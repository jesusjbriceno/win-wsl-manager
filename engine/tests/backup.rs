//! The backup of every registered distro (T9, B1-B8), tested only against a simulated host:
//! exports are a fake that writes tar bytes or fails, never a real `wsl.exe`. Nothing here
//! reaches the real WSL of this machine.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::backup::{self, BackupEvent, BackupState};
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::provision::WSL_PROGRAM;
use win_wsl_manager_engine::store::{sha256_hex, Journal, StoreError};
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const ALPHA: &str = "Alpha";
const BETA: &str = "Beta";
const GUID_A: &str = "11111111-1111-1111-1111-111111111111";
const GUID_B: &str = "22222222-2222-2222-2222-222222222222";

/// What the fake export does for one distro name; behaviours are consumed in order.
enum Behavior {
    /// Writes the tar bytes to the export target and exits with 0.
    Tar(Vec<u8>),
    /// Writes a partial stub and exits with the code, like a failed export.
    Exit(i32),
    /// Writes a partial stub and only returns once cancelled, like a killed export.
    WaitCancel,
    /// Writes a partial stub, chmods the destination folder read-only and exits with the code,
    /// like a failed export whose partial cannot be removed.
    #[cfg(unix)]
    ExitAndLockDir(i32),
    /// Fails and says why on stdout, in UTF-16 like WSL.
    Says(i32, &'static str),
    /// Fails without an exit code, in a folder where the partial cannot be removed.
    #[cfg(unix)]
    ErrorAndLockDir,
    /// Writes the tar bytes and leaves something where the manifest goes.
    TarAndBlockManifest(Vec<u8>),
    /// Writes the tar bytes and also a file where another copy would go.
    TarAndOccupy(Vec<u8>, &'static str),
    /// Writes the tar bytes and then renames a distro in the registry, mid-run.
    TarThenRename(Vec<u8>, String, String),
}

struct Inner {
    os: Cell<&'static str>,
    env_distro: RefCell<Option<&'static str>>,
    registry: RefCell<Vec<(String, String)>>,
    registry_error: RefCell<Option<&'static str>>,
    sizes: RefCell<BTreeMap<String, u64>>,
    free: Cell<u64>,
    behaviors: RefCell<BTreeMap<String, Vec<Behavior>>>,
    log: RefCell<Vec<String>>,
    base: PathBuf,
    /// Distro names that `--list --running --quiet` reports.
    running: RefCell<Vec<String>>,
    /// What the fake answers to one ACL search inside a distro, consumed in order.
    scripts: RefCell<BTreeMap<String, Vec<ScriptAnswer>>>,
    /// The arguments of every read-only run, so tests can check the exact command.
    read_only: RefCell<Vec<Vec<String>>>,
    /// When set, every disk size query signals `started` and only answers once `release`.
    measure_gate: RefCell<Option<std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>>>,
    /// When set, a cancelled-search answer signals `gate.0` before it waits for the cancel.
    /// The user cancels while WSL is being asked which distros are running.
    cancel_on_list: std::cell::Cell<bool>,
    search_gate: RefCell<Option<std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>>>,
    /// The same gate for the free space query.
    free_gate: RefCell<Option<std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>>>,
}

#[derive(Clone)]
struct Fake(Rc<Inner>);

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn output(code: Option<i32>) -> CommandOutput {
    CommandOutput { exit_code: code, stdout: Vec::new(), stderr: Vec::new(), timed_out: false, truncated: false }
}

/// How the fake answers one ACL search inside a distro; behaviours are consumed in order.
enum ScriptAnswer {
    /// Answers with this text on stdout and exit code 0.
    Says(&'static str),
    /// Answers with this text, and every distro stops meanwhile.
    AllStop(&'static str),
    /// Fails, like a command that could not run.
    Fails(&'static str),
    /// Answers with this text, but only once cancelled, like a `wsl.exe` child being killed.
    UntilCancel(&'static str),
    /// Answers after this many milliseconds, but reports a timeout when asked to stop sooner,
    /// like a search killed by its time limit.
    Slow(u64, &'static str),
}

impl Fake {
    fn new(name: &str) -> (Temp, Fake) {
        let base = std::env::temp_dir().join(format!("wwm-backup-{}-{name}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let inner = Inner {
            os: Cell::new("windows"),
            env_distro: RefCell::new(None),
            registry: RefCell::new(Vec::new()),
            registry_error: RefCell::new(None),
            sizes: RefCell::new(BTreeMap::new()),
            free: Cell::new(1_000_000),
            behaviors: RefCell::new(BTreeMap::new()),
            log: RefCell::new(Vec::new()),
            base: base.clone(),
            measure_gate: RefCell::new(None),
            search_gate: RefCell::new(None),
            cancel_on_list: std::cell::Cell::new(false),
            free_gate: RefCell::new(None),
            running: RefCell::new(Vec::new()),
            scripts: RefCell::new(BTreeMap::new()),
            read_only: RefCell::new(Vec::new()),
        };
        (Temp(PathBuf::from(base)), Fake(Rc::new(inner)))
    }

    fn destination(&self) -> PathBuf {
        self.0.base.join("backup")
    }

    fn with_distro(&self, guid: &str, name: &str, size: u64) -> &Self {
        self.0.registry.borrow_mut().push((guid.to_string(), name.to_string()));
        self.0.sizes.borrow_mut().insert(guid.to_string(), size);
        self
    }

    fn two_distros(&self) -> &Self {
        self.with_distro(GUID_A, ALPHA, 1000).with_distro(GUID_B, BETA, 2000)
    }

    fn behavior(&self, name: &str, behavior: Behavior) -> &Self {
        self.0.behaviors.borrow_mut().entry(name.to_string()).or_default().push(behavior);
        self
    }

    fn set_free(&self, free: u64) {
        self.0.free.set(free);
    }

    fn registry_error(&self, error: Option<&'static str>) {
        *self.0.registry_error.borrow_mut() = error;
    }

    fn set_os(&self, os: &'static str) {
        self.0.os.set(os);
    }

    fn set_env_distro(&self, name: Option<&'static str>) {
        *self.0.env_distro.borrow_mut() = name;
    }

    fn exports(&self) -> Vec<String> {
        self.0.log.borrow().clone()
    }

    /// Makes every disk size query signal `gate.0` and wait for `gate.1` before answering.
    fn gate_measures(&self, gate: std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>) {
        *self.0.measure_gate.borrow_mut() = Some(gate);
    }

    /// Makes the free space query signal `gate.0` and wait for `gate.1` before answering.
    fn gate_free_space(&self, gate: std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>) {
        *self.0.free_gate.borrow_mut() = Some(gate);
    }

    /// Makes a cancelled-search answer signal `gate.0` before it waits for the cancel.
    fn gate_search(&self, gate: std::sync::Arc<(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicBool)>) {
        *self.0.search_gate.borrow_mut() = Some(gate);
    }

    /// The distros that `--list --running --quiet` reports, names exactly as WSL writes them.
    fn running(&self, names: &[&str]) -> &Self {
        *self.0.running.borrow_mut() = names.iter().map(|name| name.to_string()).collect();
        self
    }

    /// Lines up one answer for the next ACL search inside `name`.
    fn script(&self, name: &str, answer: ScriptAnswer) -> &Self {
        self.0.scripts.borrow_mut().entry(name.to_string()).or_default().push(answer);
        self
    }

    /// The arguments of every read-only run so far, in order.
    fn read_only_calls(&self) -> Vec<Vec<String>> {
        self.0.read_only.borrow().clone()
    }

    /// The answers of a read-only run, without logging.
    fn answer_read_only(&self, args: &[String], timeout: Duration) -> Result<CommandOutput, String> {
        // The list of running distros, in UTF-16 like the real wsl.exe writes it.
        if args == ["--list", "--running", "--quiet"] {
            let text = self.0.running.borrow().join("\r\n");
            let mut out = output(Some(0));
            let mut bytes = vec![0xFFu8, 0xFE];
            bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            out.stdout = bytes;
            return Ok(out);
        }
        // One ACL search inside a distro.
        if args.first().map(String::as_str) == Some("-d") {
            let name = args.get(1).cloned().unwrap_or_default();
            let answer = self.0.scripts.borrow_mut().get_mut(&name).and_then(|queue| queue.pop());
            return match answer {
                Some(ScriptAnswer::Says(text)) => {
                    let mut out = output(Some(0));
                    out.stdout = text.as_bytes().to_vec();
                    Ok(out)
                }
                Some(ScriptAnswer::AllStop(text)) => {
                    self.0.running.borrow_mut().clear();
                    let mut out = output(Some(0));
                    out.stdout = text.as_bytes().to_vec();
                    Ok(out)
                }
                Some(ScriptAnswer::Fails(reason)) => Err(reason.to_string()),
                Some(ScriptAnswer::Slow(ms, text)) => {
                    let wait = Duration::from_millis(ms);
                    if timeout < wait {
                        // A search killed by its time limit: the kill still takes as long as
                        // the limit allowed, then there is no answer.
                        thread::sleep(timeout);
                        let mut out = output(None);
                        out.timed_out = true;
                        Ok(out)
                    } else {
                        thread::sleep(wait);
                        let mut out = output(Some(0));
                        out.stdout = text.as_bytes().to_vec();
                        Ok(out)
                    }
                }
                None => Err("refused".to_string()),
                // The cancellable kind is only consumed through the cancellable run; a plain
                // read-only run must not eat it.
                Some(ScriptAnswer::UntilCancel(_)) => Err("refused".to_string()),
            };
        }
        Err("refused".to_string())
    }

}

impl SystemProbe for Fake {
    fn os(&self) -> String {
        self.0.os.get().to_string()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        if key == "WSL_DISTRO_NAME" {
            self.0.env_distro.borrow().clone().map(String::from)
        } else {
            None
        }
    }

    fn file_exists(&self, _: &str) -> Result<bool, String> {
        Ok(true)
    }

    fn read_text_bounded(&self, _: &str, _: usize) -> Result<String, String> {
        Err("no such file".to_string())
    }

    fn run_bounded(&self, _: &str, _: &[&str], _: Duration, _: usize) -> Result<CommandOutput, String> {
        Err("refused program".to_string())
    }
}

impl Host for Fake {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        if let Some(error) = &*self.0.registry_error.borrow() {
            return Err(error.to_string());
        }
        Ok(self
            .0
            .registry
            .borrow()
            .iter()
            .map(|(guid, name)| Registered { guid: guid.clone(), name: name.clone() })
            .collect())
    }

    fn run_attached(&self, _: &[String]) -> Result<CommandOutput, String> {
        Err("refused".to_string())
    }

    fn run_read_only(&self, args: &[String], timeout: Duration) -> Result<CommandOutput, String> {
        self.0.read_only.borrow_mut().push(args.to_vec());
        self.answer_read_only(args, timeout)
    }

    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<CommandOutput, String> {
        self.0.read_only.borrow_mut().push(args.to_vec());
        if self.0.cancel_on_list.get() && args.first().map(String::as_str) == Some("--list") {
            cancel.cancel();
        }
        // A cancelled search: it signals that it started and answers only once cancelled, like
        // a `wsl.exe` child being killed.
        if args.first().map(String::as_str) == Some("-d") {
            let name = args.get(1).cloned().unwrap_or_default();
            let answer = self.0.scripts.borrow_mut().get_mut(&name).and_then(|queue| queue.pop());
            if let Some(ScriptAnswer::UntilCancel(text)) = answer {
                if let Some(gate) = self.0.search_gate.borrow().clone() {
                    use std::sync::atomic::Ordering;
                    gate.0.store(true, Ordering::SeqCst);
                }
                while !cancel.is_cancelled() {
                    thread::sleep(Duration::from_millis(2));
                }
                let mut out = output(Some(0));
                out.stdout = text.as_bytes().to_vec();
                return Ok(out);
            }
            // Not the cancellable kind: put it back where it was and answer normally.
            if let Some(answer) = answer {
                self.0.scripts.borrow_mut().entry(name).or_default().push(answer);
            }
        }
        self.answer_read_only(args, timeout)
    }

    fn run_stdin(&self, _: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        Err("refused".to_string())
    }

    fn disk_size(&self, guid: &str) -> Result<u64, String> {
        let gate = self.0.measure_gate.borrow().clone();
        if let Some(gate) = gate {
            use std::sync::atomic::Ordering;
            gate.0.store(true, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while !gate.1.load(Ordering::SeqCst) {
                if start.elapsed() > Duration::from_secs(10) {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        self.0.sizes.borrow().get(guid).copied().ok_or_else(|| "unknown disk".to_string())
    }

    fn free_space(&self, _: &Path) -> Result<u64, String> {
        let gate = self.0.free_gate.borrow().clone();
        if let Some(gate) = gate {
            use std::sync::atomic::Ordering;
            gate.0.store(true, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while !gate.1.load(Ordering::SeqCst) {
                if start.elapsed() > Duration::from_secs(10) {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(self.0.free.get())
    }

    fn export(&self, distro: &str, target: &Path, cancel: &Cancel) -> Result<CommandOutput, String> {
        self.0.log.borrow_mut().push(format!("export {distro} {}", target.display()));
        let behavior = self.0.behaviors.borrow_mut().get_mut(distro).and_then(|queue| queue.pop());
        let Some(behavior) = behavior else {
            return Err("no behavior prepared".to_string());
        };
        match behavior {
            Behavior::Tar(bytes) => {
                fs::write(target, bytes).unwrap();
                Ok(output(Some(0)))
            }
            Behavior::Exit(code) => {
                fs::write(target, b"tar-partial").unwrap();
                Ok(output(Some(code)))
            }
            Behavior::WaitCancel => {
                fs::write(target, b"tar-partial").unwrap();
                let start = std::time::Instant::now();
                while !cancel.is_cancelled() {
                    if start.elapsed() > Duration::from_secs(10) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                Ok(output(None))
            }
            #[cfg(unix)]
            Behavior::ExitAndLockDir(code) => {
                fs::write(target, b"tar-partial").unwrap();
                let mut perms = fs::metadata(target.parent().unwrap()).unwrap().permissions();
                std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o555);
                fs::set_permissions(target.parent().unwrap(), perms).unwrap();
                Ok(output(Some(code)))
            }
            Behavior::Says(code, text) => {
                fs::write(target, b"tar-partial").unwrap();
                let mut output = output(Some(code));
                output.stdout = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                Ok(output)
            }
            #[cfg(unix)]
            Behavior::ErrorAndLockDir => {
                fs::write(target, b"tar-partial").unwrap();
                let mode = std::os::unix::fs::PermissionsExt::from_mode(0o555);
                fs::set_permissions(target.parent().unwrap(), mode).unwrap();
                Err("wait failed".to_string())
            }
            Behavior::TarAndBlockManifest(bytes) => {
                fs::write(target, bytes).unwrap();
                fs::create_dir(target.with_file_name("manifest")).unwrap();
                Ok(output(Some(0)))
            }
            Behavior::TarAndOccupy(bytes, other) => {
                fs::write(target, bytes).unwrap();
                fs::write(target.with_file_name(other), b"mine").unwrap();
                Ok(output(Some(0)))
            }
            Behavior::TarThenRename(bytes, old, new) => {
                fs::write(target, bytes).unwrap();
                if let Some(entry) = self.0.registry.borrow_mut().iter_mut().find(|(_, name)| *name == old) {
                    entry.1 = new;
                }
                Ok(output(Some(0)))
            }
        }
    }
}

// --- tar builders -------------------------------------------------------------

fn pad512(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    while out.len() % 512 != 0 {
        out.push(0);
    }
    out
}

fn set_checksum(header: &mut [u8; 512]) {
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| byte as u32).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

fn ustar_header(name: &str, size: u64, typeflag: u8) -> [u8; 512] {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = typeflag;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263] = b'0';
    header[264] = b'0';
    set_checksum(&mut header);
    header
}

/// The size field in base 256, which tar uses for sizes beyond the octal range.
fn base256_entry(name: &str, content: &[u8]) -> Vec<u8> {
    let mut header = ustar_header(name, content.len() as u64, b'0');
    let mut field = [0u8; 12];
    field[0] = 0x80;
    field[4..12].copy_from_slice(&(content.len() as u64).to_be_bytes());
    header[124..136].copy_from_slice(&field);
    set_checksum(&mut header);
    let mut out = header.to_vec();
    out.extend(pad512(content));
    out
}

fn file_entry(name: &str, content: &[u8]) -> Vec<u8> {
    let mut out = ustar_header(name, content.len() as u64, b'0').to_vec();
    out.extend(pad512(content));
    out
}

/// A GNU long-name entry: the `L` header carries the real name of the next one.
fn gnu_long_entry(real_name: &str, content: &[u8]) -> Vec<u8> {
    let payload = pad512(format!("{real_name}\0").as_bytes());
    let mut out = ustar_header("././@LongLink", payload.len() as u64, b'L').to_vec();
    out.extend(payload);
    out.extend(file_entry("short", content));
    out
}

/// A pax entry: an `x` header with `<len> path=<real name>` records, then the real one.
fn pax_entry(real_name: &str, content: &[u8]) -> Vec<u8> {
    let body = format!("path={real_name}");
    let mut len = body.len() + 3;
    loop {
        let candidate = format!("{len} {body}\n");
        if candidate.len() == len {
            break;
        }
        len = candidate.len();
    }
    let payload = pad512(format!("{len} {body}\n").as_bytes());
    let mut out = ustar_header("pax-header", payload.len() as u64, b'x').to_vec();
    out.extend(payload);
    out.extend(file_entry("short", content));
    out
}

fn tar_bytes(entries: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        out.extend_from_slice(entry);
    }
    out.extend_from_slice(&[0u8; 1024]); // the end marker
    out
}

// --- B1 -----------------------------------------------------------------------

#[test]
fn plan_covers_every_distro_and_refuses_an_unreadable_or_empty_registry() {
    let (_temp, fake) = Fake::new("b1-scope");
    // An unreadable registry is an error, not an empty backup.
    fake.registry_error(Some("registry unreadable"));
    let error = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "registry-unreadable");
    assert!(fs::metadata(fake.destination()).is_err());
    // No distros is an error too.
    fake.registry_error(None);
    let error = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "no-distros");
    // Every registered distro is in the plan, with the size of its virtual disk.
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(
        plan.distros
            .iter()
            .map(|distro| (distro.guid.as_str(), distro.name.as_str(), distro.size))
            .collect::<Vec<_>>(),
        vec![(GUID_A, ALPHA, 1000), (GUID_B, BETA, 2000)]
    );
}

// --- B2 -----------------------------------------------------------------------

#[test]
fn plan_and_run_refuse_to_run_inside_wsl() {
    let (_temp, fake) = Fake::new("b2-inside");
    fake.two_distros();
    fake.set_os("linux");
    let error = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "inside-wsl");
    // Even on Windows, running inside a distro is refused: exporting stops every distro.
    fake.set_os("windows");
    fake.set_env_distro(Some("Ubuntu-26.04"));
    // The preview refuses as well: nothing of the backup may run from inside a distro.
    let error = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "inside-wsl");
    fake.set_env_distro(None);
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    fake.set_env_distro(Some("Ubuntu-26.04"));
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "inside-wsl");
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(fake.destination()).is_err());
}

// --- B3 -----------------------------------------------------------------------

#[test]
fn preview_reports_everything_and_the_id_ignores_sizes() {
    let (_temp, fake) = Fake::new("b3-preview");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(plan.destination, fake.destination());
    assert_eq!(plan.free_space, 1_000_000);
    // The exact command of each export, to the partial file that is renamed once checked.
    assert_eq!(plan.commands.len(), 2);
    assert_eq!(
        plan.commands[0],
        vec![
            WSL_PROGRAM.to_string(),
            "--export".to_string(),
            ALPHA.to_string(),
            fake.destination().join("Alpha.tar.partial").to_string_lossy().into_owned(),
        ]
    );
    // The user must be told that every distro stops and unsaved work is lost (L20).
    assert!(plan.warning.contains("stopped"), "{}", plan.warning);
    assert!(plan.warning.contains("unsaved"), "{}", plan.warning);
    assert!(plan.warning.contains("does not prove"), "{}", plan.warning);
    // The id covers distros, folder and commands, not sizes.
    let id = plan.id.clone();
    assert!(id.starts_with("backup-"));
    assert_eq!(backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap().id, id);
    fake.0.sizes.borrow_mut().insert(GUID_A.to_string(), 9999);
    assert_eq!(backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap().id, id);
    fake.0.registry.borrow_mut()[1].1 = "Gamma".to_string();
    assert_ne!(backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap().id, id);
    fake.0.registry.borrow_mut()[1].1 = BETA.to_string();
    let other = _temp.0.join("elsewhere");
    assert_ne!(backup::plan(&fake, &other, &Cancel::default()).unwrap().id, id);
    // The preview changes nothing: no command ran and no folder was created.
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(fake.destination()).is_err());
}

#[test]
fn not_enough_space_blocks_the_plan_and_the_run() {
    let (_temp, fake) = Fake::new("b3-space");
    fake.two_distros();
    fake.set_free(100);
    let error = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "not-enough-space");
    assert!(fs::metadata(fake.destination()).is_err());
    // Space that disappears between preview and run blocks the run as well.
    fake.set_free(1_000_000);
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    fake.set_free(100);
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "not-enough-space");
    assert!(fs::metadata(fake.destination()).is_err());
    assert!(fake.exports().is_empty());
}

// --- B4 -----------------------------------------------------------------------

#[test]
fn run_refuses_changed_distros_or_a_wrong_id() {
    let (_temp, fake) = Fake::new("b4-stale");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    // A wrong id is refused.
    let error = backup::run(&fake, &plan, "backup-wrong", &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    // A distro added after the preview changes the set.
    fake.with_distro("33333333-3333-3333-3333-333333333333", "Gamma", 100);
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    // A removed distro does too.
    fake.0.registry.borrow_mut().remove(0); // Alpha is gone
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    fake.0.registry.borrow_mut().insert(0, (GUID_A.to_string(), ALPHA.to_string()));
    // And a renamed one.
    fake.0.registry.borrow_mut()[1].1 = "Beta2".to_string();
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(fake.destination()).is_err());
}

#[test]
fn an_existing_destination_is_refused_and_left_unchanged() {
    let (_temp, fake) = Fake::new("b4-destination");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let destination = fake.destination();
    fs::create_dir_all(&destination).unwrap();
    fs::write(destination.join("keep.txt"), b"keep").unwrap();
    // The plan refuses an existing folder as well: WSL would overwrite the copies.
    let error = backup::plan(&fake, &destination, &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "destination-exists");
    let error = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "destination-exists");
    // The existing files are untouched and nothing was exported.
    assert_eq!(fs::read_to_string(destination.join("keep.txt")).unwrap(), "keep");
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert!(fake.exports().is_empty());
}

#[test]
fn names_windows_cannot_use_or_case_collisions_are_refused() {
    let (_temp, fake) = Fake::new("b4-names");
    let destination = fake.destination();
    let long = "x".repeat(201);
    let bad = [
        "",
        ".",
        "..",
        "con",
        "CON.tar",
        "aux",
        "nul.txt",
        "com1",
        "lpt9",
        "name.",
        "name ",
        "a/b",
        "a\\b",
        "a:b",
        "a*b",
        "a?b",
        "a<b",
        "a>b",
        "a|b",
        "a\"b",
        "a\u{0007}b",
        long.as_str(),
    ];
    for name in bad {
        fake.0.registry.borrow_mut().clear();
        fake.0.sizes.borrow_mut().clear();
        fake.with_distro(GUID_A, name, 100);
        let error = backup::plan(&fake, &destination, &Cancel::default()).unwrap_err();
        assert_eq!(error.code, "bad-name", "{name:?}");
    }
    assert!(fs::metadata(&destination).is_err());
    assert!(fake.exports().is_empty());
    // Names that collide ignoring case cannot both become file names.
    fake.0.registry.borrow_mut().clear();
    fake.0.sizes.borrow_mut().clear();
    fake.with_distro(GUID_A, "Ubuntu", 100);
    fake.with_distro(GUID_B, "UBUNTU", 100);
    let error = backup::plan(&fake, &destination, &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "name-collision");
    // Ordinary names with dots and spaces inside are fine.
    fake.0.registry.borrow_mut().clear();
    fake.0.sizes.borrow_mut().clear();
    fake.with_distro(GUID_A, "ubuntu-26.04 lts", 100);
    assert!(backup::plan(&fake, &destination, &Cancel::default()).is_ok());
}

// --- B5 -----------------------------------------------------------------------

#[test]
fn run_exports_checks_renames_and_writes_the_manifest_last() {
    let (_temp, fake) = Fake::new("b5-success");
    fake.two_distros();
    let tar_a = tar_bytes(&[&file_entry("etc/os-release", b"PRETTY_NAME=test\n")]);
    let tar_b = tar_bytes(&[&file_entry("etc/passwd", b"root\n")]);
    fake.behavior(ALPHA, Behavior::Tar(tar_a.clone()));
    fake.behavior(BETA, Behavior::Tar(tar_b.clone()));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let mut events = Vec::new();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |event| events.push(event.clone())).unwrap();
    assert_eq!(outcome.state, BackupState::Done);
    assert_eq!(outcome.copied, vec![ALPHA.to_string(), BETA.to_string()]);
    assert!(outcome.missing.is_empty());
    assert_eq!(outcome.problem, None);
    assert_eq!(
        events,
        vec![
            BackupEvent::Started(ALPHA.to_string()),
            BackupEvent::Checking(ALPHA.to_string()),
            BackupEvent::Checked(ALPHA.to_string()),
            BackupEvent::Started(BETA.to_string()),
            BackupEvent::Checking(BETA.to_string()),
            BackupEvent::Checked(BETA.to_string()),
        ]
    );
    // Exactly one export per distro, to the partial path the plan showed.
    assert_eq!(
        fake.exports(),
        vec![
            format!("export {ALPHA} {}", fake.destination().join("Alpha.tar.partial").display()),
            format!("export {BETA} {}", fake.destination().join("Beta.tar.partial").display()),
        ]
    );
    // The folder holds the two checked copies and the manifest, no partials.
    let mut files: Vec<String> = fs::read_dir(fake.destination())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, vec!["Alpha.tar", "Beta.tar", "manifest"]);
    assert_eq!(fs::read(fake.destination().join("Alpha.tar")).unwrap(), tar_a);
    // The manifest, written last, records guid, name, file, size, SHA-256 and time.
    let records = Journal::read(&outcome.manifest.unwrap()).unwrap();
    let entries: Vec<_> = records.iter().filter(|record| record[0] == "entry").collect();
    assert_eq!(entries.len(), 2);
    for (index, (tar, guid, name)) in [(tar_a.as_slice(), GUID_A, ALPHA), (tar_b.as_slice(), GUID_B, BETA)]
        .into_iter()
        .enumerate()
    {
        let entry = entries[index];
        assert_eq!((entry[1].as_str(), entry[2].as_str(), entry[3].as_str()), (guid, name, format!("{name}.tar").as_str()));
        assert_eq!(entry[4], tar.len().to_string(), "recorded size");
        assert_eq!(entry[5], sha256_hex(tar), "recorded SHA-256");
        assert!(entry[6].parse::<u128>().unwrap() > 0, "recorded time");
    }
    assert_eq!(records.last().unwrap()[0], "end");
    assert!(backup::verified(&fake.destination(), GUID_A));
}

#[test]
fn an_empty_truncated_or_corrupted_tar_fails_without_a_partial() {
    let (_temp, fake) = Fake::new("b5-bad-tars");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fs::create_dir_all(_temp.0.join("dests")).unwrap();
    let good = tar_bytes(&[&file_entry("etc/x", b"y")]);
    let mut corrupted = good.clone();
    corrupted[10] ^= 0xFF;
    let without_etc = tar_bytes(&[&file_entry("home/x", b"y")]);
    let cases = [
        ("tar-empty", Vec::new()),
        ("tar-truncated", good[..300].to_vec()),
        ("tar-truncated", good[..good.len() - 600].to_vec()),
        ("tar-corrupt", corrupted),
        ("tar-missing-etc", without_etc),
    ];
    for (index, (code, bytes)) in cases.into_iter().enumerate() {
        let destination = _temp.0.join("dests").join(index.to_string());
        fake.behavior(ALPHA, Behavior::Tar(bytes.clone()));
        let plan = backup::plan(&fake, &destination, &Cancel::default()).unwrap();
        let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(outcome.state, BackupState::Failed, "{code}");
        let problem = outcome.problem.unwrap();
        assert_eq!(problem.code, code, "{code}");
        assert_eq!(problem.distro, ALPHA, "{code}");
        assert!(outcome.manifest.is_none(), "{code}");
        assert_eq!(outcome.missing, vec![ALPHA.to_string()], "{code}");
        assert_eq!(outcome.copied, Vec::<String>::new(), "{code}");
        assert!(!destination.exists(), "{code}: the empty folder is removed");
    }
}

#[test]
fn the_tar_check_reads_base256_pax_and_gnu_long_names() {
    let (_temp, fake) = Fake::new("b5-tar-formats");
    fake.with_distro(GUID_A, ALPHA, 1000);
    let content = b"hello\n".as_slice();
    let long = format!("etc/{}", "g".repeat(120));
    let tar = tar_bytes(&[
        &pax_entry(&format!("etc/{}", "p".repeat(120)), content),
        &gnu_long_entry(&long, content),
        &base256_entry("etc/big", content),
        &file_entry("etc/plain", content),
    ]);
    fake.behavior(ALPHA, Behavior::Tar(tar.clone()));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Done, "{:?}", outcome.problem);
    assert_eq!(fs::read(fake.destination().join("Alpha.tar")).unwrap(), tar);
    assert!(backup::verified(&fake.destination(), GUID_A));
}

// --- B6 -----------------------------------------------------------------------

#[test]
fn a_failure_keeps_finished_copies_and_reports_the_missing() {
    let (_temp, fake) = Fake::new("b6-second-fails");
    fake.two_distros();
    let tar_a = tar_bytes(&[&file_entry("etc/a", b"a\n")]);
    fake.behavior(ALPHA, Behavior::Tar(tar_a.clone()));
    fake.behavior(BETA, Behavior::Exit(1));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    let problem = outcome.problem.unwrap();
    assert_eq!((problem.distro.as_str(), problem.code.as_str()), (BETA, "export-failed"));
    assert_eq!(outcome.copied, vec![ALPHA.to_string()]);
    assert_eq!(outcome.missing, vec![BETA.to_string()]);
    assert!(outcome.manifest.is_none());
    // The finished copy is intact; the partial of the failed export is gone; no manifest.
    assert_eq!(fs::read(fake.destination().join("Alpha.tar")).unwrap(), tar_a);
    let files: Vec<String> = fs::read_dir(fake.destination())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files, vec!["Alpha.tar"]);
    // Without a manifest the backup is not complete.
    assert!(!backup::verified(&fake.destination(), GUID_A));
}

#[test]
fn cancelling_before_the_run_touches_nothing() {
    let (_temp, fake) = Fake::new("b6-cancel-before");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    let outcome = backup::run(&fake, &plan, &plan.id, &cancel, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Cancelled);
    assert!(outcome.copied.is_empty());
    assert_eq!(outcome.missing, vec![ALPHA.to_string(), BETA.to_string()]);
    assert!(outcome.manifest.is_none());
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(fake.destination()).is_err());
}

#[test]
fn cancelling_during_an_export_keeps_finished_copies_and_removes_the_partial() {
    let (_temp, fake) = Fake::new("b6-cancel-during");
    fake.two_distros();
    let tar_a = tar_bytes(&[&file_entry("etc/a", b"a\n")]);
    fake.behavior(ALPHA, Behavior::Tar(tar_a.clone()));
    fake.behavior(BETA, Behavior::WaitCancel);
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        waiter.cancel();
    });
    let outcome = backup::run(&fake, &plan, &plan.id, &cancel, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Cancelled);
    assert_eq!(outcome.copied, vec![ALPHA.to_string()]);
    assert_eq!(outcome.missing, vec![BETA.to_string()]);
    assert!(outcome.manifest.is_none());
    // The finished copy stays; the partial of the killed export is removed.
    assert_eq!(fs::read(fake.destination().join("Alpha.tar")).unwrap(), tar_a);
    assert_eq!(fs::read_dir(fake.destination()).unwrap().count(), 1);
}

// --- B7 -----------------------------------------------------------------------

#[test]
fn verified_requires_the_manifest_and_an_unchanged_copy() {
    let (_temp, fake) = Fake::new("b7-verified");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.with_distro(GUID_B, BETA, 1000);
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a\n")])));
    fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b\n")])));
    let destination = fake.destination();
    let plan = backup::plan(&fake, &destination, &Cancel::default()).unwrap();
    backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert!(backup::verified(&destination, GUID_A));
    assert!(backup::verified(&destination, GUID_B));
    assert!(!backup::verified(&destination, "99999999-9999-9999-9999-999999999999"));
    // An altered copy no longer matches its recorded SHA-256.
    let path = destination.join("Alpha.tar");
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&path, &bytes).unwrap();
    assert!(!backup::verified(&destination, GUID_A));
    assert!(backup::verified(&destination, GUID_B), "the other copy is still intact");
    // A copy whose size no longer matches.
    fs::write(&path, b"short").unwrap();
    assert!(!backup::verified(&destination, GUID_A));
    // A missing copy.
    fs::remove_file(destination.join("Beta.tar")).unwrap();
    assert!(!backup::verified(&destination, GUID_B));
}

#[test]
fn a_damaged_manifest_is_never_verified() {
    let (_temp, fake) = Fake::new("b7-manifest");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a\n")])));
    let destination = fake.destination();
    let plan = backup::plan(&fake, &destination, &Cancel::default()).unwrap();
    backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    let manifest = destination.join("manifest");
    let original = fs::read(&manifest).unwrap();
    assert!(backup::verified(&destination, GUID_A));
    // Damage one byte of a record.
    let mut damaged = original.clone();
    let last = damaged.len() - 2;
    damaged[last] ^= 0x01;
    fs::write(&manifest, &damaged).unwrap();
    assert!(!backup::verified(&destination, GUID_A));
    // A truncated manifest is damaged too.
    fs::write(&manifest, &original[..original.len() - 5]).unwrap();
    assert!(!backup::verified(&destination, GUID_A));
    // The copies themselves were never touched by the verification.
    fs::write(&manifest, &original).unwrap();
    assert!(backup::verified(&destination, GUID_A));
}

// --- B8 -----------------------------------------------------------------------

#[test]
fn a_distro_that_changes_owner_midway_stops_before_its_export() {
    let (_temp, fake) = Fake::new("b8-owner");
    fake.two_distros();
    let tar_a = tar_bytes(&[&file_entry("etc/a", b"a\n")]);
    // After the first export the name Beta belongs to another distro.
    fake.behavior(ALPHA, Behavior::TarThenRename(tar_a.clone(), BETA.to_string(), "BetaRenamed".to_string()));
    fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b\n")])));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    let problem = outcome.problem.unwrap();
    assert_eq!((problem.distro.as_str(), problem.code.as_str()), (BETA, "distro-changed"));
    assert_eq!(fake.exports().len(), 1, "Beta was never exported");
    assert_eq!(outcome.copied, vec![ALPHA.to_string()]);
    assert_eq!(outcome.missing, vec![BETA.to_string()]);
    assert!(outcome.manifest.is_none());
    assert_eq!(fs::read(fake.destination().join("Alpha.tar")).unwrap(), tar_a);
    assert_eq!(fs::read_dir(fake.destination()).unwrap().count(), 1);
}

// --- review fixes ---------------------------------------------------------------

#[test]
fn run_recomputes_the_id_from_the_plan_contents() {
    let (_temp, fake) = Fake::new("fix-id");
    fake.two_distros();
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a\n")]))); 
    fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b\n")]))); 
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    // A destination swapped after the preview, keeping the old id.
    let mut moved = plan.clone();
    moved.destination = _temp.0.join("elsewhere");
    let error = backup::run(&fake, &moved, &moved.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert!(fs::metadata(_temp.0.join("elsewhere")).is_err());
    assert!(fs::metadata(fake.destination()).is_err());
    // A distro list swapped after the preview, keeping the old id.
    let mut changed = plan.clone();
    changed.distros[0].name = "Renamed".to_string();
    let error = backup::run(&fake, &changed, &changed.id, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert!(fake.exports().is_empty());
}

#[test]
fn cancelling_during_a_check_stops_before_the_next_export() {
    let (_temp, fake) = Fake::new("fix-cancel-check");
    fake.two_distros();
    // A big copy so checking takes long enough to cancel in the middle.
    let big = tar_bytes(&[&file_entry("etc/a", &vec![0x41u8; 32 * 1024 * 1024])]);
    fake.behavior(ALPHA, Behavior::Tar(big));
    fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b\n")]))); 
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    let partial = fake.destination().join("Alpha.tar.partial");
    thread::spawn(move || {
        let start = std::time::Instant::now();
        while !partial.exists() {
            if start.elapsed() > Duration::from_secs(10) {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(2));
        waiter.cancel();
    });
    let mut events = Vec::new();
    let outcome = backup::run(&fake, &plan, &plan.id, &cancel, &mut |event| events.push(event.clone())).unwrap();
    assert_eq!(outcome.state, BackupState::Cancelled);
    assert!(outcome.manifest.is_none());
    assert_eq!(fake.exports().len(), 1, "Beta was never exported");
    assert!(!events.iter().any(|event| *event == BackupEvent::Started(BETA.to_string())));
    assert!(!fake.destination().join("Beta.tar.partial").exists());
    assert!(!fake.destination().join("manifest").exists());
    assert!(outcome.copied.len() <= 1, "at most the first copy is finished");
}

#[test]
fn destinations_inside_wsl_or_relative_are_refused() {
    let (_temp, fake) = Fake::new("fix-inside-dest");
    fake.two_distros();
    for destination in [
        r"\\wsl.localhost\Ubuntu-26.04\backup",
        r"\\WSL$\Ubuntu-26.04\backup",
        r"\\Wsl.LocalHost\Ubuntu-26.04\backup",
        "//wsl.localhost/x/backup",
        "//?/UNC/wsl.localhost/y",
        r"\\?\UNC\wsl$\z",
    ] {
        let error = backup::plan(&fake, Path::new(destination), &Cancel::default()).unwrap_err();
        assert_eq!(error.code, "destination-inside-wsl", "{destination}");
    }
    let error = backup::plan(&fake, Path::new("relative-backup"), &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "invalid-path");
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(fake.destination()).is_err());
}

/// One pax record: `<len> key=value\n`, the length covering itself.
fn pax_record(key: &str, value: &str) -> String {
    let body = format!("{key}={value}");
    let mut len = body.len() + 3;
    loop {
        let candidate = format!("{len} {body}\n");
        if candidate.len() == len {
            break;
        }
        len = candidate.len();
    }
    format!("{len} {body}\n")
}

#[test]
fn pax_size_overrides_a_broken_header_size() {
    let (_temp, fake) = Fake::new("fix-pax-lazy");
    fake.with_distro(GUID_A, ALPHA, 1000);
    let content = b"hello\n".as_slice();
    // The real header's own size field is unusable, but pax gives the size.
    let mut header = ustar_header("short", content.len() as u64, b'0');
    header[124..136].copy_from_slice(b"xxxxxxxxxxxx");
    set_checksum(&mut header);
    let payload = pad512(format!("{}{}", pax_record("path", "etc/data"), pax_record("size", &content.len().to_string())).as_bytes());
    let mut tar = ustar_header("pax-header", payload.len() as u64, b'x').to_vec();
    tar.extend(payload);
    tar.extend(header);
    tar.extend(pad512(content));
    tar.extend_from_slice(&[0u8; 1024]);
    fake.behavior(ALPHA, Behavior::Tar(tar.clone()));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Done, "{:?}", outcome.problem);
    assert!(backup::verified(&fake.destination(), GUID_A));
}

#[test]
fn an_unparseable_pax_size_is_corrupt() {
    let (_temp, fake) = Fake::new("fix-pax-bad-size");
    fake.with_distro(GUID_A, ALPHA, 1000);
    let content = b"hello\n".as_slice();
    let payload = pad512(format!("{}{}", pax_record("path", "etc/data"), pax_record("size", "abc")).as_bytes());
    let mut tar = ustar_header("pax-header", payload.len() as u64, b'x').to_vec();
    tar.extend(payload);
    tar.extend(ustar_header("short", content.len() as u64, b'0'));
    tar.extend(pad512(content));
    tar.extend_from_slice(&[0u8; 1024]);
    fake.behavior(ALPHA, Behavior::Tar(tar));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert_eq!(outcome.problem.unwrap().code, "tar-corrupt");
}

#[cfg(unix)]
#[test]
fn a_partial_that_cannot_be_removed_is_reported() {
    let (_temp, fake) = Fake::new("fix-cleanup");
    fake.two_distros();
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a\n")]))); 
    fake.behavior(BETA, Behavior::ExitAndLockDir(1));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert_eq!(outcome.cleanup_failed, vec![BETA.to_string()]);
    assert!(fake.destination().join("Beta.tar.partial").exists(), "the partial stayed");
    // Restore the folder so the temp can be removed.
    let mut perms = fs::metadata(&fake.destination()).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o700);
    fs::set_permissions(fake.destination(), perms).unwrap();
}

#[test]
fn a_failed_export_says_what_wsl_said() {
    let (_temp, fake) = Fake::new("export-says");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.behavior(ALPHA, Behavior::Says(1, "There is not enough space on the disk.\r\n"));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    let problem = outcome.problem.unwrap();
    assert_eq!((problem.distro.as_str(), problem.code.as_str()), (ALPHA, "export-failed"));
    assert_eq!(problem.detail, "exit code 1: There is not enough space on the disk.");
    assert!(!fake.destination().exists(), "the empty folder is removed");
}

#[cfg(unix)]
#[test]
fn an_export_error_also_reports_a_partial_it_cannot_remove() {
    let (_temp, fake) = Fake::new("error-cleanup");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.behavior(ALPHA, Behavior::ErrorAndLockDir);
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    fs::set_permissions(fake.destination(), mode).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert_eq!(outcome.problem.unwrap().code, "export-failed");
    assert_eq!(outcome.cleanup_failed, vec![ALPHA.to_string()]);
}

#[test]
fn a_manifest_that_cannot_be_written_still_reports_the_copies() {
    let (_temp, fake) = Fake::new("manifest-blocked");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.behavior(ALPHA, Behavior::TarAndBlockManifest(tar_bytes(&[&file_entry("etc/a", b"a\n")])));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert_eq!(outcome.copied, vec![ALPHA.to_string()]);
    assert!(outcome.missing.is_empty() && outcome.manifest.is_none());
    let problem = outcome.problem.unwrap();
    assert_eq!((problem.distro.as_str(), problem.code.as_str()), ("", "manifest-unwritable"));
    assert!(fake.destination().join("Alpha.tar").exists());
    assert!(!backup::verified(&fake.destination(), GUID_A));
}

#[test]
fn a_pax_size_is_not_used_for_a_metadata_header_in_between() {
    let (_temp, fake) = Fake::new("pax-between");
    fake.with_distro(GUID_A, ALPHA, 1000);
    let content = [7u8; 1500];
    let records = pad512(pax_record("size", "1500").as_bytes());
    let mut tar = ustar_header("pax-header", records.len() as u64, b'x').to_vec();
    tar.extend(records);
    tar.extend(gnu_long_entry("etc/long", &content));
    tar.extend_from_slice(&[0u8; 1024]);
    fake.behavior(ALPHA, Behavior::Tar(tar));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
    assert_eq!(outcome.state, BackupState::Done, "{:?}", outcome.problem);
}

/// A bad copy fails with this code and leaves no partial, manifest or finished file.
fn expect_bad_tar(name: &str, tar: Vec<u8>, code: &str) {
    let (_temp, fake) = Fake::new(name);
    fake.with_distro(GUID_A, ALPHA, 1000).behavior(ALPHA, Behavior::Tar(tar));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert_eq!(outcome.problem.unwrap().code, code);
    assert!(!fake.destination().exists(), "the empty folder is removed");
}

#[test]
fn a_tar_without_its_whole_end_marker_or_with_data_after_it_fails() {
    let entry = file_entry("etc/a", b"a");
    expect_bad_tar("no-end", entry.clone(), "tar-truncated");
    let mut half = entry.clone();
    half.extend([0u8; 512]);
    expect_bad_tar("half-end", half, "tar-truncated");
    let mut trailing = tar_bytes(&[&entry]);
    trailing.extend([1u8; 512]);
    expect_bad_tar("trailing", trailing, "tar-corrupt");
}

#[test]
fn a_huge_pax_length_fails_without_a_panic() {
    let records = b"8 a=bcd\n18446744073709551615 x=y\n";
    let mut entry = ustar_header("p", records.len() as u64, b'x').to_vec();
    entry.extend(pad512(records));
    expect_bad_tar("pax-huge", tar_bytes(&[&entry]), "tar-corrupt");
}

#[test]
fn a_file_that_appears_where_a_copy_goes_is_never_overwritten() {
    for other in ["Beta.tar", "Beta.tar.partial"] {
        let (_temp, fake) = Fake::new(&format!("occupied-{other}"));
        fake.two_distros();
        fake.behavior(ALPHA, Behavior::TarAndOccupy(tar_bytes(&[&file_entry("etc/a", b"a")]), other));
        fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b")])));
        let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
        let outcome = run_plan(&fake, &plan, &Cancel::default()).unwrap();
        assert_eq!(outcome.state, BackupState::Failed);
        assert_eq!(outcome.problem.unwrap().code, "target-exists");
        assert_eq!(fake.exports().len(), 1, "Beta was not exported");
        assert_eq!(fs::read(fake.destination().join(other)).unwrap(), b"mine");
    }
}

/// A link or a mapped drive hides a distro behind an ordinary path: the real folder decides.
#[cfg(unix)]
#[test]
fn a_destination_that_leads_inside_a_distro_is_refused() {
    let (_temp, fake) = Fake::new("linked");
    fake.two_distros();
    let share = fake.0.base.join("wsl.localhost/Ubuntu");
    fs::create_dir_all(&share).unwrap();
    let link = fake.0.base.join("drive");
    std::os::unix::fs::symlink(&share, &link).unwrap();
    for destination in [link.join("backup"), link.join("missing/backup")] {
        let error = backup::plan(&fake, &destination, &Cancel::default()).unwrap_err();
        assert_eq!(error.code, "destination-inside-wsl");
    }
    // The link may also appear after the preview.
    let folder = fake.0.base.join("later");
    fs::create_dir(&folder).unwrap();
    let plan = backup::plan(&fake, &folder.join("backup"), &Cancel::default()).unwrap();
    fs::remove_dir(&folder).unwrap();
    std::os::unix::fs::symlink(&share, &folder).unwrap();
    assert_eq!(run_plan(&fake, &plan, &Cancel::default()).unwrap_err().code, "destination-inside-wsl");
    assert_eq!(fs::read_dir(&share).unwrap().count(), 0);
    assert!(fake.exports().is_empty());
}

#[test]
fn a_disk_that_grew_since_the_preview_is_measured_again() {
    let (_temp, fake) = Fake::new("grown");
    fake.two_distros();
    let mut plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    // Sizes are outside the id: absurd ones in the plan must neither count nor overflow.
    plan.distros.iter_mut().for_each(|distro| distro.size = u64::MAX);
    for size in [2_000_000, u64::MAX] {
        fake.0.sizes.borrow_mut().insert(GUID_B.to_string(), size);
        assert_eq!(run_plan(&fake, &plan, &Cancel::default()).unwrap_err().code, "not-enough-space");
    }
    fake.0.sizes.borrow_mut().remove(GUID_B);
    assert_eq!(run_plan(&fake, &plan, &Cancel::default()).unwrap_err().code, "disk-size-unknown");
    assert!(fs::metadata(fake.destination()).is_err());
    assert!(fake.exports().is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_copy_is_not_a_verified_copy() {
    let (_temp, fake) = Fake::new("copy-link");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a")])));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    run_plan(&fake, &plan, &Cancel::default()).unwrap();
    assert!(backup::verified(&fake.destination(), GUID_A));
    let copy = fake.destination().join("Alpha.tar");
    let elsewhere = fake.0.base.join("elsewhere.tar");
    fs::rename(&copy, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &copy).unwrap();
    assert!(!backup::verified(&fake.destination(), GUID_A));
}

#[test]
fn real_gnu_tar_archives_pass_the_checks() {
    let Ok(probe) = std::process::Command::new("tar").arg("--version").output() else {
        eprintln!("tar is not available; skipping the real-tar test");
        return;
    };
    if !probe.status.success() {
        eprintln!("tar did not run; skipping the real-tar test");
        return;
    }
    let (_temp, fake) = Fake::new("fix-real-tar");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.with_distro(GUID_B, BETA, 1000);
    for (name, format) in [(ALPHA, "pax"), (BETA, "gnu")] {
        let dir = _temp.0.join(name);
        fs::create_dir_all(dir.join("etc")).unwrap();
        fs::write(dir.join("etc/real"), b"content\n").unwrap();
        fs::hard_link(dir.join("etc/real"), dir.join("etc/hard")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("real", dir.join("etc/sym")).unwrap();
        let long = "l".repeat(140);
        fs::write(dir.join("etc").join(&long), b"long\n").unwrap();
        // A sparse file: 1 byte at 15 MiB, apparent size 16 MiB.
        use std::io::{Seek, Write};
        let mut sparse = fs::OpenOptions::new().write(true).create(true).truncate(true).open(dir.join("etc/sparse")).unwrap();
        sparse.seek(std::io::SeekFrom::Start(15 * 1024 * 1024)).unwrap();
        sparse.write_all(b"tail").unwrap();
        sparse.set_len(16 * 1024 * 1024).unwrap();
        let tar_path = _temp.0.join(format!("{name}.tar"));
        let status = std::process::Command::new("tar")
            .args(["--format", format, "--sparse", "-cf"])
            .arg(&tar_path)
            .args(["-C"])
            .arg(&dir)
            .arg("etc")
            .status()
            .unwrap();
        assert!(status.success(), "tar --format={format} failed");
        let bytes = fs::read(&tar_path).unwrap();
        fake.behavior(name, Behavior::Tar(bytes));
    }
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Done, "{:?}", outcome.problem);
    assert!(backup::verified(&fake.destination(), GUID_A), "pax");
    assert!(backup::verified(&fake.destination(), GUID_B), "gnu");
}

// --- V1 (window follow-ups) ---------------------------------------------------

/// A destination whose parent folder does not exist is refused before anything is planned.
#[test]
fn plan_refuses_a_destination_whose_parent_is_missing() {
    let (temp, fake) = Fake::new("v1-parent");
    fake.two_distros();
    let destination = temp.0.join("no-such-folder").join("backup");
    let error = backup::plan(&fake, &destination, &Cancel::default()).unwrap_err();
    assert_eq!(error.code, "parent-missing");
    assert!(fake.exports().is_empty());
    assert!(fs::metadata(&destination).is_err());
}

/// A cancellation is honoured while the disks are measured: nothing is created afterwards.
#[test]
fn a_cancel_while_measuring_creates_no_folder() {
    let (_temp, fake) = Fake::new("v1-cancel-measure");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    use std::sync::atomic::{AtomicBool, Ordering};
    let gate = std::sync::Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    fake.gate_measures(gate.clone());
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    let watcher = gate.clone();
    thread::spawn(move || {
        let start = std::time::Instant::now();
        while !watcher.0.load(Ordering::SeqCst) {
            if start.elapsed() > Duration::from_secs(10) {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        waiter.cancel();
        watcher.1.store(true, Ordering::SeqCst);
    });
    let outcome = backup::run(&fake, &plan, &plan.id, &cancel, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Cancelled);
    assert!(fake.exports().is_empty());
    assert!(!fake.destination().exists(), "nothing is created after a cancel");
}

/// A folder a run wrote nothing into is not left behind: after a failure with no finished copy
/// and after a cancellation observed once the folder already existed.
#[test]
fn an_empty_folder_left_by_a_run_is_removed() {
    // A failure before any copy is finished: the folder must not remain empty.
    let (_temp, fake) = Fake::new("v1-empty-failed");
    fake.two_distros();
    fake.behavior(ALPHA, Behavior::Exit(3));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed);
    assert!(outcome.copied.is_empty());
    assert!(!fake.destination().exists(), "the empty folder is removed");

    // A cancellation observed after the folder was created, before anything was written:
    // the cancellation arrives while the run asks for the free space, which happens just
    // before the folder is created.
    let (_temp, fake) = Fake::new("v1-empty-cancelled");
    fake.two_distros();
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    use std::sync::atomic::{AtomicBool, Ordering};
    let gate = std::sync::Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    fake.gate_free_space(gate.clone());
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    let watcher = gate.clone();
    thread::spawn(move || {
        let start = std::time::Instant::now();
        while !watcher.0.load(Ordering::SeqCst) {
            if start.elapsed() > Duration::from_secs(10) {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        waiter.cancel();
        watcher.1.store(true, Ordering::SeqCst);
    });
    let outcome = backup::run(&fake, &plan, &plan.id, &cancel, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Cancelled);
    assert!(fake.exports().is_empty());
    assert!(!fake.destination().exists(), "nothing useless is left behind");
}

/// The ustar prefix is only read for the POSIX magic (`ustar\0`), not for the old GNU one
/// (`ustar  `), whose extra field has a different meaning.
#[test]
fn an_old_gnu_magic_does_not_read_the_prefix() {
    let (_temp, fake) = Fake::new("v1-gnu-prefix");
    fake.with_distro(GUID_A, ALPHA, 1000);
    // Old GNU magic with something in the prefix field: the name is only the name field.
    let mut gnu_old = ustar_header("x", 4, b'0');
    // The old GNU magic: `ustar` plus two spaces over the magic and version fields.
    gnu_old[257..264].copy_from_slice(b"ustar  ");
    gnu_old[345..348].copy_from_slice(b"etc");
    set_checksum(&mut gnu_old);
    let mut bytes = gnu_old.to_vec();
    bytes.extend(pad512(b"data"));
    bytes.extend_from_slice(&[0u8; 1024]);
    fake.behavior(ALPHA, Behavior::Tar(bytes));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Failed, "no etc/ entry was really present");
    assert_eq!(outcome.problem.map(|problem| problem.code), Some("tar-missing-etc".to_string()));
    assert!(outcome.manifest.is_none());

    // The POSIX magic still joins the prefix.
    let (_temp, fake) = Fake::new("v1-posix-prefix");
    fake.with_distro(GUID_A, ALPHA, 1000);
    let mut posix = ustar_header("x", 4, b'0');
    posix[345..348].copy_from_slice(b"etc");
    set_checksum(&mut posix);
    let mut bytes = posix.to_vec();
    bytes.extend(pad512(b"data"));
    bytes.extend_from_slice(&[0u8; 1024]);
    fake.behavior(ALPHA, Behavior::Tar(bytes));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let outcome = backup::run(&fake, &plan, &plan.id, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, BackupState::Done, "etc/x is a real etc/ entry");
}

// A helper that keeps the outcome type in the signature for readability.
#[allow(dead_code)]
fn run_plan(fake: &Fake, plan: &backup::BackupPlan, cancel: &Cancel) -> Result<backup::BackupOutcome, StoreError> {
    backup::run(fake, plan, &plan.id, cancel, &mut |_| {})
}

// --- A1-A5: the search for ACLs before the copy --------------------------------

#[test]
fn the_plan_reports_the_acls_of_each_running_distro() {
    let (_temp, fake) = Fake::new("a2-statuses");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    // 105 ACLs in all, 103 of them under the system logs: 2 are elsewhere.
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 105 103"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::Elsewhere(2));
    assert_eq!(plan.distros[1].acls, backup::Acl::None);
    assert_eq!(plan.distros[0].size, 1000, "the plan still carries everything else");
    // ACLs only under the system logs are reported on their own.
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 5 5"));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::InLogs(5));
}

#[test]
fn a_distro_that_is_not_running_is_never_started_for_the_search() {
    let (_temp, fake) = Fake::new("a2-stopped");
    fake.two_distros();
    fake.running(&[ALPHA]);
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 0 0"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::None);
    assert_eq!(plan.distros[1].acls, backup::Acl::NotChecked);
    // Only the running distro was searched.
    let calls = fake.read_only_calls();
    let searched: Vec<&Vec<String>> = calls
        .iter()
        .filter(|args| args.first().map(String::as_str) == Some("-d"))
        .collect();
    assert_eq!(searched.len(), 1, "{searched:?}");
    assert_eq!(searched[0][1], ALPHA);
}

#[test]
fn a_distro_that_stops_during_the_search_is_not_started_again() {
    let (_temp, fake) = Fake::new("a2-stops");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    fake.script(ALPHA, ScriptAnswer::AllStop("WWM-ACL 0 0"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::None);
    assert_eq!(plan.distros[1].acls, backup::Acl::NotChecked);
    assert!(!fake.read_only_calls().iter().any(|args| args.len() > 1 && args[1] == BETA), "it would have been started");
}

#[test]
fn the_acl_search_is_one_constant_script_with_the_name_as_an_argument() {
    let (_temp, fake) = Fake::new("a2-command");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    let calls = fake.read_only_calls();
    // The running distros are asked by name only: their state word can be translated.
    assert!(calls.iter().any(|args| args[..] == ["--list", "--running", "--quiet"]));
    // Every search is the same constant script: the name is an argument of wsl.exe, never
    // part of the script.
    for name in [ALPHA, BETA] {
        let expected: Vec<String> = ["-d", name, "-u", "root", "--exec", "/bin/sh", "-c", backup::ACL_SCRIPT, "sh", "/"]
            .iter()
            .map(|part| part.to_string())
            .collect();
        assert!(calls.contains(&expected), "{name} was not searched with the constant script");
    }
    assert!(!backup::ACL_SCRIPT.contains(ALPHA) && !backup::ACL_SCRIPT.contains(BETA), "a name inside the script");
}

#[test]
fn an_acl_search_that_cannot_answer_is_never_shown_as_none() {
    let (_temp, fake) = Fake::new("a3-unknown");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    for _ in 0..6 {
        fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    }
    for answer in [
        ScriptAnswer::Says(""),
        ScriptAnswer::Says("WWM-ACL 5"),
        ScriptAnswer::Says("WWM-ACL 5 7"),
        ScriptAnswer::Says("WWM-ACL many 0"),
        ScriptAnswer::Says("WWM-ACL 1 0 and junk"),
        ScriptAnswer::Fails("the command could not run"),
    ] {
        fake.script(ALPHA, answer);
        let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
        assert_eq!(plan.distros[0].acls, backup::Acl::NotChecked, "a search that cannot answer is not checked");
        assert_eq!(plan.distros[1].acls, backup::Acl::None, "a good answer still counts");
    }
    // A search that runs out of its own time is not checked, never "none".
    fake.script(ALPHA, ScriptAnswer::Slow(500, "WWM-ACL 0 0"));
    let limits = backup::AclLimits { per_distro: Duration::from_millis(50), total: Duration::from_secs(120) };
    let plan = backup::plan_with_limits(&fake, &fake.destination(), limits, &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::NotChecked);
}

#[test]
fn the_acl_search_is_not_part_of_the_id_and_a_run_never_searches_again() {
    let (_temp, fake) = Fake::new("a4-id");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 9 0"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let warned = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(warned.distros[0].acls, backup::Acl::Elsewhere(9));
    // The same distros with a different search result: the same id.
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let quiet = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert_eq!(quiet.distros[0].acls, backup::Acl::None);
    assert_eq!(quiet.id, warned.id, "the ACL result is not part of the backupId");
    // A run recomputes the plan from what is already in it: it never searches again.
    fake.behavior(ALPHA, Behavior::Tar(tar_bytes(&[&file_entry("etc/a", b"a")])));
    fake.behavior(BETA, Behavior::Tar(tar_bytes(&[&file_entry("etc/b", b"b")])));
    let before = fake.read_only_calls().len();
    let outcome = run_plan(&fake, &quiet, &Cancel::default()).unwrap();
    assert_eq!(outcome.state, BackupState::Done);
    assert_eq!(fake.read_only_calls().len(), before, "the run searched again");
}

#[test]
fn the_acl_search_stops_at_its_time_limits() {
    // Seven running distros, each answer arriving after 100 ms; the whole search may take
    // 350 ms: the first one fits with room to spare and the last one never does.
    let (_temp, fake) = Fake::new("a2-total-limit");
    let guids = [
        "33333333-3333-3333-3333-000000000001",
        "33333333-3333-3333-3333-000000000002",
        "33333333-3333-3333-3333-000000000003",
        "33333333-3333-3333-3333-000000000004",
        "33333333-3333-3333-3333-000000000005",
        "33333333-3333-3333-3333-000000000006",
        "33333333-3333-3333-3333-000000000007",
    ];
    for (index, guid) in guids.iter().enumerate() {
        let name = format!("Distro-{}", index + 1);
        fake.with_distro(guid, &name, 1000);
        fake.running(&[&name]);
        fake.script(&name, ScriptAnswer::Slow(100, "WWM-ACL 0 0"));
    }
    fake.running(&["Distro-1", "Distro-2", "Distro-3", "Distro-4", "Distro-5", "Distro-6", "Distro-7"]);
    let limits = backup::AclLimits { per_distro: Duration::from_secs(1), total: Duration::from_millis(350) };
    let plan = backup::plan_with_limits(&fake, &fake.destination(), limits, &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::None);
    assert_eq!(plan.distros[6].acls, backup::Acl::NotChecked);
    assert!(
        !fake.read_only_calls().iter().any(|args| args.len() > 1 && args[1] == "Distro-7"),
        "a distro beyond the whole budget is not even asked"
    );

    // Each distro also has a limit of its own, shorter than the whole one.
    let (_temp, fake) = Fake::new("a2-per-distro");
    fake.with_distro(GUID_A, ALPHA, 1000);
    fake.running(&[ALPHA]);
    fake.script(ALPHA, ScriptAnswer::Slow(500, "WWM-ACL 0 0"));
    let limits = backup::AclLimits { per_distro: Duration::from_millis(100), total: Duration::from_secs(120) };
    let plan = backup::plan_with_limits(&fake, &fake.destination(), limits, &Cancel::default()).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::NotChecked);
}

/// Cancelling while the first disk is measured: the other ones, and the free space, are not
/// asked (each can take ten seconds).
#[test]
fn a_cancel_while_measuring_measures_no_further_disk() {
    let (_temp, fake) = Fake::new("a5-cancel-measure");
    fake.two_distros();
    let flag = || std::sync::atomic::AtomicBool::new(false);
    let gate = std::sync::Arc::new((flag(), flag()));
    *fake.0.measure_gate.borrow_mut() = Some(gate.clone());
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    thread::spawn(move || {
        while !gate.0.load(std::sync::atomic::Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(2));
        }
        waiter.cancel();
        gate.1.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let free = std::sync::Arc::new((flag(), flag()));
    *fake.0.free_gate.borrow_mut() = Some(free.clone());
    free.1.store(true, std::sync::atomic::Ordering::SeqCst);
    let error = backup::plan(&fake, &fake.destination(), &cancel).unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(!free.0.load(std::sync::atomic::Ordering::SeqCst), "the free space was asked after the cancel");
    assert!(fake.read_only_calls().is_empty());
}

/// Cancelling while WSL is asked which distros are running: no search starts after it.
#[test]
fn a_cancel_while_asking_what_is_running_starts_no_search() {
    let (_temp, fake) = Fake::new("a5-cancel-list");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    fake.script(ALPHA, ScriptAnswer::Says("WWM-ACL 0 0"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    fake.0.cancel_on_list.set(true);
    let plan = backup::plan(&fake, &fake.destination(), &Cancel::default()).unwrap();
    assert!(plan.distros.iter().all(|distro| distro.acls == backup::Acl::NotChecked));
    assert_eq!(fake.read_only_calls(), [["--list", "--running", "--quiet"].map(String::from).to_vec()]);
}

/// Cancelling while the preview is computed stops the search (A5): the `wsl.exe` child being
/// waited on is killed, no further distro is searched, and a cancelled answer is never read
/// as "none". Killing a search starts and stops no distro: the search only lists.
#[test]
fn a_cancel_while_planning_stops_the_search_and_searches_no_further_distro() {
    let (_temp, fake) = Fake::new("a5-cancel-planning");
    fake.two_distros();
    fake.running(&[ALPHA, BETA]);
    // The first search only answers once cancelled, like a killed `wsl.exe` child.
    fake.script(ALPHA, ScriptAnswer::UntilCancel("WWM-ACL 0 0"));
    fake.script(BETA, ScriptAnswer::Says("WWM-ACL 0 0"));
    let gate = std::sync::Arc::new((
        std::sync::atomic::AtomicBool::new(false),
        std::sync::atomic::AtomicBool::new(false),
    ));
    fake.gate_search(gate.clone());
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    thread::spawn(move || {
        let start = std::time::Instant::now();
        while !gate.0.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(10), "the search never started");
            thread::sleep(Duration::from_millis(2));
        }
        waiter.cancel();
    });
    let plan = backup::plan(&fake, &fake.destination(), &cancel).unwrap();
    assert_eq!(plan.distros[0].acls, backup::Acl::NotChecked, "a cancelled search is never 'none'");
    assert_eq!(plan.distros[1].acls, backup::Acl::NotChecked, "no distro is searched after a cancel");
    assert!(
        !fake.read_only_calls().iter().any(|args| args.len() > 1 && args[1] == BETA),
        "the distro after the cancelled one was searched anyway"
    );
}

// The constant script itself, run on invented trees exactly as the engine runs it:
// `/bin/sh -c <script> sh <root>`. Read-only: it only lists.
#[cfg(unix)]
mod acl_script {
    use super::*;
    use std::process::Command;

    /// Runs the constant script over an invented tree, exactly as the engine runs it:
    /// `/bin/sh -c <script> sh <root>`. With `bin`, the `PATH` is ONLY that folder, so the
    /// machine's own `ls` and `gnuls` cannot interfere; `isolate` must have linked the tools
    /// the script needs into it.
    fn run_script(root: &Path, path: Option<&Path>) -> String {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(backup::ACL_SCRIPT).arg("sh").arg(root);
        if let Some(dir) = path {
            command.env("PATH", dir);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "the script always exits 0: {:?}", out.stderr);
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Links the tools the script needs into an isolated `PATH` folder, leaving `ls` and
    /// `gnuls` to the test's own stand-ins.
    fn isolate(bin: &Path) {
        for tool in ["find", "awk", "head"] {
            let found = ["/usr/bin", "/bin"]
                .iter()
                .map(|dir| format!("{dir}/{tool}"))
                .find(|path| Path::new(path).exists())
                .unwrap_or_else(|| panic!("{tool} is needed for the isolated PATH"));
            std::os::unix::fs::symlink(found, bin.join(tool)).unwrap();
        }
    }

    /// A stand-in `ls` (or `gnuls`) that answers `--version` with the given line and renders
    /// every real argument as an entry, marking the journal ones with `+`: it lets the
    /// counting be tested on any machine, with marks that only real ACLs would produce.
    fn marking_ls(dir: &Path, name: &str, version: &str) -> PathBuf {
        let program = dir.join(name);
        fs::write(
            &program,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n--version) printf '%s\\n' '{version}'; exit 0;;\nesac\nfor f in \"$@\"; do\n  case \"$f\" in\n    -*) continue;;\n    */var/log/journal/*) printf -- '-rw-rwxr--+ 1 0 0 5 Jan  1  2026 %s\\n' \"$f\";;\n    *) printf -- '-rw-r--r-- 1 0 0 5 Jan  1  2026 %s\\n' \"$f\";;\n  esac\ndone\n"
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        program
    }

    /// An `ls` whose `--version` cannot be recognised, like BusyBox's.
    fn busybox_ls(dir: &Path) -> PathBuf {
        let program = dir.join("ls");
        fs::write(
            &program,
            "#!/bin/sh\ncase \"$1\" in\n--version) printf 'BusyBox v1.36.1 multi-call binary.\\n' >&2; exit 1;;\nesac\nexec /bin/ls \"$@\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        program
    }

    /// An `ls` or `gnuls` that passes or fails the gate with a given version line and then
    /// executes `exec` (when given, a real GNU `ls`), else the machine's ls: it proves which
    /// program the gate trusts without depending on which coreutils this computer has.
    fn gated_ls(dir: &Path, name: &str, version: &str, exec: Option<&str>) -> PathBuf {
        let program = dir.join(name);
        let exec = exec.unwrap_or(
            "for d in /usr/bin/gnuls /usr/bin /bin; do\n  [ -x \"$d/ls\" ] && exec \"$d/ls\" \"$@\"\ndone\n",
        );
        fs::write(
            &program,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n--version) printf '%s\\n' '{version}'; exit 0;;\nesac\n{exec}"
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        program
    }

    /// A real GNU `ls` program on this machine, if there is one: only it can show how a GNU
    /// ls renders an ordinary extended attribute.
    fn real_gnu_ls() -> Option<String> {
        ["/usr/bin/gnuls", "/bin/ls", "/usr/bin/ls"]
            .iter()
            .find(|candidate| {
                Command::new(candidate)
                    .arg("--version")
                    .output()
                    .map(|out| String::from_utf8_lossy(&out.stdout).contains("GNU coreutils"))
                    .unwrap_or(false)
            })
            .map(|candidate| candidate.to_string())
    }

    /// The real `ls` this machine runs, from its version line.
    fn real_ls_is_gnu() -> bool {
        let Ok(out) = Command::new("ls").arg("--version").output() else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout).contains("GNU coreutils")
    }

    #[test]
    fn the_acl_script_counts_the_marks_and_admits_what_it_could_not_read() {
        let base = std::env::temp_dir().join(format!("wwm-acl-script-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        let journal = root.join("var/log/journal");
        fs::create_dir_all(&journal).unwrap();
        fs::create_dir_all(root.join("home/user")).unwrap();
        fs::create_dir_all(root.join("var/tmp/locked")).unwrap();
        fs::create_dir_all(&bin).unwrap();
        isolate(&bin);
        // Ordinary files, a name with a `+` and one with a newline: none of them may add a
        // mark of its own to the count.
        fs::write(journal.join("plain"), b"x").unwrap();
        fs::write(journal.join("with+plus"), b"x").unwrap();
        fs::write(root.join("home/user/file"), b"x").unwrap();
        fs::write(root.join("home/user/plus+file"), b"x").unwrap();
        fs::write(root.join("home/user/broken\nname"), b"x").unwrap();
        fs::write(root.join("var/tmp/locked/hidden"), b"x").unwrap();
        // A stand-in ls that shows the mark only on the journal entries: it lets the counting
        // be tested on any machine, with marks that only real ACLs would produce. Only GNU's
        // ls is trusted, so the stand-in says GNU.
        marking_ls(&bin, "ls", "ls (GNU coreutils) 9.4");
        // Exactly the two marks, both under the journal: the names with `+` and the newline
        // added no phantom mark.
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 2 2");
        // An unreadable folder may hide ACLs outside the logs, so "only in the logs" can no
        // longer be said: not checked.
        let locked = root.join("var/tmp/locked");
        let mut perms = fs::metadata(&locked).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o000);
        fs::set_permissions(&locked, perms).unwrap();
        // Root reads any folder, so there it proves nothing.
        if fs::read_dir(&locked).is_err() {
            assert_eq!(run_script(&root, Some(&bin)).trim(), "");
        }
        // Restore the folder so the temp directory can be removed.
        let mut perms = fs::metadata(&locked).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o700);
        fs::set_permissions(&locked, perms).unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    /// An `ls` killed halfway through a line leaves that line open: the error marker must
    /// still be seen, or a search cut short would read as "none".
    #[test]
    fn an_ls_killed_in_the_middle_of_a_line_prints_nothing() {
        let base = std::env::temp_dir().join(format!("wwm-acl-midline-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (bin, root) = (base.join("bin"), base.join("distro"));
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&root).unwrap();
        isolate(&bin);
        let journal = root.join("var/log/journal").display().to_string();
        for entry in [
            "drwxr-xr-x 2 0 0 5 Jan 1 2026 /a".to_string(),
            format!("drwxr-xr-x+ 2 0 0 5 Jan 1 2026 {journal}"),
        ] {
            let _ = fs::remove_file(bin.join("ls"));
            let body = format!("printf '%s\\n' '{entry}'; printf drwx; kill -9 $$\n");
            gated_ls(&bin, "ls", "ls (GNU coreutils) 9.4", Some(&body));
            assert_eq!(run_script(&root, Some(&bin)).trim(), "", "{entry}");
        }
        let _ = fs::remove_dir_all(&base);
    }

    /// A name cannot invent an entry, whoever wrote it (a real GNU `ls` is needed to tell).
    #[test]
    fn a_file_name_cannot_forge_an_acl() {
        let Some(gnu) = real_gnu_ls() else { return };
        let base = std::env::temp_dir().join(format!("wwm-acl-forged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();
        isolate(&bin);
        gated_ls(&bin, "ls", "ls (GNU coreutils) 9.4", Some(&format!("exec {gnu} \"$@\"\n")));
        fs::write(root.join("a\n-rw-r--r--+ 1 0 0 5 Jan  1  2026 x"), b"x").unwrap();
        fs::write(root.join("b\nWWM-BAD"), b"x").unwrap();
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0");
        let _ = fs::remove_dir_all(&base);
    }

    /// A search that did not really happen must never read as "none" (A3).
    #[test]
    fn a_failed_acl_search_prints_nothing() {
        let base = std::env::temp_dir().join(format!("wwm-acl-failed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();
        isolate(&bin);
        marking_ls(&bin, "ls", "ls (GNU coreutils) 9.4");
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0", "the control");
        assert_eq!(run_script(&base.join("missing"), Some(&bin)).trim(), "", "a root that is not there");
        let find = |body: &str| {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::remove_file(bin.join("find"));
            fs::write(bin.join("find"), format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(bin.join("find"), fs::Permissions::from_mode(0o755)).unwrap();
        };
        let line = "printf '%s\\n' 'drwxr-xr-x 2 0 0 5 Jan  1  2026 /'";
        find(&format!("{line}; echo 'find: /x: Input/output error' >&2; exit 1"));
        assert_eq!(run_script(&root, Some(&bin)).trim(), "", "a read error");
        find(&format!("{line}; kill -9 $$"));
        assert_eq!(run_script(&root, Some(&bin)).trim(), "", "a killed search");
        // A file that vanished meanwhile is normal in a running distro.
        find(&format!("{line}; echo 'find: /x: No such file or directory' >&2; exit 1"));
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0", "a vanished file");
        // With an ACL already seen outside the logs, an error does not hide the warning.
        find("printf '%s\\n' 'drwxr-xr-x+ 2 0 0 5 Jan  1  2026 /srv'; echo 'find: /x: Input/output error' >&2; exit 1");
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 1 0", "an ACL seen is still told");
        fs::remove_file(bin.join("find")).unwrap();
        assert_eq!(run_script(&root, Some(&bin)).trim(), "", "no find program");
        let _ = fs::remove_dir_all(&base);
    }

    /// The little `awk` that reads the errors can die too: when it does and `find` also
    /// erred, the search must still be marked bad, never read as "none" (A3).
    #[test]
    fn a_dead_error_reader_is_also_marked_bad() {
        let base = std::env::temp_dir().join(format!("wwm-acl-awk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();
        isolate(&bin);
        marking_ls(&bin, "ls", "ls (GNU coreutils) 9.4");
        // A stand-in `awk` that kills itself when its input starts with the probe line, and
        // otherwise passes everything on to the real awk: only the error reader dies.
        let real = ["/usr/bin/awk", "/bin/awk"]
            .iter()
            .find(|path| Path::new(path).exists())
            .expect("awk is needed for the stand-in")
            .to_string();
        let _ = fs::remove_file(bin.join("awk"));
        let real_cat = ["/bin/cat", "/usr/bin/cat"]
            .iter()
            .find(|path| Path::new(path).exists())
            .expect("cat is needed for the stand-in");
        fs::write(
            bin.join("awk"),
            format!(
                "#!/bin/sh\nfirst=\nif IFS= read -r first && [ -n \"$first\" ]; then\n  case \"$first\" in\n    *WWM-ERR-PROBE*) kill -9 $$ ;;\n  esac\nfi\n{{ [ -n \"$first\" ] && printf '%s\\n' \"$first\"; {real_cat}; }} | {real} \"$@\"\n"
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(bin.join("awk"), fs::Permissions::from_mode(0o755)).unwrap();
        let find = |body: &str| {
            let _ = fs::remove_file(bin.join("find"));
            fs::write(bin.join("find"), format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(bin.join("find"), fs::Permissions::from_mode(0o755)).unwrap();
        };
        let line = "printf '%s\\n' 'drwxr-xr-x 2 0 0 5 Jan  1  2026 /'";
        // One good line and then a real error, with the error reader dead: not checked,
        // never "none".
        find(&format!("{line}; echo WWM-ERR-PROBE >&2; exit 1"));
        assert_eq!(run_script(&root, Some(&bin)).trim(), "");
        // The control: the same listing without the error still reads as "none".
        find(&format!("{line}"));
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn the_acl_script_only_trusts_gnu_ls_and_prefers_gnuls() {
        let base = std::env::temp_dir().join(format!("wwm-acl-gate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();
        isolate(&bin);
        for name in ["a", "b", "c"] {
            fs::write(root.join(name), b"x").unwrap();
        }
        // No gnuls, and the distro's ls is the uutils build: it marks any file with an
        // extended attribute, so it is not trusted. The script prints nothing: not checked.
        gated_ls(&bin, "ls", "ls (uutils coreutils) 0.10.0", None);
        assert_eq!(run_script(&root, Some(&bin)).trim(), "", "the uutils build is not trusted");
        // No gnuls, and the distro's ls is GNU: used.
        gated_ls(&bin, "ls", "ls (GNU coreutils) 9.4", None);
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0");
        // gnuls present and GNU: preferred, even when the distro's ls is the uutils build.
        gated_ls(&bin, "gnuls", "ls (GNU coreutils) 9.4", None);
        gated_ls(&bin, "ls", "ls (uutils coreutils) 0.10.0", None);
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0", "gnuls was used, not ls");
        // gnuls present but not GNU: the gate falls back to a GNU ls.
        gated_ls(&bin, "gnuls", "ls (uutils coreutils) 0.10.0", None);
        gated_ls(&bin, "ls", "ls (GNU coreutils) 9.4", None);
        assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0");
        // And an unrecognised ls, like BusyBox's, is not checked either.
        fs::remove_file(bin.join("gnuls")).unwrap();
        busybox_ls(&bin);
        assert_eq!(run_script(&root, Some(&bin)).trim(), "", "an unrecognised ls: not checked");
        let _ = fs::remove_dir_all(&base);
    }

    /// Sets a `user.*` extended attribute on `path`: with `setfattr` when present, with
    /// Python's os.setxattr otherwise. False when no tool is available.
    fn set_ordinary_attribute(path: &Path) -> bool {
        if Command::new("setfattr").args(["-n", "user.demo", "-v", "v"]).arg(path).status().map(|s| s.success()).unwrap_or(false) {
            return true;
        }
        Command::new("python3")
            .args(["-c", "import os,sys; os.setxattr(sys.argv[1], b'user.demo', b'v')"])
            .arg(path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Whether a real ACL can be set, with `setfacl` when present.
    fn set_real_acl(path: &Path) -> bool {
        Command::new("setfacl")
            .args(["-m", "g:0:r--"])
            .arg(path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Whether the machine offers a trusted GNU ls under its real `PATH`.
    fn a_trusted_gnu_ls() -> bool {
        if real_ls_is_gnu() {
            return true;
        }
        Command::new("/bin/sh")
            .arg("-c")
            .arg("command -v gnuls >/dev/null 2>&1 && gnuls --version 2>/dev/null | head -n 1 | grep -q 'GNU coreutils'")
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    #[test]
    fn an_ordinary_attribute_is_never_counted_as_an_acl() {
        let base = std::env::temp_dir().join(format!("wwm-acl-xattr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let bin = base.join("bin");
        let root = base.join("distro");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();
        let plain = root.join("plain");
        let marked = root.join("with-attribute");
        fs::write(&plain, b"x").unwrap();
        fs::write(&marked, b"x").unwrap();
        if !set_ordinary_attribute(&marked) {
            eprintln!("no tool to set an extended attribute; the xattr half is skipped");
            let _ = fs::remove_dir_all(&base);
            return;
        }
        // The real PATH, with whatever ls or gnuls this machine has: a uutils ls marks the
        // file with the attribute, so it must not be trusted; a GNU ls must not mark it.
        let text = run_script(&root, None).trim().to_string();
        if a_trusted_gnu_ls() {
            assert_eq!(text, "WWM-ACL 0 0", "a GNU ls does not mark an ordinary attribute");
        } else {
            assert_eq!(text, "", "no trusted GNU ls: not checked");
        }
        // With a real GNU ls the gate passes and the attribute is still not a mark; when no
        // GNU ls exists on this machine, only the gate could be proven, and the stand-in
        // tests above already did.
        if let Some(gnu) = real_gnu_ls() {
            isolate(&bin);
            gated_ls(&bin, "ls", "ls (GNU coreutils) 9.4", Some(&format!("exec {gnu} \"$@\"\n")));
            assert_eq!(run_script(&root, Some(&bin)).trim(), "WWM-ACL 0 0", "an ordinary extended attribute is not an ACL");
        } else {
            eprintln!("no real GNU ls to count with; the GNU counting half is skipped");
        }
        // The ACL half: only when a tool can set a real ACL.
        if a_trusted_gnu_ls() && set_real_acl(&plain) {
            assert_eq!(run_script(&root, None).trim(), "WWM-ACL 1 0", "a real ACL is counted");
        } else {
            eprintln!("no tool to set a real ACL; the ACL half is skipped");
        }
        let _ = fs::remove_dir_all(&base);
    }
}
