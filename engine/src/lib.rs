pub mod analysis;
pub mod apply;
pub mod backup;
pub mod guest;
pub mod install;
pub mod install_run;
pub mod host;
pub mod plan;
pub mod provision;
pub mod run_cli;
pub mod store;

pub use provision::{parse_platform_verdict, PlatformVerdict};

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const PROC_VERSION_PATH: &str = "/proc/version";
pub const DPKG_STATUS_PATH: &str = "/var/lib/dpkg/status";
pub const FIXED_BIN_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/local/bin"];
#[cfg(not(windows))]
pub const WSL_EXE: &str = "/mnt/c/Windows/System32/wsl.exe";
#[cfg(windows)]
pub const WSL_EXE: &str = r"C:\Windows\System32\wsl.exe";
#[cfg(not(windows))]
pub const POWERSHELL_EXE: &str =
    "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";
#[cfg(windows)]
pub const POWERSHELL_EXE: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
/// The installed WSL. `WSL_EXE` alone proves nothing: Windows ships it as a placeholder that
/// offers to install WSL.
#[cfg(not(windows))]
pub const WSL_PACKAGE_EXE: &str = "/mnt/c/Program Files/WSL/wsl.exe";
#[cfg(windows)]
pub const WSL_PACKAGE_EXE: &str = r"C:\Program Files\WSL\wsl.exe";

const MAX_METADATA_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMMAND_BYTES: usize = 64 * 1024;
const WSL_TIMEOUT: Duration = Duration::from_secs(5);
/// The PowerShell version probe reached through Linux/WSL interop.
const POWERSHELL_TIMEOUT: Duration = Duration::from_secs(10);
/// The PowerShell version probe run natively on Windows (L134: can take more than 10 s).
const WINDOWS_POWERSHELL_TIMEOUT: Duration = Duration::from_secs(30);

const POWERSHELL_SCRIPT: &str = r#"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$p=Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion';function E($k,$v){if($null -ne $v){Write-Output ($k+'='+$v)}};E 'product_name' $p.ProductName;E 'edition' $p.EditionID;E 'display_version' $p.DisplayVersion;E 'build' ($p.CurrentBuild.ToString()+'.'+$p.UBR.ToString());E 'architecture' $env:PROCESSOR_ARCHITECTURE"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe<T> {
    Present(T),
    Absent,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformInfo {
    pub os: String,
    pub in_wsl: Probe<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsHost {
    pub product_name: String,
    pub edition: Option<String>,
    pub display_version: Option<String>,
    pub build: String,
    pub architecture: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WslVersion {
    V1,
    V2,
    Unknown(u8),
}

impl WslVersion {
    pub fn parse(value: &str) -> Option<Self> {
        value.trim().parse::<u8>().ok().map(|v| match v {
            1 => WslVersion::V1,
            2 => WslVersion::V2,
            other => WslVersion::Unknown(other),
        })
    }

    pub fn label(self) -> String {
        match self {
            WslVersion::V1 => "wsl1".to_string(),
            WslVersion::V2 => "wsl2".to_string(),
            WslVersion::Unknown(v) => format!("unknown({v})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslDistro {
    pub name: String,
    pub state: String,
    pub is_default: bool,
    pub version: WslVersion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslInfo {
    pub version: Probe<String>,
    pub distros: Probe<Vec<WslDistro>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningDistro {
    pub name: String,
    pub wsl_version: Probe<WslVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolInfo {
    pub version: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolStatus {
    pub id: String,
    pub status: Probe<ToolInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    pub platform: PlatformInfo,
    pub windows_host: Probe<WindowsHost>,
    pub wsl: Probe<WslInfo>,
    pub running_distro: Probe<RunningDistro>,
    pub tools: Probe<Vec<ToolStatus>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub truncated: bool,
}

pub trait SystemProbe {
    fn os(&self) -> String;
    fn env_var(&self, key: &str) -> Option<String>;
    fn file_exists(&self, absolute_path: &str) -> Result<bool, String>;
    fn read_text_bounded(&self, absolute_path: &str, max_bytes: usize) -> Result<String, String>;
    fn run_bounded(
        &self,
        absolute_program: &str,
        args: &[&str],
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<CommandOutput, String>;
}

pub struct RealSystem;

impl SystemProbe for RealSystem {
    fn os(&self) -> String {
        std::env::consts::OS.to_string()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn file_exists(&self, absolute_path: &str) -> Result<bool, String> {
        match std::fs::metadata(absolute_path) {
            Ok(meta) => Ok(meta.is_file()),
            Err(err)
                if err.kind() == ErrorKind::NotFound
                    || err.kind() == ErrorKind::NotADirectory =>
            {
                Ok(false)
            }
            Err(err) => Err(format!("metadata {absolute_path}: {err}")),
        }
    }

    fn read_text_bounded(&self, absolute_path: &str, max_bytes: usize) -> Result<String, String> {
        let file = File::open(absolute_path)
            .map_err(|err| format!("open {absolute_path}: {err}"))?;
        let mut bytes = Vec::new();
        file.take(max_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| format!("read {absolute_path}: {err}"))?;
        if bytes.len() > max_bytes {
            return Err(format!(
                "read {absolute_path}: exceeds {max_bytes} byte bound"
            ));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn run_bounded(
        &self,
        absolute_program: &str,
        args: &[&str],
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<CommandOutput, String> {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        run_captured(Path::new(absolute_program), &args, None, Some(timeout), None, max_bytes, None)
    }
}

/// Captures one program run: optional bytes on stdin, an optional timeout that kills the
/// process, an optional `Cancel` that kills it too (B8: exports have no time limit, cancelling
/// kills them), and a cap on captured output. Never goes through a shell.
pub(crate) fn run_captured(
    absolute_program: &Path,
    args: &[String],
    stdin: Option<&[u8]>,
    timeout: Option<Duration>,
    dir: Option<&Path>,
    max_bytes: usize,
    cancel: Option<&crate::apply::Cancel>,
) -> Result<CommandOutput, String> {
    let mut command = Command::new(absolute_program);
    command.args(args);
    command.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    // Captured programs have nothing to show: without this each one flashes a console window.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command
        .spawn()
        .map_err(|err| format!("spawn {}: {err}", absolute_program.display()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("stdout unavailable for {}", absolute_program.display()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| format!("stderr unavailable for {}", absolute_program.display()))?;

    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = out_tx.send(read_capped(stdout, max_bytes));
    });
    thread::spawn(move || {
        let _ = err_tx.send(read_capped(stderr, max_bytes));
    });

    // Written from its own thread: a child that never reads must not hold up the time limit.
    let (in_tx, in_rx) = mpsc::channel();
    if let Some(bytes) = stdin {
        let mut pipe = child
            .stdin
            .take()
            .ok_or_else(|| format!("stdin unavailable for {}", absolute_program.display()))?;
        let bytes = bytes.to_vec();
        thread::spawn(move || {
            let _ = in_tx.send(pipe.write_all(&bytes));
        });
    }

    let start = Instant::now();
    let mut timed_out = false;
    let mut exit_code = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                let expired = timeout.is_some_and(|limit| start.elapsed() >= limit);
                let cancelled = cancel.is_some_and(|cancel| cancel.is_cancelled());
                if expired || cancelled {
                    // Killing leaves the exit code unset; the caller decides from its own flag.
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = expired;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait {}: {err}", absolute_program.display()));
            }
        }
    }

    let grace = Duration::from_millis(500);
    if stdin.is_some() && !timed_out {
        match in_rx.recv_timeout(grace) {
            // The program ended without reading everything: its exit code tells why.
            Ok(Err(err)) if err.kind() != ErrorKind::BrokenPipe => {
                return Err(format!("stdin {}: {err}", absolute_program.display()));
            }
            _ => {}
        }
    }
    let (stdout, out_truncated) = out_rx
        .recv_timeout(grace)
        .unwrap_or_else(|_| (Vec::new(), true));
    let (stderr, err_truncated) = err_rx
        .recv_timeout(grace)
        .unwrap_or_else(|_| (Vec::new(), true));
    Ok(CommandOutput {
        exit_code,
        stdout,
        stderr,
        timed_out,
        truncated: out_truncated || err_truncated,
    })
}

pub(crate) fn read_capped<R: Read>(mut reader: R, max_bytes: usize) -> (Vec<u8>, bool) {
    let mut output = Vec::new();
    let mut buffer = [0u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = max_bytes.saturating_sub(output.len());
                if n > remaining {
                    output.extend_from_slice(&buffer[..remaining]);
                    truncated = true;
                } else {
                    output.extend_from_slice(&buffer[..n]);
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    (output, truncated)
}

pub fn detect() -> Inventory {
    detect_with(&RealSystem)
}

pub fn detect_with<S: SystemProbe + ?Sized>(system: &S) -> Inventory {
    let os = system.os();
    if os == "windows" {
        return detect_windows(system, os);
    }
    let in_wsl = if os == "linux" {
        match system.read_text_bounded(PROC_VERSION_PATH, 4096) {
            Ok(text) => {
                let lower = text.to_lowercase();
                Probe::Present(lower.contains("microsoft") || lower.contains("wsl"))
            }
            Err(err) => Probe::Unknown(format!("could not read {PROC_VERSION_PATH}: {err}")),
        }
    } else {
        Probe::Unknown(format!("unsupported host: {os}"))
    };

    let tools = if os == "linux" {
        detect_tools(system)
    } else {
        Probe::Unknown(format!("unsupported host: {os}"))
    };

    let (windows_host, wsl, running_distro) = match &in_wsl {
        Probe::Present(true) => {
            let windows_host = probe_windows_host(system, POWERSHELL_TIMEOUT);
            let wsl = probe_wsl(system);
            let running_distro = probe_running_distro(system, &wsl);
            (windows_host, wsl, running_distro)
        }
        Probe::Present(false) => (
            Probe::Unknown(
                "not running inside WSL; Windows host interop is unavailable".to_string(),
            ),
            Probe::Absent,
            Probe::Absent,
        ),
        Probe::Unknown(reason) => {
            let message = format!("WSL detection unavailable: {reason}");
            (
                Probe::Unknown(message.clone()),
                Probe::Unknown(message.clone()),
                Probe::Unknown(message),
            )
        }
        Probe::Absent => {
            let message = "WSL detection unavailable".to_string();
            (
                Probe::Unknown(message.clone()),
                Probe::Unknown(message.clone()),
                Probe::Unknown(message),
            )
        }
    };

    Inventory {
        platform: PlatformInfo { os, in_wsl },
        windows_host,
        wsl,
        running_distro,
        tools,
    }
}

/// On Windows itself. Tools belong to each distro and starting one is not a read-only query.
fn detect_windows<S: SystemProbe + ?Sized>(system: &S, os: String) -> Inventory {
    let wsl = match system.file_exists(WSL_PACKAGE_EXE) {
        Ok(true) => probe_wsl(system),
        Ok(false) => Probe::Absent,
        Err(err) => Probe::Unknown(format!("WSL availability probe failed: {err}")),
    };
    Inventory {
        platform: PlatformInfo { os, in_wsl: Probe::Present(false) },
        windows_host: probe_windows_host(system, WINDOWS_POWERSHELL_TIMEOUT),
        wsl,
        running_distro: Probe::Absent,
        tools: Probe::Unknown("tools are inspected inside each distro".to_string()),
    }
}

fn probe_windows_host<S: SystemProbe + ?Sized>(system: &S, timeout: Duration) -> Probe<WindowsHost> {
    match system.file_exists(POWERSHELL_EXE) {
        Ok(false) => {
            return Probe::Unknown(format!("interop executable not found: {POWERSHELL_EXE}"))
        }
        Err(err) => return Probe::Unknown(format!("Windows host probe failed: {err}")),
        Ok(true) => {}
    }
    let args = [
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        POWERSHELL_SCRIPT,
    ];
    match system.run_bounded(POWERSHELL_EXE, &args, timeout, MAX_COMMAND_BYTES) {
        Ok(output) => match command_text(&output) {
            Ok(text) => match parse_windows_host(&text) {
                Ok(host) => Probe::Present(host),
                Err(err) => Probe::Unknown(format!("Windows host probe parse failed: {err}")),
            },
            Err(err) => Probe::Unknown(format!("Windows host probe failed: {err}")),
        },
        Err(err) => Probe::Unknown(format!("Windows host probe failed: {err}")),
    }
}

fn probe_wsl<S: SystemProbe + ?Sized>(system: &S) -> Probe<WslInfo> {
    match system.file_exists(WSL_EXE) {
        Ok(false) => return Probe::Unknown(format!("interop executable not found: {WSL_EXE}")),
        Err(err) => return Probe::Unknown(format!("WSL availability probe failed: {err}")),
        Ok(true) => {}
    }
    let version = match system.run_bounded(
        WSL_EXE,
        &["--version"],
        WSL_TIMEOUT,
        MAX_COMMAND_BYTES,
    ) {
        Ok(output) => match command_text(&output) {
            Ok(text) => match parse_wsl_version(&text) {
                Some(version) => Probe::Present(version),
                None => Probe::Unknown("WSL version not found in probe output".to_string()),
            },
            Err(err) => Probe::Unknown(format!("WSL version probe failed: {err}")),
        },
        Err(err) => Probe::Unknown(format!("WSL version probe failed: {err}")),
    };
    let distros = match system.run_bounded(
        WSL_EXE,
        &["--list", "--verbose"],
        WSL_TIMEOUT,
        MAX_COMMAND_BYTES,
    ) {
        Ok(output) => match command_text(&output) {
            Ok(text) => match parse_wsl_list(&text) {
                Ok(distros) => Probe::Present(distros),
                Err(err) => Probe::Unknown(format!("WSL list parse failed: {err}")),
            },
            Err(err) => Probe::Unknown(format!("WSL list probe failed: {err}")),
        },
        Err(err) => Probe::Unknown(format!("WSL list probe failed: {err}")),
    };
    let available =
        matches!(version, Probe::Present(_)) || matches!(distros, Probe::Present(_));
    if available {
        Probe::Present(WslInfo { version, distros })
    } else {
        Probe::Unknown("WSL probes did not return usable output".to_string())
    }
}

fn command_text(output: &CommandOutput) -> Result<String, String> {
    if output.timed_out {
        return Err("probe timed out".to_string());
    }
    if output.exit_code != Some(0) {
        return Err(format!("probe exited with code {:?}", output.exit_code));
    }
    if output.truncated {
        return Err("probe output truncated".to_string());
    }
    Ok(decode_windows_text(&output.stdout))
}

fn probe_running_distro<S: SystemProbe + ?Sized>(system: &S, wsl: &Probe<WslInfo>) -> Probe<RunningDistro> {
    let Some(name) = system
        .env_var("WSL_DISTRO_NAME")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    else {
        return Probe::Unknown("WSL_DISTRO_NAME is not set".to_string());
    };
    let wsl_version = match wsl {
        Probe::Present(info) => match &info.distros {
            Probe::Present(list) => list
                .iter()
                .find(|distro| distro.name.eq_ignore_ascii_case(&name))
                .map(|distro| Probe::Present(distro.version))
                .unwrap_or_else(|| {
                    Probe::Unknown(format!("running distro '{name}' not found in WSL list"))
                }),
            Probe::Unknown(reason) => Probe::Unknown(format!("WSL list unavailable: {reason}")),
            Probe::Absent => Probe::Unknown("WSL list unavailable".to_string()),
        },
        Probe::Unknown(reason) => Probe::Unknown(format!("WSL inventory unavailable: {reason}")),
        Probe::Absent => Probe::Unknown("WSL inventory unavailable".to_string()),
    };
    Probe::Present(RunningDistro { name, wsl_version })
}

struct ToolSpec {
    id: &'static str,
    packages: &'static [&'static str],
    binaries: &'static [&'static str],
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec { id: "bash", packages: &["bash"], binaries: &["bash"] },
    ToolSpec { id: "zsh", packages: &["zsh"], binaries: &["zsh"] },
    ToolSpec { id: "git", packages: &["git"], binaries: &["git"] },
    ToolSpec { id: "curl", packages: &["curl"], binaries: &["curl"] },
    ToolSpec { id: "wget", packages: &["wget"], binaries: &["wget"] },
    ToolSpec { id: "jq", packages: &["jq"], binaries: &["jq"] },
    ToolSpec { id: "fzf", packages: &["fzf"], binaries: &["fzf"] },
    ToolSpec { id: "ripgrep", packages: &["ripgrep"], binaries: &["rg"] },
    ToolSpec { id: "fd", packages: &["fd-find"], binaries: &["fdfind", "fd"] },
    ToolSpec { id: "zoxide", packages: &["zoxide"], binaries: &["zoxide"] },
    ToolSpec { id: "eza", packages: &["eza"], binaries: &["eza"] },
    ToolSpec { id: "starship", packages: &["starship"], binaries: &["starship"] },
    ToolSpec { id: "lazygit", packages: &["lazygit"], binaries: &["lazygit"] },
    ToolSpec { id: "delta", packages: &["git-delta"], binaries: &["delta"] },
    ToolSpec { id: "fastfetch", packages: &["fastfetch"], binaries: &["fastfetch"] },
    ToolSpec { id: "neovim", packages: &["neovim"], binaries: &["nvim"] },
    ToolSpec { id: "node", packages: &["nodejs"], binaries: &["node"] },
    ToolSpec { id: "npm", packages: &["npm"], binaries: &["npm"] },
    ToolSpec { id: "python3", packages: &["python3"], binaries: &["python3"] },
    ToolSpec { id: "pip3", packages: &["python3-pip"], binaries: &["pip3"] },
    ToolSpec { id: "go", packages: &["golang-go"], binaries: &["go"] },
    ToolSpec {
        id: "dotnet",
        packages: &["dotnet-sdk-8.0", "dotnet-sdk-9.0", "dotnet-sdk-10.0"],
        binaries: &["dotnet"],
    },
    ToolSpec { id: "docker", packages: &["docker.io", "docker-ce"], binaries: &["docker"] },
    ToolSpec {
        id: "kubectl",
        packages: &["kubectl", "kubernetes-client"],
        binaries: &["kubectl"],
    },
    ToolSpec { id: "gh", packages: &["gh"], binaries: &["gh"] },
];

fn detect_tools<S: SystemProbe + ?Sized>(system: &S) -> Probe<Vec<ToolStatus>> {
    let (dpkg, dpkg_error) = match system.read_text_bounded(DPKG_STATUS_PATH, MAX_METADATA_BYTES)
    {
        Ok(text) => (parse_dpkg_status(&text), None),
        Err(err) => (BTreeMap::new(), Some(err)),
    };
    let mut statuses = Vec::with_capacity(TOOLS.len());
    for spec in TOOLS {
        let installed = spec
            .packages
            .iter()
            .find_map(|package| dpkg.get(*package).map(|version| (*package, version.clone())));
        if let Some((package, version)) = installed {
            statuses.push(ToolStatus {
                id: spec.id.to_string(),
                status: Probe::Present(ToolInfo {
                    version: (!version.is_empty()).then_some(version),
                    source: format!("dpkg:{package}"),
                }),
            });
            continue;
        }
        let mut binary = None;
        let mut binary_error = None;
        'probe: for dir in FIXED_BIN_DIRS {
            for name in spec.binaries {
                let path = format!("{dir}/{name}");
                match system.file_exists(&path) {
                    Ok(true) => {
                        binary = Some(path);
                        break 'probe;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        binary_error = Some(err);
                        break 'probe;
                    }
                }
            }
        }
        let status = if let Some(path) = binary {
            Probe::Present(ToolInfo {
                version: None,
                source: format!("binary:{path}"),
            })
        } else if let Some(err) = binary_error {
            Probe::Unknown(format!("binary probe failed: {err}"))
        } else if let Some(err) = &dpkg_error {
            Probe::Unknown(format!(
                "package metadata unavailable ({err}); not found in fixed binary paths"
            ))
        } else {
            Probe::Absent
        };
        statuses.push(ToolStatus {
            id: spec.id.to_string(),
            status,
        });
    }
    Probe::Present(statuses)
}

pub fn decode_windows_text(bytes: &[u8]) -> String {
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16le(&bytes[2..])
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else if looks_utf16le(bytes) {
        decode_utf16le(bytes)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.trim_start_matches(|c| c == '\u{feff}' || c == '\0')
        .trim_end_matches('\0')
        .to_string()
}

fn looks_utf16le(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let pairs = bytes.len() / 2;
    let odd_zeros = bytes
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|byte| **byte == 0)
        .count();
    odd_zeros * 2 > pairs
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    char::decode_utf16(units)
        .map(|item| item.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

pub fn parse_windows_host(text: &str) -> Result<WindowsHost, String> {
    let mut fields = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let value = value.trim();
            if !value.is_empty() {
                fields.insert(key.trim().to_string(), value.to_string());
            }
        }
    }
    let product_name = fields
        .remove("product_name")
        .ok_or_else(|| "missing product_name".to_string())?;
    let build = fields
        .remove("build")
        .ok_or_else(|| "missing build".to_string())?;
    Ok(WindowsHost {
        product_name,
        edition: fields.remove("edition"),
        display_version: fields.remove("display_version"),
        build,
        architecture: fields.remove("architecture"),
    })
}

pub fn parse_wsl_version(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let label = label.trim().to_lowercase();
        if label.contains("wslg") || !label.contains("wsl") {
            continue;
        }
        let value = value.trim();
        if !value.is_empty() && value.chars().any(|c| c.is_ascii_digit()) {
            return Some(value.to_string());
        }
    }
    None
}

pub fn parse_wsl_list(text: &str) -> Result<Vec<WslDistro>, String> {
    let mut distros = Vec::new();
    let mut saw_content = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if let Some(distro) = parse_wsl_line(line) {
            saw_content = true;
            distros.push(distro);
            continue;
        }
        if !saw_content {
            saw_content = true;
            continue;
        }
        return Err(format!("unrecognized WSL list line {}", index + 1));
    }
    Ok(distros)
}

fn parse_wsl_line(line: &str) -> Option<WslDistro> {
    let columns = split_columns(line);
    if columns.len() >= 3 {
        let version = WslVersion::parse(columns[columns.len() - 1])?;
        let first = columns[0].trim();
        let (is_default, name) = match first.strip_prefix('*') {
            Some(rest) => (true, rest.trim()),
            None => (false, first),
        };
        if name.is_empty() {
            return None;
        }
        let state = columns[1..columns.len() - 1].join(" ").trim().to_string();
        return Some(WslDistro {
            name: name.to_string(),
            state,
            is_default,
            version,
        });
    }
    let mut tokens: Vec<&str> = line.split_whitespace().collect();
    let version = WslVersion::parse(tokens.pop()?)?;
    let is_default = tokens.first().is_some_and(|token| *token == "*");
    if is_default {
        tokens.remove(0);
    }
    let name = tokens.first().copied()?;
    let state = tokens[1..].join(" ");
    Some(WslDistro {
        name: name.to_string(),
        state,
        is_default,
        version,
    })
}

fn split_columns(line: &str) -> Vec<&str> {
    let mut columns = Vec::new();
    let mut column_start = 0;
    let mut whitespace_start = None;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if whitespace_start.is_none() {
                whitespace_start = Some(index);
            }
        } else if let Some(start) = whitespace_start.take() {
            let count = line[start..index].chars().count();
            if count >= 2 {
                let column = line[column_start..start].trim();
                if !column.is_empty() {
                    columns.push(column);
                }
                column_start = index;
            }
        }
    }
    let last = line[column_start..].trim();
    if !last.is_empty() {
        columns.push(last);
    }
    columns
}

pub fn parse_dpkg_status(text: &str) -> BTreeMap<String, String> {
    let mut installed = BTreeMap::new();
    let mut package = None;
    let mut status = None;
    let mut version = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            finish_dpkg_stanza(&mut installed, &mut package, &mut status, &mut version);
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if let Some(value) = line.strip_prefix("Package:") {
            package = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Status:") {
            status = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Version:") {
            version = Some(value.trim().to_string());
        }
    }
    finish_dpkg_stanza(&mut installed, &mut package, &mut status, &mut version);
    installed
}

fn finish_dpkg_stanza(
    installed: &mut BTreeMap<String, String>,
    package: &mut Option<String>,
    status: &mut Option<String>,
    version: &mut Option<String>,
) {
    let package = package.take();
    let status = status.take();
    let version = version.take().unwrap_or_default();
    if let (Some(package), Some(status)) = (package, status) {
        if status
            .split_whitespace()
            .last()
            .is_some_and(|word| word == "installed")
        {
            installed.insert(package, version);
        }
    }
}

impl Inventory {
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"platform\":");
        write_platform(&mut out, &self.platform);
        out.push_str(",\"windows_host\":");
        write_probe(&mut out, &self.windows_host, write_windows_host);
        out.push_str(",\"wsl\":");
        write_probe(&mut out, &self.wsl, write_wsl_info);
        out.push_str(",\"running_distro\":");
        write_probe(&mut out, &self.running_distro, write_running_distro);
        out.push_str(",\"tools\":");
        write_probe(&mut out, &self.tools, |tools, out| write_tools(tools, out));
        out.push('}');
        out
    }
}

fn write_probe<T>(out: &mut String, probe: &Probe<T>, write_value: impl Fn(&T, &mut String)) {
    match probe {
        Probe::Present(value) => {
            out.push_str("{\"status\":\"present\",\"value\":");
            write_value(value, out);
            out.push('}');
        }
        Probe::Absent => out.push_str("{\"status\":\"absent\"}"),
        Probe::Unknown(reason) => {
            out.push_str("{\"status\":\"unknown\",\"reason\":");
            write_json_string(out, reason);
            out.push('}');
        }
    }
}

fn write_platform(out: &mut String, platform: &PlatformInfo) {
    out.push_str("{\"os\":");
    write_json_string(out, &platform.os);
    out.push_str(",\"in_wsl\":");
    write_probe(out, &platform.in_wsl, |value, out| {
        out.push_str(if *value { "true" } else { "false" });
    });
    out.push('}');
}

fn write_windows_host(host: &WindowsHost, out: &mut String) {
    out.push_str("{\"product_name\":");
    write_json_string(out, &host.product_name);
    out.push_str(",\"edition\":");
    write_json_option(out, host.edition.as_deref());
    out.push_str(",\"display_version\":");
    write_json_option(out, host.display_version.as_deref());
    out.push_str(",\"build\":");
    write_json_string(out, &host.build);
    out.push_str(",\"architecture\":");
    write_json_option(out, host.architecture.as_deref());
    out.push('}');
}

fn write_wsl_info(info: &WslInfo, out: &mut String) {
    out.push_str("{\"version\":");
    write_probe(out, &info.version, |value, out| write_json_string(out, value));
    out.push_str(",\"distros\":");
    write_probe(out, &info.distros, |distros, out| {
        out.push('[');
        for (index, distro) in distros.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_wsl_distro(distro, out);
        }
        out.push(']');
    });
    out.push('}');
}

fn write_wsl_distro(distro: &WslDistro, out: &mut String) {
    out.push_str("{\"name\":");
    write_json_string(out, &distro.name);
    out.push_str(",\"state\":");
    write_json_string(out, &distro.state);
    out.push_str(",\"is_default\":");
    out.push_str(if distro.is_default { "true" } else { "false" });
    out.push_str(",\"version\":");
    write_json_string(out, &distro.version.label());
    out.push('}');
}

fn write_running_distro(distro: &RunningDistro, out: &mut String) {
    out.push_str("{\"name\":");
    write_json_string(out, &distro.name);
    out.push_str(",\"wsl_version\":");
    write_probe(out, &distro.wsl_version, |version, out| {
        write_json_string(out, &version.label())
    });
    out.push('}');
}

fn write_tools(tools: &[ToolStatus], out: &mut String) {
    out.push('[');
    for (index, tool) in tools.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        write_json_string(out, &tool.id);
        out.push_str(",\"status\":");
        write_probe(out, &tool.status, |info, out| {
            out.push_str("{\"version\":");
            write_json_option(out, info.version.as_deref());
            out.push_str(",\"source\":");
            write_json_string(out, &info.source);
            out.push('}');
        });
        out.push('}');
    }
    out.push(']');
}

fn write_json_option(out: &mut String, value: Option<&str>) {
    match value {
        Some(value) => write_json_string(out, value),
        None => out.push_str("null"),
    }
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
