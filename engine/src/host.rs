//! The Windows backend and the executor of a consented plan.
//!
//! [`RealHost`] runs the plan's programs on Windows: every argument is passed as an array, never
//! through a shell, and any program other than the plan's `wsl.exe` and `powershell.exe` is
//! refused. [`Executor`] keeps a durable journal (reusing [`Store`] and [`Journal`]) and runs the
//! steps of one consented `planId`, with ownership, resume, removal and settlement rules. The
//! opt-in native Windows API ([`preview_windows`], [`Executor::apply_windows`]) plans fresh with
//! [`provision::prepare_windows`] and the authoritative registry; the CLI keeps its earlier path.
//! Only that opt-in native path can mark the exact `wsl2` platform install as elevated, and only
//! Windows [`RealHost`] implements the dedicated no-argument UAC method. Generic [`Executor::resume`]
//! refuses elevated journals before writing anything; [`Executor::resume_windows`] is the explicit
//! native opt-in that may continue them. No command in this crate starts a real execution yet:
//! the executor is a library.

mod elevation;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::apply::Cancel;
use crate::plan::{Catalog, PlanError};
use crate::provision::{self, Expect, Preparation, Step};
pub use crate::provision::{parse_platform_verdict, PlatformVerdict};
use crate::store::{now_ms, sha256_hex, Journal, Store, StoreError, Result};
use crate::{
    decode_windows_text, detect_with, run_captured, CommandOutput, Inventory, Probe, SystemProbe, MAX_COMMAND_BYTES,
    POWERSHELL_EXE, WSL_EXE,
};

/// Version of the host journal record grammar.
const JOURNAL_VERSION: &str = "host-1";
/// The registry query: one constant read-only PowerShell script.
const REGISTRY_SCRIPT: &str = r#"$ErrorActionPreference='Stop';$base='HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss';if(-not (Test-Path -LiteralPath $base)){exit 0};$d=(Get-ItemProperty -LiteralPath $base).DefaultDistribution;if($null -ne $d){Write-Output ('default='+$d)};Get-ChildItem -LiteralPath $base | ForEach-Object { $p=Get-ItemProperty -LiteralPath $_.PSPath; if($null -ne $p.DistributionName){Write-Output ($_.PSChildName+'='+$p.DistributionName)} }"#;
/// One constant read-only PowerShell script for an estimate of a distro's virtual disk size
/// (B3): the `BasePath` of its `Lxss` key, its `VhdFileName` when present (falling back to
/// `ext4.vhdx`), then the length of that FILE — never of the path string, and it is an
/// estimate, not an upper bound (a tar can expand sparse files). The identifier arrives as a
/// separate argument, validated as a GUID by `valid_guid`.
const DISK_SIZE_SCRIPT: &str = r#"& {param($g) $ErrorActionPreference='Stop';$p=Get-ItemProperty -LiteralPath ('HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\{'+$g+'}');if($null -eq $p.BasePath){exit 1};$n=if($null -ne $p.VhdFileName){$p.VhdFileName}else{'ext4.vhdx'};$v=Join-Path ($p.BasePath -replace '^\\\\\?\\','') $n;if(-not (Test-Path -LiteralPath $v)){exit 2};Write-Output (Get-Item -LiteralPath $v -Force).Length}"#;

/// One constant read-only PowerShell script for the native Windows WSL2 platform verdict (P1,
/// P2). No user input; stable machine-readable lines. `InstallStatus` is WSL's VOLATILE key under
/// the `Lxss` key and exists only until Windows restarts. Services count as present by their
/// service key (a stopped service still counts), `vfpext` is required from build 22621, and
/// `VirtualMachinePlatform` comes from `Win32_OptionalFeature` (read-only, no elevation).
const PLATFORM_SCRIPT: &str = r#"$ErrorActionPreference='Stop';$base='HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss';if(Test-Path -LiteralPath ($base+'\InstallStatus')){Write-Output 'install_status=present';exit 0};Write-Output 'install_status=absent';$svc='HKLM:\SYSTEM\CurrentControlSet\Services\';$hns=Test-Path -LiteralPath ($svc+'HNS');$vmcompute=Test-Path -LiteralPath ($svc+'vmcompute');$vfpext=Test-Path -LiteralPath ($svc+'vfpext');if($hns){Write-Output 'service_hns=present'}else{Write-Output 'service_hns=absent'};if($vmcompute){Write-Output 'service_vmcompute=present'}else{Write-Output 'service_vmcompute=absent'};if($vfpext){Write-Output 'service_vfpext=present'}else{Write-Output 'service_vfpext=absent'};$p=Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion';if($null -eq $p.CurrentBuildNumber){exit 1};$build=[int]$p.CurrentBuildNumber.ToString();Write-Output ('build='+$build);if(-not ($hns -and $vmcompute -and ($build -lt 22621 -or $vfpext))){Write-Output 'hypervisor=not-queried';Write-Output 'feature=not-queried'}else{try{$f=Get-CimInstance -ClassName Win32_OptionalFeature -Filter "Name='VirtualMachinePlatform'" -ErrorAction Stop;if($null -eq $f){Write-Output 'feature=unknown'}else{Write-Output ('feature='+$f.InstallState)}}catch{if($_.FullyQualifiedErrorId.StartsWith('HRESULT 0x800f0831,')){Write-Output 'feature=unknown'}else{Write-Output 'feature=error'}};try{$c=Get-CimInstance -ClassName Win32_ComputerSystem -ErrorAction Stop;if($null -eq $c -or $null -eq $c.HypervisorPresent){Write-Output 'hypervisor=error'}else{Write-Output ('hypervisor='+$c.HypervisorPresent)}}catch{Write-Output 'hypervisor=error'}};"#;

/// One constant read-only PowerShell script for the drive of a distro's virtual disk: the first
/// two characters of its `Lxss` key's `BasePath` (like `D:`), which may start with `\\?\`. The identifier arrives as a
/// separate argument, validated as a GUID by `valid_guid`.
const DISTRO_DRIVE_SCRIPT: &str = r#"& {param($g) $ErrorActionPreference='Stop';$p=Get-ItemProperty -LiteralPath ('HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\{'+$g+'}');if($null -eq $p.BasePath){exit 1};Write-Output ($p.BasePath -replace '^\\\\\?\\','').Substring(0,2)}"#;

// Free space of a volume, through the Windows API directly.
#[cfg(windows)]
extern "system" {
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_bytes_available: *mut u64,
        total_bytes: *mut u64,
        total_free_bytes: *mut u64,
    ) -> i32;
}
/// The registry listing probe run during detection (L134: can take more than 10 s).
const REGISTERED_TIMEOUT: Duration = Duration::from_secs(30);
/// The native platform verdict query (WMI took more than 8 s on a fast PC; allow 30 s).
const PLATFORM_TIMEOUT: Duration = Duration::from_secs(30);
/// The per-distro disk size and drive registry probes keep the earlier bound.
const REGISTRY_TIMEOUT: Duration = Duration::from_secs(10);
/// The first check after a stop also starts the distro.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// Sending and running the guest program, and removing a distro with a large disk. Running out of
/// time is not a result: the state is looked at afterwards, as with any other failure.
const STDIN_TIMEOUT: Duration = Duration::from_secs(600);

/// One registered distro, told apart by its Windows identifier (GUID).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    pub guid: String,
    pub name: String,
}

/// Whether an elevated platform attempt was definitely not launched or might have launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevatedFailure {
    /// `ShellExecuteExW` refused before creating a process (for example UAC declined or a
    /// launch or system-directory error): an explicit native resume may try again.
    NotLaunched,
    /// A process may have been launched but its outcome is unknown (missing handle, wait
    /// timeout/failure or unreadable exit code): resume may only recheck, never relaunch.
    Ambiguous,
}

/// A classified elevation failure. `detail` is a fixed message and `os_code` is the numeric
/// Windows error code when one exists; neither comes from journal or user input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElevatedError {
    pub failure: ElevatedFailure,
    pub os_code: Option<u32>,
    pub detail: String,
}

impl ElevatedError {
    pub fn not_launched(os_code: Option<u32>, detail: impl Into<String>) -> Self {
        Self { failure: ElevatedFailure::NotLaunched, os_code, detail: detail.into() }
    }

    pub fn ambiguous(os_code: Option<u32>, detail: impl Into<String>) -> Self {
        Self { failure: ElevatedFailure::Ambiguous, os_code, detail: detail.into() }
    }
}

/// The Windows backend: what the executor needs beyond the general inventory.
pub trait Host: SystemProbe {
    /// Registered distros from the registry, GUID and name. Unreadable is an error, never a guess.
    fn registered(&self) -> std::result::Result<Vec<Registered>, String>;
    /// Typed native-Windows platform readiness (P1, P2). The default is unknown, never ready.
    fn platform_verdict(&self) -> PlatformVerdict {
        PlatformVerdict::Unknown("this backend has no platform verdict".to_string())
    }
    /// Runs a command attached to the terminal: the user sees it, no timeout.
    fn run_attached(&self, args: &[String]) -> std::result::Result<CommandOutput, String>;
    /// Runs a read-only command, bounded and with captured output.
    fn run_read_only(&self, args: &[String], timeout: Duration)
        -> std::result::Result<CommandOutput, String>;
    /// The same, but cancelling kills the child while it is being waited on (the ACL search of
    /// the preview, whose `wsl.exe` can take minutes). Killing a read-only child stops nothing
    /// and starts nothing in WSL. The default keeps waiting until the time limit.
    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &Cancel,
    ) -> std::result::Result<CommandOutput, String> {
        let _ = cancel;
        self.run_read_only(args, timeout)
    }
    /// Runs a command with bytes on stdin, bounded and with captured output.
    fn run_stdin(&self, args: &[String], stdin: &[u8], timeout: Duration)
        -> std::result::Result<CommandOutput, String>;

    /// Runs `wsl.exe` in a visible console window of its own and waits for its exit code
    /// (J4): the console has its own input and output, nothing is captured, and sudo asks
    /// its password there. There is no timeout. The default refuses, so no backend can run
    /// an install by accident, and every existing implementor keeps its behaviour.
    fn run_console(&self, args: &[String]) -> std::result::Result<CommandOutput, String> {
        let _ = args;
        Err("this backend has no visible console".to_string())
    }

    /// Runs only the fixed platform install `wsl.exe --install --no-distribution` elevated
    /// through UAC, with no arguments from the caller or journal. The default refuses, so no
    /// backend (and none of the CLI or Linux paths) can elevate by accident.
    fn run_elevated_platform_install(&self) -> std::result::Result<CommandOutput, ElevatedError> {
        Err(ElevatedError::not_launched(None, "this backend has no elevation"))
    }

    /// Size in bytes of the distro's virtual disk, an estimate of its export's size — never an
    /// upper bound, since a tar can expand sparse files. Unknown is an error, never zero (B3).
    fn disk_size(&self, guid: &str) -> std::result::Result<u64, String> {
        let _ = guid;
        Err("the disk size is not available".to_string())
    }

    /// Free bytes on the volume that would hold `folder`. Unknown is an error, never zero (B3).
    fn free_space(&self, folder: &Path) -> std::result::Result<u64, String> {
        let _ = folder;
        Err("the free space is not available".to_string())
    }

    /// The drive (like `D:`) of the volume that holds the distro's virtual disk, read from its
    /// `Lxss` key's `BasePath`; unknown is `None`, never a guess.
    fn distro_drive(&self, guid: &str) -> Option<String> {
        let _ = guid;
        None
    }

    /// Exports the distro's files to `target` with no time limit; cancelling kills the export
    /// process (B8).
    fn export(
        &self,
        distro: &str,
        target: &Path,
        cancel: &Cancel,
    ) -> std::result::Result<CommandOutput, String> {
        let _ = (distro, target, cancel);
        Err("export is not available".to_string())
    }
}

/// The real backend. The programs are fields so tests can point them at a fake script; the
/// plan's fixed program paths are translated and any other program is refused (D1).
#[derive(Debug, Clone)]
pub struct RealHost {
    pub wsl: PathBuf,
    pub powershell: PathBuf,
    /// Working directory for the spawned programs, when set.
    pub dir: Option<PathBuf>,
}

impl Default for RealHost {
    fn default() -> Self {
        Self { wsl: WSL_EXE.into(), powershell: POWERSHELL_EXE.into(), dir: None }
    }
}

impl RealHost {
    /// Translates the plan's fixed program paths; every other program is refused.
    fn program(&self, requested: &str) -> std::result::Result<String, String> {
        match requested {
            WSL_EXE => Ok(self.wsl.to_string_lossy().into_owned()),
            POWERSHELL_EXE => Ok(self.powershell.to_string_lossy().into_owned()),
            _ => Err(format!("refused program {requested}")),
        }
    }

    fn command(&self, program: &Path, args: &[String]) -> Command {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(dir) = &self.dir {
            command.current_dir(dir);
        }
        command
    }
}

impl SystemProbe for RealHost {
    fn os(&self) -> String {
        std::env::consts::OS.to_string()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn file_exists(&self, absolute_path: &str) -> std::result::Result<bool, String> {
        let real = match absolute_path {
            WSL_EXE => self.wsl.to_string_lossy().into_owned(),
            POWERSHELL_EXE => self.powershell.to_string_lossy().into_owned(),
            other => other.to_string(),
        };
        crate::RealSystem.file_exists(&real)
    }

    fn read_text_bounded(&self, absolute_path: &str, max_bytes: usize) -> std::result::Result<String, String> {
        crate::RealSystem.read_text_bounded(absolute_path, max_bytes)
    }

    fn run_bounded(
        &self,
        absolute_program: &str,
        args: &[&str],
        timeout: Duration,
        max_bytes: usize,
    ) -> std::result::Result<CommandOutput, String> {
        let program = self.program(absolute_program)?;
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        run_captured(Path::new(&program), &args, None, Some(timeout), self.dir.as_deref(), max_bytes, None)
    }
}

impl Host for RealHost {
    fn registered(&self) -> std::result::Result<Vec<Registered>, String> {
        read_registered(self)
    }

    fn platform_verdict(&self) -> PlatformVerdict {
        read_platform_verdict(self)
    }

    fn run_attached(&self, args: &[String]) -> std::result::Result<CommandOutput, String> {
        // stdio is inherited: the user sees the window. No timeout (D1).
        let status = self
            .command(&self.wsl, args)
            .status()
            .map_err(|err| format!("spawn {}: {err}", self.wsl.display()))?;
        Ok(CommandOutput {
            exit_code: status.code(),
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
        })
    }

    fn run_read_only(
        &self,
        args: &[String],
        timeout: Duration,
    ) -> std::result::Result<CommandOutput, String> {
        run_captured(&self.wsl, args, None, Some(timeout), self.dir.as_deref(), MAX_COMMAND_BYTES, None)
    }

    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &Cancel,
    ) -> std::result::Result<CommandOutput, String> {
        run_captured(&self.wsl, args, None, Some(timeout), self.dir.as_deref(), MAX_COMMAND_BYTES, Some(cancel))
    }

    fn run_stdin(
        &self,
        args: &[String],
        stdin: &[u8],
        timeout: Duration,
    ) -> std::result::Result<CommandOutput, String> {
        run_captured(&self.wsl, args, Some(stdin), Some(timeout), self.dir.as_deref(), MAX_COMMAND_BYTES, None)
    }

    /// The visible console (J4): `wsl.exe` in a new console window (CREATE_NEW_CONSOLE,
    /// value 0x10 compared with the mingw `winbase.h` of the toolchain), with the console's
    /// own input and output — nothing is captured, no timeout (D1). Only Windows. NOT
    /// PROVEN on Windows: that a program without a console of its own gives the new
    /// window working input and output — that needs the real Windows trial.
    #[cfg(windows)]
    fn run_console(&self, args: &[String]) -> std::result::Result<CommandOutput, String> {
        use std::os::windows::process::CommandExt;
        /// `winbase.h`: `#define CREATE_NEW_CONSOLE 0x10`.
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let status = self
            .command(&self.wsl, args)
            .creation_flags(CREATE_NEW_CONSOLE)
            .status()
            .map_err(|err| format!("spawn {}: {err}", self.wsl.display()))?;
        Ok(CommandOutput {
            exit_code: status.code(),
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
        })
    }

    /// Outside Windows nothing can run by accident (J4).
    #[cfg(not(windows))]
    fn run_console(&self, _args: &[String]) -> std::result::Result<CommandOutput, String> {
        Err("the visible console needs Windows".to_string())
    }

    /// Only Windows can elevate, through the fixed `ShellExecuteExW` command in `elevation`.
    fn run_elevated_platform_install(&self) -> std::result::Result<CommandOutput, ElevatedError> {
        elevation::run_elevated_platform_install()
    }

    /// The virtual disk behind the GUID, read from its `Lxss` key's `BasePath` (B3). The value
    /// is an estimate of the copy's size, not an upper bound.
    fn disk_size(&self, guid: &str) -> std::result::Result<u64, String> {
        if !valid_guid(guid) {
            return Err("not a valid distro identifier".to_string());
        }
        // The script adds the braces of the registry key itself.
        let guid = guid.trim_start_matches('{').trim_end_matches('}');
        let args: Vec<String> = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", DISK_SIZE_SCRIPT, guid]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        let output = run_captured(
            &self.powershell,
            &args,
            None,
            Some(REGISTRY_TIMEOUT),
            self.dir.as_deref(),
            MAX_COMMAND_BYTES,
            None,
        )?;
        if output.timed_out || output.truncated {
            return Err("incomplete disk size output".to_string());
        }
        if output.exit_code != Some(0) {
            return Err(format!("disk size query exited with {:?}", output.exit_code));
        }
        let text = decode_windows_text(&output.stdout);
        text.trim().parse::<u64>().map_err(|_| "the virtual disk size is unknown".to_string())
    }

    /// The drive of the distro's virtual disk, from its `Lxss` key's `BasePath`. A failing query
    /// or a strange answer is `None`, never a guess.
    fn distro_drive(&self, guid: &str) -> Option<String> {
        if !valid_guid(guid) {
            return None;
        }
        // The script adds the braces of the registry key itself.
        let guid = guid.trim_start_matches('{').trim_end_matches('}');
        let args: Vec<String> = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", DISTRO_DRIVE_SCRIPT, guid]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        let output = run_captured(
            &self.powershell,
            &args,
            None,
            Some(REGISTRY_TIMEOUT),
            self.dir.as_deref(),
            MAX_COMMAND_BYTES,
            None,
        )
        .ok()?;
        if output.timed_out || output.truncated || output.exit_code != Some(0) {
            return None;
        }
        let text = decode_windows_text(&output.stdout).trim().to_string();
        let text = text.trim_end_matches('\\').trim_end_matches('/').to_string();
        let bytes = text.as_bytes();
        let valid = bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if valid { Some(text.to_uppercase()) } else { None }
    }

    /// Free bytes on the volume of the nearest existing ancestor of `folder` (B3).
    #[cfg(windows)]
    fn free_space(&self, folder: &Path) -> std::result::Result<u64, String> {
        use std::os::windows::ffi::OsStrExt;
        let existing = folder
            .ancestors()
            .find(|path| path.exists())
            .ok_or_else(|| "no existing folder to query".to_string())?;
        let wide = existing.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let mut free: u64 = 0;
        let ok =
            unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        if ok == 0 {
            return Err("the free space query failed".to_string());
        }
        Ok(free)
    }

    #[cfg(not(windows))]
    fn free_space(&self, folder: &Path) -> std::result::Result<u64, String> {
        let _ = folder;
        Err("the free space needs Windows".to_string())
    }

    /// Exports the distro with no time limit; cancelling kills the export process (B8, L20).
    fn export(
        &self,
        distro: &str,
        target: &Path,
        cancel: &Cancel,
    ) -> std::result::Result<CommandOutput, String> {
        let args = vec!["--export".to_string(), distro.to_string(), target.to_string_lossy().into_owned()];
        run_captured(&self.wsl, &args, None, None, self.dir.as_deref(), MAX_COMMAND_BYTES, Some(cancel))
    }
}

/// Reads the registered distros through the host's PowerShell probe, bounded and with fixed
/// argv. Timed-out, truncated or failing output is an error, never a guess.
fn read_registered<S: SystemProbe + ?Sized>(probe: &S) -> std::result::Result<Vec<Registered>, String> {
    let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", REGISTRY_SCRIPT];
    let output = probe.run_bounded(POWERSHELL_EXE, &args, REGISTERED_TIMEOUT, MAX_COMMAND_BYTES)?;
    if output.timed_out || output.truncated {
        return Err("incomplete registry output".to_string());
    }
    if output.exit_code != Some(0) {
        return Err(format!("registry query exited with {:?}", output.exit_code));
    }
    parse_registry(&decode_windows_text(&output.stdout))
}

/// Reads the typed native platform verdict through the host's fixed PowerShell probe, bounded
/// and with fixed argv. Any timeout, truncation, failing exit or malformed answer is unknown.
fn read_platform_verdict<S: SystemProbe + ?Sized>(probe: &S) -> PlatformVerdict {
    let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", PLATFORM_SCRIPT];
    let output = match probe.run_bounded(POWERSHELL_EXE, &args, PLATFORM_TIMEOUT, MAX_COMMAND_BYTES) {
        Ok(output) => output,
        Err(error) => return PlatformVerdict::Unknown(error),
    };
    if output.timed_out || output.truncated {
        return PlatformVerdict::Unknown("incomplete platform probe output".to_string());
    }
    if output.exit_code != Some(0) {
        return PlatformVerdict::Unknown(format!("platform probe exited with {:?}", output.exit_code));
    }
    parse_platform_verdict(&decode_windows_text(&output.stdout))
}

/// Parses the registry query output: an optional `default=<guid>` line and `<guid>=<name>` lines.
fn parse_registry(text: &str) -> std::result::Result<Vec<Registered>, String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, name)) = line.split_once('=') else {
            return Err("unexpected registry line".to_string());
        };
        if key == "default" {
            continue;
        }
        if !valid_guid(key) || name.is_empty() || name.contains('=') {
            return Err("unexpected registry entry".to_string());
        }
        let guid = key.trim_start_matches('{').trim_end_matches('}').to_string();
        out.push(Registered { guid, name: name.to_string() });
    }
    Ok(out)
}

/// Normalized GUID identity: case and surrounding braces do not change who a distro is.
fn guid_key(text: &str) -> String {
    text.trim_start_matches('{').trim_end_matches('}').to_ascii_lowercase()
}

fn same_guid(a: &str, b: &str) -> bool {
    guid_key(a) == guid_key(b)
}

/// Duplicate or ambiguous names are grouped the same way the Windows planner groups them.
fn same_or_ambiguous_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || (!a.is_empty() && a.to_lowercase() == b.to_lowercase())
        || (!a.is_empty() && a.to_uppercase() == b.to_uppercase())
}

/// Registry evidence is only usable when every identifier and name is unique and non-empty.
fn validate_registered(registered: &[Registered]) -> std::result::Result<(), String> {
    let mut guids = BTreeSet::new();
    let mut names: Vec<&str> = Vec::new();
    for entry in registered {
        let key = guid_key(&entry.guid);
        if key.is_empty() || !guids.insert(key) {
            return Err("the registry contains duplicate or empty distro identifiers".to_string());
        }
        if entry.name.is_empty() || names.iter().any(|name| same_or_ambiguous_name(name, &entry.name)) {
            return Err("the registry contains duplicate or empty distro names".to_string());
        }
        names.push(&entry.name);
    }
    Ok(())
}

/// The registry stores GUIDs with or without braces; both spellings are accepted.
fn valid_guid(text: &str) -> bool {
    let text = text.trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12] == parts.iter().map(|part| part.len()).collect::<Vec<_>>()[..]
        && text.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

/// The inventory, completed with the registry: `wsl.exe --list` fails when there are no distros,
/// and a WSL too old to have its own package still has its distros registered.
pub fn detect_host(host: &dyn Host) -> Inventory {
    let mut inventory = detect_with(host);
    match &mut inventory.wsl {
        Probe::Present(info) if matches!(info.distros, Probe::Unknown(_)) => {
            if matches!(host.registered(), Ok(list) if list.is_empty()) {
                info.distros = Probe::Present(Vec::new());
            }
        }
        Probe::Absent => match host.registered() {
            Ok(list) if list.is_empty() => {}
            Ok(_) => inventory.wsl = Probe::Unknown("this WSL is too old: it has distros but no package".to_string()),
            Err(error) => inventory.wsl = Probe::Unknown(format!("the registered distros could not be read: {error}")),
        },
        _ => {}
    }
    inventory
}

/// Native Windows preview: fresh detection, host facts and the host's authoritative registry fed
/// to [`provision::prepare_windows`]. Opt-in library API; `wwm-plan` and [`Executor::apply`] keep
/// their Linux/WSL path. A registry error becomes evidence for the planner (blocked as
/// `registry-unreadable`), never an empty list.
pub fn preview_windows(
    host: &dyn Host,
    catalog: &Catalog,
    profile: &str,
    name: &str,
) -> std::result::Result<Preparation, PlanError> {
    windows_plan(host, catalog, profile, name).map(|(preparation, _)| preparation)
}

fn windows_plan(
    host: &dyn Host,
    catalog: &Catalog,
    profile: &str,
    name: &str,
) -> std::result::Result<(Preparation, Probe<Vec<Registered>>), PlanError> {
    let mut inventory = detect_with(host);
    let facts = provision::probe_host(host);
    let platform = host.platform_verdict();
    // The authoritative registry is read after probing, so a distro that arrived during the
    // probes is part of the evidence used for planning and the pre-existing GUIDs.
    let registered = match host.registered() {
        Ok(list) => Probe::Present(list),
        Err(error) => Probe::Unknown(error),
    };
    // Normalize only the reliably empty WSL list with a fresh empty registry; never use the
    // registry to turn an absent WSL into an "old WSL" diagnostic.
    if let (Probe::Present(info), Probe::Present(list)) = (&mut inventory.wsl, &registered) {
        if matches!(info.distros, Probe::Unknown(_)) && list.is_empty() {
            info.distros = Probe::Present(Vec::new());
        }
    }
    let preparation =
        provision::prepare_windows_with_platform(catalog, profile, &inventory, &facts, &registered, &platform, name)?;
    Ok((preparation, registered))
}

/// How the executor runs one command of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Attached to the terminal: the user sees it, no timeout.
    Attached,
    /// Visible console window of its own (the native Windows first-start prompt).
    Console,
    /// With captured output and bytes on stdin (the guest program goes over stdin once).
    Stdin,
    /// Read-only and bounded.
    ReadOnly,
    /// The exact native Windows platform install, elevated through UAC. Only `wsl2` step id
    /// with the fixed program and arguments may carry it; old journals never do.
    Elevated,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Attached => "attached",
            Self::Console => "console",
            Self::Stdin => "stdin",
            Self::ReadOnly => "read-only",
            Self::Elevated => "elevated",
        }
    }

    fn parse(label: &str) -> Option<Self> {
        [Self::Attached, Self::Console, Self::Stdin, Self::ReadOnly, Self::Elevated]
            .into_iter()
            .find(|mode| mode.label() == label)
    }
}

/// One executable step, rebuilt from the plan at apply time and from the journal at resume.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ExecStep {
    id: String,
    commands: Vec<(Mode, Vec<String>)>,
    checks: Vec<(Vec<String>, Expect)>,
}

/// The guest's fixed one-line answer, as recorded in the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Kept,
    Applied(String),
    Review,
    Failed(String),
}

impl Answer {
    fn kind(&self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::Applied(_) => "applied",
            Self::Review => "review",
            Self::Failed(_) => "error",
        }
    }

    fn arg(&self) -> Option<&str> {
        match self {
            Self::Applied(id) => Some(id),
            Self::Failed(code) => Some(code),
            _ => None,
        }
    }

    /// Parses the guest's one fixed line. Anything else is `None`: output never goes to the journal.
    fn parse(text: &str) -> Option<Self> {
        let line = text.lines().next()?.trim();
        match line {
            "kept" => return Some(Self::Kept),
            "review" => return Some(Self::Review),
            _ => {}
        }
        let (kind, value) = line.split_once(' ')?;
        let value = value.trim();
        // Run ids and error codes only, so nothing else can end up in the journal.
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        let one_word = (1..=64).contains(&value.len()) && value.bytes().all(plain);
        match kind {
            "applied" if one_word => Some(Self::Applied(value.to_string())),
            "error" if one_word => Some(Self::Failed(value.to_string())),
            _ => None,
        }
    }
}

/// Why a step stopped the run, and the state the run ends in.
struct Stop {
    code: String,
    state: RunState,
}

impl Stop {
    fn new(code: &'static str, state: RunState) -> Self {
        Self { code: code.to_string(), state }
    }
}

/// Journal states of a host run. `unsettled` ones block a new apply (D12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Done,
    Partial,
    Cancelled,
    /// The process died; `resume` or `close` is required.
    Interrupted,
    /// A distro with the planned name appeared but this run does not own it.
    Uncertain,
    /// The platform was installed but WSL needs a Windows restart first.
    PendingRestart,
    /// The owned distro could not be removed yet; `remove` can be retried.
    RemovalIncomplete,
    /// The owned distro was removed.
    Removed,
    /// An unsettled run that the user settled by hand; nothing was touched.
    Closed,
}

impl RunState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Partial => "partial",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Uncertain => "uncertain",
            Self::PendingRestart => "pending-restart",
            Self::RemovalIncomplete => "removal-incomplete",
            Self::Removed => "removed",
            Self::Closed => "closed",
        }
    }

    fn parse(label: &str) -> Option<Self> {
        [
            Self::Done,
            Self::Partial,
            Self::Cancelled,
            Self::Interrupted,
            Self::Uncertain,
            Self::PendingRestart,
            Self::RemovalIncomplete,
            Self::Removed,
            Self::Closed,
        ]
        .into_iter()
        .find(|state| state.label() == label)
    }

    /// Runs in this state block a new apply until they are settled (D12).
    fn unsettled(self) -> bool {
        matches!(
            self,
            Self::Interrupted | Self::Uncertain | Self::PendingRestart | Self::RemovalIncomplete
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub step: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub state: RunState,
    pub run: Option<String>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    pub id: String,
    pub state: RunState,
    pub distro: String,
}

/// An unsettled run from the host journal (D12): the exact run that blocks a new apply,
/// with its recorded step ids and whether an elevated platform install may still be running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsettledRun {
    pub id: String,
    pub state: RunState,
    pub distro: String,
    pub steps: Vec<String>,
    /// Step ids already checked when the journal was read.
    pub checked: Vec<String>,
    /// Step ids already skipped when the journal was read.
    pub skipped: Vec<String>,
    pub elevation_uncertain: bool,
}

/// A partial or cancelled run that started at least one step and the engine can resume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumableRun {
    pub id: String,
    pub state: RunState,
    pub distro: String,
    /// The step where it stopped, when the journal shows it.
    pub step: Option<String>,
    /// The failure code where it stopped, when the journal has one.
    pub code: Option<String>,
    pub steps: Vec<String>,
    pub checked: Vec<String>,
    pub skipped: Vec<String>,
}

/// Progress of the run, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started(String),
    Checked(String),
    Skipped(String),
    Failed(String, String),
}

/// A recorded execution, as replayed from the journal.
#[derive(Default)]
struct RunData {
    plan_id: String,
    profile: String,
    distro: String,
    steps_hash: String,
    steps: Vec<ExecStep>,
    pre_guids: Vec<String>,
    owned: Option<String>,
    /// A previously owned distro vanished and was released (D6, P7).
    released: bool,
    started: BTreeSet<usize>,
    checked: BTreeSet<usize>,
    skipped: BTreeSet<usize>,
    failed: Option<(usize, String)>,
    exits: BTreeMap<(usize, usize), i32>,
    answers: BTreeMap<usize, Answer>,
    elevated: BTreeMap<usize, (ElevatedState, Option<u32>)>,
    state: RunState,
}

/// The explicit opt-in required to resume an elevated platform journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResumeOptIn {
    /// Generic resume and the CLI: elevated journals are refused before any write.
    Generic,
    /// Native Windows API (`resume_windows`): elevated journals may continue.
    NativeWindowsElevated,
}

/// Durable state of one elevated platform dispatch, independent of process output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElevatedState {
    /// Dispatch began; no definite launch attempt result was recorded.
    Dispatched,
    /// Definitely not launched; explicit native resume may retry after checks fail.
    NotLaunched,
    /// A process may have launched; resume may only recheck.
    Ambiguous,
}

impl ElevatedState {
    fn label(self) -> &'static str {
        match self {
            Self::Dispatched => "dispatched",
            Self::NotLaunched => "not-launched",
            Self::Ambiguous => "ambiguous",
        }
    }

    fn parse(label: &str) -> Option<Self> {
        [Self::Dispatched, Self::NotLaunched, Self::Ambiguous]
            .into_iter()
            .find(|state| state.label() == label)
    }
}

impl Default for RunState {
    fn default() -> Self {
        Self::Interrupted
    }
}

/// What `removal(run)` would delete. Handing it to [`Executor::remove`] is the consent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    run: String,
    distro: String,
    guid: String,
    /// The exact command that would delete the distro.
    pub command: Vec<String>,
    consent: String,
}

impl Removal {
    pub fn distro(&self) -> &str {
        &self.distro
    }

    pub fn guid(&self) -> &str {
        &self.guid
    }

    /// What the user would see: the command and what it deletes.
    pub fn describe(&self) -> String {
        format!(
            "{} deletes the distro {} (identifier {guid}) and everything inside it",
            self.command.join(" "),
            self.distro,
            guid = self.guid,
        )
    }
}

pub struct Executor {
    store: Store,
}

impl Executor {
    /// `state` is the host journal directory (on the Windows side in production).
    pub fn open(state: &Path) -> Result<Self> {
        Ok(Self { store: Store::open(state)? })
    }

    /// Recorded executions, oldest first.
    pub fn runs(&self) -> Result<Vec<RunInfo>> {
        let mut out = Vec::new();
        for id in self.store.run_ids()? {
            if let Some(data) = self.load(&id).map_err(|error| named(&id, error))? {
                out.push(RunInfo { id, state: data.state, distro: data.distro });
            }
        }
        Ok(out)
    }

    /// The first unsettled run (D12), if any, with its exact identity, step ids and whether
    /// an elevated platform install may still be running.
    pub fn unsettled(&self) -> Result<Option<UnsettledRun>> {
        for id in self.store.run_ids()? {
            if let Some(data) = self.load(&id).map_err(|error| named(&id, error))? {
                if data.state.unsettled() {
                    let elevation_uncertain = elevation_uncertain(&data);
                    let (steps, checked, skipped) = step_lists(&data);
                    return Ok(Some(UnsettledRun {
                        id,
                        state: data.state,
                        distro: data.distro,
                        steps,
                        checked,
                        skipped,
                        elevation_uncertain,
                    }));
                }
            }
        }
        Ok(None)
    }

    /// Partial and cancelled runs that started a step and can still be resumed (D6, D8).
    /// Runs that never started a step and removed runs are left out; `close` does not accept them.
    pub fn resumable(&self) -> Result<Vec<ResumableRun>> {
        let mut out = Vec::new();
        for id in self.store.run_ids()? {
            let Some(data) = self.load(&id).map_err(|error| named(&id, error))? else { continue };
            if !matches!(data.state, RunState::Partial | RunState::Cancelled) || data.started.is_empty() {
                continue;
            }
            if fingerprint(&data.steps) != data.steps_hash {
                continue;
            }
            let (steps, checked, skipped) = step_lists(&data);
            // A failure whose step passed in a later attempt no longer says where it stopped.
            let failed = data
                .failed
                .as_ref()
                .filter(|(index, _)| !data.checked.contains(index) && !data.skipped.contains(index));
            let (step, code) = match failed {
                Some((index, code)) => (data.steps.get(*index).map(|step| step.id.clone()), Some(code.clone())),
                None => (first_unfinished(&data), None),
            };
            out.push(ResumableRun { id, state: data.state, distro: data.distro, step, code, steps, checked, skipped });
        }
        Ok(out)
    }

    /// Runs a consented plan. Plans again with fresh detection first; refuses unless the plan id
    /// still matches and nothing stands in the way (D3). Everything is durable before the first
    /// command.
    pub fn apply(
        &self,
        host: &dyn Host,
        catalog: &Catalog,
        profile: &str,
        name: &str,
        plan_id: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        check_guest(guest)?;
        if let Some(run) = self.unsettled_run()? {
            return Err(StoreError::new(
                "unfinished-run",
                format!("settle run {run} first: resume, close or remove it"),
            ));
        }
        let inventory = detect_with(host);
        let facts = provision::probe_host(host);
        let preparation = match provision::prepare(catalog, profile, &inventory, &facts, name) {
            Ok(preparation) => preparation,
            Err(error) => {
                return Err(StoreError::new("plan-blocked", format!("{} ({})", error.code, error.message)))
            }
        };
        if !preparation.problems.is_empty() {
            let codes = preparation.problems.iter().map(|p| p.code).collect::<Vec<_>>().join(", ");
            return Err(StoreError::new("plan-blocked", format!("the plan is blocked: {codes}")));
        }
        if preparation.plan_id() != plan_id {
            return Err(StoreError::new("authorization-stale", "the plan changed since it was consented"));
        }
        let registered = host
            .registered()
            .map_err(|error| StoreError::new("registry-unreadable", error))?;
        if registered.iter().any(|entry| entry.name.eq_ignore_ascii_case(name)) {
            return Err(StoreError::new(
                "distro-exists",
                "that name is already registered; existing distros are never changed",
            ));
        }
        let steps = exec_steps(&preparation.steps);
        let id = self.store.create_run()?;
        let mut journal = Journal::create(&self.journal_path(&id))?;
        self.prepare_journal(&mut journal, plan_id, profile, name, &steps, &registered)
            .map_err(|error| named(&id, error))?;
        let data = self.load(&id)?.ok_or_else(corrupt)?;
        self.execute(host, &id, data, journal, guest, cancel, observe, false).map_err(|error| named(&id, error))
    }

    /// Opt-in native Windows apply: replans fresh with [`preview_windows`], refuses a blocked
    /// plan or a different `planId`, records everything durably, and then runs through the same
    /// journal and executor. The `linux-user` prompt uses the visible console (never collected
    /// credentials). The CLI still calls [`Executor::apply`]. A run whose exact platform install
    /// is elevated may only be continued through [`Executor::resume_windows`].
    pub fn apply_windows(
        &self,
        host: &dyn Host,
        catalog: &Catalog,
        profile: &str,
        name: &str,
        plan_id: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        self.apply_windows_created(host, catalog, profile, name, plan_id, guest, cancel, observe, &mut |_| {})
    }

    /// Same as [`Executor::apply_windows`], and reports the exact run id it created to
    /// `created` before executing any step (so a caller can name its own run even if the run
    /// fails or panics). `created` is never called when no run was created.
    pub fn apply_windows_created(
        &self,
        host: &dyn Host,
        catalog: &Catalog,
        profile: &str,
        name: &str,
        plan_id: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
        created: &mut dyn FnMut(&str),
    ) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        check_guest(guest)?;
        if let Some(run) = self.unsettled_run()? {
            return Err(StoreError::new(
                "unfinished-run",
                format!("settle run {run} first: resume, close or remove it"),
            ));
        }
        let (preparation, registered) = windows_plan(host, catalog, profile, name)
            .map_err(|error| StoreError::new("plan-blocked", format!("{} ({})", error.code, error.message)))?;
        if !preparation.problems.is_empty() {
            let codes = preparation.problems.iter().map(|p| p.code).collect::<Vec<_>>().join(", ");
            return Err(StoreError::new("plan-blocked", format!("the plan is blocked: {codes}")));
        }
        if preparation.plan_id() != plan_id {
            return Err(StoreError::new("authorization-stale", "the plan changed since it was consented"));
        }
        let Probe::Present(registered) = registered else {
            return Err(StoreError::new("registry-unreadable", "the registered distros could not be read"));
        };
        let steps = exec_steps_windows(&preparation.steps);
        let id = self.store.create_run()?;
        let mut journal = Journal::create(&self.journal_path(&id))?;
        self.prepare_journal(&mut journal, plan_id, profile, name, &steps, &registered)
            .map_err(|error| named(&id, error))?;
        let data = self.load(&id)?.ok_or_else(corrupt)?;
        created(&id);
        self.execute(host, &id, data, journal, guest, cancel, observe, true).map_err(|error| named(&id, error))
    }

    /// Continues an interrupted, partial, cancelled, pending-restart or uncertain run from its
    /// journal (D6). The recorded steps must still hash to the recorded value. A journal with
    /// the exact elevated platform install is refused before any write: only the explicit
    /// native opt-in [`Executor::resume_windows`] may continue it.
    pub fn resume(
        &self,
        host: &dyn Host,
        run: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        self.resume_with(host, run, guest, cancel, observe, &mut || {}, ResumeOptIn::Generic)
    }

    /// Opt-in native Windows resume: same as [`Executor::resume`], and also permits a journal
    /// whose exact platform install step is elevated (created by [`Executor::apply_windows`]).
    /// Generic resume and the CLI never use this entry point.
    pub fn resume_windows(
        &self,
        host: &dyn Host,
        run: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        self.resume_windows_begun(host, run, guest, cancel, observe, &mut || {})
    }

    /// Same as [`Executor::resume_windows`], and calls `begun` once the run was accepted and
    /// its resumption is durable, before executing any step. `begun` is never called when the
    /// resume is refused, so a caller can tell a refusal from a step that failed.
    pub fn resume_windows_begun(
        &self,
        host: &dyn Host,
        run: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
        begun: &mut dyn FnMut(),
    ) -> Result<Outcome> {
        self.resume_with(host, run, guest, cancel, observe, begun, ResumeOptIn::NativeWindowsElevated)
    }

    fn resume_with(
        &self,
        host: &dyn Host,
        run: &str,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
        begun: &mut dyn FnMut(),
        opt_in: ResumeOptIn,
    ) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        check_guest(guest)?;
        let data = self.load(run)?.ok_or_else(|| StoreError::new("unknown-run", "no such execution"))?;
        if opt_in == ResumeOptIn::Generic && has_elevated_steps(&data.steps) {
            return Err(StoreError::new(
                "native-resume-required",
                "elevated runs must be resumed through the native Windows API",
            ));
        }
        match data.state {
            RunState::Interrupted
            | RunState::Partial
            | RunState::Cancelled
            | RunState::Uncertain
            | RunState::PendingRestart => {}
            RunState::RemovalIncomplete => {
                return Err(StoreError::new("not-resumable", "retry the removal instead"))
            }
            RunState::Done | RunState::Removed | RunState::Closed => {
                return Err(StoreError::new("not-resumable", "the execution is already settled"))
            }
        }
        if fingerprint(&data.steps) != data.steps_hash {
            return Err(StoreError::new("plan-changed", "the recorded steps do not match their hash"));
        }
        let mut journal = Journal::reopen(&self.journal_path(run))?;
        journal.append(&["resume", &now_ms().to_string()])?;
        begun();
        let native = opt_in == ResumeOptIn::NativeWindowsElevated;
        self.execute(host, run, data, journal, guest, cancel, observe, native).map_err(|error| named(run, error))
    }

    /// Describes exactly what would be deleted. Only for the owned distro, still under the same
    /// name, never one that existed before and never the distro the engine runs in (D11).
    pub fn removal(&self, host: &dyn Host, run: &str) -> Result<Removal> {
        let _lock = self.store.lock()?;
        let data = self.load(run)?.ok_or_else(|| StoreError::new("unknown-run", "no such execution"))?;
        let owned = data
            .owned
            .clone()
            .ok_or_else(|| StoreError::new("not-owned", "this run owns no distro"))?;
        if data.state != RunState::Removed {
            self.still_registered(host, &data, &owned)?;
        }
        Ok(Removal {
            run: run.to_string(),
            distro: data.distro.clone(),
            guid: owned.clone(),
            command: vec![provision::WSL_PROGRAM.to_string(), "--unregister".to_string(), data.distro.clone()],
            consent: sha256_hex(format!("{run}|{}|{owned}", data.distro).as_bytes()),
        })
    }

    /// Removes the owned distro after consent. Done when the GUID is gone; otherwise
    /// `removal-incomplete`, which can be retried (D11). Unregistering deletes the durable
    /// core's journal inside the distro too, so the file step is not undone separately.
    pub fn remove(
        &self,
        host: &dyn Host,
        removal: &Removal,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        let data = self
            .load(&removal.run)?
            .ok_or_else(|| StoreError::new("unknown-run", "no such execution"))?;
        let consent = sha256_hex(format!("{}|{}|{}", removal.run, removal.distro, removal.guid).as_bytes());
        if data.owned.as_deref() != Some(&removal.guid)
            || data.distro != removal.distro
            || consent != removal.consent
        {
            return Err(StoreError::new(
                "authorization-stale",
                "the removal description no longer matches the run",
            ));
        }
        let mut journal = Journal::reopen(&self.journal_path(&removal.run))?;
        if data.state != RunState::Removed {
            if !self.still_registered(host, &data, &removal.guid)? {
                // Already gone, by an earlier attempt or by hand: there is nothing to run.
                journal.append(&["removed", &now_ms().to_string()])?;
                journal.append(&["end", RunState::Removed.label(), &now_ms().to_string()])?;
                return Ok(Outcome { state: RunState::Removed, run: Some(removal.run.clone()), problems: Vec::new() });
            }
            journal.append(&["remove", &now_ms().to_string()])?;
            observe(&Event::Started(REMOVAL_STEP.to_string()));
            // The progress callback may have changed the registry: revalidate identity
            // immediately before the destructive command.
            let registered = self.checked_registered(host)?;
            let named = registered.iter().find(|entry| entry.name.eq_ignore_ascii_case(&data.distro));
            let owned_left = registered.iter().any(|entry| same_guid(&entry.guid, &removal.guid));
            match named {
                Some(entry) if same_guid(&entry.guid, &removal.guid) => {}
                None if !owned_left => {
                    journal.append(&["removed", &now_ms().to_string()])?;
                    journal.append(&["end", RunState::Removed.label(), &now_ms().to_string()])?;
                    observe(&Event::Checked(REMOVAL_STEP.to_string()));
                    return Ok(Outcome {
                        state: RunState::Removed,
                        run: Some(removal.run.clone()),
                        problems: Vec::new(),
                    });
                }
                _ => {
                    return Err(StoreError::new(
                        "distro-changed",
                        "the name no longer belongs to the owned distro",
                    ))
                }
            }
            let argv = [provision::WSL_PROGRAM.to_string(), "--unregister".to_string(), data.distro.clone()];
            let output = self.wsl_command(host, Mode::Stdin, &argv, &[])?;
            if let Some(code) = output.exit_code {
                journal.append(&["remove-exit", &code.to_string()])?;
            }
            let registered = self.checked_registered(host)?;
            if registered.iter().any(|entry| same_guid(&entry.guid, &removal.guid)) {
                journal.append(&["end", RunState::RemovalIncomplete.label(), &now_ms().to_string()])?;
                observe(&Event::Failed(REMOVAL_STEP.to_string(), "removal-incomplete".to_string()));
                return Ok(Outcome {
                    state: RunState::RemovalIncomplete,
                    run: Some(removal.run.clone()),
                    problems: vec![Problem { step: REMOVAL_STEP.to_string(), code: "removal-incomplete".into() }],
                });
            }
            journal.append(&["removed", &now_ms().to_string()])?;
            observe(&Event::Checked(REMOVAL_STEP.to_string()));
        }
        journal.append(&["end", RunState::Removed.label(), &now_ms().to_string()])?;
        Ok(Outcome { state: RunState::Removed, run: Some(removal.run.clone()), problems: Vec::new() })
    }

    /// Ends an unsettled run without touching anything (D12). For `uncertain` or
    /// `pending-restart` runs the user resolves the system state by hand first.
    pub fn close(&self, run: &str) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        let data = self.load(run)?.ok_or_else(|| StoreError::new("unknown-run", "no such execution"))?;
        if !data.state.unsettled() {
            return Err(StoreError::new("not-closable", "the execution is already settled"));
        }
        let mut journal = Journal::reopen(&self.journal_path(run))?;
        journal.append(&["end", RunState::Closed.label(), &now_ms().to_string()])?;
        Ok(Outcome { state: RunState::Closed, run: Some(run.to_string()), problems: Vec::new() })
    }

    fn journal_path(&self, id: &str) -> PathBuf {
        self.store.run_dir(id).join("journal")
    }

    /// An unsettled run blocks a new apply (D3, D12).
    fn unsettled_run(&self) -> Result<Option<String>> {
        for id in self.store.run_ids()? {
            if let Some(data) = self.load(&id).map_err(|error| named(&id, error))? {
                if data.state.unsettled() {
                    return Ok(Some(id));
                }
            }
        }
        Ok(None)
    }

    /// Writes everything that must be durable before the first command (D2, D3).
    fn prepare_journal(
        &self,
        journal: &mut Journal,
        plan_id: &str,
        profile: &str,
        distro: &str,
        steps: &[ExecStep],
        registered: &[Registered],
    ) -> Result<()> {
        journal.append(&[
            "begin",
            JOURNAL_VERSION,
            plan_id,
            profile,
            distro,
            &fingerprint(steps),
            &now_ms().to_string(),
        ])?;
        for (index, step) in steps.iter().enumerate() {
            let number = index.to_string();
            journal.append(&["step", &number, &step.id])?;
            for (seq, (mode, argv)) in step.commands.iter().enumerate() {
                let mut record = vec![
                    "plan".to_string(),
                    number.clone(),
                    seq.to_string(),
                    mode.label().to_string(),
                    argv.len().to_string(),
                ];
                record.extend(argv.iter().cloned());
                journal.append(&fields(&record))?;
            }
            for (seq, (argv, expect)) in step.checks.iter().enumerate() {
                let mut record = vec![
                    "check".to_string(),
                    number.clone(),
                    seq.to_string(),
                    argv.len().to_string(),
                    expect.kind().to_string(),
                ];
                record.extend(argv.iter().cloned());
                record.push(expect.arg().unwrap_or_else(|| "-".to_string()));
                journal.append(&fields(&record))?;
            }
        }
        for entry in registered {
            journal.append(&["pre", &entry.guid])?;
        }
        journal.append(&["prepared", &now_ms().to_string()])?;
        Ok(())
    }

    /// Runs the steps in order. The first failure stops the run (D4); cancellation acts between
    /// steps.
    fn execute(
        &self,
        host: &dyn Host,
        id: &str,
        mut data: RunData,
        mut journal: Journal,
        guest: &[u8],
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
        native: bool,
    ) -> Result<Outcome> {
        let mut state = RunState::Done;
        let mut problems = Vec::new();
        for index in 0..data.steps.len() {
            if cancel.is_cancelled() {
                state = RunState::Cancelled;
                break;
            }
            match self.advance(host, id, index, &mut data, &mut journal, guest, observe, native) {
                Ok(Ok(())) => {}
                Ok(Err(stop)) => {
                    let step = &data.steps[index];
                    journal.append(&["failed", &index.to_string(), &stop.code, &now_ms().to_string()])?;
                    observe(&Event::Failed(step.id.clone(), stop.code.clone()));
                    problems.push(Problem { step: step.id.clone(), code: stop.code.clone() });
                    state = stop.state;
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        // Stopping without a reliable look at the distros cannot rule out one nobody claimed.
        let unseen = state == RunState::Cancelled || problems.iter().any(|p| p.code == REGISTRY_UNREADABLE);
        let installing = data.steps.iter().position(|step| step.id == "distro");
        if unseen && data.owned.is_none() && installing.is_some_and(|index| data.started.contains(&index)) {
            state = RunState::Uncertain;
        }
        // One rule for every exit path: a platform step that was dispatched and whose check has
        // not passed (exit 0 waiting for restart, or uncertain elevation) keeps the run
        // pending-restart; cancel, errors or early stops never settle it.
        if let Some(waiting) = waiting_platform(&data) {
            let step_id = data.steps[waiting.index].id.clone();
            // A native check-only step dispatched nothing, so it never leaves a restart owed.
            let nothing_dispatched = native && data.steps[waiting.index].commands.is_empty();
            if !nothing_dispatched {
                if waiting.ambiguous
                    && !matches!(
                        data.elevated.get(&waiting.index).map(|(state, _)| *state),
                        Some(ElevatedState::Ambiguous)
                    )
                {
                    self.record_elevated(waiting.index, &mut data, &mut journal, ElevatedState::Ambiguous, None)?;
                }
                state = RunState::PendingRestart;
                if !problems.iter().any(|problem| problem.step == step_id) {
                    journal.append(&["failed", &waiting.index.to_string(), waiting.code, &now_ms().to_string()])?;
                    observe(&Event::Failed(step_id.clone(), waiting.code.to_string()));
                    problems.push(Problem { step: step_id, code: waiting.code.to_string() });
                }
            }
        }
        journal.append(&["end", state.label(), &now_ms().to_string()])?;
        Ok(Outcome { state, run: Some(id.to_string()), problems })
    }

    /// Brings one step to its checked state. The inner result is the step's own stop; the outer
    /// one is a journal or program failure.
    fn advance(
        &self,
        host: &dyn Host,
        id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        guest: &[u8],
        observe: &mut dyn FnMut(&Event),
        native: bool,
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        if data.checked.contains(&index) {
            // Q5: only a platform step WITH a command is revalidated when an old journal says
            // checked; a check-only step is not probed again on resume.
            if native && data.steps[index].id == "wsl2" && !data.steps[index].commands.is_empty() {
                return self.advance_wsl2(host, id, index, data, journal, observe, native);
            }
            return Ok(Ok(()));
        }
        match data.steps[index].id.as_str() {
            "distro" => self.advance_distro(host, id, index, data, journal, observe, native),
            "wsl2" => self.advance_wsl2(host, id, index, data, journal, observe, native),
            "wsl-conf" => self.advance_guest(host, id, index, data, journal, guest, observe),
            "distro-restart" => self.advance_restart(host, id, index, data, journal, observe),
            _ => self.advance_generic(host, id, index, data, journal, observe),
        }
    }

    /// The restart step only runs when the guest wrote the file in this run (D10); otherwise
    /// it is recorded as skipped.
    fn advance_restart(
        &self,
        host: &dyn Host,
        _id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        if data.checked.contains(&index) || data.skipped.contains(&index) {
            return Ok(Ok(()));
        }
        let conf_index = data
            .steps
            .iter()
            .position(|step| step.id == "wsl-conf")
            .ok_or_else(corrupt)?;
        if !matches!(data.answers.get(&conf_index), Some(Answer::Applied(_))) {
            journal.append(&["skipped", &index.to_string(), &now_ms().to_string()])?;
            data.skipped.insert(index);
            observe(&Event::Skipped(data.steps[index].id.clone()));
            return Ok(Ok(()));
        }
        self.advance_generic(host, _id, index, data, journal, observe)
    }

    /// The platform step (Q2-Q6, P3-P5, D7). One pure table decides the native outcome for
    /// both a fresh dispatch and a resume; check-only and command steps differ (Q4/Q5).
    fn advance_wsl2(
        &self,
        host: &dyn Host,
        _id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
        native: bool,
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        let has_command = !data.steps[index].commands.is_empty();
        let elevated = is_elevated_step(&data.steps[index]);
        let already_checked = data.checked.contains(&index);
        let started = data.started.contains(&index);
        if started || (native && has_command && already_checked) {
            if elevated && !data.exits.contains_key(&(index, 0)) {
                let known = data.elevated.get(&index).map(|(state, _)| *state);
                if !matches!(known, Some(ElevatedState::NotLaunched | ElevatedState::Ambiguous)) {
                    self.record_elevated(index, data, journal, ElevatedState::Ambiguous, None)?;
                }
            }
            if native {
                // P5 / Q6: re-probe once here; the exit path never probes.
                let verdict = host.platform_verdict();
                let checks = self.run_checks(host, index, data)?;
                let action = decide_platform(
                    &verdict,
                    data.exits.get(&(index, 0)).copied(),
                    has_command,
                    checks.is_none(),
                );
                match action {
                    PlatformAction::Done => {
                        if already_checked {
                            return Ok(Ok(()));
                        }
                        return self.mark_checked(index, data, journal, observe);
                    }
                    PlatformAction::Stop { code, state } | PlatformAction::Retry { code, state } => {
                        // Existing elevation-ambiguous rules win over the platform verdict.
                        if elevated && !data.exits.contains_key(&(index, 0)) {
                            let now = data.elevated.get(&index).map(|(state, _)| *state);
                            if now != Some(ElevatedState::NotLaunched) {
                                if now != Some(ElevatedState::Ambiguous) {
                                    self.record_elevated(index, data, journal, ElevatedState::Ambiguous, None)?;
                                }
                                return Ok(Err(Stop::new("elevation-ambiguous", RunState::PendingRestart)));
                            }
                        }
                        if !matches!(action, PlatformAction::Retry { .. }) || already_checked {
                            return Ok(Err(Stop::new(code, state)));
                        }
                        // Retry allowed after a proven nonzero exit or a not-launched UAC.
                    }
                }
            } else {
                // Generic and CLI resume keep their earlier behaviour (P1).
                let checks = self.run_checks(host, index, data)?;
                if checks.is_none() {
                    if already_checked {
                        return Ok(Ok(()));
                    }
                    return self.mark_checked(index, data, journal, observe);
                }
                if elevated && !data.exits.contains_key(&(index, 0)) {
                    let state = data.elevated.get(&index).map(|(state, _)| *state);
                    if state != Some(ElevatedState::NotLaunched) {
                        if state != Some(ElevatedState::Ambiguous) {
                            self.record_elevated(index, data, journal, ElevatedState::Ambiguous, None)?;
                        }
                        return Ok(Err(Stop::new("elevation-ambiguous", RunState::PendingRestart)));
                    }
                }
                if data.exits.get(&(index, 0)) == Some(&0) {
                    return Ok(Err(Stop::new("pending-restart", RunState::PendingRestart)));
                }
                if already_checked {
                    return Ok(Err(checks.unwrap_or_else(|| Stop::new("check-failed", RunState::Partial))));
                }
            }
        }
        if already_checked {
            return Ok(Ok(()));
        }
        self.mark_started(index, data, journal, observe)?;
        if let Some((mode, argv)) = data.steps[index].commands.first().cloned() {
            if mode == Mode::Elevated {
                if !is_elevated_platform_step(&data.steps[index], &argv) {
                    return Err(StoreError::new(
                        "unsafe-program",
                        "elevation is only allowed for the exact platform install",
                    ));
                }
                self.record_elevated(index, data, journal, ElevatedState::Dispatched, None)?;
                match host.run_elevated_platform_install() {
                    Ok(output) => {
                        if output.exit_code.is_none() {
                            self.record_elevated(index, data, journal, ElevatedState::Ambiguous, None)?;
                            return Err(StoreError::new(
                                "elevation-ambiguous",
                                "the elevated install returned no exit code",
                            ));
                        }
                        self.record_exit(journal, index, 0, output.exit_code)?;
                        data.exits.insert((index, 0), output.exit_code.unwrap_or(-1));
                    }
                    Err(error) => {
                        let ambiguous = error.failure == ElevatedFailure::Ambiguous;
                        let state = if ambiguous {
                            ElevatedState::Ambiguous
                        } else {
                            ElevatedState::NotLaunched
                        };
                        self.record_elevated(index, data, journal, state, error.os_code)?;
                        let code = if ambiguous { "elevation-ambiguous" } else { "command-failed" };
                        return Err(StoreError::new(code, elevated_error_detail(&error)));
                    }
                }
            } else {
                let output = self.run_command(host, mode, &argv, &[])?;
                self.record_exit(journal, index, 0, output.exit_code)?;
                data.exits.insert((index, 0), output.exit_code.unwrap_or(-1));
            }
        }
        if native {
            // Fresh dispatch/check: probe once after the command (or for the check-only step).
            let verdict = host.platform_verdict();
            let checks = self.run_checks(host, index, data)?;
            let action = decide_platform(
                &verdict,
                data.exits.get(&(index, 0)).copied(),
                has_command,
                checks.is_none(),
            );
            match action {
                PlatformAction::Done => self.mark_checked(index, data, journal, observe),
                PlatformAction::Stop { code, state } | PlatformAction::Retry { code, state } => {
                    Ok(Err(Stop::new(code, state)))
                }
            }
        } else {
            let checks = self.run_checks(host, index, data)?;
            match checks {
                None => self.mark_checked(index, data, journal, observe),
                Some(_) if data.exits.get(&(index, 0)) == Some(&0) => {
                    Ok(Err(Stop::new("pending-restart", RunState::PendingRestart)))
                }
                Some(stop) => Ok(Err(stop)),
            }
        }
    }

    /// Any other single-command step: ownership, the command, then the checks (D4, D5, D8).
    fn advance_generic(
        &self,
        host: &dyn Host,
        _id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        if data.started.contains(&index) && self.run_checks(host, index, data)?.is_none() {
            return self.mark_checked(index, data, journal, observe);
        }
        if let Err(stop) = self.verify_ownership(host, data) {
            return Ok(Err(stop));
        }
        self.mark_started(index, data, journal, observe)?;
        let commands = data.steps[index].commands.clone();
        for (seq, (mode, argv)) in commands.iter().enumerate() {
            if let Err(stop) = self.verify_ownership(host, data) {
                return Ok(Err(stop));
            }
            let output = self.run_command(host, *mode, argv, &[])?;
            self.record_exit(journal, index, seq, output.exit_code)?;
            data.exits.insert((index, seq), output.exit_code.unwrap_or(-1));
        }
        match self.run_checks(host, index, data)? {
            None => self.mark_checked(index, data, journal, observe),
            Some(stop) => Ok(Err(stop)),
        }
    }

    /// The guest step: deliver the program over stdin, run it, and record its fixed answer.
    /// A `review` answer stops the run as partial without writing (D9).
    fn advance_guest(
        &self,
        host: &dyn Host,
        _id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        guest: &[u8],
        observe: &mut dyn FnMut(&Event),
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        if data.started.contains(&index) && data.answers.contains_key(&index) {
            if self.run_checks(host, index, data)?.is_none() {
                return self.mark_checked(index, data, journal, observe);
            }
            // Fall through and ask the guest again: it is idempotent and answers one line.
        }
        if let Err(stop) = self.verify_ownership(host, data) {
            return Ok(Err(stop));
        }
        self.mark_started(index, data, journal, observe)?;
        let commands = data.steps[index].commands.clone();
        let count = commands.len();
        for (seq, (mode, argv)) in commands.iter().enumerate() {
            // The first stdin command receives the guest program; the run command gets nothing.
            if let Err(stop) = self.verify_ownership(host, data) {
                return Ok(Err(stop));
            }
            let bytes: &[u8] = if *mode == Mode::Stdin && seq == 0 { guest } else { &[] };
            let output = self.run_command(host, *mode, argv, bytes)?;
            self.record_exit(journal, index, seq, output.exit_code)?;
            data.exits.insert((index, seq), output.exit_code.unwrap_or(-1));
            if seq + 1 < count && output.exit_code != Some(0) {
                return Ok(Err(Stop::new("guest-delivery", RunState::Partial)));
            }
            if seq + 1 == count {
                let answer = Answer::parse(&decode_windows_text(&output.stdout));
                if let Some(answer) = &answer {
                    let mut record = vec!["answer".to_string(), index.to_string(), answer.kind().to_string()];
                    if let Some(arg) = answer.arg() {
                        record.push(arg.to_string());
                    }
                    journal.append(&fields(&record))?;
                    data.answers.insert(index, answer.clone());
                }
                match answer {
                    Some(Answer::Review) => {
                        return Ok(Err(Stop::new("review", RunState::Partial)));
                    }
                    Some(Answer::Failed(code)) => {
                        return Ok(Err(Stop { code, state: RunState::Partial }));
                    }
                    // No fixed answer: the output is never recorded, and the step fails.
                    None => return Ok(Err(Stop::new("guest-answer", RunState::Partial))),
                    Some(_) => {}
                }
            }
        }
        match self.run_checks(host, index, data)? {
            None => self.mark_checked(index, data, journal, observe),
            Some(stop) => Ok(Err(stop)),
        }
    }

    /// The distro step, with the ownership rules (D5, D6) and the native install-failure
    /// codes (P7). The name must belong to a GUID that did not exist before, and only after a
    /// clean exit, before any check.
    fn advance_distro(
        &self,
        host: &dyn Host,
        _id: &str,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
        native: bool,
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        let listed = match self.registered_or_stop(host) {
            Ok(listed) => listed,
            Err(stop) => return Ok(Err(stop)),
        };
        let mut had_owned = data.released;
        match listed.iter().find(|entry| entry.name.eq_ignore_ascii_case(&data.distro)) {
            Some(entry) if data.owned.as_deref().is_some_and(|owned| same_guid(owned, &entry.guid)) => {
                // Owned and present: never run the command again, only finish the checks.
                return match self.run_checks(host, index, data)? {
                    None => self.mark_checked(index, data, journal, observe),
                    Some(stop) => Ok(Err(stop)),
                };
            }
            // The name appeared, but this run does not own it: nothing is adopted (D5).
            Some(_) => return Ok(Err(Stop::new("distro-unowned", RunState::Uncertain))),
            // The owned distro still exists under another name: installing would make a second one.
            None if data.owned.as_deref().is_some_and(|owned| listed.iter().any(|entry| same_guid(owned, &entry.guid))) => {
                return Ok(Err(Stop::new("distro-changed", RunState::Partial)));
            }
            // Only run, or run again, while the name is absent (D6). A distro owned earlier is gone.
            None => {
                if let Some(gone) = data.owned.take() {
                    journal.append(&["released", &gone, &now_ms().to_string()])?;
                    data.released = true;
                    had_owned = true;
                }
            }
        }
        let was_started = data.started.contains(&index);
        // P7: after an exit 0 that registered nothing, resume re-probes first and only runs the
        // distro installer again once the platform is ready.
        if native && !had_owned && was_started && data.exits.get(&(index, 0)) == Some(&0) {
            match host.platform_verdict() {
                PlatformVerdict::RestartRequired | PlatformVerdict::NotEnabled => {
                    return Ok(Err(Stop::new("pending-restart", RunState::PendingRestart)));
                }
                PlatformVerdict::VirtualizationOff => {
                    return Ok(Err(Stop::new("virtualization-off", RunState::PendingRestart)));
                }
                // Q7: ready and unknown may retry the distro install (name absent, GUIDs excluded).
                PlatformVerdict::Ready | PlatformVerdict::Unknown(_) => {}
            }
        }
        self.mark_started(index, data, journal, observe)?;
        // Re-read after any progress callback and before every install attempt (first attempt,
        // retry or resume): record all current GUIDs durably as prior exclusions before running.
        let listed = match self.registered_or_stop(host) {
            Ok(listed) => listed,
            Err(stop) => return Ok(Err(stop)),
        };
        if listed.iter().any(|entry| entry.name.eq_ignore_ascii_case(&data.distro)) {
            return Ok(Err(Stop::new("distro-unowned", RunState::Uncertain)));
        }
        for entry in &listed {
            if !data.pre_guids.iter().any(|known| same_guid(known, &entry.guid)) {
                journal.append(&["pre", &entry.guid])?;
                data.pre_guids.push(entry.guid.clone());
            }
        }
        let Some((mode, argv)) = data.steps[index].commands.first().cloned() else {
            return Err(StoreError::new("internal", "the distro step has no command"));
        };
        let output = self.run_command(host, mode, &argv, &[])?;
        self.record_exit(journal, index, 0, output.exit_code)?;
        data.exits.insert((index, 0), output.exit_code.unwrap_or(-1));
        let exited_clean = output.exit_code == Some(0);
        let listed = match self.registered_or_stop(host) {
            Ok(listed) => listed,
            Err(stop) => return Ok(Err(stop)),
        };
        let claimed = listed.iter().find(|entry| entry.name.eq_ignore_ascii_case(&data.distro));
        match claimed {
            Some(entry)
                if exited_clean && !data.pre_guids.iter().any(|known| same_guid(known, &entry.guid)) =>
            {
                // Ownership is durable before any check runs (D5).
                journal.append(&["owned", &entry.guid, &now_ms().to_string()])?;
                data.owned = Some(entry.guid.clone());
                data.released = false;
            }
            // The name appeared in any other case: the run stays undecided about it.
            Some(_) => return Ok(Err(Stop::new("distro-unowned", RunState::Uncertain))),
            // P7: without prior ownership, a failed install is a new stable code; only an
            // environment that was owned and vanished is still `distro-missing`.
            None => {
                if had_owned {
                    return Ok(Err(Stop::new("distro-missing", RunState::Partial)));
                }
                if native {
                    if exited_clean {
                        match host.platform_verdict() {
                            PlatformVerdict::RestartRequired | PlatformVerdict::NotEnabled => {
                                return Ok(Err(Stop::new("pending-restart", RunState::PendingRestart)));
                            }
                            PlatformVerdict::VirtualizationOff => {
                                return Ok(Err(Stop::new("virtualization-off", RunState::PendingRestart)));
                            }
                            PlatformVerdict::Ready | PlatformVerdict::Unknown(_) => {
                                return Ok(Err(Stop::new("distro-install-failed", RunState::Partial)));
                            }
                        }
                    }
                    return Ok(Err(Stop::new("distro-install-failed", RunState::Partial)));
                }
                return Ok(Err(Stop::new("distro-missing", RunState::Partial)));
            }
        }
        match self.run_checks(host, index, data)? {
            None => self.mark_checked(index, data, journal, observe),
            Some(stop) => Ok(Err(stop)),
        }
    }

    /// Reads the registry or stops the run: an unreadable registry is never guessed around.
    fn registered_or_stop(
        &self,
        host: &dyn Host,
    ) -> std::result::Result<Vec<Registered>, Stop> {
        let listed = host.registered().map_err(|_| Stop {
            code: REGISTRY_UNREADABLE.to_string(),
            state: RunState::Partial,
        })?;
        if validate_registered(&listed).is_err() {
            return Err(Stop { code: REGISTRY_UNREADABLE.to_string(), state: RunState::Partial });
        }
        Ok(listed)
    }

    fn checked_registered(&self, host: &dyn Host) -> Result<Vec<Registered>> {
        let listed = host
            .registered()
            .map_err(|error| StoreError::new("registry-unreadable", error))?;
        validate_registered(&listed).map_err(|detail| StoreError::new("registry-unreadable", detail))?;
        Ok(listed)
    }

    /// Every later command or check that names the distro needs the ownership to still hold (D5).
    fn verify_ownership(&self, host: &dyn Host, data: &RunData) -> std::result::Result<(), Stop> {
        let Some(owned) = &data.owned else {
            return Err(Stop::new("not-owned", RunState::Partial));
        };
        let registered = self.registered_or_stop(host)?;
        match registered.iter().find(|entry| entry.name.eq_ignore_ascii_case(&data.distro)) {
            Some(entry) if same_guid(&entry.guid, owned) => Ok(()),
            _ => Err(Stop::new("distro-changed", RunState::Partial)),
        }
    }

    /// The removal rules shared by `removal` and `remove` (D11). Returns whether the distro is
    /// still there to be removed.
    fn still_registered(&self, host: &dyn Host, data: &RunData, guid: &str) -> Result<bool> {
        if data.pre_guids.iter().any(|known| same_guid(known, guid)) {
            return Err(StoreError::new("pre-existing", "the distro existed before this run"));
        }
        if host.env_var("WSL_DISTRO_NAME").is_some_and(|name| name.trim().eq_ignore_ascii_case(&data.distro)) {
            return Err(StoreError::new("running-distro", "the engine runs inside that distro"));
        }
        let registered = self.checked_registered(host)?;
        let named = registered.iter().find(|entry| entry.name.eq_ignore_ascii_case(&data.distro));
        let owned_left = registered.iter().any(|entry| same_guid(&entry.guid, guid));
        match named {
            Some(entry) if same_guid(&entry.guid, guid) => Ok(true),
            // Gone: expected once a removal started, whoever uses the name now.
            _ if !owned_left && (named.is_none() || data.state == RunState::RemovalIncomplete) => Ok(false),
            _ => Err(StoreError::new("distro-changed", "the name no longer belongs to the owned distro")),
        }
    }

    fn mark_started(
        &self,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<()> {
        if data.started.contains(&index) {
            return Ok(());
        }
        journal.append(&["started", &index.to_string(), &now_ms().to_string()])?;
        data.started.insert(index);
        observe(&Event::Started(data.steps[index].id.clone()));
        Ok(())
    }

    fn mark_checked(
        &self,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
    ) -> std::result::Result<std::result::Result<(), Stop>, StoreError> {
        journal.append(&["checked", &index.to_string(), &now_ms().to_string()])?;
        data.checked.insert(index);
        observe(&Event::Checked(data.steps[index].id.clone()));
        Ok(Ok(()))
    }

    fn record_exit(&self, journal: &mut Journal, index: usize, seq: usize, code: Option<i32>) -> Result<()> {
        if let Some(code) = code {
            journal.append(&["exit", &index.to_string(), &seq.to_string(), &code.to_string()])?;
        }
        Ok(())
    }

    fn record_elevated(
        &self,
        index: usize,
        data: &mut RunData,
        journal: &mut Journal,
        state: ElevatedState,
        os_code: Option<u32>,
    ) -> Result<()> {
        let index_text = index.to_string();
        let code_text = os_code.map(|code| code.to_string()).unwrap_or_else(|| "-".to_string());
        journal.append(&["elevated", &index_text, state.label(), &code_text])?;
        if state == ElevatedState::Dispatched {
            // A previous attempt's exit code says nothing about this dispatch.
            data.exits.remove(&(index, 0));
        }
        data.elevated.insert(index, (state, os_code));
        Ok(())
    }

    /// Runs the recorded checks in order; all must hold for the step to be done (D4). Returns why
    /// the step is not done, or `None`. Even a check starts the distro it names, so ownership is
    /// verified before each one, except in the steps that come before there is a distro to own.
    fn run_checks(
        &self,
        host: &dyn Host,
        index: usize,
        data: &RunData,
    ) -> std::result::Result<Option<Stop>, StoreError> {
        let step = &data.steps[index];
        for (argv, expect) in &step.checks {
            if !matches!(step.id.as_str(), "wsl2" | "distro") {
                if let Err(stop) = self.verify_ownership(host, data) {
                    return Ok(Some(stop));
                }
            }
            let output = self.wsl_command(host, Mode::ReadOnly, argv, &[])?;
            if !expect.holds(&output) {
                return Ok(Some(Stop::new(check_code(expect.kind()), RunState::Partial)));
            }
        }
        Ok(None)
    }

    /// Runs one command of a step through the host. The program is always the plan's `wsl.exe`.
    fn wsl_command(
        &self,
        host: &dyn Host,
        mode: Mode,
        argv: &[String],
        stdin: &[u8],
    ) -> std::result::Result<CommandOutput, StoreError> {
        let Some((program, args)) = argv.split_first() else {
            return Err(StoreError::new("internal", "a command is missing its program"));
        };
        if program != provision::WSL_PROGRAM {
            return Err(StoreError::new("unsafe-program", "the command does not name the plan's wsl.exe"));
        }
        let run = |result: std::result::Result<CommandOutput, String>| {
            result.map_err(|error| StoreError::new("command-failed", error))
        };
        match mode {
            Mode::Attached => run(host.run_attached(args)),
            Mode::Console => run(host.run_console(args)),
            Mode::Stdin => run(host.run_stdin(args, stdin, STDIN_TIMEOUT)),
            Mode::ReadOnly => run(host.run_read_only(args, CHECK_TIMEOUT)),
            Mode::Elevated => Err(StoreError::new(
                "unsafe-mode",
                "elevation is only allowed for the platform install step",
            )),
        }
    }

    fn run_command(
        &self,
        host: &dyn Host,
        mode: Mode,
        argv: &[String],
        stdin: &[u8],
    ) -> std::result::Result<CommandOutput, StoreError> {
        self.wsl_command(host, mode, argv, stdin)
    }

    /// Replays a journal. `None` means it never finished preparing, so no command was run.
    fn load(&self, id: &str) -> Result<Option<RunData>> {
        // The name comes from the user and becomes a path.
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Ok(None);
        }
        let path = self.journal_path(id);
        let records = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(_) => Journal::read(&path)?,
        };
        let mut data = RunData::default();
        let mut prepared = false;
        for (at, record) in records.iter().enumerate() {
            let fields: Vec<&str> = record.iter().map(String::as_str).collect();
            let number = |text: &str| text.parse::<usize>().ok().ok_or_else(corrupt);
            match fields.as_slice() {
                ["begin", version, plan_id, profile, distro, hash, _] if at == 0 => {
                    if *version != JOURNAL_VERSION {
                        return Err(StoreError::new("journal-version", "journal was written by another version"));
                    }
                    data.plan_id = plan_id.to_string();
                    data.profile = profile.to_string();
                    data.distro = distro.to_string();
                    data.steps_hash = hash.to_string();
                }
                ["pre", guid] => data.pre_guids.push(guid.to_string()),
                ["step", index, step_id] => {
                    let index = number(index)?;
                    if index != data.steps.len() {
                        return Err(corrupt());
                    }
                    data.steps.push(ExecStep { id: step_id.to_string(), commands: Vec::new(), checks: Vec::new() });
                }
                ["plan", index, seq, mode, argc, rest @ ..] => {
                    let (index, seq, argc) = (number(index)?, number(seq)?, number(argc)?);
                    let mode = Mode::parse(mode).ok_or_else(corrupt)?;
                    let step = data.steps.get_mut(index).ok_or_else(corrupt)?;
                    if seq != step.commands.len() || rest.len() != argc {
                        return Err(corrupt());
                    }
                    step.commands.push((mode, rest.iter().map(|arg| arg.to_string()).collect()));
                }
                ["check", index, seq, argc, kind, rest @ ..] => {
                    let (index, seq, argc) = (number(index)?, number(seq)?, number(argc)?);
                    let step = data.steps.get_mut(index).ok_or_else(corrupt)?;
                    if seq != step.checks.len() || rest.len() != argc + 1 {
                        return Err(corrupt());
                    }
                    let arg = rest[argc];
                    let expect = Expect::parse(kind, (arg != "-").then_some(arg)).ok_or_else(corrupt)?;
                    step.checks.push((rest[..argc].iter().map(|arg| arg.to_string()).collect(), expect));
                }
                ["prepared", _] => prepared = true,
                ["started", index, _] => {
                    data.started.insert(number(index)?);
                }
                ["exit", index, seq, code] => {
                    data.exits.insert((number(index)?, number(seq)?), code.parse().map_err(|_| corrupt())?);
                }
                ["elevated", index, state, code] => {
                    let index = number(index)?;
                    // Fail closed on malformed order: an elevated record needs its matching
                    // started record already replayed for the exact elevated step.
                    if !data.started.contains(&index)
                        || !data.steps.get(index).is_some_and(is_elevated_step)
                    {
                        return Err(corrupt());
                    }
                    let state = ElevatedState::parse(state).ok_or_else(corrupt)?;
                    let code = if *code == "-" {
                        None
                    } else {
                        Some(code.parse::<u32>().map_err(|_| corrupt())?)
                    };
                    if state == ElevatedState::Dispatched {
                        // Replay invalidates a stale exit from an earlier attempt.
                        data.exits.remove(&(index, 0));
                    }
                    data.elevated.insert(index, (state, code));
                }
                ["answer", index, kind, rest @ ..] => {
                    let index = number(index)?;
                    let answer = match (*kind, rest) {
                        ("kept", []) => Answer::Kept,
                        ("review", []) => Answer::Review,
                        ("applied", [id]) => Answer::Applied(id.to_string()),
                        ("error", [code]) => Answer::Failed(code.to_string()),
                        _ => return Err(corrupt()),
                    };
                    data.answers.insert(index, answer);
                }
                ["owned", guid, _] => {
                    data.owned = Some(guid.to_string());
                    data.released = false;
                }
                ["released", guid, _] if data.owned.as_deref() == Some(*guid) => {
                    data.owned = None;
                    data.released = true;
                }
                ["checked", index, _] => {
                    data.checked.insert(number(index)?);
                }
                ["skipped", index, _] => {
                    data.skipped.insert(number(index)?);
                }
                ["failed", index, code, _] => {
                    data.failed = Some((number(index)?, code.to_string()));
                }
                // The state holds until the matching `end`, so a crash in between is visible.
                ["resume", _] => data.state = RunState::Interrupted,
                ["remove", _] => data.state = RunState::RemovalIncomplete,
                ["removed", _] => data.state = RunState::Removed,
                ["remove-exit", _] => {}
                ["end", state, _] => data.state = RunState::parse(state).ok_or_else(corrupt)?,
                _ => return Err(corrupt()),
            }
        }
        if !valid_elevated_steps(&data.steps)
            || data.elevated.iter().any(|(index, _)| {
                data.steps.get(*index).is_none_or(|step| !is_elevated_step(step))
            })
        {
            return Err(corrupt());
        }
        Ok(prepared.then_some(data))
    }
}

/// What the platform step should do for one native attempt (Q2-Q5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlatformAction {
    Done,
    Stop { code: &'static str, state: RunState },
    Retry { code: &'static str, state: RunState },
}

/// Pure table of the native platform-step outcome (Q2-Q5).
fn decide_platform(
    verdict: &PlatformVerdict,
    exit: Option<i32>,
    has_command: bool,
    version_ok: bool,
) -> PlatformAction {
    use PlatformAction::{Done, Retry, Stop};
    if !has_command {
        return match verdict {
            PlatformVerdict::Ready | PlatformVerdict::Unknown(_) if version_ok => Done,
            PlatformVerdict::Ready | PlatformVerdict::Unknown(_) => {
                Stop { code: "check-failed", state: RunState::Partial }
            }
            PlatformVerdict::RestartRequired => {
                Stop { code: "pending-restart", state: RunState::Partial }
            }
            PlatformVerdict::NotEnabled => {
                Stop { code: "platform-not-enabled", state: RunState::Partial }
            }
            PlatformVerdict::VirtualizationOff => {
                Stop { code: "virtualization-off", state: RunState::Partial }
            }
        };
    }
    match verdict {
        PlatformVerdict::Ready => {
            if version_ok {
                Done
            } else {
                match exit {
                    Some(0) => Stop { code: "pending-restart", state: RunState::PendingRestart },
                    _ => Retry { code: "check-failed", state: RunState::Partial },
                }
            }
        }
        // Only a dispatch that exited 0 may still owe something; one that never launched or
        // failed can be tried again on an explicit resume.
        PlatformVerdict::Unknown(_) => match exit {
            Some(0) => Stop { code: "platform-unproven", state: RunState::PendingRestart },
            _ => Retry { code: "platform-unproven", state: RunState::Partial },
        },
        PlatformVerdict::RestartRequired => {
            Stop { code: "pending-restart", state: RunState::PendingRestart }
        }
        PlatformVerdict::NotEnabled => match exit {
            Some(0) => Stop { code: "pending-restart", state: RunState::PendingRestart },
            _ => Retry { code: "platform-not-enabled", state: RunState::Partial },
        },
        PlatformVerdict::VirtualizationOff => {
            Stop { code: "virtualization-off", state: RunState::PendingRestart }
        }
    }
}

const REGISTRY_UNREADABLE: &str = "registry-unreadable";

/// Step ids of a run, with those already checked and skipped.
fn step_lists(data: &RunData) -> (Vec<String>, Vec<String>, Vec<String>) {
    let id_at = |index: &usize| data.steps.get(*index).map(|step| step.id.clone());
    let steps = data.steps.iter().map(|step| step.id.clone()).collect();
    let checked = data.checked.iter().filter_map(id_at).collect();
    let skipped = data.skipped.iter().filter_map(id_at).collect();
    (steps, checked, skipped)
}

/// First step the journal does not record as finished; used when no failure code was recorded.
fn first_unfinished(data: &RunData) -> Option<String> {
    (0..data.steps.len())
        .find(|index| !data.checked.contains(index) && !data.skipped.contains(index))
        .map(|index| data.steps[index].id.clone())
}

struct PlatformWait {
    index: usize,
    code: &'static str,
    ambiguous: bool,
}

/// A platform step (the exact platform install) that was started and not checked, with an
/// exit code 0 waiting for restart or an uncertain elevation. Journal evidence only (Q6):
/// the exit path never probes the host again. A declined/not-launched or nonzero exit may
/// still end cancelled.
fn waiting_platform(data: &RunData) -> Option<PlatformWait> {
    for (index, step) in data.steps.iter().enumerate() {
        if !(step.id == "wsl2" || is_elevated_step(step))
            || data.checked.contains(&index)
            || !data.started.contains(&index)
        {
            continue;
        }
        match data.exits.get(&(index, 0)) {
            Some(0) => return Some(PlatformWait { index, code: "pending-restart", ambiguous: false }),
            Some(_) => continue,
            None if is_elevated_step(step) => {
                if matches!(data.elevated.get(&index).map(|(state, _)| *state), Some(ElevatedState::NotLaunched)) {
                    continue;
                }
                return Some(PlatformWait { index, code: "elevation-ambiguous", ambiguous: true });
            }
            None => return Some(PlatformWait { index, code: "pending-restart", ambiguous: false }),
        }
    }
    None
}

/// True when an elevated platform install was dispatched, or its result is ambiguous, and no
/// exit code has been recorded since: it may still be running.
fn elevation_uncertain(data: &RunData) -> bool {
    data.steps.iter().enumerate().any(|(index, step)| {
        is_elevated_step(step)
            && data.started.contains(&index)
            && !data.exits.contains_key(&(index, 0))
            && !matches!(data.elevated.get(&index).map(|(state, _)| *state), Some(ElevatedState::NotLaunched))
    })
}

/// Says which execution an error belongs to, so the user can find it.
fn named(run: &str, mut error: StoreError) -> StoreError {
    error.detail = format!("execution {run}: {}", error.detail);
    error
}

fn check_guest(guest: &[u8]) -> Result<()> {
    if guest.is_empty() {
        return Err(StoreError::new("guest-missing", "the guest program is empty"));
    }
    Ok(())
}

/// The removal is recorded under this pseudo-step in the journal.
const REMOVAL_STEP: &str = "remove";

/// Converts a journal record built as `Vec<String>` into the borrowed form `append` takes.
fn fields(record: &[String]) -> Vec<&str> {
    record.iter().map(String::as_str).collect()
}

/// A stable problem code for a failed check, so a person can tell them apart.
fn check_code(kind: &str) -> &'static str {
    match kind {
        "uid-non-zero" => "still-root",
        _ => "check-failed",
    }
}

fn corrupt() -> StoreError {
    StoreError::new("journal-corrupt", "journal has an unexpected record")
}

/// Turns the planned steps into executable ones: commands with their mode and machine checks.
fn exec_steps(steps: &[Step]) -> Vec<ExecStep> {
    build_exec_steps(steps, false)
}

/// The native Windows path runs the interactive user prompt in its own visible console.
fn exec_steps_windows(steps: &[Step]) -> Vec<ExecStep> {
    build_exec_steps(steps, true)
}

/// The exact-step predicate: only the `wsl2` step with its single exact platform install
/// program and argument order may be elevated.
fn is_elevated_platform_step(step: &ExecStep, argv: &[String]) -> bool {
    step.id == "wsl2"
        && step.commands.len() == 1
        && elevation::is_platform_install_argv(argv)
}

fn is_elevated_step(step: &ExecStep) -> bool {
    step.commands.len() == 1
        && step.commands[0].0 == Mode::Elevated
        && is_elevated_platform_step(step, &step.commands[0].1)
}

/// True when the journal records the exact elevated platform install.
fn has_elevated_steps(steps: &[ExecStep]) -> bool {
    steps.iter().any(is_elevated_step)
}

/// Malformed journals fail closed: elevated mode belongs only to the exact platform install.
fn valid_elevated_steps(steps: &[ExecStep]) -> bool {
    steps.iter().all(|step| {
        step.commands.iter().enumerate().all(|(seq, (mode, argv))| {
            *mode != Mode::Elevated || (seq == 0 && is_elevated_platform_step(step, argv))
        })
    })
}

/// Fixed error detail plus the numeric OS error code when present, never journal or command
/// output. The caller may show it; the journal stores only the numeric code separately.
fn elevated_error_detail(error: &ElevatedError) -> String {
    let mut detail = error.detail.clone();
    if let Some(code) = error.os_code {
        if !detail.contains(&format!("error {code}")) {
            detail.push_str(&format!(" (os error {code})"));
        }
    }
    detail
}

fn build_exec_steps(steps: &[Step], windows: bool) -> Vec<ExecStep> {
    steps
        .iter()
        .map(|step| {
            let mut commands = Vec::new();
            if !step.command.is_empty() {
                let elevated = windows
                    && step.id == "wsl2"
                    && step.needs_admin
                    && step.run.is_none()
                    && !step.stdin
                    && !step.interactive
                    && elevation::is_platform_install_argv(&step.command);
                let mode = if elevated {
                    Mode::Elevated
                } else if windows && step.interactive {
                    Mode::Console
                } else if step.stdin {
                    Mode::Stdin
                } else {
                    Mode::Attached
                };
                commands.push((mode, step.command.clone()));
            }
            if let Some(run) = &step.run {
                commands.push((Mode::Stdin, run.clone()));
            }
            ExecStep {
                id: step.id.to_string(),
                commands,
                checks: step.verify.iter().map(|check| (check.command.clone(), check.expect.clone())).collect(),
            }
        })
        .collect()
}

/// The steps are hashed as rebuilt from the journal, so altered steps are detected (D6).
fn fingerprint(steps: &[ExecStep]) -> String {
    let mut text = String::new();
    for step in steps {
        text.push_str(&format!("{}:{}\n", step.id.len(), step.id));
        for (mode, argv) in &step.commands {
            text.push_str(&format!("{} {}\n", mode.label(), argv.join("\u{1f}")));
        }
        for (argv, expect) in &step.checks {
            text.push_str(&format!("c {}\n{}\n", argv.join("\u{1f}"), expect.kind()));
            if let Some(arg) = expect.arg() {
                text.push_str(&arg);
                text.push('\n');
            }
        }
    }
    sha256_hex(text.as_bytes())
}

/// Conditions that cannot be provoked through the public API on Linux: the platform install
/// step only appears in a plan when WSL is absent, which the engine cannot detect from inside
/// WSL. A crafted journal drives the executor's `pending-restart` mechanics (D7) directly.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::apply::Cancel;
    use std::cell::{Cell, RefCell};
    use std::fs;

    /// The real host really kills what it waits for, not only the simulated one.
    #[cfg(unix)]
    #[test]
    fn cancelling_a_read_only_run_kills_the_real_program() {
        use std::time::Instant;
        let host = RealHost { wsl: PathBuf::from("/bin/sh"), powershell: PathBuf::from("/bin/false"), dir: None };
        let cancel = Cancel::default();
        let waiter = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            waiter.cancel();
        });
        let started = Instant::now();
        let args = ["-c", "exec sleep 30"].map(String::from);
        let output = host.run_read_only_until_cancelled(&args, Duration::from_secs(25), &cancel).unwrap();
        assert!(started.elapsed() < Duration::from_secs(15), "the program was waited for");
        assert!(!output.timed_out && output.exit_code.is_none());
    }

    /// A minimal host: no registered distros at first, a platform install that exits with 0,
    /// and a `--version` probe that fails until the simulated restart is done.
    struct Tiny {
        restarted: Cell<bool>,
        registered: RefCell<Vec<String>>,
    }

    impl Tiny {
        fn fake_argv(&self, args: &[String], stdin: &[u8]) -> std::result::Result<CommandOutput, String> {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let text = match a.as_slice() {
                ["--version"] if self.restarted.get() => "WSL version: 3.0.5.0\n".to_string(),
                ["--version"] => String::new(),
                ["--install", "--no-distribution"] => String::new(),
                ["--install", "Ubuntu-26.04", "--name", name, "--no-launch", "--version", "2"] => {
                    self.registered.borrow_mut().push(name.to_string());
                    String::new()
                }
                ["--list", "--verbose"] => {
                    let mut out = String::from("  NAME             STATE           VERSION\n");
                    for (index, name) in self.registered.borrow().iter().enumerate() {
                        out.push_str(&format!("{:>2} {} {:<15} {}\n", " ", name, "Stopped", "2"));
                        let _ = index;
                    }
                    out
                }
                ["--distribution", name, "--exec", "/usr/bin/id", "-u"] => {
                    let _ = (name, stdin);
                    "1000\n".to_string()
                }
                ["--distribution", name, "--exec", "/usr/bin/cat", path] => {
                    let _ = name;
                    if *path == "/etc/os-release" {
                        "VERSION_ID=\"26.04\"\n".to_string()
                    } else {
                        String::new()
                    }
                }
                ["--distribution", name, "--exec", "/usr/bin/ps", "1", "-o", "comm="] => {
                    let _ = name;
                    "systemd\n".to_string()
                }
                _ => String::new(),
            };
            let exit = if text.is_empty() && args.first().is_some_and(|a| a == "--version") { 1 } else { 0 };
            Ok(CommandOutput {
                exit_code: Some(exit),
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
                timed_out: false,
                truncated: false,
            })
        }
    }

    impl SystemProbe for Tiny {
        fn os(&self) -> String {
            "linux".to_string()
        }

        fn env_var(&self, key: &str) -> Option<String> {
            (key == "WSL_DISTRO_NAME").then(|| "Ubuntu-26.04".to_string())
        }

        fn file_exists(&self, _: &str) -> std::result::Result<bool, String> {
            Ok(true)
        }

        fn read_text_bounded(&self, path: &str, _: usize) -> std::result::Result<String, String> {
            if path == "/proc/version" {
                Ok("Linux version 5.15.0-microsoft-standard-WSL2\n".to_string())
            } else {
                Err("no such file".to_string())
            }
        }

        fn run_bounded(
            &self,
            program: &str,
            args: &[&str],
            _: Duration,
            _: usize,
        ) -> std::result::Result<CommandOutput, String> {
            let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
            if program == WSL_EXE {
                self.fake_argv(&args, &[])
            } else {
                Err(format!("refused program {program}"))
            }
        }
    }

    impl Host for Tiny {
        fn registered(&self) -> std::result::Result<Vec<Registered>, String> {
            Ok(self
                .registered
                .borrow()
                .iter()
                .map(|name: &String| Registered { guid: format!("guid-{name}"), name: name.clone() })
                .collect())
        }

        fn run_attached(&self, args: &[String]) -> std::result::Result<CommandOutput, String> {
            self.fake_argv(args, &[])
        }

        fn run_read_only(
            &self,
            args: &[String],
            _: Duration,
        ) -> std::result::Result<CommandOutput, String> {
            self.fake_argv(args, &[])
        }

        fn run_stdin(
            &self,
            args: &[String],
            stdin: &[u8],
            _: Duration,
        ) -> std::result::Result<CommandOutput, String> {
            self.fake_argv(args, stdin)
        }
    }

    /// The platform step with its command and check, followed by a plain distro step.
    fn platform_steps() -> Vec<ExecStep> {
        let wsl2 = ExecStep {
            id: "wsl2".to_string(),
            commands: vec![(Mode::Attached, vec!["C:\\Windows\\System32\\wsl.exe".into(), "--install".into(), "--no-distribution".into()])],
            checks: vec![(
                vec!["C:\\Windows\\System32\\wsl.exe".into(), "--version".into()],
                Expect::WslVersion,
            )],
        };
        let distro = ExecStep {
            id: "distro".to_string(),
            commands: vec![(
                Mode::Attached,
                vec![
                    "C:\\Windows\\System32\\wsl.exe".into(),
                    "--install".into(),
                    "Ubuntu-26.04".into(),
                    "--name".into(),
                    "wwm-lab".into(),
                    "--no-launch".into(),
                    "--version".into(),
                    "2".into(),
                ],
            )],
            checks: vec![(
                vec!["C:\\Windows\\System32\\wsl.exe".into(), "--list".into(), "--verbose".into()],
                Expect::Listed { distro: "wwm-lab".into(), default: None },
            )],
        };
        vec![wsl2, distro]
    }

    /// A scratch directory removed at the end of the test.
    struct TempGuard(PathBuf);

    impl Drop for TempGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Writes a run journal for the crafted steps and returns (executor, run id).
    fn crafted_run(name: &str, steps: &[ExecStep]) -> (TempGuard, Executor, String) {
        let base = std::env::temp_dir().join(format!("wwm-host-{}-{name}", std::process::id()));
        let executor = Executor::open(&base.join("state")).unwrap();
        let id = "run-0000000000000-0-0";
        let dir = base.join("state").join("runs").join(id);
        fs::create_dir_all(&dir).unwrap();
        let mut journal = Journal::create(&dir.join("journal")).unwrap();
        journal
            .append(&["begin", JOURNAL_VERSION, "plan-id", "wsl-base", "wwm-lab", &fingerprint(steps), "0"])
            .unwrap();
        for (index, step) in steps.iter().enumerate() {
            let number = index.to_string();
            journal.append(&["step", &number, &step.id]).unwrap();
            for (seq, (mode, argv)) in step.commands.iter().enumerate() {
                let mut record = vec![
                    "plan".to_string(),
                    number.clone(),
                    seq.to_string(),
                    mode.label().to_string(),
                    argv.len().to_string(),
                ];
                record.extend(argv.iter().cloned());
                journal.append(&record.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
            }
            for (seq, (argv, expect)) in step.checks.iter().enumerate() {
                let mut record = vec![
                    "check".to_string(),
                    number.clone(),
                    seq.to_string(),
                    argv.len().to_string(),
                    expect.kind().to_string(),
                ];
                record.extend(argv.iter().cloned());
                record.push(expect.arg().unwrap_or_else(|| "-".to_string()));
                journal.append(&record.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
            }
        }
        journal.append(&["prepared", "0"]).unwrap();
        // The platform command already ran and exited with 0; the check failed.
        journal.append(&["started", "0", "0"]).unwrap();
        journal.append(&["exit", "0", "0", "0"]).unwrap();
        journal.append(&["end", RunState::PendingRestart.label(), "0"]).unwrap();
        (TempGuard(base), executor, id.to_string())
    }

    #[test]
    fn a_pending_restart_is_never_repeated_and_finishes_after_the_restart() {
        let (_temp, executor, run) = crafted_run("pending-restart", &platform_steps());
        let tiny = Tiny { restarted: Cell::new(false), registered: RefCell::default() };
        // Resuming only checks again: still pending-restart, no command repeated.
        let outcome = executor.resume(&tiny, &run, b"guest", &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(outcome.state, RunState::PendingRestart);
        // The journal never gained a second `started` record for the platform step.
        let records = Journal::read(&_temp.0.join("state/runs").join(&run).join("journal")).unwrap();
        assert_eq!(records.iter().filter(|record| record[0] == "started").count(), 1);
        // After the simulated restart the check passes and the run finishes.
        tiny.restarted.set(true);
        let outcome = executor.resume(&tiny, &run, b"guest", &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(outcome.state, RunState::Done);
        assert!(tiny.registered.borrow().iter().any(|name| name == "wwm-lab"));
        let records = Journal::read(&_temp.0.join("state/runs").join(&run).join("journal")).unwrap();
        assert_eq!(records.iter().filter(|record| record[0] == "started").count(), 2, "only the distro step ran");
        let owned = records.iter().find(|record| record[0] == "owned").unwrap();
        assert_eq!(owned[1], "guid-wwm-lab");
    }

    /// The crash came after the command finished but before the run recorded its state.
    #[test]
    fn a_finished_platform_command_is_not_repeated_after_a_crash() {
        let (temp, executor, run) = crafted_run("restart-crash", &platform_steps());
        let path = temp.0.join("state/runs").join(&run).join("journal");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, &text[..text.find("\nend\t").unwrap() + 1]).unwrap();
        let tiny = Tiny { restarted: Cell::new(false), registered: RefCell::default() };
        let outcome = executor.resume(&tiny, &run, b"guest", &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(outcome.state, RunState::PendingRestart);
        let records = Journal::read(&path).unwrap();
        assert_eq!(records.iter().filter(|record| record[0] == "exit").count(), 1);
    }

    /// Nothing says a failed attempt installed anything, so resuming tries again.
    #[test]
    fn a_failed_platform_command_runs_again_when_resumed() {
        let (temp, executor, run) = crafted_run("platform-failed", &platform_steps());
        let path = temp.0.join("state/runs").join(&run).join("journal");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, &text[..text.find("\nexit\t").unwrap() + 1]).unwrap();
        let mut journal = Journal::reopen(&path).unwrap();
        journal.append(&["exit", "0", "0", "1"]).unwrap();
        journal.append(&["end", RunState::Partial.label(), "0"]).unwrap();
        let tiny = Tiny { restarted: Cell::new(false), registered: RefCell::default() };
        let outcome = executor.resume(&tiny, &run, b"guest", &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(outcome.state, RunState::PendingRestart, "the second attempt exits with 0");
        let records = Journal::read(&path).unwrap();
        assert_eq!(records.iter().filter(|record| record[0] == "exit").count(), 2);
    }

    #[test]
    fn the_default_elevation_method_refuses() {
        let tiny = Tiny { restarted: Cell::new(false), registered: RefCell::default() };
        assert!(tiny.run_elevated_platform_install().is_err());
    }

    #[test]
    fn only_short_fixed_answers_are_accepted() {
        assert_eq!(Answer::parse("applied run-1-2-0\n"), Some(Answer::Applied("run-1-2-0".into())));
        let long = format!("error {}", "a".repeat(65));
        for text in ["applied a/b", "error x=y", "applied", "", "error a b", long.as_str()] {
            assert_eq!(Answer::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_crafted_journal_with_a_broken_hash_is_refused() {
        let (_temp, executor, run) = crafted_run("bad-hash", &platform_steps());
        // Damage one record: the rebuilt steps no longer hash to the recorded value.
        let path = _temp.0.join("state/runs").join(&run).join("journal");
        let text = fs::read_to_string(&path).unwrap();
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        let index = lines.iter().position(|line| line.starts_with("plan\t0\t")).unwrap();
        let (body, _) = lines[index].rsplit_once('\t').unwrap();
        let mut fields: Vec<String> = body.split('\t').map(String::from).collect();
        let last = fields.len() - 1;
        fields[last] = "--install-all".to_string();
        let body = fields.join("\t");
        lines[index] = format!("{body}\t{}", &sha256_hex(body.as_bytes())[..16]);
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        let tiny = Tiny { restarted: Cell::new(true), registered: RefCell::default() };
        let error = executor.resume(&tiny, &run, b"guest", &Cancel::default(), &mut |_| {}).unwrap_err();
        assert_eq!(error.code, "plan-changed");
    }
}

/// The registry listing query (detection) allows 30 s (L134); the per-distro disk size and
/// drive queries keep their earlier bound.
#[cfg(test)]
mod registry_probe {
    use std::cell::RefCell;
    use std::time::Duration;
    use crate::{CommandOutput, SystemProbe, MAX_COMMAND_BYTES, POWERSHELL_EXE};
    use super::{read_registered, Registered};

    struct Fake {
        answer: RefCell<CommandOutput>,
        calls: RefCell<Vec<(String, Vec<String>, Duration, usize)>>,
    }

    impl SystemProbe for Fake {
        fn os(&self) -> String {
            "windows".to_string()
        }
        fn env_var(&self, _: &str) -> Option<String> {
            None
        }
        fn file_exists(&self, _: &str) -> std::result::Result<bool, String> {
            Ok(true)
        }
        fn read_text_bounded(&self, _: &str, _: usize) -> std::result::Result<String, String> {
            Err("unused".to_string())
        }
        fn run_bounded(
            &self,
            program: &str,
            args: &[&str],
            timeout: Duration,
            max_bytes: usize,
        ) -> std::result::Result<CommandOutput, String> {
            self.calls.borrow_mut().push((
                program.to_string(),
                args.iter().map(|arg| arg.to_string()).collect(),
                timeout,
                max_bytes,
            ));
            Ok(self.answer.borrow().clone())
        }
    }

    fn output(exit: Option<i32>, timed_out: bool, truncated: bool, stdout: &str) -> CommandOutput {
        CommandOutput {
            exit_code: exit,
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
            timed_out,
            truncated,
        }
    }

    #[test]
    fn registry_read_allows_thirty_seconds_and_keeps_bounded_failures() {
        let fake = Fake {
            answer: RefCell::new(output(
                Some(0),
                false,
                false,
                "default=aaaaaaaa-0001-0002-0003-000000000001\naaaaaaaa-0001-0002-0003-000000000001=Ubuntu-26.04\n",
            )),
            calls: RefCell::new(Vec::new()),
        };
        assert_eq!(
            read_registered(&fake).unwrap(),
            vec![Registered {
                guid: "aaaaaaaa-0001-0002-0003-000000000001".to_string(),
                name: "Ubuntu-26.04".to_string(),
            }]
        );
        {
            let calls = fake.calls.borrow();
            assert_eq!(calls.len(), 1);
            let (program, args, timeout, max_bytes) = &calls[0];
            assert_eq!(program, POWERSHELL_EXE);
            assert_eq!(&args[..4], ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]);
            assert_eq!(args.len(), 5);
            assert_eq!(*timeout, Duration::from_secs(30));
            assert_eq!(*max_bytes, MAX_COMMAND_BYTES);
        }
        for (answer, expected) in [
            (output(None, true, false, ""), "incomplete registry output"),
            (output(Some(0), false, true, ""), "incomplete registry output"),
            (output(Some(3), false, false, ""), "registry query exited with Some(3)"),
            (output(Some(0), false, false, "oops\n"), "unexpected registry line"),
        ] {
            *fake.answer.borrow_mut() = answer;
            let error = read_registered(&fake).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}

/// The platform probe runs with a fixed script and a 30 s bound (L134, L189); failures are
/// always unknown, never ready.
#[cfg(test)]
mod platform_probe {
    use std::cell::RefCell;
    use std::time::Duration;
    use crate::{CommandOutput, SystemProbe, MAX_COMMAND_BYTES, POWERSHELL_EXE};
    use super::{parse_platform_verdict, read_platform_verdict, PlatformVerdict, PLATFORM_SCRIPT};

    struct Fake {
        answer: RefCell<CommandOutput>,
        calls: RefCell<Vec<(String, Vec<String>, Duration, usize)>>,
    }

    impl SystemProbe for Fake {
        fn os(&self) -> String {
            "windows".to_string()
        }
        fn env_var(&self, _: &str) -> Option<String> {
            None
        }
        fn file_exists(&self, _: &str) -> std::result::Result<bool, String> {
            Ok(true)
        }
        fn read_text_bounded(&self, _: &str, _: usize) -> std::result::Result<String, String> {
            Err("unused".to_string())
        }
        fn run_bounded(
            &self,
            program: &str,
            args: &[&str],
            timeout: Duration,
            max_bytes: usize,
        ) -> std::result::Result<CommandOutput, String> {
            self.calls.borrow_mut().push((
                program.to_string(),
                args.iter().map(|arg| arg.to_string()).collect(),
                timeout,
                max_bytes,
            ));
            Ok(self.answer.borrow().clone())
        }
    }

    fn output(exit: Option<i32>, timed_out: bool, truncated: bool, stdout: &str) -> CommandOutput {
        CommandOutput {
            exit_code: exit,
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
            timed_out,
            truncated,
        }
    }

    #[test]
    fn platform_probe_is_fixed_bounded_and_fails_closed() {
        let ready = "install_status=absent\nservice_hns=present\nservice_vmcompute=present\nservice_vfpext=present\nbuild=26100\nhypervisor=True\nfeature=1\n";
        let fake = Fake {
            answer: RefCell::new(output(Some(0), false, false, ready)),
            calls: RefCell::new(Vec::new()),
        };
        assert_eq!(read_platform_verdict(&fake), PlatformVerdict::Ready);
        {
            let calls = fake.calls.borrow();
            assert_eq!(calls.len(), 1);
            let (program, args, timeout, max_bytes) = &calls[0];
            assert_eq!(program, POWERSHELL_EXE);
            assert_eq!(&args[..4], ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]);
            assert_eq!(args.len(), 5);
            assert_eq!(args[4], PLATFORM_SCRIPT);
            assert_eq!(*timeout, Duration::from_secs(30));
            assert_eq!(*max_bytes, MAX_COMMAND_BYTES);
        }
        for needle in [
            "InstallStatus",
            r#"HKLM:\SYSTEM\CurrentControlSet\Services\"#,
            "HNS",
            "vmcompute",
            "vfpext",
            "Test-Path",
            "CurrentBuildNumber",
            "Win32_OptionalFeature",
            "VirtualMachinePlatform",
            "Win32_ComputerSystem",
            "HypervisorPresent",
            "HRESULT 0x800f0831,",
            "feature=not-queried",
            "22621",
        ] {
            assert!(PLATFORM_SCRIPT.contains(needle), "missing {needle}");
        }
        assert!(!PLATFORM_SCRIPT.contains("--status"), "no localized status text");
        let service = PLATFORM_SCRIPT.find("service_hns=").unwrap();
        let wmi = PLATFORM_SCRIPT.find("Win32_OptionalFeature").unwrap();
        assert!(service < wmi && PLATFORM_SCRIPT.find("$svc+'HNS'").unwrap() < wmi, "services before WMI");
        assert_eq!(parse_platform_verdict(ready), PlatformVerdict::Ready);
        for answer in [
            output(None, true, false, ""),
            output(Some(0), false, true, ready),
            output(Some(1), false, false, ready),
            output(Some(0), false, false, "garbage\n"),
        ] {
            *fake.answer.borrow_mut() = answer;
            assert!(matches!(read_platform_verdict(&fake), PlatformVerdict::Unknown(_)));
        }
    }
}

#[cfg(test)]
mod platform_decision {
    use super::{decide_platform, PlatformAction, PlatformVerdict, RunState};

    #[test]
    fn platform_decision_table_covers_every_combination() {
        let stop = |code, state| PlatformAction::Stop { code, state };
        let retry = |code, state| PlatformAction::Retry { code, state };
        let cases = [
            // Check-only platform step (WSL was already installed).
            (PlatformVerdict::Ready, None, false, true, PlatformAction::Done),
            (PlatformVerdict::Unknown("x".into()), None, false, true, PlatformAction::Done),
            (PlatformVerdict::Ready, None, false, false, stop("check-failed", RunState::Partial)),
            (PlatformVerdict::Unknown("x".into()), None, false, false, stop("check-failed", RunState::Partial)),
            (PlatformVerdict::RestartRequired, None, false, true, stop("pending-restart", RunState::Partial)),
            (PlatformVerdict::RestartRequired, None, false, false, stop("pending-restart", RunState::Partial)),
            (PlatformVerdict::NotEnabled, None, false, true, stop("platform-not-enabled", RunState::Partial)),
            (PlatformVerdict::NotEnabled, None, false, false, stop("platform-not-enabled", RunState::Partial)),
            (PlatformVerdict::VirtualizationOff, None, false, true, stop("virtualization-off", RunState::Partial)),
            (PlatformVerdict::VirtualizationOff, None, false, false, stop("virtualization-off", RunState::Partial)),
            // Command dispatched: ready succeeds only with a passing version check, whatever the exit.
            (PlatformVerdict::Ready, Some(0), true, true, PlatformAction::Done),
            (PlatformVerdict::Ready, Some(1), true, true, PlatformAction::Done),
            (PlatformVerdict::Ready, None, true, true, PlatformAction::Done),
            (PlatformVerdict::Ready, Some(0), true, false, stop("pending-restart", RunState::PendingRestart)),
            (PlatformVerdict::Ready, Some(1), true, false, retry("check-failed", RunState::Partial)),
            (PlatformVerdict::Ready, None, true, false, retry("check-failed", RunState::Partial)),
            (PlatformVerdict::Unknown("x".into()), Some(0), true, true, stop("platform-unproven", RunState::PendingRestart)),
            (PlatformVerdict::Unknown("x".into()), Some(1), true, true, retry("platform-unproven", RunState::Partial)),
            (PlatformVerdict::Unknown("x".into()), None, true, false, retry("platform-unproven", RunState::Partial)),
            (PlatformVerdict::RestartRequired, Some(0), true, true, stop("pending-restart", RunState::PendingRestart)),
            (PlatformVerdict::RestartRequired, Some(1), true, false, stop("pending-restart", RunState::PendingRestart)),
            (PlatformVerdict::NotEnabled, Some(0), true, true, stop("pending-restart", RunState::PendingRestart)),
            (PlatformVerdict::NotEnabled, Some(1), true, true, retry("platform-not-enabled", RunState::Partial)),
            (PlatformVerdict::NotEnabled, None, true, false, retry("platform-not-enabled", RunState::Partial)),
            (PlatformVerdict::VirtualizationOff, Some(0), true, true, stop("virtualization-off", RunState::PendingRestart)),
            (PlatformVerdict::VirtualizationOff, Some(1), true, true, stop("virtualization-off", RunState::PendingRestart)),
            (PlatformVerdict::VirtualizationOff, None, true, false, stop("virtualization-off", RunState::PendingRestart)),
        ];
        for (verdict, exit, has_command, version_ok, expected) in cases {
            assert_eq!(
                decide_platform(&verdict, exit, has_command, version_ok),
                expected,
                "{verdict:?}/{exit:?}/{has_command}/{version_ok}"
            );
        }
    }
}

/// The registry scripts are constant texts run only on Windows, so their crucial behaviour is
/// pinned here as text: both strip the `\\?\` long-path prefix of `BasePath` before using it
/// (L39), and the drive is what the stripped path names (L41).
#[cfg(test)]
mod registry_scripts {
    use super::{DISK_SIZE_SCRIPT, DISTRO_DRIVE_SCRIPT};

    #[test]
    fn both_scripts_strip_the_long_path_prefix_of_basepath() {
        for script in [DISK_SIZE_SCRIPT, DISTRO_DRIVE_SCRIPT] {
            assert!(
                script.contains(r#"-replace '^\\\\\?\\',''"#),
                "the \\?\\ prefix strip is missing: {script}"
            );
        }
        assert!(DISTRO_DRIVE_SCRIPT.contains(".Substring(0,2)"), "the drive is the first two characters");
        assert!(DISK_SIZE_SCRIPT.contains("Join-Path"), "the stripped path is reused for the disk file");
    }
}
