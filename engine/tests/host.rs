//! The host executor and `RealHost`, tested only against a simulated `wsl.exe`: a small state
//! machine with registered distros (GUIDs), a default distro, per-distro Linux state, queued
//! failures and a log of every command. Nothing here reaches a real `wsl.exe`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::guest;
use win_wsl_manager_engine::host::{detect_host, preview_windows, ElevatedError, Executor, Event, Host, PlatformVerdict, RealHost, Registered, Removal, RunState};
use win_wsl_manager_engine::plan::Catalog;
use win_wsl_manager_engine::provision::{prepare, probe_host, Preparation};
use win_wsl_manager_engine::run_cli;
use win_wsl_manager_engine::store::{sha256_hex, Journal, Store, StoreError};
use win_wsl_manager_engine::{detect_with, CommandOutput, Probe, SystemProbe, POWERSHELL_EXE, WSL_EXE, WSL_PACKAGE_EXE};

const DEVTOP: &str = "Ubuntu-26.04";
const LAB: &str = "wwm-lab";
const GUEST: &[u8] = b"wwm-guest program";
const HELP: &str = "    --install [Distro] [Options...]\n        Opciones:\n            --name <Name>\n            --no-launch, -n\n            --version <Version>\n\n    --manage <Distro> <Options...>\n";
const ONLINE: &str = "Lista de distribuciones.\n\nNAME            FRIENDLY NAME\nUbuntu          Ubuntu\nUbuntu-26.04    Ubuntu 26.04 LTS\n";
const WINDOWS_PROBE: &str = "product_name=Windows 11 Pro\nbuild=19045.1000\n";
const OS_RELEASE: &str = "PRETTY_NAME=\"Ubuntu 26.04 LTS\"\nVERSION_ID=\"26.04\"\n";
const LATE_GUID: &str = "bbbbbbbb-0001-0002-0003-000000000009";
const TARGET_LATE_GUID: &str = "cccccccc-0001-0002-0003-000000000009";
const DUP_GUID: &str = "dddddddd-0001-0002-0003-000000000009";
const PRIOR_BRACED: &str = "{EEEEEEEE-0001-0002-0003-000000000009}";
const PRIOR_LOWER: &str = "eeeeeeee-0001-0002-0003-000000000009";

/// What the simulated user does in the first-start window.
#[derive(Clone, Copy, PartialEq)]
enum Window {
    CreateUser(u32),
    ExitRoot,
}

struct Inner {
    os: &'static str,
    version_ok: Cell<bool>,
    wsl_installed: Cell<bool>,
    registry: RefCell<Vec<(String, String)>>,
    default: RefCell<String>,
    registry_error: RefCell<Option<String>>,
    fails: RefCell<VecDeque<&'static str>>,
    windows: RefCell<VecDeque<Window>>,
    create_on_fail: Cell<bool>,
    list_fails: Cell<bool>,
    /// Attached commands fail to start, like a missing program.
    cannot_start: Cell<bool>,
    garbage_answer: Cell<bool>,
    /// Conf content written when the distro is registered (None: no file).
    preenabled_conf: RefCell<Option<String>>,
    /// Names present in the registry but missing from `--list` (a glitch the plan must catch).
    hidden: RefCell<BTreeSet<String>>,
    /// Names in `--list` but missing from the registry (the opposite glitch).
    ghosts: RefCell<BTreeSet<String>>,
    /// Another distro takes the name right after the guest program is delivered.
    swap_after_delivery: Cell<bool>,
    uid: RefCell<BTreeMap<String, u32>>,
    terminated: RefCell<BTreeSet<String>>,
    delivered: RefCell<BTreeMap<String, Vec<u8>>>,
    log: RefCell<Vec<String>>,
    next_guid: Cell<u32>,
    base: PathBuf,
    /// WSL_DISTRO_NAME as the engine's host reports it.
    env_distro: RefCell<String>,
    /// Entries injected in the registry when the online list is probed.
    online_registered: RefCell<Vec<(String, String)>>,
    /// After a clean install, substitute this prior GUID spelling for the target name.
    substitute_after_install: RefCell<Option<(String, String)>>,
    /// The next elevated platform invocation fails with this error (declined, launch or ambiguous).
    elevation_error: RefCell<Option<ElevatedError>>,
    /// How many times the elevated platform method was called.
    elevation_calls: Cell<u32>,
    /// Typed native-Windows platform verdict returned by the simulated host.
    platform_verdict: RefCell<PlatformVerdict>,
    /// Scripted answers returned before falling back to `platform_verdict`.
    platform_script: RefCell<VecDeque<PlatformVerdict>>,
    /// How many times the host was asked for a platform verdict.
    platform_calls: Cell<u32>,
    /// The distro install exits 0 without registering anything.
    distro_no_register: Cell<bool>,
}

#[derive(Clone)]
struct Fake(Rc<Inner>);

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Fake {
    /// `os` is "linux" (the engine inside WSL, WSL installed) or "windows" (the future Windows
    /// engine, WSL not installed yet, so the plan starts with the platform step).
    fn new(name: &str) -> (Temp, Fake) {
        let base = std::env::temp_dir().join(format!("wwm-exec-{}-{name}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let base: PathBuf = base;
        let devtop_guid = "aaaaaaaa-0001-0002-0003-000000000001".to_string();
        let inner = Inner {
            os: "linux",
            version_ok: Cell::new(true),
            wsl_installed: Cell::new(true),
            registry: RefCell::new(vec![(devtop_guid.clone(), DEVTOP.to_string())]),
            default: RefCell::new(devtop_guid),
            registry_error: RefCell::new(None),
            fails: RefCell::default(),
            windows: RefCell::default(),
            create_on_fail: Cell::new(false),
            list_fails: Cell::new(false),
            cannot_start: Cell::new(false),
            garbage_answer: Cell::new(false),
            preenabled_conf: RefCell::new(None),
            hidden: RefCell::default(),
            ghosts: RefCell::default(),
            swap_after_delivery: Cell::new(false),
            uid: RefCell::new(BTreeMap::from([(DEVTOP.to_string(), 1000)])),
            terminated: RefCell::default(),
            delivered: RefCell::default(),
            log: RefCell::default(),
            next_guid: Cell::new(2),
            base: base.clone(),
            env_distro: RefCell::new(DEVTOP.to_string()),
            online_registered: RefCell::default(),
            substitute_after_install: RefCell::default(),
            elevation_error: RefCell::default(),
            elevation_calls: Cell::new(0),
            platform_verdict: RefCell::new(PlatformVerdict::Ready),
            platform_script: RefCell::default(),
            platform_calls: Cell::new(0),
            distro_no_register: Cell::new(false),
        };
        (Temp(base), Fake(Rc::new(inner)))
    }

    fn wsl_commands(&self) -> Vec<String> {
        self.0.log.borrow().iter().filter(|line| !line.starts_with("registry")).cloned().collect()
    }

    fn registry_reads(&self) -> usize {
        self.0.log.borrow().iter().filter(|line| line.starts_with("registry")).count()
    }

    fn fail_next(&self, command: &'static str) {
        self.0.fails.borrow_mut().push_back(command);
    }

    fn platform(&self, verdict: PlatformVerdict) -> &Self {
        *self.0.platform_verdict.borrow_mut() = verdict;
        self.0.platform_script.borrow_mut().clear();
        self
    }

    fn platform_answers(&self, verdicts: impl IntoIterator<Item = PlatformVerdict>) -> &Self {
        self.0.platform_script.borrow_mut().extend(verdicts);
        self
    }

    fn platform_calls(&self) -> u32 {
        self.0.platform_calls.get()
    }

    fn reset_platform_calls(&self) {
        self.0.platform_calls.set(0);
    }

    fn no_distro_registration(&self) -> &Self {
        self.0.distro_no_register.set(true);
        self
    }

    fn pop_fail(&self, command: &str) -> bool {
        let mut fails = self.0.fails.borrow_mut();
        fails.front().copied() == Some(command) && {
            fails.pop_front();
            true
        }
    }

    fn distro_root(&self, name: &str) -> PathBuf {
        self.0.base.join("fs").join(name)
    }

    fn g2_state(&self, name: &str) -> PathBuf {
        self.0.base.join("g2").join(name)
    }

    fn register(&self, name: &str) -> String {
        let g = self.0.next_guid.get();
        self.0.next_guid.set(g + 1);
        let guid = format!("aaaaaaaa-{:04x}-{:04x}-{:04x}-{:012x}", g, g, g, g);
        self.add_registered(&guid, name);
        guid
    }

    fn add_registered(&self, guid: &str, name: &str) {
        self.0.registry.borrow_mut().push((guid.to_string(), name.to_string()));
        fs::create_dir_all(self.distro_root(name).join("etc")).unwrap();
        fs::write(self.distro_root(name).join("etc/os-release"), OS_RELEASE).unwrap();
        if let Some(conf) = self.0.preenabled_conf.borrow().clone() {
            fs::write(self.distro_root(name).join("etc/wsl.conf"), conf).unwrap();
        }
        self.0.uid.borrow_mut().insert(name.to_string(), 0);
    }

    fn unregister(&self, name: &str) {
        self.0.registry.borrow_mut().retain(|(_, known)| known != name);
        self.0.uid.borrow_mut().remove(name);
        let _ = fs::remove_dir_all(self.distro_root(name));
        let _ = fs::remove_dir_all(self.g2_state(name));
    }

    /// The user reuses the name for another distro: same name, different identifier.
    fn rename_to_new_guid(&self, name: &str) {
        self.unregister(name);
        self.register(name);
    }

    fn conf_of(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.distro_root(name).join("etc/wsl.conf")).ok()
    }

    fn systemd_enabled(&self, name: &str) -> bool {
        self.conf_of(name).is_some_and(|text| text.contains("[boot]\nsystemd=true"))
    }

    fn out(&self, code: i32, text: &str) -> CommandOutput {
        CommandOutput {
            exit_code: Some(code),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
        }
    }

    fn list_verbose(&self) -> String {
        let registry = self.0.registry.borrow();
        let default = self.0.default.borrow().clone();
        let mut out = String::from("  NAME             STATE           VERSION\n");
        let hidden = self.0.hidden.borrow();
        for (guid, name) in registry.iter() {
            if hidden.contains(name) {
                continue;
            }
            let mark = if *guid == default { "*" } else { " " };
            out.push_str(&format!("{:>2} {} {:<15} {}\n", mark, name, "Stopped", "2"));
        }
        out
    }

    fn wsl(&self, args: &[String], stdin: Option<&[u8]>, mode: &str) -> CommandOutput {
        self.0.log.borrow_mut().push(format!("{mode} {}", args.join(" ")));
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--version"] => {
                if self.0.version_ok.get() {
                    self.out(0, "WSL version: 3.0.5.0\n")
                } else {
                    self.out(1, "")
                }
            }
            ["--list", "--verbose"] if self.0.list_fails.get() => self.out(1, ""),
            ["--list", "--verbose"] => self.out(0, &self.list_verbose()),
            ["--list", "--online"] => {
                let adds: Vec<(String, String)> = self.0.online_registered.borrow_mut().drain(..).collect();
                for (guid, name) in adds {
                    self.add_registered(&guid, &name);
                }
                self.out(0, ONLINE)
            }
            ["--help"] => {
                if self.0.wsl_installed.get() {
                    self.out(0, HELP)
                } else {
                    self.out(1, "")
                }
            }
            ["--install", "--no-distribution"] => {
                self.0.wsl_installed.set(true);
                if self.pop_fail("platform") {
                    self.out(1, "")
                } else {
                    self.out(0, "")
                }
            }
            ["--install", "Ubuntu-26.04", "--name", name, "--no-launch", "--version", "2"] => {
                let failed = self.pop_fail("distro");
                if failed && !self.0.create_on_fail.get() {
                    return self.out(1, "");
                }
                if self.0.distro_no_register.get() && !failed {
                    return self.out(0, "");
                }
                let fresh = self.register(name);
                if let Some((old, new)) = self.0.substitute_after_install.borrow_mut().take() {
                    let key = |g: &str| g.trim_start_matches('{').trim_end_matches('}').to_ascii_lowercase();
                    let old_key = key(&old);
                    let mut registry = self.0.registry.borrow_mut();
                    registry.retain(|(guid, known)| !(guid == &fresh && known == name));
                    let mut found = false;
                    for (guid, known) in registry.iter_mut() {
                        if key(guid) == old_key {
                            *guid = new.clone();
                            *known = name.to_string();
                            found = true;
                        }
                    }
                    if !found {
                        registry.push((new.clone(), name.to_string()));
                    }
                }
                if failed {
                    self.out(1, "")
                } else {
                    self.out(0, "")
                }
            }
            ["--distribution", name] => {
                let window = self.0.windows.borrow_mut().pop_front().unwrap_or(Window::CreateUser(1000));
                if let Window::CreateUser(uid) = window {
                    self.0.uid.borrow_mut().insert(name.to_string(), uid);
                }
                self.out(0, "")
            }
            ["--distribution", name, rest @ ..] => {
                let rest: Vec<String> = rest.iter().map(|arg| arg.to_string()).collect();
                self.exec(name, &rest, stdin)
            }
            ["--terminate", name] => {
                self.0.terminated.borrow_mut().insert(name.to_string());
                self.out(0, "")
            }
            ["--unregister", name] => {
                if self.pop_fail("unregister") {
                    self.out(1, "")
                } else {
                    self.unregister(name);
                    self.out(0, "")
                }
            }
            _ => self.out(1, ""),
        }
    }

    /// `--distribution <name> [--user root] --exec <program> <args...>`
    fn exec(&self, name: &str, rest: &[String], stdin: Option<&[u8]>) -> CommandOutput {
        let a: Vec<&str> = rest.iter().map(String::as_str).collect();
        let Some(at) = a.iter().position(|part| *part == "--exec") else { return self.out(1, "") };
        let (program, args) = (a[at + 1], &a[at + 2..]);
        let root = self.distro_root(name);
        match (program, args) {
            ("/usr/bin/id", ["-u"]) => {
                let uid = self.0.uid.borrow().get(name).copied().unwrap_or(0);
                self.out(0, &format!("{uid}\n"))
            }
            ("/usr/bin/cat", [path]) => match fs::read_to_string(root.join(path.strip_prefix('/').unwrap_or(path))) {
                Ok(text) => self.out(0, &text),
                Err(_) => self.out(1, ""),
            },
            ("/usr/bin/ps", ["-p", "1", "-o", "comm="]) => {
                let systemd = self.0.terminated.borrow().contains(name) && self.systemd_enabled(name);
                self.out(0, if systemd { "systemd\n" } else { "init\n" })
            }
            ("/usr/bin/install", ["-D", "-m", "0755", "/dev/stdin", path]) => {
                if self.pop_fail("delivery") {
                    return self.out(1, "");
                }
                let bytes = stdin.unwrap_or_default().to_vec();
                let target = root.join(path.strip_prefix('/').unwrap_or(path));
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(&target, &bytes).unwrap();
                self.0.delivered.borrow_mut().insert(name.to_string(), bytes);
                if self.0.swap_after_delivery.get() {
                    self.rename_to_new_guid(name);
                }
                self.out(0, "")
            }
            (guest::GUEST_INSTALL_PATH, [arg]) => {
                if self.0.garbage_answer.get() {
                    return self.out(0, "hello, I am not the guest\n");
                }
                // The real guest program runs inside the simulated distro.
                let answer = guest::run(arg, Some(name), &root, &self.g2_state(name));
                self.out(answer.exit_code() as i32, &format!("{}\n", answer.line()))
            }
            _ => self.out(1, ""),
        }
    }
}

impl SystemProbe for Fake {
    fn os(&self) -> String {
        self.0.os.to_string()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        (key == "WSL_DISTRO_NAME").then(|| self.0.env_distro.borrow().clone())
    }

    fn file_exists(&self, path: &str) -> Result<bool, String> {
        Ok(match path {
            WSL_EXE | WSL_PACKAGE_EXE => self.0.wsl_installed.get(),
            POWERSHELL_EXE => true,
            _ => false,
        })
    }

    fn read_text_bounded(&self, path: &str, _: usize) -> Result<String, String> {
        if path == "/proc/version" && self.0.os == "linux" {
            Ok("Linux version 5.15.0-microsoft-standard-WSL2\n".to_string())
        } else {
            Err("no such file".to_string())
        }
    }

    fn run_bounded(&self, program: &str, args: &[&str], _: Duration, _: usize) -> Result<CommandOutput, String> {
        match program {
            WSL_EXE => {
                let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
                Ok(self.wsl(&args, None, "readonly"))
            }
            POWERSHELL_EXE => Ok(self.out(0, WINDOWS_PROBE)),
            _ => Err(format!("refused program {program}")),
        }
    }
}

impl Host for Fake {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        self.0.log.borrow_mut().push("registry".to_string());
        if let Some(error) = self.0.registry_error.borrow().clone() {
            return Err(error);
        }
        Ok(self
            .0
            .registry
            .borrow()
            .iter()
            .filter(|(_, name)| !self.0.ghosts.borrow().contains(name))
            .map(|(guid, name)| Registered { guid: guid.clone(), name: name.clone() })
            .collect())
    }

    fn platform_verdict(&self) -> PlatformVerdict {
        self.0.platform_calls.set(self.0.platform_calls.get() + 1);
        if let Some(scripted) = self.0.platform_script.borrow_mut().pop_front() {
            return scripted;
        }
        self.0.platform_verdict.borrow().clone()
    }

    fn run_attached(&self, args: &[String]) -> Result<CommandOutput, String> {
        if self.0.cannot_start.get() {
            return Err("spawn wsl.exe: not found".to_string());
        }
        Ok(self.wsl(args, None, "attached"))
    }

    fn run_console(&self, args: &[String]) -> Result<CommandOutput, String> {
        if self.0.cannot_start.get() {
            return Err("spawn wsl.exe: not found".to_string());
        }
        Ok(self.wsl(args, None, "console"))
    }

    fn run_elevated_platform_install(&self) -> Result<CommandOutput, ElevatedError> {
        self.0.elevation_calls.set(self.0.elevation_calls.get() + 1);
        if let Some(error) = self.0.elevation_error.borrow_mut().take() {
            return Err(error);
        }
        if self.0.cannot_start.get() {
            return Err(ElevatedError::not_launched(None, "spawn wsl.exe: not found"));
        }
        Ok(self.wsl(
            &["--install".to_string(), "--no-distribution".to_string()],
            None,
            "elevated",
        ))
    }

    fn run_read_only(&self, args: &[String], _: Duration) -> Result<CommandOutput, String> {
        Ok(self.wsl(args, None, "readonly"))
    }

    fn run_stdin(&self, args: &[String], stdin: &[u8], _: Duration) -> Result<CommandOutput, String> {
        Ok(self.wsl(args, Some(stdin), "stdin"))
    }
}

fn consented_plan_id(host: &Fake, name: &str) -> String {
    let inventory = detect_with(host);
    let facts = probe_host(host);
    prepare(&Catalog::builtin(), "wsl-base", &inventory, &facts, name).unwrap().plan_id()
}

fn outcome(result: std::result::Result<win_wsl_manager_engine::host::Outcome, StoreError>) -> win_wsl_manager_engine::host::Outcome {
    result.unwrap()
}

fn windows_fake(name: &str) -> (Temp, Fake) {
    let (temp, mut fake) = Fake::new(name);
    Rc::get_mut(&mut fake.0).unwrap().os = "windows";
    (temp, fake)
}

fn windows_preview(host: &Fake, name: &str) -> Preparation {
    preview_windows(host, &Catalog::builtin(), "wsl-base", name).unwrap()
}

fn state_commands(fake: &Fake) -> Vec<String> {
    fake.wsl_commands()
        .into_iter()
        .filter(|line| {
            line.starts_with("attached")
                || line.starts_with("stdin")
                || line.starts_with("console")
                || line.starts_with("elevated")
        })
        .collect()
}

fn windows_platform_fake(name: &str) -> (Temp, Fake) {
    let (temp, fake) = windows_fake(name);
    fake.0.wsl_installed.set(false);
    fake.0.registry.borrow_mut().clear();
    fake.0.version_ok.set(false);
    (temp, fake)
}

/// Writes a one-step journal in the public `host-1` grammar with a matching fingerprint.
fn craft_single_step_journal(
    state: &Path,
    step_id: &str,
    commands: &[(&str, Vec<String>)],
) -> String {
    let _ = Store::open(state).unwrap();
    let id = "run-0000000000000-0-0";
    let dir = state.join("runs").join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut journal = Journal::create(&dir.join("journal")).unwrap();
    let mut text = format!("{}:{step_id}\n", step_id.len());
    for (mode, argv) in commands {
        text.push_str(&format!("{mode} {}\n", argv.join("\u{1f}")));
    }
    let hash = sha256_hex(text.as_bytes());
    journal
        .append(&["begin", "host-1", "plan-id", "wsl-base", LAB, &hash, "0"])
        .unwrap();
    journal.append(&["step", "0", step_id]).unwrap();
    for (seq, (mode, argv)) in commands.iter().enumerate() {
        let mut fields = vec![
            "plan".to_string(),
            "0".to_string(),
            seq.to_string(),
            mode.to_string(),
            argv.len().to_string(),
        ];
        fields.extend(argv.iter().cloned());
        journal.append(&fields.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    }
    journal.append(&["prepared", "0"]).unwrap();
    id.to_string()
}

fn apply(host: &Fake, executor: &Executor, name: &str) -> win_wsl_manager_engine::host::Outcome {
    let plan_id = consented_plan_id(host, name);
    outcome(executor.apply(host, &Catalog::builtin(), "wsl-base", name, &plan_id, GUEST, &Cancel::default(), &mut |_| {}))
}

fn apply_with(
    host: &Fake,
    executor: &Executor,
    name: &str,
    cancel: &Cancel,
    observe: &mut dyn FnMut(&Event),
) -> win_wsl_manager_engine::host::Outcome {
    let plan_id = consented_plan_id(host, name);
    outcome(executor.apply(host, &Catalog::builtin(), "wsl-base", name, &plan_id, GUEST, cancel, observe))
}

fn resume(host: &Fake, executor: &Executor, run: &str) -> win_wsl_manager_engine::host::Outcome {
    outcome(executor.resume(host, run, GUEST, &Cancel::default(), &mut |_| {}))
}

fn resume_native(host: &Fake, executor: &Executor, run: &str) -> win_wsl_manager_engine::host::Outcome {
    outcome(executor.resume_windows(host, run, GUEST, &Cancel::default(), &mut |_| {}))
}

fn apply_remove(
    executor: &Executor,
    host: &Fake,
    removal: &Removal,
) -> win_wsl_manager_engine::host::Outcome {
    outcome(executor.remove(host, removal, &mut |_| {}))
}

fn journal_path(state: &Path, run: &str) -> PathBuf {
    state.join("runs").join(run).join("journal")
}

fn journal_text(state: &Path, run: &str) -> String {
    fs::read_to_string(journal_path(state, run)).unwrap()
}

fn records(state: &Path, run: &str) -> Vec<Vec<String>> {
    Journal::read(&journal_path(state, run)).unwrap()
}

/// Simulates a crash: everything after the `occurrence`-th record with this prefix was never
/// written. Cutting at a record boundary keeps the earlier records valid.
fn truncate_after(state: &Path, run: &str, prefix: &str, occurrence: usize) {
    let path = journal_path(state, run);
    let text = fs::read_to_string(&path).unwrap();
    let mut seen = 0;
    let mut cut = text.len();
    let mut pos = 0;
    for line in text.lines() {
        let start = pos;
        pos += line.len() + 1;
        if line.starts_with(prefix) {
            seen += 1;
            if seen == occurrence {
                cut = start + line.len() + 1;
                break;
            }
        }
    }
    assert_eq!(seen, occurrence, "record {prefix} x{occurrence} not found");
    fs::write(&path, &text[..cut]).unwrap();
}

/// Simulates disk damage in the middle of a record: its checksum no longer matches.
fn damage_record(state: &Path, run: &str, index: usize) {
    let path = journal_path(state, run);
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let (body, _) = lines[index].rsplit_once('\t').unwrap();
    lines[index] = format!("{body}\t{:0>16}", "0");
    fs::write(&path, lines.join("\n") + "\n").unwrap();
}

/// Simulates tampering: the record is replaced, keeping a valid checksum.
fn rewrite_record(state: &Path, run: &str, index: usize, fields: &[String]) {
    let path = journal_path(state, run);
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let body = fields.join("\t");
    lines[index] = format!("{body}\t{}", &sha256_hex(body.as_bytes())[..16]);
    fs::write(&path, lines.join("\n") + "\n").unwrap();
}

/// Commands that run something inside the lab distro, checks included.
fn inside_lab(fake: &Fake) -> usize {
    fake.wsl_commands().iter().filter(|line| line.contains("--distribution wwm-lab")).count()
}

fn codes(outcome: &win_wsl_manager_engine::host::Outcome) -> Vec<&str> {
    outcome.problems.iter().map(|problem| problem.code.as_str()).collect()
}

// ---------------------------------------------------------------- ownership and crashes

#[test]
fn a_distro_missing_from_the_registry_is_never_used() {
    let (_temp, fake) = Fake::new("ghost");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.ghosts.borrow_mut().insert(LAB.to_string());
    let first = apply(&fake, &executor, LAB);
    assert_eq!((first.state, codes(&first)), (RunState::Partial, vec!["distro-missing"]));
    assert_eq!(inside_lab(&fake), 0);
    let run = first.run.unwrap();
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "not-owned");
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Partial);
    assert_eq!(inside_lab(&fake), 0);
}

#[test]
fn resuming_never_queries_a_distro_that_took_the_name() {
    let (_temp, fake) = Fake::new("resume-moved");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    let run = apply(&fake, &executor, LAB).run.unwrap();
    fake.rename_to_new_guid(LAB);
    let before = inside_lab(&fake);
    let resumed = resume(&fake, &executor, &run);
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec!["distro-changed"]));
    assert_eq!(inside_lab(&fake), before, "not even a check may start the other distro");
}

#[test]
fn ownership_is_checked_again_between_the_two_guest_commands() {
    let (_temp, fake) = Fake::new("swap-guest");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.swap_after_delivery.set(true);
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["distro-changed"]));
    assert_eq!(fake.conf_of(LAB), None, "the other distro was not configured");
}

#[test]
fn a_crash_while_resuming_leaves_the_run_interrupted() {
    let (_temp, fake) = Fake::new("resume-crash");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    let run = apply(&fake, &executor, LAB).run.unwrap();
    resume(&fake, &executor, &run);
    truncate_after(&state, &run, "resume\t", 1);
    assert_eq!(executor.runs().unwrap()[0].state, RunState::Interrupted);
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
}

#[test]
fn a_crash_right_after_unregistering_is_settled_without_repeating_it() {
    let (_temp, fake) = Fake::new("remove-crash");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    apply_remove(&executor, &fake, &removal);
    truncate_after(&state, &run, "remove\t", 1);
    assert_eq!(executor.runs().unwrap()[0].state, RunState::RemovalIncomplete);
    // Meanwhile the user reuses the name: that distro must survive.
    fake.register(LAB);
    let removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(apply_remove(&executor, &fake, &removal).state, RunState::Removed);
    let unregisters = fake.wsl_commands().iter().filter(|line| line.contains("--unregister")).count();
    assert_eq!(unregisters, 1);
    assert_eq!(fake.0.registry.borrow().len(), 2);
}

#[test]
fn a_registry_failure_midway_has_a_stable_code() {
    let (_temp, fake) = Fake::new("registry-midway");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let breaking = fake.clone();
    let outcome = apply_with(&fake, &executor, LAB, &Cancel::default(), &mut |event: &Event| {
        if *event == Event::Checked("distro".into()) {
            *breaking.0.registry_error.borrow_mut() = Some("some detail".into());
        }
    });
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["registry-unreadable"]));
    assert_eq!(inside_lab(&fake), 0);
}

#[test]
fn the_engine_distro_is_recognised_in_any_letter_case() {
    let (_temp, fake) = Fake::new("engine-case");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    *fake.0.env_distro.borrow_mut() = "WWM-Lab".to_string();
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "running-distro");
}

#[test]
fn an_empty_guest_program_is_refused_before_anything_runs() {
    let (_temp, fake) = Fake::new("no-guest");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan_id = consented_plan_id(&fake, LAB);
    let catalog = Catalog::builtin();
    let result = executor.apply(&fake, &catalog, "wsl-base", LAB, &plan_id, b"", &Cancel::default(), &mut |_| {});
    assert_eq!(result.unwrap_err().code, "guest-missing");
    assert!(executor.runs().unwrap().is_empty());
}

#[test]
fn a_program_that_exits_without_reading_stdin_reports_its_exit_code() {
    let host = RealHost { wsl: "/bin/sh".into(), powershell: "/bin/false".into(), dir: None };
    let output = host.run_stdin(&["-c".into(), "exit 3".into()], &vec![0; 4 << 20], Duration::from_secs(5)).unwrap();
    assert_eq!(output.exit_code, Some(3));
}

#[test]
fn no_distros_is_told_apart_from_an_unreadable_list() {
    let (_temp, fake) = Fake::new("no-distros");
    fake.0.list_fails.set(true);
    let distros = |fake: &Fake| match detect_host(fake).wsl {
        Probe::Present(info) => info.distros,
        other => panic!("{other:?}"),
    };
    assert!(matches!(distros(&fake), Probe::Unknown(_)), "a distro is registered but not listed");
    fake.0.registry.borrow_mut().clear();
    assert_eq!(distros(&fake), Probe::Present(Vec::new()));
    *fake.0.registry_error.borrow_mut() = Some("x".into());
    assert!(matches!(distros(&fake), Probe::Unknown(_)));
}

#[test]
fn a_wsl_without_its_package_is_only_absent_when_nothing_is_registered() {
    let (_temp, mut fake) = Fake::new("old-wsl");
    Rc::get_mut(&mut fake.0).unwrap().os = "windows";
    fake.0.wsl_installed.set(false);
    assert!(matches!(detect_host(&fake).wsl, Probe::Unknown(_)), "its distros are still registered");
    fake.0.registry.borrow_mut().clear();
    assert_eq!(detect_host(&fake).wsl, Probe::Absent);
}

#[test]
fn an_unreadable_registry_without_the_package_is_not_absent() {
    let (_temp, mut fake) = Fake::new("unreadable-old");
    Rc::get_mut(&mut fake.0).unwrap().os = "windows";
    fake.0.wsl_installed.set(false);
    *fake.0.registry_error.borrow_mut() = Some("x".into());
    assert!(matches!(detect_host(&fake).wsl, Probe::Unknown(_)));
}

/// The program never reads its input, so sending more than a pipe holds would wait forever.
#[test]
fn sending_a_program_that_is_never_read_stops_at_the_time_limit() {
    let host = RealHost { wsl: "/bin/sleep".into(), powershell: "/bin/false".into(), dir: None };
    let start = std::time::Instant::now();
    let output = host.run_stdin(&["20".into()], &vec![0; 4 << 20], Duration::from_millis(300)).unwrap();
    assert!(output.timed_out);
    assert_eq!(output.exit_code, None);
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// A copied journal outside the runs folder must not be able to offer a deletion.
#[test]
fn a_run_name_cannot_leave_the_runs_folder() {
    let (temp, fake) = Fake::new("run-path");
    let state = temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    let outside = temp.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::copy(journal_path(&state, &run), outside.join("journal")).unwrap();
    for name in [outside.to_str().unwrap(), "../../outside", "", ".", "..\\x"] {
        assert_eq!(executor.removal(&fake, name).unwrap_err().code, "unknown-run", "{name}");
        assert_eq!(executor.close(name).unwrap_err().code, "unknown-run", "{name}");
    }
}

#[test]
fn a_damaged_journal_is_named() {
    let (temp, fake) = Fake::new("damaged-named");
    let state = temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    let path = state.join("runs").join(&run).join("journal");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("prepared", "prepaired", 1)).unwrap();
    let plan = consented_plan_id(&fake, "wwm-other");
    let before = fake.wsl_commands().len();
    let blocked = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", "wwm-other", &plan, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    for error in [blocked, executor.runs().unwrap_err()] {
        assert_eq!(error.code, "journal-corrupt");
        assert!(error.detail.contains(&run), "{error}");
    }
    assert_eq!(fake.wsl_commands().len(), before, "nothing ran");
}

#[test]
fn a_command_that_cannot_start_names_its_run() {
    let (temp, fake) = Fake::new("cannot-start");
    let executor = Executor::open(&temp.0.join("state")).unwrap();
    let plan = consented_plan_id(&fake, LAB);
    fake.0.cannot_start.set(true);
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let runs = executor.runs().unwrap();
    assert_eq!((error.code, runs[0].state), ("command-failed", RunState::Interrupted));
    assert!(error.detail.contains(&runs[0].id), "{error}");
    fake.0.cannot_start.set(false);
    assert_eq!(resume(&fake, &executor, &runs[0].id).state, RunState::Done);
}

#[test]
fn removing_reports_its_progress() {
    let (temp, fake) = Fake::new("remove-progress");
    let executor = Executor::open(&temp.0.join("state")).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    let step = || "remove".to_string();
    let mut events = Vec::new();
    fake.fail_next("unregister");
    executor.remove(&fake, &removal, &mut |event| events.push(event.clone())).unwrap();
    executor.remove(&fake, &removal, &mut |event| events.push(event.clone())).unwrap();
    assert_eq!(
        events,
        [
            Event::Started(step()),
            Event::Failed(step(), "removal-incomplete".into()),
            Event::Started(step()),
            Event::Checked(step()),
        ]
    );
}

/// Runs `wwm-run` with the simulated host: exit code, output and errors.
fn cli(fake: &Fake, state: &Path, args: &[&str]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli::run(&args, fake, state, &|| Ok(GUEST.to_vec()), &mut out, &mut err).unwrap();
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn the_command_runs_lists_and_removes_only_with_the_right_identifiers() {
    let (temp, fake) = Fake::new("cli");
    let state = temp.0.join("state");
    let plan = consented_plan_id(&fake, LAB);
    let before = fake.0.registry.borrow().clone();

    let start = |plan: &str| cli(&fake, &state, &["--profile", "wsl-base", "--new-distro", LAB, "--plan", plan]);
    let (code, out, err) = start("0000");
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("authorization-stale: "), "{err}");
    assert_eq!(*fake.0.registry.borrow(), before);
    assert_eq!(cli(&fake, &state, &["--list"]), (0, String::new(), String::new()));

    let (code, out, err) = start(&plan);
    assert_eq!((code, err.as_str()), (0, ""));
    let run = out.lines().last().unwrap().strip_prefix("done ").unwrap().to_string();
    assert_eq!(out.lines().next(), Some("started wsl2"));
    assert_eq!(cli(&fake, &state, &["--list"]).1, format!("{run} done {LAB}\n"));

    let guid = fake.0.registry.borrow()[1].0.clone();
    let created = fake.0.registry.borrow().clone();
    let (code, out, _) = cli(&fake, &state, &["--remove", &run]);
    assert_eq!(code, 0);
    assert!(out.contains(LAB) && out.contains(&format!("--confirm {guid}")), "{out}");
    let other = before[0].0.as_str();
    let (code, out, err) = cli(&fake, &state, &["--remove", &run, "--confirm", other]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("authorization-stale: "), "{err}");
    assert_eq!(*fake.0.registry.borrow(), created, "nothing was deleted");

    let (code, out, _) = cli(&fake, &state, &["--remove", &run, "--confirm", &guid]);
    assert_eq!((code, out), (0, format!("started remove\nchecked remove\nremoved {run}\n")));
    assert_eq!(*fake.0.registry.borrow(), before);
}

#[test]
fn the_command_resumes_and_closes_unfinished_runs() {
    let (temp, fake) = Fake::new("cli-resume");
    let state = temp.0.join("state");
    let plan = consented_plan_id(&fake, LAB);
    fake.fail_next("delivery");
    let (code, out, _) = cli(&fake, &state, &["--profile", "wsl-base", "--new-distro", LAB, "--plan", &plan]);
    assert_eq!(code, 1);
    assert!(out.contains("failed wsl-conf guest-delivery\npartial "), "{out}");
    let run = out.lines().last().unwrap().strip_prefix("partial ").unwrap();
    assert_eq!(cli(&fake, &state, &["--resume", run]).0, 0);
    let (code, _, err) = cli(&fake, &state, &["--close", run]);
    assert_eq!((code, err.split(':').next()), (1, Some("not-closable")));

    truncate_after(&state, run, "owned\t", 1);
    let before = fake.0.registry.borrow().clone();
    assert_eq!(cli(&fake, &state, &["--close", run]), (0, format!("closed {run}\n"), String::new()));
    assert_eq!(*fake.0.registry.borrow(), before);
}

#[test]
fn wrong_usage_runs_nothing() {
    let (temp, fake) = Fake::new("cli-usage");
    let state = temp.0.join("state");
    let bad: [&[&str]; 6] = [
        &[],
        &["--remove"],
        &["--profile", "wsl-base", "--new-distro", LAB],
        &["--profile", "nope", "--new-distro", LAB, "--plan", "x"],
        &["--profile", "wsl-base", "--new-distro", "--all", "--plan", "x"],
        &["--list", "extra"],
    ];
    for args in bad {
        assert_eq!(cli(&fake, &state, args), (2, String::new(), run_cli::HELP.to_string()), "{args:?}");
    }
    assert_eq!(cli(&fake, &state, &["--help"]), (0, run_cli::HELP.to_string(), String::new()));
    let (code, _, err) = cli(&fake, &state, &["--resume", "../x"]);
    assert_eq!(code, 1, "{err}");
    assert!(fake.wsl_commands().is_empty());
}

#[test]
fn executions_are_recorded_in_the_users_own_folder() {
    let env = |known: &'static [(&str, &str)]| {
        move |key: &str| known.iter().find(|(name, _)| *name == key).map(|(_, value)| value.to_string())
    };
    let dir = |windows, known| run_cli::default_state(windows, env(known));
    assert_eq!(dir(true, &[("LOCALAPPDATA", "/l"), ("HOME", "/h")]), Some("/l/WinWslManager".into()));
    assert_eq!(dir(true, &[("HOME", "/h")]), None);
    assert_eq!(dir(false, &[("HOME", "/h")]), Some("/h/.local/state/win-wsl-manager".into()));
    assert_eq!(dir(false, &[("HOME", "/h"), ("XDG_STATE_HOME", "/s")]), Some("/s/win-wsl-manager".into()));
    assert_eq!(dir(false, &[("HOME", "/h"), ("XDG_STATE_HOME", "rel")]), Some("/h/.local/state/win-wsl-manager".into()));
}

#[test]
fn a_distro_installed_again_after_being_deleted_by_hand_is_owned() {
    let (_temp, fake) = Fake::new("reinstall");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    truncate_after(&state, &run, "owned\t", 1);
    fake.unregister(LAB);
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
    let removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(apply_remove(&executor, &fake, &removal).state, RunState::Removed);
    assert_eq!(fake.0.registry.borrow().len(), 1);
}

#[test]
fn an_owned_distro_with_another_name_is_not_installed_again() {
    let (_temp, fake) = Fake::new("renamed");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    truncate_after(&state, &run, "owned\t", 1);
    fake.0.registry.borrow_mut()[1].1 = "renamed".to_string();
    let resumed = resume(&fake, &executor, &run);
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec!["distro-changed"]));
    assert_eq!(fake.0.registry.borrow().len(), 2);
}

#[test]
fn an_uncertain_run_stays_uncertain_until_it_is_settled() {
    let (_temp, fake) = Fake::new("still-uncertain");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.create_on_fail.set(true);
    fake.fail_next("distro");
    let run = apply(&fake, &executor, LAB).run.unwrap();
    *fake.0.registry_error.borrow_mut() = Some("x".into());
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Uncertain);
    let cancel = Cancel::default();
    cancel.cancel();
    let cancelled = executor.resume(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(cancelled.state, RunState::Uncertain);
    assert_eq!(executor.close(&run).unwrap().state, RunState::Closed);
}

#[test]
fn a_failed_reinstall_stays_uncertain_until_it_is_settled() {
    let (_temp, fake) = Fake::new("reinstall-uncertain");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    truncate_after(&state, &run, "owned\t", 1);
    fake.unregister(LAB);
    fake.0.create_on_fail.set(true);
    fake.fail_next("distro");
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Uncertain);
    let cancel = Cancel::default();
    cancel.cancel();
    let cancelled = executor.resume(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(cancelled.state, RunState::Uncertain);
    *fake.0.registry_error.borrow_mut() = Some("x".into());
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Uncertain);
    *fake.0.registry_error.borrow_mut() = None;
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "not-owned");
    assert_eq!(executor.close(&run).unwrap().state, RunState::Closed);
    assert_eq!(fake.0.registry.borrow().len(), 2, "the unclaimed distro is untouched");
}

#[test]
fn resuming_refuses_an_empty_guest_program() {
    let (_temp, fake) = Fake::new("empty-resume");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    let run = apply(&fake, &executor, LAB).run.unwrap();
    let result = executor.resume(&fake, &run, b"", &Cancel::default(), &mut |_| {});
    assert_eq!(result.unwrap_err().code, "guest-missing");
    assert_eq!(executor.runs().unwrap()[0].state, RunState::Partial);
}

#[test]
fn a_guest_program_that_was_not_delivered_is_not_run() {
    let (_temp, fake) = Fake::new("no-delivery");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.fail_next("delivery");
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["guest-delivery"]));
    assert_eq!(fake.conf_of(LAB), None);
    assert_eq!(resume(&fake, &executor, &outcome.run.unwrap()).state, RunState::Done);
}

// ---------------------------------------------------------------- the executor

#[test]
fn a_consented_plan_runs_in_order_and_finishes_done() {
    let (_temp, fake) = Fake::new("happy");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let outcome = apply_with(&fake, &executor, LAB, &Cancel::default(), &mut |event: &Event| {
        seen.borrow_mut().push(event.clone())
    });

    assert_eq!(outcome.state, RunState::Done);
    assert_eq!(
        events.borrow().iter().map(|e| format!("{e:?}")).collect::<Vec<_>>(),
        [
            "Started(\"wsl2\")",
            "Checked(\"wsl2\")",
            "Started(\"distro\")",
            "Checked(\"distro\")",
            "Started(\"linux-user\")",
            "Checked(\"linux-user\")",
            "Started(\"wsl-conf\")",
            "Checked(\"wsl-conf\")",
            "Started(\"distro-restart\")",
            "Checked(\"distro-restart\")",
        ]
    );
    // The exact commands, in order, with their runner mode. No shell, no surprises. The two
    // detection rounds (consent and re-plan) run the same four read-only probes first.
    assert_eq!(
        &fake.wsl_commands()[8..],
        [
            "readonly --version",
            "attached --install Ubuntu-26.04 --name wwm-lab --no-launch --version 2",
            "readonly --list --verbose",
            "attached --distribution wwm-lab",
            "readonly --distribution wwm-lab --exec /usr/bin/id -u",
            "readonly --distribution wwm-lab --exec /usr/bin/cat /etc/os-release",
            "stdin --distribution wwm-lab --user root --exec /usr/bin/install -D -m 0755 /dev/stdin /usr/local/lib/win-wsl-manager/wwm-guest",
            "stdin --distribution wwm-lab --user root --exec /usr/local/lib/win-wsl-manager/wwm-guest wwm-lab",
            "readonly --distribution wwm-lab --exec /usr/bin/cat /etc/wsl.conf",
            "attached --terminate wwm-lab",
            "readonly --distribution wwm-lab --exec /usr/bin/ps -p 1 -o comm=",
        ]
    );
    assert_eq!(fake.0.delivered.borrow()[LAB], GUEST);
    // The run owns the new distro and only it; the default distro is untouched.
    let registry = fake.0.registry.borrow().clone();
    assert_eq!(registry.len(), 2);
    assert_eq!(registry[0].0, fake.0.default.borrow().clone(), "DevTop is still the default");
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    // Ownership is durable before any check, and the GUIDs that existed before are recorded.
    let owned_at = journal.iter().position(|r| r[0] == "owned").unwrap();
    let checked_at = journal.iter().position(|r| r[0] == "checked" && r[1] == "1").unwrap();
    assert!(owned_at < checked_at, "ownership is durable before any check");
    let pre: Vec<&str> = journal.iter().filter(|r| r[0] == "pre").map(|r| r[1].as_str()).collect();
    assert_eq!(pre, ["aaaaaaaa-0001-0002-0003-000000000001"]);
    assert_eq!(journal.last().unwrap()[0], "end");
    assert_eq!(journal.last().unwrap()[1], "done");
    // The recorded answer points at the durable-core run, and systemd is on after the restart.
    let answer = journal.iter().find(|r| r[0] == "answer").unwrap();
    assert_eq!(answer[2], "applied");
    let g2_run = answer[3].clone();
    let g2 = Journal::read(&fake.g2_state(LAB).join("runs").join(&g2_run).join("journal")).unwrap();
    assert!(g2.iter().any(|record| record[0] == "plan" && record[1] == "wsl-conf"));
    // And no restart step was skipped.
    assert!(journal.iter().all(|r| r[0] != "skipped"));
    // Ownership was re-verified before every later command that names the distro (D5).
    assert_eq!(fake.registry_reads(), 15, "apply + distro pre/refresh/post + three verifications");
}

#[test]
fn the_journal_records_results_and_never_command_output() {
    let (_temp, fake) = Fake::new("journal");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan_id = consented_plan_id(&fake, LAB);
    let outcome = {
        let result = executor.apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {});
        outcome(result)
    };
    let run = outcome.run.unwrap();
    let text = journal_text(&_temp.0.join("state"), &run);
    for secret in [
        "VERSION_ID",
        "PRETTY_NAME",
        "systemd=true",
        "microsoft-standard",
        &format!("{}/fs", _temp.0.display()),
    ] {
        assert!(!text.contains(secret), "journal leaks output: {secret}");
    }
    // What is recorded: steps, commands, exit codes, consent, results.
    let journal = records(&_temp.0.join("state"), &run);
    let begin = &journal[0];
    assert_eq!(begin[0], "begin");
    assert_eq!(begin[1], "host-1");
    assert_eq!(begin[2], plan_id, "the consented plan id is recorded");
    assert_eq!(begin[4], LAB);
    let exits: Vec<&Vec<String>> = journal.iter().filter(|r| r[0] == "exit").collect();
    assert_eq!(exits.len(), 5, "every command's exit code (the platform step runs none)");
    assert!(exits.iter().all(|r| r[3] == "0"));
    let run_ids: Vec<_> = executor.runs().unwrap();
    assert_eq!(run_ids.len(), 1);
    assert_eq!(run_ids[0].state, RunState::Done);
    assert_eq!(run_ids[0].distro, LAB);
}

#[test]
fn a_stale_consent_is_refused_before_anything_is_created() {
    let (_temp, fake) = Fake::new("stale");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let other_plan = consented_plan_id(&fake, "wwm-other");
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &other_plan, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert!(executor.runs().unwrap().is_empty(), "no run was created");
    assert!(
        !fake.wsl_commands().iter().any(|line| line.starts_with("attached") || line.starts_with("stdin")),
        "no step command ran"
    );
}

#[test]
fn a_blocked_plan_is_refused() {
    let (_temp, fake) = Fake::new("blocked");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan_id = consented_plan_id(&fake, DEVTOP);
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", DEVTOP, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "plan-blocked");
    assert!(executor.runs().unwrap().is_empty());
    // DevTop is never touched.
    assert!(
        !fake.wsl_commands().iter().any(|line| line.starts_with("attached") || line.starts_with("stdin"))
    );
}

#[test]
fn an_unreadable_registry_refuses_the_apply() {
    let (_temp, fake) = Fake::new("registry");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    *fake.0.registry_error.borrow_mut() = Some("access denied".to_string());
    let plan_id = consented_plan_id(&fake, LAB);
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "registry-unreadable");
    assert!(executor.runs().unwrap().is_empty());
}

#[test]
fn a_name_that_is_only_in_the_registry_is_refused() {
    let (_temp, fake) = Fake::new("registry-only");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.registry.borrow_mut().push(("bbbbbbbb-0001-0002-0003-000000000002".to_string(), LAB.to_string()));
    fake.0.hidden.borrow_mut().insert(LAB.to_string());
    let plan_id = consented_plan_id(&fake, LAB);
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "distro-exists");
    assert!(executor.runs().unwrap().is_empty());
}

#[test]
fn an_interrupted_run_blocks_the_next_apply_until_it_is_settled() {
    let (_temp, fake) = Fake::new("unsettled");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    // The first run is cancelled after the platform check, so the distro does not exist yet.
    let cancel = Cancel::default();
    let outcome = apply_with(&fake, &executor, LAB, &cancel, &mut |event| {
        if matches!(event, Event::Checked(step) if step == "wsl2") {
            cancel.cancel();
        }
    });
    assert_eq!(outcome.state, RunState::Cancelled);
    let run = outcome.run.unwrap();
    // A crash right after the first step started leaves the run interrupted.
    truncate_after(&_temp.0.join("state"), &run, "started\t0", 1);
    let plan_id = consented_plan_id(&fake, "wwm-other");
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", "wwm-other", &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "unfinished-run");
    // Resuming settles it, and then a new apply is accepted.
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Done);
    let second = apply(&fake, &executor, "wwm-other");
    assert_eq!(second.state, RunState::Done);
    assert_ne!(second.run.unwrap(), run);
}

#[test]
fn a_crash_after_the_ownership_record_resumes_with_checks_only() {
    let (_temp, fake) = Fake::new("crash-owned");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let outcome = apply(&fake, &executor, LAB);
    let run = outcome.run.unwrap();
    truncate_after(&_temp.0.join("state"), &run, "owned", 1);
    let installs_before = fake
        .wsl_commands()
        .iter()
        .filter(|line| line.contains("--install Ubuntu-26.04"))
        .count();
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Done);
    // The install is never repeated once the distro is owned (D6).
    let installs_after = fake
        .wsl_commands()
        .iter()
        .filter(|line| line.contains("--install Ubuntu-26.04"))
        .count();
    assert_eq!(installs_before, 1);
    assert_eq!(installs_after, 1);
    // The run ends owning the same distro.
    let journal = records(&_temp.0.join("state"), &run);
    assert_eq!(journal.iter().filter(|r| r[0] == "owned").count(), 1);
}

#[test]
fn a_crash_before_the_install_command_runs_it_again() {
    let (_temp, fake) = Fake::new("crash-install");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    // The first attempt fails at the distro step (a transient failure, not a real one).
    fake.fail_next("distro");
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Partial);
    let run = outcome.run.unwrap();
    // The crash cut happens before the exit was ever written: the journal ends at `started`.
    truncate_after(&_temp.0.join("state"), &run, "started\t1", 1);
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Done);
    let installs = fake.wsl_commands().iter().filter(|line| line.contains("--install Ubuntu-26.04")).count();
    assert_eq!(installs, 2, "the distro install ran again after the crash");
}

/// The install ran but the crash came before the ownership record: the name now belongs to a
/// distro this run does not own, so nothing is adopted (D5).
#[test]
fn a_crash_after_the_install_command_leaves_the_run_uncertain() {
    let (_temp, fake) = Fake::new("crash-exit");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    // The install fails but WSL created the distro anyway; the run answers `uncertain`.
    fake.fail_next("distro");
    fake.0.create_on_fail.set(true);
    let outcome = apply(&fake, &executor, LAB);
    let run = outcome.run.unwrap();
    truncate_after(&_temp.0.join("state"), &run, "exit\t1\t0", 1);
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Uncertain);
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    assert!(journal.iter().all(|r| r[0] != "owned"), "nothing is adopted");
    // No later command touched the distro.
    let commands = fake.wsl_commands();
    assert!(!commands.iter().any(|line| line.contains("--distribution")));
    assert!(!commands.iter().any(|line| line.contains("--terminate")));
    // It stays uncertain on every resume while the unclaimed distro exists (D6).
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Uncertain);
}

#[test]
fn a_crash_between_the_guest_commands_asks_the_guest_again() {
    let (_temp, fake) = Fake::new("crash-guest");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let outcome = apply(&fake, &executor, LAB);
    let run = outcome.run.unwrap();
    // The delivery ran, the guest did not answer yet.
    truncate_after(&_temp.0.join("state"), &run, "exit\t3\t0", 1);
    let deliveries = fake
        .wsl_commands()
        .iter()
        .filter(|line| line.contains("/usr/bin/install"))
        .count();
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Done);
    let again = fake.wsl_commands().iter().filter(|line| line.contains("/usr/bin/install")).count();
    assert_eq!(again, deliveries + 1, "the guest commands run again to collect the answer");
    assert!(fake.wsl_commands().iter().any(|line| line.contains("--terminate")), "the restart still runs");
}

#[test]
fn a_crash_after_the_guest_answer_does_not_repeat_the_guest() {
    let (_temp, fake) = Fake::new("crash-answer");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let outcome = apply(&fake, &executor, LAB);
    let run = outcome.run.unwrap();
    truncate_after(&_temp.0.join("state"), &run, "answer\t3", 1);
    let guest_runs = fake
        .wsl_commands()
        .iter()
        .filter(|line| line.contains(guest::GUEST_INSTALL_PATH) && !line.contains("/usr/bin/install"))
        .count();
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Done);
    let guest_runs_after = fake
        .wsl_commands()
        .iter()
        .filter(|line| line.contains(guest::GUEST_INSTALL_PATH) && !line.contains("/usr/bin/install"))
        .count();
    assert_eq!(guest_runs, guest_runs_after, "the answer is already recorded");
    // The step is not run again, only checked and finished.
    let deliveries = fake.wsl_commands().iter().filter(|line| line.contains("/usr/bin/install")).count();
    assert_eq!(deliveries, 1);
}

/// A distro with the planned name appeared but this run does not own it: `uncertain`, never
/// adopted, never changed, never removed; only `close` settles it (D5, D12).
#[test]
fn an_unowned_distro_is_never_adopted_and_close_settles_the_run() {
    let (_temp, fake) = Fake::new("unowned");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.fail_next("distro");
    fake.0.create_on_fail.set(true);
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Uncertain);
    assert_eq!(outcome.problems[0].code, "distro-unowned");
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    assert!(journal.iter().all(|r| r[0] != "owned"));
    assert_eq!(journal.last().unwrap()[1], "uncertain");
    // Nothing else ran: no window, no guest, no restart. DevTop is untouched.
    let commands = fake.wsl_commands();
    assert!(!commands.iter().any(|line| line.contains("--distribution")));
    assert!(!commands.iter().any(|line| line.contains("--terminate")));
    assert!(fake.conf_of(DEVTOP).is_none() || fake.systemd_enabled(DEVTOP) == false);
    // Removal refuses: nothing is owned (D11).
    let error = executor.removal(&fake, &run).unwrap_err();
    assert_eq!(error.code, "not-owned");
    // The run blocks a new apply until the user settles it by hand (D12).
    let plan_id = consented_plan_id(&fake, "wwm-other");
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", "wwm-other", &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "unfinished-run");
    // Close ends the run without touching anything (D12).
    let closed = executor.close(&run).unwrap();
    assert_eq!(closed.state, RunState::Closed);
    let error = executor.close(&run).unwrap_err();
    assert_eq!(error.code, "not-closable");
    // And a new apply is accepted again.
    let second = apply(&fake, &executor, "wwm-other");
    assert_eq!(second.state, RunState::Done);
}

#[test]
fn a_name_moved_to_another_guid_refuses_the_following_commands() {
    let (_temp, fake) = Fake::new("moved");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let events = Rc::new(RefCell::new(None));
    let seen = events.clone();
    let cancel = Cancel::default();
    let outcome = apply_with(&fake, &executor, LAB, &cancel, &mut |event| {
        if matches!(event, Event::Checked(step) if step == "distro") {
            cancel.cancel();
            *seen.borrow_mut() = Some(event.clone());
        }
    });
    assert_eq!(outcome.state, RunState::Cancelled);
    // The user registered another distro under the same name; the owned one is gone.
    fake.rename_to_new_guid(LAB);
    let resumed = resume(&fake, &executor, &outcome.run.unwrap());
    assert_eq!(resumed.state, RunState::Partial);
    assert_eq!(resumed.problems[0].step, "linux-user");
    assert_eq!(resumed.problems[0].code, "distro-changed");
    // The engine never removed anything itself, and DevTop is untouched.
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--unregister")));
    assert_eq!(fake.0.registry.borrow()[0].0, fake.0.default.borrow().clone());
}

/// The window's exit code is ignored; the checks decide (D8). A default user that is still root
/// leaves the run partial, and resuming opens the window again.
#[test]
fn a_root_default_user_leaves_the_run_partial_until_the_user_is_created() {
    let (_temp, fake) = Fake::new("root-user");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    fake.0.windows.borrow_mut().push_back(Window::CreateUser(1000));
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Partial);
    assert_eq!(outcome.problems[0].code, "still-root");
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    // The window's exit code was recorded, but the checks decided.
    assert!(journal.iter().any(|r| r[0] == "exit" && r[1] == "2"));
    assert_eq!(journal.last().unwrap()[1], "partial");
    // Resuming with the same answer opens the window again and stays partial.
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Partial);
    let windows = fake.wsl_commands().iter().filter(|line| line.as_str() == "attached --distribution wwm-lab").count();
    assert_eq!(windows, 2, "the window opened again on resume");
    // The third queued action creates the user, so the next resume finishes the run.
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
    let windows = fake.wsl_commands().iter().filter(|line| line.as_str() == "attached --distribution wwm-lab").count();
    assert_eq!(windows, 3, "the window opened three times");
}

/// systemd was already enabled when the distro was created: the guest answers kept and the
/// restart is recorded as skipped (D10).
#[test]
fn a_kept_answer_skips_the_restart() {
    let (_temp, fake) = Fake::new("kept");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    *fake.0.preenabled_conf.borrow_mut() = Some("[boot]\nsystemd=true\n".to_string());
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Done);
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    let answer = journal.iter().find(|r| r[0] == "answer").unwrap();
    assert_eq!(answer[2], "kept");
    let skipped = journal.iter().find(|r| r[0] == "skipped").unwrap();
    assert_eq!(skipped[1], "4", "the restart step is the skipped one");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--terminate")));
    // The run is done and removable: the owned distro is still under the same name.
    let removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(removal.distro(), LAB);
}

/// A `[boot]` section with another intent: the guest answers review, the run stops as partial
/// without writing, and resuming after the user fixes the file finishes the run (D9).
#[test]
fn a_review_answer_stops_the_run_without_writing() {
    let (_temp, fake) = Fake::new("review");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    *fake.0.preenabled_conf.borrow_mut() = Some("[boot]\nsystemd=false\n".to_string());
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Partial);
    assert_eq!(outcome.problems[0].code, "review");
    assert_eq!(fake.conf_of(LAB).as_deref(), Some("[boot]\nsystemd=false\n"), "nothing was written");
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    let journal = records(state, &run);
    assert_eq!(journal.iter().find(|r| r[0] == "answer").unwrap()[2], "review");
    assert_eq!(journal.last().unwrap()[1], "partial");
    // The user fixes the file by hand; the guest then answers kept and the restart is skipped.
    fs::write(fake.distro_root(LAB).join("etc/wsl.conf"), "[boot]\nsystemd=true\n").unwrap();
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--terminate")));
}

/// An unreadable config makes the guest answer `error read-conf`; the run stops as partial
/// with the guest's code, and resumes once the file is readable again (D9).
#[test]
fn a_guest_error_stops_the_run_with_the_guest_code() {
    let (_temp, fake) = Fake::new("guest-error");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.windows.borrow_mut().push_back(Window::ExitRoot);
    fake.0.windows.borrow_mut().push_back(Window::CreateUser(1000));
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Partial, "the first window left root as the default");
    let run = outcome.run.unwrap();
    // The user breaks the config before the guest step runs.
    let conf = fake.distro_root(LAB).join("etc/wsl.conf");
    fs::create_dir(&conf).unwrap();
    let resumed = resume(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::Partial);
    assert_eq!(resumed.problems[0].code, "read-conf");
    let journal = records(&_temp.0.join("state"), &run);
    let answer = journal.iter().filter(|r| r[0] == "answer").last().unwrap();
    assert_eq!(answer[2], "error");
    assert_eq!(answer[3], "read-conf");
    // Once the file is readable the guest applies the block and the run finishes.
    fs::remove_dir(&conf).unwrap();
    fs::write(&conf, "[user]\ndefault=a\n").unwrap();
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
}

#[test]
fn a_garbage_guest_answer_stops_the_run_and_never_reaches_the_journal() {
    let (_temp, fake) = Fake::new("guest-garbage");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    fake.0.garbage_answer.set(true);
    let outcome = apply(&fake, &executor, LAB);
    assert_eq!(outcome.state, RunState::Partial);
    assert_eq!(outcome.problems[0].code, "guest-answer");
    let run = outcome.run.unwrap();
    let text = journal_text(&_temp.0.join("state"), &run);
    assert!(!text.contains("hello, I am not the guest"), "output never reaches the journal");
    assert!(records(&_temp.0.join("state"), &run).iter().all(|r| r[0] != "answer"));
    // Resuming asks the guest again; with the garbage gone the run finishes.
    fake.0.garbage_answer.set(false);
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
}

#[test]
fn removal_describes_and_removes_only_the_owned_distro() {
    let (_temp, fake) = Fake::new("removal");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let result = apply(&fake, &executor, LAB);
    let run = result.run.unwrap();
    let owned = records(&_temp.0.join("state"), &run).iter().find(|r| r[0] == "owned").unwrap()[1].clone();
    let removal: Removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(removal.distro(), LAB);
    assert_eq!(removal.guid(), owned);
    assert_eq!(
        removal.command,
        [r"C:\Windows\System32\wsl.exe".to_string(), "--unregister".to_string(), LAB.to_string()]
    );
    assert!(removal.describe().contains("--unregister wwm-lab"));
    assert!(removal.describe().contains(&owned));
    let commands_before = fake.wsl_commands().len();
    let done = apply_remove(&executor, &fake, &removal);
    assert_eq!(done.state, RunState::Removed);
    assert!(!fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "only the owned distro");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == DEVTOP), "DevTop stays");
    assert!(fake.distro_root(LAB).join("etc/wsl.conf").metadata().is_err(), "the distro fs is gone");
    assert!(fake.g2_state(LAB).metadata().is_err(), "the durable-core journal inside is gone too");
    assert!(fake.wsl_commands().iter().skip(commands_before).any(|line| line.contains("--unregister wwm-lab")));
    // Removing again is idempotent when the GUID is gone (D11).
    let again = apply_remove(&executor, &fake, &removal);
    assert_eq!(again.state, RunState::Removed);
    assert_eq!(fake.wsl_commands().iter().filter(|l| l.contains("--unregister")).count(), 1);
}

#[test]
fn removal_refuses_when_the_name_no_longer_belongs_to_the_owned_distro() {
    let (_temp, fake) = Fake::new("removal-refusal");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let result = apply(&fake, &executor, LAB);
    let run = result.run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    // The name now belongs to another distro: refuse, and remove nothing.
    fake.rename_to_new_guid(LAB);
    let error = executor.remove(&fake, &removal, &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "distro-changed");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "nothing was removed");
    let error = executor.removal(&fake, &run).unwrap_err();
    assert_eq!(error.code, "distro-changed");
}

/// The distro the engine runs in is never removed (D11).
#[test]
fn the_engine_distro_is_never_removed() {
    let (_temp, fake) = Fake::new("engine-distro");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let result = apply(&fake, &executor, LAB);
    let run = result.run.unwrap();
    *fake.0.env_distro.borrow_mut() = LAB.to_string();
    let error = executor.removal(&fake, &run).unwrap_err();
    assert_eq!(error.code, "running-distro");
    let removal = {
        *fake.0.env_distro.borrow_mut() = DEVTOP.to_string();
        executor.removal(&fake, &run).unwrap()
    };
    *fake.0.env_distro.borrow_mut() = LAB.to_string();
    let error = executor.remove(&fake, &removal, &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "running-distro");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "nothing was removed");
}

/// A failed removal is `removal-incomplete`, can be retried, and blocks a new apply until done
/// (D11, D12).
#[test]
fn a_failed_removal_is_retried_and_blocks_the_apply_until_done() {
    let (_temp, fake) = Fake::new("removal-retry");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let result = apply(&fake, &executor, LAB);
    let run = result.run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    fake.fail_next("unregister");
    let partial = apply_remove(&executor, &fake, &removal);
    assert_eq!(partial.state, RunState::RemovalIncomplete);
    assert_eq!(partial.problems[0].code, "removal-incomplete");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
    // An unfinished removal blocks a new apply.
    let plan_id = consented_plan_id(&fake, "wwm-other");
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", "wwm-other", &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "unfinished-run");
    // Retrying finishes it.
    let done = apply_remove(&executor, &fake, &removal);
    assert_eq!(done.state, RunState::Removed);
    assert!(!fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
    // And a new apply is accepted again.
    let next = outcome(executor.apply(&fake, &Catalog::builtin(), "wsl-base", "wwm-other", &plan_id, GUEST, &Cancel::default(), &mut |_| {}));
    assert_eq!(next.state, RunState::Done);
}

#[test]
fn cancellation_stops_between_steps_and_resume_continues() {
    let (_temp, fake) = Fake::new("cancel");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let cancel = Cancel::default();
    let outcome = apply_with(&fake, &executor, LAB, &cancel, &mut |event| {
        if matches!(event, Event::Checked(step) if step == "linux-user") {
            cancel.cancel();
        }
    });
    assert_eq!(outcome.state, RunState::Cancelled);
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("/usr/bin/install")), "the guest never ran");
    let run = outcome.run.unwrap();
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
    let journal = records(&_temp.0.join("state"), &run);
    assert_eq!(journal.last().unwrap()[1], "done");
}

#[test]
fn a_damaged_journal_is_refused() {
    let (_temp, fake) = Fake::new("damage");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let outcome = apply(&fake, &executor, LAB);
    let run = outcome.run.unwrap();
    // Corrupt a middle record: the checksum no longer matches.
    damage_record(&_temp.0.join("state"), &run, 3);
    let error = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "journal-corrupt");
    assert!(executor.runs().is_err(), "a damaged journal is never guessed around");
}

#[test]
fn altered_steps_are_detected_as_plan_changed() {
    let (_temp, fake) = Fake::new("altered");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let cancel = Cancel::default();
    let outcome = apply_with(&fake, &executor, LAB, &cancel, &mut |event| {
        if matches!(event, Event::Checked(step) if step == "distro") {
            cancel.cancel();
        }
    });
    assert_eq!(outcome.state, RunState::Cancelled);
    let run = outcome.run.unwrap();
    let state = &_temp.0.join("state");
    // Tamper with a check of the linux-user step, keeping a valid checksum.
    let index = records(state, &run).iter().position(|r| r[0] == "check").unwrap();
    let mut fields = records(state, &run)[index].clone();
    let last = fields.len() - 1;
    fields[last] = "exactly|systemd".to_string();
    rewrite_record(state, &run, index, &fields);
    let error = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "plan-changed");
}

#[test]
fn the_store_lock_refuses_a_second_operation() {
    let (_temp, fake) = Fake::new("lock");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let _lock = Store::open(&_temp.0.join("state")).unwrap().lock().unwrap();
    let plan_id = consented_plan_id(&fake, LAB);
    let error = executor
        .apply(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "locked");
}

// ---------------------------------------------------------------- preserve existing Linux path

#[test]
fn existing_linux_apply_keeps_attached_prompt_and_never_uses_console() {
    let (_temp, fake) = Fake::new("linux-preserve");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let run = apply(&fake, &executor, LAB).run.unwrap();
    assert!(fake.wsl_commands().iter().any(|line| line == "attached --distribution wwm-lab"));
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("console")));
    let journal = records(&state, &run);
    assert!(journal.iter().any(|r| r[0] == "plan" && r[3] == "attached"));
    assert!(journal.iter().all(|r| r[0] != "plan" || r[3] != "console"));
}

// ---------------------------------------------------------------- native Windows apply

#[test]
fn native_windows_preview_and_apply_prompt_in_console_and_own_only_the_new_guid() {
    let (_temp, fake) = windows_fake("win-happy");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(plan.steps.iter().map(|s| s.id).collect::<Vec<_>>(), ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"]);
    let cancel = Cancel::default();
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(first.state, RunState::Cancelled);
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("console")));
    let run = first.run.unwrap();
    let done = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(done.state, RunState::Done);
    let commands = fake.wsl_commands();
    assert_eq!(commands.iter().filter(|line| *line == "console --distribution wwm-lab").count(), 1, "{commands:?}");
    assert!(!commands.iter().any(|line| line == "attached --distribution wwm-lab"), "the user prompt is not plain stdio");
    assert!(commands.iter().any(|line| line.contains("--install Ubuntu-26.04 --name wwm-lab")));
    let registry = fake.0.registry.borrow().clone();
    assert_eq!(registry.len(), 2);
    assert_eq!(registry[0].0, fake.0.default.borrow().clone(), "the default distro stays");
    let journal = records(&state, &run);
    let pre: Vec<&str> = journal.iter().filter(|r| r[0] == "pre").map(|r| r[1].as_str()).collect();
    assert_eq!(pre, [registry[0].0.as_str()]);
    let owned = journal.iter().find(|r| r[0] == "owned").unwrap();
    assert_eq!(owned[1], registry[1].0);
    assert!(journal.iter().any(|r| r[0] == "plan" && r[3] == "console"), "the console mode is journalled");
    assert_eq!(journal.last().unwrap()[1], "done");
}

#[test]
fn native_windows_apply_refuses_a_wrong_or_changed_plan_before_any_state_change() {
    let (_temp, fake) = windows_fake("win-stale");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    for other in [None, Some("wwm-other")] {
        let plan_id = other.map(|name| windows_preview(&fake, name).plan_id()).unwrap_or_else(|| "0000".into());
        let error = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code, "authorization-stale", "{other:?}");
        assert!(executor.runs().unwrap().is_empty());
        assert!(state_commands(&fake).is_empty(), "refused before any state change");
    }
    let plan = windows_preview(&fake, LAB);
    let other = fake.register("wwm-other");
    *fake.0.default.borrow_mut() = other;
    let error = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "authorization-stale", "a changed default changes the plan");
    assert!(state_commands(&fake).is_empty());
}

#[test]
fn native_windows_apply_blocks_occupied_names_contradictions_and_missing_registry() {
    for (case, setup, blocker) in [
        ("occupied", 0, "distro-exists"),
        ("contradiction", 1, "wsl-unknown"),
        ("registry", 2, "registry-unreadable"),
    ] {
        let (_temp, fake) = windows_fake(&format!("win-{case}"));
        match setup {
            0 => {
                fake.register(LAB);
            }
            1 => fake.0.wsl_installed.set(false),
            _ => *fake.0.registry_error.borrow_mut() = Some("access denied".into()),
        }
        let plan = windows_preview(&fake, LAB);
        assert!(plan.problems.iter().any(|p| p.code == blocker), "{case}: {:?}", plan.problems);
        if case == "contradiction" {
            assert!(plan.problems.iter().all(|p| !p.detail.contains("too old")), "{:?}", plan.problems);
        }
        assert!(plan.steps.is_empty());
        let executor = Executor::open(&_temp.0.join("state")).unwrap();
        let error = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code, "plan-blocked", "{case}");
        assert!(error.detail.contains(blocker), "{case}: {error}");
        assert!(executor.runs().unwrap().is_empty());
        assert!(state_commands(&fake).is_empty(), "{case}: refused before any state change");
    }
    let (_temp, fake) = windows_fake("win-absent-registry");
    fake.0.wsl_installed.set(false);
    *fake.0.registry_error.borrow_mut() = Some("access denied".into());
    let plan = windows_preview(&fake, LAB);
    assert_eq!(plan.problems.iter().map(|p| p.code).collect::<Vec<_>>(), ["registry-unreadable"]);
    let (_temp, fake) = Fake::new("win-not-native");
    assert_eq!(preview_windows(&fake, &Catalog::builtin(), "wsl-base", LAB).unwrap_err().code, "not-native-windows");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let error = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, "x", GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "plan-blocked");
    assert!(error.detail.contains("not-native-windows"));
    assert!(executor.runs().unwrap().is_empty());
    assert!(state_commands(&fake).is_empty());
}

#[test]
fn native_windows_apply_never_adopts_a_distro_from_an_unclean_install() {
    let (_temp, fake) = windows_fake("win-unowned");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    fake.fail_next("distro");
    fake.0.create_on_fail.set(true);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Uncertain, vec!["distro-unowned"]));
    let run = outcome.run.unwrap();
    let journal = records(&state, &run);
    assert!(journal.iter().all(|r| r[0] != "owned"), "nothing is adopted");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--distribution") || line.contains("--terminate")));
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "not-owned");
    assert_eq!(fake.0.registry.borrow()[0].0, fake.0.default.borrow().clone());
}

#[test]
fn native_windows_platform_only_install_waits_for_a_manual_restart_and_replan() {
    let (_temp, fake) = windows_fake("win-platform");
    fake.0.wsl_installed.set(false);
    fake.0.registry.borrow_mut().clear();
    fake.0.version_ok.set(false);
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(plan.steps.iter().map(|s| s.id).collect::<Vec<_>>(), ["wsl2"]);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let run = outcome.run.unwrap();
    let commands = fake.wsl_commands();
    assert!(commands.iter().any(|line| line.contains("--install --no-distribution")));
    assert!(!commands.iter().any(|line| line.contains("--install Ubuntu-26.04")));
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.contains("--install --no-distribution")).count(), 1);
    fake.0.version_ok.set(true);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert!(fake.0.registry.borrow().is_empty());
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--install Ubuntu-26.04")));
    let next = windows_preview(&fake, LAB);
    assert!(next.steps.iter().any(|step| step.id == "distro"));
}

#[test]
fn native_windows_platform_install_is_elevated_and_persisted_across_resume() {
    let (_temp, fake) = windows_platform_fake("win-elevated");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert_eq!(plan.steps.iter().map(|step| step.id).collect::<Vec<_>>(), ["wsl2"]);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let run = outcome.run.unwrap();
    let commands = fake.wsl_commands();
    assert_eq!(
        commands.iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(),
        1,
        "{commands:?}"
    );
    assert!(!commands.iter().any(|line| line.starts_with("attached --install")), "{commands:?}");
    let journal = records(&state, &run);
    assert!(
        journal.iter().any(|r| r[0] == "plan" && r[1] == "0" && r[3] == "elevated"),
        "the elevated mode is journalled: {journal:?}"
    );
    // A manual restart rechecks without repeating the elevated command.
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(), 1);
    fake.0.version_ok.set(true);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(), 1);
}

#[test]
fn generic_resume_and_cli_refuse_elevated_journal_before_changing_state() {
    let (_temp, fake) = windows_platform_fake("elevated-generic-refusal");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let run = outcome.run.unwrap();
    let journal_before = fs::read(journal_path(&state, &run)).unwrap();
    let commands_before = fake.wsl_commands().len();

    let error = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "native-resume-required", "{error}");
    assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), journal_before);
    assert_eq!(fake.wsl_commands().len(), commands_before, "generic resume ran nothing");

    let (code, out, err) = cli(&fake, &state, &["--resume", &run]);
    assert_eq!(code, 1, "{out} {err}");
    assert_eq!(out, "");
    assert!(err.contains("native-resume-required"), "{err}");
    assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), journal_before);
    assert_eq!(fake.wsl_commands().len(), commands_before, "CLI resume ran nothing");

    // Only the explicit native opt-in continues the run, rechecking without repeating.
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(), 1);
    assert_eq!(records(&state, &run).iter().filter(|r| r[0] == "resume").count(), 1);
    fake.0.version_ok.set(true);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(), 1);
}

#[test]
fn ambiguous_elevated_failures_are_persisted_and_never_relaunch_after_reload() {
    for (case, error_value, code) in [
        (
            "missing",
            ElevatedError::ambiguous(None, "the elevated process handle is missing after launch"),
            "-",
        ),
        (
            "wait",
            ElevatedError::ambiguous(Some(6), "waiting for the elevated process failed (error 6)"),
            "6",
        ),
        (
            "exit",
            ElevatedError::ambiguous(Some(5), "the elevated process exit code could not be read (error 5)"),
            "5",
        ),
        (
            "timeout",
            ElevatedError::ambiguous(Some(258), "waiting for the elevated process timed out (error 258)"),
            "258",
        ),
    ] {
        let (_temp, fake) = windows_platform_fake(&format!("ambiguous-{case}"));
        let message = error_value.detail.clone();
        *fake.0.elevation_error.borrow_mut() = Some(error_value);
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let error = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code, "elevation-ambiguous", "{case}: {error}");
        assert!(error.detail.contains(&message), "{case}: {error}");
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}");
        let run = executor.runs().unwrap()[0].id.clone();
        let journal = records(&state, &run);
        assert!(
            journal.iter().any(|r| r[0] == "elevated" && r[2] == "ambiguous" && r[3] == code),
            "{case}: ambiguity and code are durable: {journal:?}"
        );
        assert!(!journal_text(&state, &run).contains(&message), "{case}: detail is not journalled");
        // Reload from disk: resuming only rechecks, never launches a second installer.
        let reloaded = Executor::open(&state).unwrap();
        let resumed = resume_native(&fake, &reloaded, &run);
        assert_eq!(resumed.state, RunState::PendingRestart, "{case}");
        assert_eq!(codes(&resumed), vec!["elevation-ambiguous"], "{case}");
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}: no second installer");
        fake.0.version_ok.set(true);
        assert_eq!(resume_native(&fake, &reloaded, &run).state, RunState::Done, "{case}");
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}: still no second installer");
    }
}

#[test]
fn stale_nonzero_exit_never_allows_a_third_elevated_install() {
    for (case, interruption) in [("timeout", false), ("interruption", true)] {
        let (_temp, fake) = windows_platform_fake(&format!("stale-exit-{case}"));
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        fake.fail_next("platform");
        let first = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap();
        assert_eq!(first.state, RunState::Partial, "{case}: first nonzero exit");
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}");
        let run = first.run.unwrap();
        *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(
            Some(258),
            "waiting for the elevated process timed out (error 258)",
        ));
        let error = executor
            .resume_windows(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code, "elevation-ambiguous", "{case}");
        assert_eq!(fake.0.elevation_calls.get(), 2, "{case}");
        if interruption {
            truncate_after(&state, &run, "elevated\t0\tdispatched", 2);
        }
        let reloaded = Executor::open(&state).unwrap();
        for attempt in 0..2 {
            let resumed = resume_native(&fake, &reloaded, &run);
            assert_eq!(resumed.state, RunState::PendingRestart, "{case} attempt {attempt}");
            assert_eq!(codes(&resumed), vec!["elevation-ambiguous"], "{case} attempt {attempt}");
            assert_eq!(fake.0.elevation_calls.get(), 2, "{case} attempt {attempt}: no third installer");
        }
        fake.0.version_ok.set(true);
        assert_eq!(resume_native(&fake, &reloaded, &run).state, RunState::Done, "{case}");
        assert_eq!(fake.0.elevation_calls.get(), 2, "{case}: still no third installer");
    }
}

#[test]
fn interrupted_elevated_dispatch_is_persisted_ambiguous_and_only_rechecks() {
    let (_temp, fake) = windows_platform_fake("interrupted-elevated-dispatch");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(
        Some(258),
        "waiting for the elevated process timed out (error 258)",
    ));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    // Crash right after dispatch, before any outcome record was written.
    truncate_after(&state, &run, "elevated\t0\tdispatched", 1);
    assert_eq!(fake.0.elevation_calls.get(), 1);
    let reloaded = Executor::open(&state).unwrap();
    let resumed = resume_native(&fake, &reloaded, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(codes(&resumed), vec!["elevation-ambiguous"]);
    assert_eq!(fake.0.elevation_calls.get(), 1, "never a second installer");
    assert!(records(&state, &run).iter().any(|r| r[0] == "elevated" && r[2] == "ambiguous"));
    fake.0.version_ok.set(true);
    assert_eq!(resume_native(&fake, &reloaded, &run).state, RunState::Done);
    assert_eq!(fake.0.elevation_calls.get(), 1, "still never a second installer");
}

#[test]
fn reordered_elevated_args_are_rejected_without_journal_or_host_changes() {
    let (_temp, fake) = windows_platform_fake("reordered-elevated-args");
    let state = _temp.0.join("state");
    let commands = [(
        "elevated",
        vec![
            r"C:\Windows\System32\wsl.exe".to_string(),
            "--no-distribution".to_string(),
            "--install".to_string(),
        ],
    )];
    let run = craft_single_step_journal(&state, "wsl2", &commands);
    let journal_before = fs::read(journal_path(&state, &run)).unwrap();
    let log_before = fake.wsl_commands();
    let executor = Executor::open(&state).unwrap();
    let error = executor
        .resume_windows(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "journal-corrupt", "{error}");
    assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), journal_before);
    assert_eq!(fake.wsl_commands(), log_before);
    assert_eq!(fake.0.elevation_calls.get(), 0);
}

#[test]
fn native_windows_elevation_failures_are_not_success_and_only_retry_on_explicit_resume() {
    for (case, error_value, message) in [
        (
            "declined",
            ElevatedError::not_launched(Some(1223), "elevation was declined"),
            "elevation was declined",
        ),
        (
            "launch",
            ElevatedError::not_launched(Some(2), "could not start the elevated WSL install (error 2)"),
            "could not start the elevated WSL install (error 2)",
        ),
    ] {
        let (_temp, fake) = windows_platform_fake(&format!("win-elevation-{case}"));
        *fake.0.elevation_error.borrow_mut() = Some(error_value);
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let error = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code, "command-failed", "{case}");
        assert!(error.detail.contains(message), "{case}: {error}");
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}");
        assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{case}");
        assert_eq!(fake.0.registry.borrow().len(), 0, "{case}: nothing was installed");
        let runs = executor.runs().unwrap();
        assert_eq!(runs.len(), 1, "{case}");
        assert_eq!(runs[0].state, RunState::Interrupted, "{case}");
        let journal = records(&state, &runs[0].id);
        assert!(
            journal.iter().any(|r| r[0] == "elevated" && r[2] == "not-launched"),
            "{case}: not-launched is durable: {journal:?}"
        );
        // No automatic retry happened. An explicit native resume after reload may try again.
        let run = runs[0].id.clone();
        let reloaded = Executor::open(&state).unwrap();
        let resumed = resume_native(&fake, &reloaded, &run);
        assert_eq!(resumed.state, RunState::PendingRestart, "{case}");
        assert_eq!(fake.0.elevation_calls.get(), 2, "{case}: explicit resume retried");
        let commands = fake.wsl_commands();
        assert_eq!(
            commands.iter().filter(|line| line.as_str() == "elevated --install --no-distribution").count(),
            1,
            "{case}: {commands:?}"
        );
        assert!(!commands.iter().any(|line| line.starts_with("attached --install")), "{case}: {commands:?}");
    }
}

#[test]
fn native_windows_elevates_only_the_platform_install_never_other_steps_or_removal() {
    let (_temp, fake) = windows_fake("win-no-other-elevation");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Done);
    let run = outcome.run.unwrap();
    let journal = records(&state, &run);
    assert!(journal.iter().all(|r| r[0] != "plan" || r[3] != "elevated"), "{journal:?}");
    assert!(journal.iter().any(|r| r[0] == "plan" && r[3] == "attached"));
    assert!(journal.iter().any(|r| r[0] == "plan" && r[3] == "console"));
    assert!(journal.iter().any(|r| r[0] == "plan" && r[3] == "stdin"));
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{:?}", fake.wsl_commands());
    let removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(apply_remove(&executor, &fake, &removal).state, RunState::Removed);
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{:?}", fake.wsl_commands());
}

#[test]
fn old_attached_platform_journal_still_resumes_without_elevation() {
    let (_temp, fake) = windows_platform_fake("old-attached-journal");
    let state = _temp.0.join("state");
    let commands = [(
        "attached",
        vec![
            r"C:\Windows\System32\wsl.exe".to_string(),
            "--install".to_string(),
            "--no-distribution".to_string(),
        ],
    )];
    let run = craft_single_step_journal(&state, "wsl2", &commands);
    let executor = Executor::open(&state).unwrap();
    let outcome = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, RunState::Done);
    assert!(fake.wsl_commands().iter().any(|line| line.as_str() == "attached --install --no-distribution"), "{:?}", fake.wsl_commands());
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{:?}", fake.wsl_commands());
}

#[test]
fn malformed_elevated_records_without_prior_started_are_refused_on_load() {
    let wsl = r"C:\Windows\System32\wsl.exe".to_string();
    let commands = [(
        "elevated",
        vec![wsl, "--install".into(), "--no-distribution".into()],
    )];
    let cases: [(&str, Vec<Vec<&str>>); 2] = [
        ("absent", vec![vec!["elevated", "0", "ambiguous", "-"] ]),
        (
            "out-of-order",
            vec![
                vec!["elevated", "0", "ambiguous", "-"],
                vec!["started", "0", "0"],
            ],
        ),
    ];
    for (case, records_to_add) in cases {
        let (_temp, fake) = windows_platform_fake(&format!("elevated-without-start-{case}"));
        let state = _temp.0.join("state");
        let run = craft_single_step_journal(&state, "wsl2", &commands);
        {
            let mut journal = Journal::reopen(&journal_path(&state, &run)).unwrap();
            for record in &records_to_add {
                journal.append(record).unwrap();
            }
        }
        let before = fs::read(journal_path(&state, &run)).unwrap();
        let executor = Executor::open(&state).unwrap();
        for native in [false, true] {
            let result = if native {
                executor.resume_windows(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
            } else {
                executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
            };
            let error = result.unwrap_err();
            assert_eq!(error.code, "journal-corrupt", "{case} native={native}: {error}");
            assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), before, "{case}");
            assert!(fake.wsl_commands().is_empty(), "{case}: no commands: {:?}", fake.wsl_commands());
            assert_eq!(fake.0.elevation_calls.get(), 0, "{case}");
        }
    }
}

#[test]
fn malformed_elevated_journals_are_refused_before_dispatch() {
    let wsl = r"C:\Windows\System32\wsl.exe".to_string();
    let cases: Vec<(&str, &str, Vec<(&str, Vec<String>)>)> = vec![
        (
            "other-step",
            "distro",
            vec![("elevated", vec![wsl.clone(), "--install".into(), "--no-distribution".into()])],
        ),
        (
            "wrong-program",
            "wsl2",
            vec![("elevated", vec![r"C:\Temp\wsl.exe".into(), "--install".into(), "--no-distribution".into()])],
        ),
        (
            "extra-arg",
            "wsl2",
            vec![("elevated", vec![wsl.clone(), "--install".into(), "--no-distribution".into(), "--extra".into()])],
        ),
        (
            "missing-arg",
            "wsl2",
            vec![("elevated", vec![wsl.clone(), "--install".into()])],
        ),
        (
            "two-commands",
            "wsl2",
            vec![
                ("elevated", vec![wsl.clone(), "--install".into(), "--no-distribution".into()]),
                ("attached", vec![wsl.clone(), "--version".into()]),
            ],
        ),
    ];
    for (case, step_id, commands) in cases {
        let (_temp, fake) = windows_platform_fake(&format!("bad-elevated-{case}"));
        let state = _temp.0.join("state");
        let run = craft_single_step_journal(&state, step_id, &commands);
        let executor = Executor::open(&state).unwrap();
        let before = fake.wsl_commands().len();
        let error = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap_err();
        assert_eq!(error.code, "journal-corrupt", "{case}: {error}");
        assert_eq!(fake.wsl_commands().len(), before, "{case}: nothing may run");
        assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{case}");
    }
}

#[test]
fn cli_platform_install_keeps_the_old_attached_mode() {
    let (_temp, fake) = windows_platform_fake("cli-attached");
    let state = _temp.0.join("state");
    let plan = consented_plan_id(&fake, LAB);
    let (code, out, err) = cli(
        &fake,
        &state,
        &["--profile", "wsl-base", "--new-distro", LAB, "--plan", &plan],
    );
    assert_eq!(err, "", "{out}");
    assert_eq!(code, 1, "{out}");
    assert_eq!(out.lines().next(), Some("started wsl2"), "{out}");
    assert!(out.starts_with("started wsl2\nfailed wsl2 pending-restart\n"), "{out}");
    assert!(fake.wsl_commands().iter().any(|line| line.as_str() == "attached --install --no-distribution"), "{:?}", fake.wsl_commands());
    assert!(!fake.wsl_commands().iter().any(|line| line.starts_with("elevated ")), "{:?}", fake.wsl_commands());
}

#[test]
fn native_windows_apply_refuses_a_guid_that_arrived_during_online_probing() {
    let (_temp, fake) = windows_fake("win-late-online");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan_id = windows_preview(&fake, LAB).plan_id();
    *fake.0.online_registered.borrow_mut() = vec![(LATE_GUID.into(), "prior".into())];
    *fake.0.substitute_after_install.borrow_mut() = Some((LATE_GUID.into(), LATE_GUID.into()));
    let error = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "plan-blocked");
    assert!(executor.runs().unwrap().is_empty(), "refused before any state change");
    assert!(state_commands(&fake).is_empty(), "refused before any state change");
    assert!(!fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "target was not created");
    assert_eq!(fake.0.registry.borrow()[0].0, fake.0.default.borrow().clone());
}

#[test]
fn native_windows_apply_refuses_a_target_that_arrived_during_probing() {
    let (_temp, fake) = windows_fake("win-late-target");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan_id = windows_preview(&fake, LAB).plan_id();
    *fake.0.online_registered.borrow_mut() = vec![(TARGET_LATE_GUID.into(), LAB.into())];
    let error = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan_id, GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code, "plan-blocked");
    assert!(error.detail.contains("distro-exists"), "{error}");
    assert!(executor.runs().unwrap().is_empty(), "refused before any state change");
    assert!(state_commands(&fake).is_empty(), "refused before any state change");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
}

#[test]
fn native_windows_duplicate_name_after_ownership_blocks_the_prompt_and_guest() {
    let (_temp, fake) = windows_fake("win-dup-apply");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let adding = fake.clone();
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                adding.add_registered(DUP_GUID, "WWM-LAB");
            }
        })
        .unwrap();
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["registry-unreadable"]));
    let commands = fake.wsl_commands();
    assert!(
        !commands.iter().any(|line| line.contains("console") || line.contains("--user root") || line.contains("--terminate")),
        "{commands:?}"
    );
    let run = outcome.run.unwrap();
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "registry-unreadable");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--unregister")));
    let journal = records(&state, &run);
    assert!(journal.iter().all(|r| r[0] != "answer" && r[0] != "removed"));
}

#[test]
fn native_windows_resume_and_removal_refuse_a_duplicate_name_after_ownership() {
    let (_temp, fake) = windows_fake("win-dup-name");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(first.state, RunState::Cancelled);
    let run = first.run.unwrap();
    fake.add_registered(DUP_GUID, "WWM-LAB");
    let before = fake.wsl_commands().len();
    let resumed = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec!["registry-unreadable"]));
    let after = &fake.wsl_commands()[before..];
    assert!(!after.iter().any(|line| line.contains("console") || line.contains("--user root") || line.contains("--terminate")), "{after:?}");
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "registry-unreadable");
    fake.unregister("WWM-LAB");
    let removal = executor.removal(&fake, &run).unwrap();
    fake.add_registered(DUP_GUID, "WWM-LAB");
    assert_eq!(executor.remove(&fake, &removal, &mut |_| {}).unwrap_err().code, "registry-unreadable");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--unregister")));
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == "WWM-LAB"));
}

#[test]
fn native_windows_duplicate_guid_spellings_fail_closed_after_ownership() {
    let (_temp, fake) = windows_fake("win-dup-guid");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                cancel.cancel();
            }
        })
        .unwrap();
    let run = first.run.unwrap();
    let owned = records(&state, &run).iter().find(|r| r[0] == "owned").unwrap()[1].clone();
    fake.add_registered(&format!("{{{}}}", owned.to_uppercase()), "alias");
    let resumed = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec!["registry-unreadable"]));
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "registry-unreadable");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("console") || line.contains("--unregister")));
}

#[test]
fn native_windows_apply_does_not_adopt_a_prior_registered_guid_after_substitution() {
    let (_temp, fake) = windows_fake("win-substitute");
    let state = _temp.0.join("state");
    fake.add_registered(PRIOR_BRACED, "prior");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    *fake.0.substitute_after_install.borrow_mut() = Some((PRIOR_BRACED.into(), PRIOR_LOWER.into()));
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Uncertain, vec!["distro-unowned"]));
    let run = outcome.run.unwrap();
    let journal = records(&state, &run);
    assert!(journal.iter().all(|r| r[0] != "owned"), "the prior GUID is not adopted");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("console") || line.contains("--user root") || line.contains("--terminate")));
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "not-owned");
    assert!(fake.0.registry.borrow().iter().any(|(guid, name)| guid == PRIOR_LOWER && name == LAB));
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == DEVTOP));
}

#[test]
fn retry_sees_prior_guid() {
    let (_temp, fake) = windows_fake("retry-prior");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    fake.fail_next("distro");
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(first.state, RunState::Partial);
    let run = first.run.unwrap();
    fake.add_registered(LATE_GUID, "prior");
    *fake.0.substitute_after_install.borrow_mut() = Some((LATE_GUID.into(), LATE_GUID.into()));
    let resumed = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Uncertain, vec!["distro-unowned"]));
    let journal = records(&state, &run);
    let pre: Vec<&str> = journal.iter().filter(|r| r[0] == "pre").map(|r| r[1].as_str()).collect();
    assert!(pre.iter().any(|guid| guid.eq_ignore_ascii_case(LATE_GUID)), "{pre:?}");
    assert!(journal.iter().all(|r| r[0] != "owned"), "nothing is adopted");
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("console") || line.contains("--user root") || line.contains("--terminate")));
    assert_eq!(executor.removal(&fake, &run).unwrap_err().code, "not-owned");
}

#[test]
fn remove_rechecks_after_progress() {
    let (_temp, fake) = windows_fake("remove-recheck-progress");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Done);
    let run = outcome.run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    let owned_guid = removal.guid().to_string();
    let replacing = fake.clone();
    let mut events = Vec::new();
    let error = executor
        .remove(&fake, &removal, &mut |event| {
            events.push(event.clone());
            if matches!(event, Event::Started(step) if step == "remove") {
                replacing.rename_to_new_guid(LAB);
            }
        })
        .unwrap_err();
    assert_eq!(error.code, "distro-changed");
    assert!(events.contains(&Event::Started("remove".to_string())));
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--unregister")));
    let registry = fake.0.registry.borrow();
    assert_eq!(registry.len(), 2);
    assert!(registry.iter().any(|(guid, name)| name == LAB && !guid.eq_ignore_ascii_case(&owned_guid)));
    assert!(registry.iter().any(|(_, name)| name == DEVTOP));
}

// ---------------------------------------------------------------- RealHost with fake scripts

#[test]
fn real_host_passes_argv_as_an_array_and_never_a_shell() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-argv", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("wsl-fake");
    write_script(&script, "#!/bin/sh\nfor arg in \"$@\"; do echo \"$arg\" >> \"$0.log\"; done\necho captured\nexit 7\n");
    let host = win_wsl_manager_engine::host::RealHost {
        wsl: script.clone(),
        powershell: script.clone(),
        dir: None,
    };
    let args: Vec<String> = ["--list", "--verbose"].iter().map(|s| s.to_string()).collect();
    let output = host.run_read_only(&args, Duration::from_secs(5)).unwrap();
    assert_eq!(output.exit_code, Some(7));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "captured");
    let logged = fs::read_to_string(dir.join("wsl-fake.log")).unwrap();
    assert_eq!(logged.lines().collect::<Vec<_>>(), ["--list", "--verbose"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn real_host_delivers_stdin_and_propagates_the_exit() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-stdin", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("wsl-fake");
    write_script(&script, "#!/bin/sh\ncat > \"$0.out\"\n");
    let host = win_wsl_manager_engine::host::RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let args: Vec<String> = ["--distribution", "x", "--exec", "install"].iter().map(|s| s.to_string()).collect();
    let output = host.run_stdin(&args, GUEST, Duration::from_secs(5)).unwrap();
    assert_eq!(output.exit_code, Some(0));
    assert_eq!(fs::read(dir.join("wsl-fake.out")).unwrap(), GUEST);
    // Attached commands run without a timeout and report the exit code.
    write_script(&script, "#!/bin/sh\nexit 3\n");
    let output = host.run_attached(&args).unwrap();
    assert_eq!(output.exit_code, Some(3));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn real_host_times_out_and_refuses_foreign_programs() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-time", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("wsl-fake");
    write_script(&script, "#!/bin/sh\nsleep 2\n");
    let host = win_wsl_manager_engine::host::RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let args: Vec<String> = ["--sleep"].iter().map(|s| s.to_string()).collect();
    let output = host.run_read_only(&args, Duration::from_millis(300)).unwrap();
    assert!(output.timed_out, "the process was killed on the timeout");
    // Any program other than the plan's two is refused.
    let error = SystemProbe::run_bounded(&host, "/bin/other", &[], Duration::from_secs(1), 1024).unwrap_err();
    assert!(error.contains("refused program"), "{error}");
    // The plan's program paths are translated to the configured ones.
    assert_eq!(SystemProbe::file_exists(&host, WSL_EXE).unwrap(), true, "the fake script stands in for wsl.exe");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn real_host_parses_the_registry_and_refuses_damage() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-reg", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("ps-fake");
    write_script(&script, "#!/bin/sh\ncat \"$0.out\"\n");
    fs::write(
        dir.join("ps-fake.out"),
        "default=aaaaaaaa-0001-0002-0003-000000000001\n\
         aaaaaaaa-0001-0002-0003-000000000001=Ubuntu-26.04\n\
         {bbbbbbbb-0001-0002-0003-000000000002}=wwm-lab\n",
    )
    .unwrap();
    let host = win_wsl_manager_engine::host::RealHost {
        wsl: script.clone(),
        powershell: script.clone(),
        dir: None,
    };
    let registered = host.registered().unwrap();
    assert_eq!(
        registered,
        [
            Registered { guid: "aaaaaaaa-0001-0002-0003-000000000001".into(), name: DEVTOP.into() },
            Registered { guid: "bbbbbbbb-0001-0002-0003-000000000002".into(), name: LAB.into() },
        ]
    );
    // A damaged registry output is an error, never a guess.
    fs::write(dir.join("ps-fake.out"), "oops\n").unwrap();
    assert!(host.registered().is_err());
    fs::write(dir.join("ps-fake.out"), "").unwrap();
    // Exit 0 with no distros is fine; a failing query is an error.
    write_script(&script, "#!/bin/sh\nexit 1\n");
    assert!(host.registered().is_err());
    let _ = fs::remove_dir_all(&dir);
}

/// The methods the backup needs default to errors on hosts that do not implement them (B3, B8):
/// anything unknown is an error, never zero, and no existing implementor has to change.
#[test]
fn hosts_without_the_backup_methods_report_them_unavailable() {
    let (_temp, fake) = Fake::new("backup-defaults");
    assert!(fake.disk_size("aaaaaaaa-0001-0002-0003-000000000001").is_err());
    assert!(fake.free_space(Path::new("/tmp")).is_err());
    assert!(fake.export(DEVTOP, Path::new("/tmp/x.tar"), &Cancel::default()).is_err());
    #[cfg(not(windows))]
    assert!(RealHost::default().run_elevated_platform_install().is_err());
}

/// `disk_size` passes the GUID as a separate argument and the script measures the virtual disk
/// file, never the path string, and honours `VhdFileName`.
#[test]
fn disk_size_queries_a_fake_powershell_and_never_measures_the_path() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-disk", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("ps-fake");
    write_script(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat \"$0.size\"\n");
    fs::write(dir.join("ps-fake.size"), b"74697408512\n").unwrap();
    let host = win_wsl_manager_engine::host::RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let guid = "cccccccc-0001-0002-0003-000000000003";
    assert_eq!(host.disk_size(guid).unwrap(), 74697408512);
    let args: Vec<String> = fs::read_to_string(dir.join("ps-fake.args"))
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(args.len(), 6, "the GUID travels as a separate argument");
    assert_eq!((args[0].as_str(), args[1].as_str(), args[2].as_str(), args[3].as_str()), ("-NoLogo", "-NoProfile", "-NonInteractive", "-Command"));
    assert_eq!(args[5], guid);
    // The script measures the file, not the path, and uses VhdFileName when present.
    let text = &args[4];
    assert!(text.contains("(Get-Item -LiteralPath $v -Force).Length"), "{text}");
    assert!(!text.contains("Write-Output $v.Length"), "{text}");
    assert!(text.contains("VhdFileName"), "{text}");
    assert!(text.contains("ext4.vhdx"), "{text}");
    // A failing query is an error, never zero.
    write_script(&script, "#!/bin/sh\nexit 1\n");
    assert!(host.disk_size(guid).is_err());
    let _ = fs::remove_dir_all(&dir);
}

/// `export` passes the arguments as an array and reports the exit code, on every system.
#[test]
fn real_host_export_passes_arguments_and_reports_the_exit_code() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-export", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("wsl-fake");
    write_script(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nexit 3\n");
    let host = win_wsl_manager_engine::host::RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let target = dir.join("out.tar");
    let output = host.export(DEVTOP, &target, &Cancel::default()).unwrap();
    assert_eq!(output.exit_code, Some(3));
    let args: Vec<String> = fs::read_to_string(dir.join("wsl-fake.args")).unwrap().lines().map(String::from).collect();
    assert_eq!(args, vec!["--export".to_string(), DEVTOP.to_string(), target.to_string_lossy().into_owned()]);
    let _ = fs::remove_dir_all(&dir);
}

/// Cancelling kills the export process, which has no time limit.
#[test]
fn cancelling_kills_an_export_without_a_time_limit() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-kill", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("wsl-fake");
    write_script(&script, "#!/bin/sh\nsleep 30\n");
    let host = win_wsl_manager_engine::host::RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let cancel = Cancel::default();
    let waiter = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        waiter.cancel();
    });
    let start = std::time::Instant::now();
    let output = host.export(DEVTOP, &dir.join("out.tar"), &cancel).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5), "the export was killed, not waited out");
    assert_ne!(output.exit_code, Some(0));
    let _ = fs::remove_dir_all(&dir);
}



/// Writes an executable script from another process. Written from here, its descriptor could leak
/// into a program another test starts at the same time, and running it would fail with "Text file
/// busy".
fn write_script(path: &Path, text: &str) {
    let status = std::process::Command::new("/bin/sh")
        .args(["-c", "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .arg(text)
        .status()
        .unwrap();
    assert!(status.success());
}

/// `distro_drive` reports the drive of the distro's virtual disk from its `BasePath`; a failing
/// query or a strange answer is `None`, never a guess.
#[test]
fn real_host_distro_drive_reads_the_basepath_drive() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-drive", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("ps-fake");
    write_script(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat \"$0.drive\"\n");
    fs::write(dir.join("ps-fake.drive"), b"D:\\\n").unwrap();
    let host = RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    let guid = "cccccccc-0001-0002-0003-000000000003";
    assert_eq!(host.distro_drive(guid).as_deref(), Some("D:"));
    let args: Vec<String> = fs::read_to_string(dir.join("ps-fake.args"))
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(args[5], guid, "the GUID travels as a separate argument");
    // A strange or failing answer is None, never a guess.
    fs::write(dir.join("ps-fake.drive"), b"nonsense\n").unwrap();
    assert_eq!(host.distro_drive(guid), None);
    write_script(&script, "#!/bin/sh\nexit 1\n");
    assert_eq!(host.distro_drive(guid), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn elevated_records_for_other_steps_are_refused_on_load() {
    let wsl = r"C:\Windows\System32\wsl.exe".to_string();
    let argv = vec![wsl, "--install".into(), "--no-distribution".into()];
    for (case, mode, index) in [("attached-step", "attached", "0"), ("out-of-range", "elevated", "1")] {
        let (temp, fake) = windows_platform_fake(&format!("elevated-other-{case}"));
        let state = temp.0.join("state");
        let run = craft_single_step_journal(&state, "wsl2", &[(mode, argv.clone())]);
        {
            let mut journal = Journal::reopen(&journal_path(&state, &run)).unwrap();
            journal.append(&["started", "0", "0"]).unwrap();
            journal.append(&["elevated", index, "ambiguous", "-"]).unwrap();
        }
        let before = fs::read(journal_path(&state, &run)).unwrap();
        let executor = Executor::open(&state).unwrap();
        for native in [false, true] {
            let result = if native {
                executor.resume_windows(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
            } else {
                executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {})
            };
            assert_eq!(result.unwrap_err().code, "journal-corrupt", "{case} native={native}");
            assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), before, "{case}");
            assert!(fake.wsl_commands().is_empty(), "{case}");
            assert_eq!(fake.0.elevation_calls.get(), 0, "{case}");
        }
    }
}

#[test]
fn a_crash_after_started_never_launches_on_resume() {
    let (temp, fake) = windows_platform_fake("crash-after-started");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(Some(258), "x"));
    let state = temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    truncate_after(&state, &run, "started\t0", 1);
    for _ in 0..3 {
        let out = resume_native(&fake, &Executor::open(&state).unwrap(), &run);
        assert_eq!(codes(&out), vec!["elevation-ambiguous"]);
    }
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn a_declined_elevation_is_refused_by_generic_and_cli_resume() {
    let (temp, fake) = windows_platform_fake("declined-generic");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::not_launched(Some(1223), "declined"));
    let state = temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    let before = fs::read(journal_path(&state, &run)).unwrap();
    let error = executor.resume(&fake, &run, GUEST, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "native-resume-required");
    assert_ne!(cli(&fake, &state, &["--resume", &run]).0, 0);
    assert_eq!(fs::read(journal_path(&state, &run)).unwrap(), before);
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn a_bad_registry_after_the_install_callback_never_installs() {
    for kind in ["target", "duplicate", "unreadable"] {
        let (temp, fake) = windows_fake(&format!("bad-after-callback-{kind}"));
        let executor = Executor::open(&temp.0.join("state")).unwrap();
        let plan = windows_preview(&fake, LAB);
        let inner = fake.clone();
        let out = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |e| {
                if matches!(e, Event::Started(s) if s == "distro") {
                    match kind {
                        "target" => inner.add_registered(LATE_GUID, "WWM-LAB"),
                        "duplicate" => inner.add_registered(LATE_GUID, "ubuntu-26.04"),
                        _ => *inner.0.registry_error.borrow_mut() = Some("boom".into()),
                    }
                }
            })
            .unwrap();
        assert_eq!(out.state, RunState::Uncertain, "{kind}");
        assert!(!fake.wsl_commands().iter().any(|l| l.contains("--install Ubuntu")), "{kind}");
    }
}

#[test]
fn removal_never_unregisters_when_the_registry_turns_bad_after_started() {
    for (kind, code) in [
        ("renamed", "distro-changed"),
        ("duplicate", "registry-unreadable"),
        ("unreadable", "registry-unreadable"),
    ] {
        let (temp, fake) = windows_fake(&format!("remove-bad-{kind}"));
        let executor = Executor::open(&temp.0.join("state")).unwrap();
        let plan = windows_preview(&fake, LAB);
        let run = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap()
            .run
            .unwrap();
        let removal = executor.removal(&fake, &run).unwrap();
        let inner = fake.clone();
        let error = executor
            .remove(&fake, &removal, &mut |e| {
                if matches!(e, Event::Started(s) if s == "remove") {
                    match kind {
                        "renamed" => inner.0.registry.borrow_mut().iter_mut().for_each(|(_, n)| {
                            if n == LAB {
                                *n = "moved".into()
                            }
                        }),
                        "duplicate" => inner.add_registered(LATE_GUID, "WWM-LAB"),
                        _ => *inner.0.registry_error.borrow_mut() = Some("boom".into()),
                    }
                }
            })
            .unwrap_err();
        assert_eq!(error.code, code, "{kind}");
        assert!(!fake.wsl_commands().iter().any(|l| l.contains("--unregister")), "{kind}");
    }
}

#[test]
fn unsettled_reports_the_exact_run_and_whether_elevation_may_still_be_running() {
    let (_temp, fake) = windows_platform_fake("unsettled-ambiguous");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(Some(258), "timeout"));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    let unsettled = executor.unsettled().unwrap().expect("an unsettled run");
    assert_eq!((unsettled.id.as_str(), unsettled.distro.as_str()), (run.as_str(), LAB));
    assert_eq!(unsettled.state, RunState::Interrupted);
    assert_eq!(unsettled.steps, ["wsl2"]);
    assert!(unsettled.elevation_uncertain, "an ambiguous elevated install may still be running");

    let (_temp, fake) = windows_platform_fake("unsettled-pending");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let pending = executor.unsettled().unwrap().unwrap();
    assert_eq!(pending.id, outcome.run.unwrap());
    assert_eq!(pending.state, RunState::PendingRestart);
    assert!(!pending.elevation_uncertain, "the installer exited");
    executor.close(&pending.id).unwrap();
    assert_eq!(executor.unsettled().unwrap(), None);

    let (_temp, fake) = windows_platform_fake("unsettled-declined");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::not_launched(Some(1223), "declined"));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let declined = executor.unsettled().unwrap().unwrap();
    assert_eq!(declined.state, RunState::Interrupted);
    assert!(!declined.elevation_uncertain, "a declined elevation was definitely not launched");
}

#[test]
fn apply_windows_created_reports_the_exact_new_run_even_on_failure() {
    let (_temp, fake) = windows_fake("created-ok");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    let mut seen = Vec::new();
    let outcome = executor
        .apply_windows_created(
            &fake,
            &Catalog::builtin(),
            "wsl-base",
            LAB,
            &plan.plan_id(),
            GUEST,
            &Cancel::default(),
            &mut |_| {},
            &mut |id| seen.push(id.to_string()),
        )
        .unwrap();
    assert_eq!(seen, vec![outcome.run.clone().unwrap()]);

    let (_temp, fake) = windows_fake("created-refused");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let mut seen = Vec::new();
    let error = executor
        .apply_windows_created(
            &fake,
            &Catalog::builtin(),
            "wsl-base",
            LAB,
            "wrong",
            GUEST,
            &Cancel::default(),
            &mut |_| {},
            &mut |id| seen.push(id.to_string()),
        )
        .unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert!(seen.is_empty(), "no run was created");
    assert!(executor.runs().unwrap().is_empty());

    let (_temp, fake) = windows_platform_fake("created-error");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(Some(258), "timeout"));
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    let mut seen = Vec::new();
    let error = executor
        .apply_windows_created(
            &fake,
            &Catalog::builtin(),
            "wsl-base",
            LAB,
            &plan.plan_id(),
            GUEST,
            &Cancel::default(),
            &mut |_| {},
            &mut |id| seen.push(id.to_string()),
        )
        .unwrap_err();
    assert_eq!(error.code, "elevation-ambiguous");
    assert_eq!(seen, vec![executor.runs().unwrap()[0].id.clone()]);
}

#[test]
fn cancelling_a_dispatched_platform_step_never_settles_the_run() {
    // A clean elevated install left pending-restart: cancelling resume keeps it pending-restart.
    let (_temp, fake) = windows_platform_fake("cancel-pending-restart");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let run = outcome.run.unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    let resumed = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(codes(&resumed), vec!["pending-restart"]);
    assert_eq!(fake.0.elevation_calls.get(), 1, "cancel never launches a second installer");
    assert_eq!(executor.runs().unwrap()[0].state, RunState::PendingRestart);
    assert_eq!(executor.unsettled().unwrap().unwrap().state, RunState::PendingRestart);

    // An ambiguous elevated dispatch: cancelling resume keeps it pending-restart and uncertain.
    let (_temp, fake) = windows_platform_fake("cancel-ambiguous");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::ambiguous(Some(258), "timeout"));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    let cancel = Cancel::default();
    cancel.cancel();
    let resumed = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(codes(&resumed), vec!["elevation-ambiguous"]);
    assert_eq!(fake.0.elevation_calls.get(), 1);
    assert_eq!(executor.runs().unwrap()[0].state, RunState::PendingRestart);
    let unsettled = executor.unsettled().unwrap().unwrap();
    assert_eq!(unsettled.state, RunState::PendingRestart);
    assert!(unsettled.elevation_uncertain);

    // A declined elevation was definitely not launched and may still end cancelled.
    let (_temp, fake) = windows_platform_fake("cancel-declined");
    *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::not_launched(Some(1223), "declined"));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap_err();
    let run = executor.runs().unwrap()[0].id.clone();
    let cancel = Cancel::default();
    cancel.cancel();
    let resumed = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(resumed.state, RunState::Cancelled);
    assert_eq!(fake.0.elevation_calls.get(), 1);

    // A platform command that exited nonzero may still end cancelled, never relaunched here.
    let (_temp, fake) = windows_platform_fake("cancel-nonzero");
    fake.fail_next("platform");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Partial);
    let run = outcome.run.unwrap();
    let calls = fake.0.elevation_calls.get();
    let cancel = Cancel::default();
    cancel.cancel();
    let resumed = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(resumed.state, RunState::Cancelled);
    assert_eq!(fake.0.elevation_calls.get(), calls);
}

#[test]
fn resumable_lists_partial_and_cancelled_runs_that_started_a_step() {
    let (_temp, fake) = windows_fake("resumable-partial");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    fake.fail_next("delivery");
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Partial);
    let run = outcome.run.unwrap();
    let list = executor.resumable().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id.as_str(), list[0].state, list[0].distro.as_str()), (run.as_str(), RunState::Partial, LAB));
    assert_eq!(list[0].step.as_deref(), Some("wsl-conf"));
    assert_eq!(list[0].code.as_deref(), Some("guest-delivery"));
    assert!(list[0].checked.iter().any(|step| step == "linux-user"), "{:?}", list[0].checked);
    assert!(list[0].steps.iter().any(|step| step == "wsl-conf"));
    // close does not accept a partial run: the engine close contract is unchanged.
    assert_eq!(executor.close(&run).unwrap_err().code, "not-closable");
    // An unsettled query does not include partial runs.
    assert_eq!(executor.unsettled().unwrap(), None);

    // Cancelled before any step started: not resumable.
    let (_temp, fake) = windows_fake("resumable-cancel-before");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    cancel.cancel();
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Cancelled);
    assert!(executor.resumable().unwrap().is_empty());

    // A removed run is never resumable.
    let (_temp, fake) = windows_fake("resumable-removed");
    let executor = Executor::open(&_temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Done);
    let run = outcome.run.unwrap();
    let removal = executor.removal(&fake, &run).unwrap();
    assert_eq!(apply_remove(&executor, &fake, &removal).state, RunState::Removed);
    assert!(executor.resumable().unwrap().is_empty());
}

#[test]
fn resumable_never_blames_a_step_that_passed_later() {
    let (temp, fake) = windows_fake("resumable-stale-failure");
    let executor = Executor::open(&temp.0.join("state")).unwrap();
    let plan = windows_preview(&fake, LAB);
    fake.fail_next("delivery");
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    let run = outcome.run.unwrap();
    let cancel = Cancel::default();
    let resumed = executor
        .resume_windows(&fake, &run, GUEST, &cancel, &mut |event| {
            if *event == Event::Checked("wsl-conf".to_string()) {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(resumed.state, RunState::Cancelled);
    let list = executor.resumable().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].step.as_deref(), Some("distro-restart"));
    assert_eq!(list[0].code, None);
}

// ---------------------------------------------------------------- P1-P7 platform verdict and distro failures

/// Writes an old `host-1` journal for a wsl2 step with only the `--version` check.
fn craft_old_wsl2_journal(
    state: &Path,
    commands: &[(&str, Vec<String>)],
    extra: &[Vec<&str>],
) -> String {
    let _ = Store::open(state).unwrap();
    let id = "run-0000000000000-0-0";
    let dir = state.join("runs").join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut journal = Journal::create(&dir.join("journal")).unwrap();
    let check_argv = vec![r"C:\Windows\System32\wsl.exe".to_string(), "--version".to_string()];
    let mut text = "4:wsl2\n".to_string();
    for (mode, argv) in commands {
        text.push_str(&format!("{mode} {}\n", argv.join("\u{1f}")));
    }
    text.push_str(&format!("c {}\n{}\n", check_argv.join("\u{1f}"), "wsl-version"));
    let hash = sha256_hex(text.as_bytes());
    journal
        .append(&["begin", "host-1", "plan-id", "wsl-base", LAB, &hash, "0"])
        .unwrap();
    journal.append(&["step", "0", "wsl2"]).unwrap();
    for (seq, (mode, argv)) in commands.iter().enumerate() {
        let mut fields = vec![
            "plan".to_string(),
            "0".to_string(),
            seq.to_string(),
            mode.to_string(),
            argv.len().to_string(),
        ];
        fields.extend(argv.iter().cloned());
        journal.append(&fields.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    }
    let mut check = vec![
        "check".to_string(),
        "0".to_string(),
        "0".to_string(),
        check_argv.len().to_string(),
        "wsl-version".to_string(),
    ];
    check.extend(check_argv.iter().cloned());
    check.push("-".to_string());
    journal.append(&check.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    journal.append(&["prepared", "0"]).unwrap();
    for record in extra {
        journal.append(record).unwrap();
    }
    id.to_string()
}

#[test]
fn preview_windows_reads_each_platform_verdict_through_the_host_trait() {
    let (_temp, fake) = windows_fake("preview-verdicts");
    fake.platform(PlatformVerdict::Ready);
    let ready = windows_preview(&fake, LAB);
    assert!(ready.problems.is_empty(), "{:?}", ready.problems);
    assert!(ready.warnings.is_empty());
    assert_eq!(ready.steps.len(), 5);

    fake.platform(PlatformVerdict::NotEnabled);
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(plan.steps.iter().map(|s| s.id).collect::<Vec<_>>(), ["wsl2"]);
    assert_eq!(plan.steps[0].command[1..], ["--install", "--no-distribution"]);

    fake.platform(PlatformVerdict::RestartRequired);
    let plan = windows_preview(&fake, LAB);
    assert_eq!(plan.problems.iter().map(|p| p.code).collect::<Vec<_>>(), ["pending-restart"]);
    assert!(plan.steps.is_empty());

    fake.platform(PlatformVerdict::VirtualizationOff);
    let plan = windows_preview(&fake, LAB);
    assert_eq!(plan.problems.iter().map(|p| p.code).collect::<Vec<_>>(), ["virtualization-off"]);
    assert!(plan.steps.is_empty());

    fake.0.registry.borrow_mut().clear();
    fake.platform(PlatformVerdict::Unknown("timed out".into()));
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(plan.warnings.iter().map(|p| p.code).collect::<Vec<_>>(), ["wsl2-unproven"]);
    assert_eq!(plan.steps.len(), 5);
}

#[test]
fn nonzero_exit_with_version_ok_and_not_enabled_is_not_done() {
    let (_temp, fake) = windows_platform_fake("real-defect");
    fake.0.version_ok.set(true);
    fake.platform(PlatformVerdict::NotEnabled);
    fake.fail_next("platform");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert_eq!(plan.steps.iter().map(|s| s.id).collect::<Vec<_>>(), ["wsl2"]);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["platform-not-enabled"]));
    assert_eq!(fake.0.elevation_calls.get(), 1);
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--install Ubuntu")));
    assert_eq!(executor.unsettled().unwrap(), None, "partial is resumable, not unsettled");
}

#[test]
fn exit_zero_with_restart_required_waits_and_finishes_when_ready() {
    let (_temp, fake) = windows_platform_fake("restart-required");
    fake.platform(PlatformVerdict::RestartRequired);
    fake.0.version_ok.set(true);
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    assert_eq!(codes(&outcome), vec!["pending-restart"]);
    let run = outcome.run.unwrap();
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::PendingRestart);
    assert_eq!(fake.0.elevation_calls.get(), 1, "no second installer");
    fake.platform(PlatformVerdict::Ready);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.0.elevation_calls.get(), 1, "still no second installer");
}

#[test]
fn exit_zero_with_not_enabled_stays_pending_restart_without_a_second_installer() {
    let (_temp, fake) = windows_platform_fake("exit0-not-enabled");
    fake.platform(PlatformVerdict::NotEnabled);
    fake.0.version_ok.set(true);
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    let run = outcome.run.unwrap();
    let again = resume_native(&fake, &executor, &run);
    assert_eq!(again.state, RunState::PendingRestart);
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn unknown_after_dispatch_is_never_done_cancelled_or_installed_twice() {
    let (_temp, fake) = windows_platform_fake("unknown-after-dispatch");
    fake.platform(PlatformVerdict::Unknown("malformed".into()));
    fake.0.version_ok.set(true);
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::PendingRestart);
    assert_eq!(codes(&outcome), vec!["platform-unproven"]);
    let run = outcome.run.unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    let cancelled_resume = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(cancelled_resume.state, RunState::PendingRestart, "cancel never settles unknown");
    assert_eq!(codes(&cancelled_resume), vec!["pending-restart"], "base exit-path code");
    assert_eq!(fake.0.elevation_calls.get(), 1);
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_eq!(codes(&resumed), vec!["platform-unproven"]);
    assert_eq!(fake.0.elevation_calls.get(), 1, "never a second installer");
    fake.platform(PlatformVerdict::Ready);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn ready_with_a_nonzero_installer_exit_is_done() {
    let (_temp, fake) = windows_platform_fake("ready-nonzero");
    fake.platform(PlatformVerdict::Ready);
    fake.0.version_ok.set(true);
    fake.fail_next("platform");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Done);
    assert!(outcome.problems.is_empty());
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn old_version_only_journal_does_not_finish_without_ready_in_native_path() {
    let commands = [(
        "attached",
        vec![
            r"C:\Windows\System32\wsl.exe".to_string(),
            "--install".to_string(),
            "--no-distribution".to_string(),
        ],
    )];
    let (_temp, fake) = windows_platform_fake("old-version-only-native");
    fake.0.version_ok.set(true);
    fake.platform(PlatformVerdict::NotEnabled);
    let state = _temp.0.join("state");
    let run = craft_old_wsl2_journal(
        &state,
        &commands,
        &[
            vec!["started", "0", "0"],
            vec!["exit", "0", "0", "0"],
            vec!["end", "pending-restart", "0"],
        ],
    );
    let executor = Executor::open(&state).unwrap();
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart, "version alone never finishes");
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.starts_with("attached --install")).count(), 0);
    fake.platform(PlatformVerdict::Unknown("garbage".into()));
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!((resumed.state, codes(&resumed)), (RunState::PendingRestart, vec!["platform-unproven"]));
    fake.platform(PlatformVerdict::Ready);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.starts_with("attached --install")).count(), 0);

    // Generic resume keeps its old behaviour (P1).
    let (_temp, fake) = windows_platform_fake("old-version-only-generic");
    fake.0.version_ok.set(true);
    fake.platform(PlatformVerdict::NotEnabled);
    let state = _temp.0.join("state");
    let run = craft_old_wsl2_journal(
        &state,
        &commands,
        &[
            vec!["started", "0", "0"],
            vec!["exit", "0", "0", "0"],
            vec!["end", "pending-restart", "0"],
        ],
    );
    let executor = Executor::open(&state).unwrap();
    assert_eq!(resume(&fake, &executor, &run).state, RunState::Done);
}

#[test]
fn native_distro_install_without_registration_reports_the_new_failures() {
    // Nonzero exit without registration: distro-install-failed for every verdict.
    for verdict in [
        PlatformVerdict::Ready,
        PlatformVerdict::NotEnabled,
        PlatformVerdict::RestartRequired,
        PlatformVerdict::VirtualizationOff,
        PlatformVerdict::Unknown("x".into()),
    ] {
        let (_temp, fake) = windows_fake("distro-nonzero");
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        fake.fail_next("distro");
        let inner = fake.clone();
        let outcome = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |e| {
                if matches!(e, Event::Started(s) if s == "distro") {
                    inner.platform(verdict.clone());
                }
            })
            .unwrap();
        assert_eq!(
            (outcome.state, codes(&outcome)),
            (RunState::Partial, vec!["distro-install-failed"]),
            "{verdict:?}"
        );
        assert!(!fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
    }

    // Exit 0 without registration: re-probe; waiting verdicts wait; others fail.
    for (verdict, expected, waiting_code) in [
        (PlatformVerdict::RestartRequired, (RunState::PendingRestart, vec!["pending-restart"]), "pending-restart"),
        (PlatformVerdict::NotEnabled, (RunState::PendingRestart, vec!["pending-restart"]), "pending-restart"),
        (PlatformVerdict::VirtualizationOff, (RunState::PendingRestart, vec!["virtualization-off"]), "virtualization-off"),
        (PlatformVerdict::Ready, (RunState::Partial, vec!["distro-install-failed"]), ""),
        (PlatformVerdict::Unknown("x".into()), (RunState::Partial, vec!["distro-install-failed"]), ""),
    ] {
        let (_temp, fake) = windows_fake("distro-exit0");
        fake.no_distro_registration();
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let inner = fake.clone();
        let outcome = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |e| {
                if matches!(e, Event::Started(s) if s == "distro") {
                    inner.platform(verdict.clone());
                }
            })
            .unwrap();
        assert_eq!((outcome.state, codes(&outcome)), expected, "{verdict:?}");
        let run = outcome.run.unwrap();
        if outcome.state == RunState::PendingRestart {
            let installs = |fake: &Fake| {
                fake.wsl_commands().iter().filter(|line| line.contains("--install Ubuntu-26.04")).count()
            };
            let before = installs(&fake);
            // Still waiting: resuming neither finishes nor runs the distro installer again.
            let again = resume_native(&fake, &executor, &run);
            assert_eq!(
                (again.state, codes(&again)),
                (RunState::PendingRestart, vec![waiting_code]),
                "{verdict:?}"
            );
            assert_eq!(installs(&fake), before);
            // Once ready, resume runs the distro install because the name is still absent.
            fake.platform(PlatformVerdict::Ready);
            fake.0.distro_no_register.set(false);
            assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
            assert_eq!(installs(&fake), before + 1);
            assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
        }
    }
}

#[test]
fn an_owned_distro_that_vanished_still_reports_distro_missing() {
    let (_temp, fake) = windows_fake("owned-vanished");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                cancel.cancel();
            }
        })
        .unwrap();
    let run = outcome.run.unwrap();
    // Crash right after ownership was recorded: the run owned LAB, which now vanished.
    truncate_after(&state, &run, "owned\t", 1);
    fake.unregister(LAB);
    fake.fail_next("distro");
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec!["distro-missing"]));
    // The release is durable: a later resume still knows the environment was owned.
    fake.fail_next("distro");
    let again = resume_native(&fake, &executor, &run);
    assert_eq!((again.state, codes(&again)), (RunState::Partial, vec!["distro-missing"]));
}

#[test]
fn real_host_platform_verdict_uses_a_fixed_bounded_powershell_probe() {
    let dir = std::env::temp_dir().join(format!("wwm-real-{}-platform", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("ps-fake");
    write_script(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat \"$0.out\"\n");
    fs::write(
        dir.join("ps-fake.out"),
        "install_status=absent\nservice_hns=present\nservice_vmcompute=present\nservice_vfpext=present\nbuild=26100\nhypervisor=True\nfeature=1\n",
    )
    .unwrap();
    let host = RealHost { wsl: script.clone(), powershell: script.clone(), dir: None };
    assert_eq!(host.platform_verdict(), PlatformVerdict::Ready);
    let args: Vec<String> = fs::read_to_string(dir.join("ps-fake.args"))
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(args.len(), 5);
    assert_eq!((args[0].as_str(), args[1].as_str(), args[2].as_str(), args[3].as_str()), ("-NoLogo", "-NoProfile", "-NonInteractive", "-Command"));
    let text = &args[4];
    for needle in [
        "InstallStatus",
        r"HKLM:\SYSTEM\CurrentControlSet\Services\",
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
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    assert!(!text.contains("Get-Service"), "service status is not queried: {text}");
    assert!(!text.contains("--status"), "no localized status text is used: {text}");
    let services = text.find("service_hns=").unwrap();
    let wmi = text.find("Win32_OptionalFeature").unwrap();
    assert!((text.find("Test-Path").unwrap() < wmi) && (services < wmi), "services are checked before WMI: {text}");
    // A malformed answer, a nonzero exit and a timeout are unknown, never ready.
    fs::write(dir.join("ps-fake.out"), "garbage\n").unwrap();
    assert!(matches!(host.platform_verdict(), PlatformVerdict::Unknown(_)));
    write_script(&script, "#!/bin/sh\nexit 1\n");
    assert!(matches!(host.platform_verdict(), PlatformVerdict::Unknown(_)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn old_checked_version_only_journal_still_requires_ready_on_native_resume() {
    let commands = [(
        "attached",
        vec![
            r"C:\Windows\System32\wsl.exe".to_string(),
            "--install".to_string(),
            "--no-distribution".to_string(),
        ],
    )];
    let (_temp, fake) = windows_platform_fake("old-checked-version-only");
    fake.0.version_ok.set(true);
    fake.platform(PlatformVerdict::NotEnabled);
    let state = _temp.0.join("state");
    let run = craft_old_wsl2_journal(
        &state,
        &commands,
        &[
            vec!["started", "0", "0"],
            vec!["exit", "0", "0", "0"],
            vec!["checked", "0", "0"],
            vec!["end", "cancelled", "0"],
        ],
    );
    let executor = Executor::open(&state).unwrap();
    fake.reset_platform_calls();
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(resumed.state, RunState::PendingRestart);
    assert_ne!(resumed.state, RunState::Done);
    assert_eq!(fake.platform_calls(), 1, "a checked step with a command is re-probed once");
    fake.platform(PlatformVerdict::Ready);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.wsl_commands().iter().filter(|line| line.starts_with("attached --install")).count(), 0);
}

// ---------------------------------------------------------------- L191 amendments Q1-Q7

fn replace_journal_records(state: &Path, run: &str, keep: impl Fn(&[String]) -> bool) {
    let path = journal_path(state, run);
    let rows = Journal::read(&path).unwrap();
    let kept: Vec<Vec<String>> = rows.into_iter().filter(|row| keep(row)).collect();
    fs::remove_file(&path).unwrap();
    let mut journal = Journal::create(&path).unwrap();
    for row in kept {
        let fields: Vec<&str> = row.iter().map(String::as_str).collect();
        journal.append(&fields).unwrap();
    }
}

#[test]
fn virtualization_off_waits_after_dispatch_and_never_reinstalls() {
    for (case, nonzero) in [("exit-zero", false), ("nonzero", true)] {
        let (_temp, fake) = windows_platform_fake(&format!("virt-off-{case}"));
        fake.platform(PlatformVerdict::VirtualizationOff);
        fake.0.version_ok.set(true);
        if nonzero {
            fake.fail_next("platform");
        }
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let outcome = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap();
        assert_eq!(
            (outcome.state, codes(&outcome)),
            (RunState::PendingRestart, vec!["virtualization-off"]),
            "{case}"
        );
        let run = outcome.run.unwrap();
        let again = resume_native(&fake, &executor, &run);
        assert_eq!(
            (again.state, codes(&again)),
            (RunState::PendingRestart, vec!["virtualization-off"]),
            "{case}"
        );
        assert_eq!(fake.0.elevation_calls.get(), 1, "{case}: no second installer");
    }
}

#[test]
fn virtualization_off_distro_exit_zero_waits_with_its_own_code() {
    let (_temp, fake) = windows_fake("virt-off-distro");
    fake.no_distro_registration();
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let inner = fake.clone();
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |e| {
            if matches!(e, Event::Started(s) if s == "distro") {
                inner.platform(PlatformVerdict::VirtualizationOff);
            }
        })
        .unwrap();
    assert_eq!(
        (outcome.state, codes(&outcome)),
        (RunState::PendingRestart, vec!["virtualization-off"])
    );
    let run = outcome.run.unwrap();
    let installs = |fake: &Fake| {
        fake.wsl_commands().iter().filter(|line| line.contains("--install Ubuntu-26.04")).count()
    };
    let before = installs(&fake);
    let again = resume_native(&fake, &executor, &run);
    assert_eq!(
        (again.state, codes(&again)),
        (RunState::PendingRestart, vec!["virtualization-off"])
    );
    assert_eq!(installs(&fake), before, "still waiting: no second distro install");
}

#[test]
fn check_only_platform_unknown_continues_to_the_distro_step() {
    let (_temp, fake) = windows_fake("check-only-unknown");
    fake.platform(PlatformVerdict::Unknown("broken WMI".into()));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(plan.steps.len(), 5);
    assert!(plan.steps[0].command.is_empty(), "WSL is already installed");
    fake.reset_platform_calls();
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Done);
    assert!(outcome.problems.is_empty());
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "the distro step ran");
    assert_eq!(fake.0.elevation_calls.get(), 0);
    assert!(!fake.wsl_commands().iter().any(|line| line.contains("--install --no-distribution")));
    assert_eq!(fake.platform_calls(), 2, "one planning probe and one platform-step probe");
}

#[test]
fn check_only_negative_verdicts_stop_partial_without_dispatch_unsettled_or_blocking() {
    for (verdict, code) in [
        (PlatformVerdict::RestartRequired, "pending-restart"),
        (PlatformVerdict::NotEnabled, "platform-not-enabled"),
        (PlatformVerdict::VirtualizationOff, "virtualization-off"),
    ] {
        let (_temp, fake) = windows_fake("check-only-negative");
        fake.platform(PlatformVerdict::Unknown("planning".into()));
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        // Preview and apply planning see Unknown (5 steps); the platform step sees the negative verdict.
        fake.platform_answers([PlatformVerdict::Unknown("planning".into()), verdict.clone()]);
        let outcome = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap();
        assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec![code]), "{verdict:?}");
        assert_eq!(fake.0.elevation_calls.get(), 0);
        assert!(state_commands(&fake).is_empty(), "{verdict:?}: nothing dispatched");
        assert!(executor.unsettled().unwrap().is_none(), "{verdict:?}: partial is not unsettled");
        // A new start is allowed once the platform is fine again.
        fake.platform(PlatformVerdict::Ready);
        let next = windows_preview(&fake, "wwm-next");
        assert!(next.problems.is_empty(), "{:?}", next.problems);
        let second = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", "wwm-next", &next.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap();
        assert_eq!(second.state, RunState::Done);
    }
}

#[test]
fn check_only_negative_verdict_on_resume_stops_partial_and_keeps_owned_distro() {
    // Resume of an untouched cancelled run: platform never checked, nothing dispatched.
    for (verdict, code) in [
        (PlatformVerdict::RestartRequired, "pending-restart"),
        (PlatformVerdict::NotEnabled, "platform-not-enabled"),
        (PlatformVerdict::VirtualizationOff, "virtualization-off"),
    ] {
        let (_temp, fake) = windows_fake("resume-check-only-negative");
        fake.platform(PlatformVerdict::Unknown("planning".into()));
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let cancel = Cancel::default();
        cancel.cancel();
        let first = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |_| {})
            .unwrap();
        assert_eq!(first.state, RunState::Cancelled);
        let run = first.run.unwrap();
        fake.platform(verdict.clone());
        let before = fake.wsl_commands().len();
        let resumed = resume_native(&fake, &executor, &run);
        assert_eq!((resumed.state, codes(&resumed)), (RunState::Partial, vec![code]), "{verdict:?}");
        let after = &fake.wsl_commands()[before..];
        assert!(!after.iter().any(|line| line.contains("--install") || line.starts_with("console") || line.starts_with("stdin") || line.starts_with("elevated")), "{after:?}");
        assert!(executor.unsettled().unwrap().is_none());
    }

    // An owned distro with later steps still pending: the platform check-only stop leaves it untouched.
    let (_temp, fake) = windows_fake("resume-check-only-owned");
    fake.platform(PlatformVerdict::Ready);
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "distro") {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(first.state, RunState::Cancelled);
    let run = first.run.unwrap();
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
    // Remove only the platform step's progress: the platform is unchecked while the distro is owned.
    replace_journal_records(&state, &run, |row| {
        !(matches!(row[0].as_str(), "started" | "checked" | "failed" | "skipped" | "exit" | "elevated")
            && row.get(1).map(String::as_str) == Some("0"))
    });
    fake.platform(PlatformVerdict::VirtualizationOff);
    let before = fake.wsl_commands().len();
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!(
        (resumed.state, codes(&resumed)),
        (RunState::Partial, vec!["virtualization-off"])
    );
    let after = &fake.wsl_commands()[before..];
    assert!(!after.iter().any(|line| line.starts_with("console") || line.starts_with("stdin") || line.starts_with("elevated") || line.contains("--terminate")), "{after:?}");
    assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB), "owned distro kept");
    assert!(executor.unsettled().unwrap().is_none());
}

#[test]
fn checked_check_only_step_is_not_probed_again_on_resume() {
    let (_temp, fake) = windows_fake("checked-check-only");
    fake.platform(PlatformVerdict::Unknown("planning".into()));
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let cancel = Cancel::default();
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &cancel, &mut |event| {
            if matches!(event, Event::Checked(step) if step == "linux-user") {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(first.state, RunState::Cancelled);
    let run = first.run.unwrap();
    fake.reset_platform_calls();
    fake.platform(PlatformVerdict::NotEnabled);
    assert_eq!(resume_native(&fake, &executor, &run).state, RunState::Done);
    assert_eq!(fake.platform_calls(), 0, "checked check-only platform step is never re-probed");
}

#[test]
fn exit_path_does_not_probe_again_and_cancel_before_reprobe_keeps_base_behaviour() {
    let (_temp, fake) = windows_platform_fake("exit-path-no-probe");
    fake.platform(PlatformVerdict::NotEnabled);
    fake.0.version_ok.set(true);
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let first = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(first.state, RunState::PendingRestart);
    let run = first.run.unwrap();
    fake.reset_platform_calls();
    // The second scripted answer would change the outcome if the exit path probed again.
    fake.platform_answers([PlatformVerdict::Unknown("first".into()), PlatformVerdict::Ready]);
    let resumed = resume_native(&fake, &executor, &run);
    assert_eq!((resumed.state, codes(&resumed)), (RunState::PendingRestart, vec!["platform-unproven"]));
    assert_eq!(fake.platform_calls(), 1, "only the platform-step attempt probes; never the exit path");

    // A proven nonzero exit cancelled before re-probing uses base behaviour and probes nothing.
    let (_temp, fake) = windows_platform_fake("cancel-before-reprobe");
    fake.platform(PlatformVerdict::Ready);
    fake.0.version_ok.set(false);
    fake.fail_next("platform");
    let state = _temp.0.join("state");
    let executor = Executor::open(&state).unwrap();
    let plan = windows_preview(&fake, LAB);
    let outcome = executor
        .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Partial);
    let run = outcome.run.unwrap();
    fake.reset_platform_calls();
    let cancel = Cancel::default();
    cancel.cancel();
    let resumed = executor.resume_windows(&fake, &run, GUEST, &cancel, &mut |_| {}).unwrap();
    assert_eq!(resumed.state, RunState::Cancelled);
    assert_eq!(fake.platform_calls(), 0, "cancel before re-probing probes nothing");
    assert_eq!(fake.0.elevation_calls.get(), 1);
}

#[test]
fn distro_exit_zero_without_registration_resumes_for_each_verdict() {
    for (verdict, wait) in [
        (PlatformVerdict::RestartRequired, Some("pending-restart")),
        (PlatformVerdict::NotEnabled, Some("pending-restart")),
        (PlatformVerdict::VirtualizationOff, Some("virtualization-off")),
        (PlatformVerdict::Ready, None),
        (PlatformVerdict::Unknown("x".into()), None),
    ] {
        let (_temp, fake) = windows_fake("distro-resume-verdict");
        fake.no_distro_registration();
        let state = _temp.0.join("state");
        let executor = Executor::open(&state).unwrap();
        let plan = windows_preview(&fake, LAB);
        let outcome = executor
            .apply_windows(&fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {})
            .unwrap();
        assert_eq!((outcome.state, codes(&outcome)), (RunState::Partial, vec!["distro-install-failed"]));
        let run = outcome.run.unwrap();
        let installs = |fake: &Fake| {
            fake.wsl_commands().iter().filter(|line| line.contains("--install Ubuntu-26.04")).count()
        };
        let before = installs(&fake);
        fake.platform(verdict.clone());
        if wait.is_none() {
            fake.0.distro_no_register.set(false);
        }
        let resumed = resume_native(&fake, &executor, &run);
        match wait {
            Some(code) => {
                assert_eq!(
                    (resumed.state, codes(&resumed)),
                    (RunState::PendingRestart, vec![code]),
                    "{verdict:?}"
                );
                assert_eq!(installs(&fake), before, "{verdict:?}: waits without installing");
            }
            None => {
                assert_eq!(resumed.state, RunState::Done, "{verdict:?}: may retry when name is absent");
                assert_eq!(installs(&fake), before + 1, "{verdict:?}");
                assert!(fake.0.registry.borrow().iter().any(|(_, name)| name == LAB));
            }
        }
    }
}

#[test]
fn an_unknown_verdict_still_allows_the_retry_of_an_install_that_never_ran_or_failed() {
    for (kind, first_codes) in [("declined", None), ("failed", Some(vec!["platform-unproven"]))] {
        let (temp, fake) = windows_platform_fake(&format!("unknown-retry-{kind}"));
        fake.platform(PlatformVerdict::Unknown("slow".into()));
        fake.0.version_ok.set(false);
        let executor = Executor::open(&temp.0.join("state")).unwrap();
        let plan = windows_preview(&fake, LAB);
        if kind == "declined" {
            *fake.0.elevation_error.borrow_mut() = Some(ElevatedError::not_launched(Some(1223), "declined"));
        } else {
            fake.fail_next("platform");
        }
        let first = executor.apply_windows(
            &fake, &Catalog::builtin(), "wsl-base", LAB, &plan.plan_id(), GUEST, &Cancel::default(), &mut |_| {},
        );
        match first_codes {
            None => assert_eq!(first.unwrap_err().code, "command-failed"),
            Some(expected) => {
                let first = first.unwrap();
                assert_eq!((first.state, codes(&first)), (RunState::Partial, expected), "no restart is owed");
            }
        }
        assert_eq!(fake.0.elevation_calls.get(), 1, "{kind}");
        let run = executor.runs().unwrap()[0].id.clone();
        // The explicit resume launches it again; its exit 0 is then never repeated.
        let resumed = resume_native(&fake, &executor, &run);
        assert_eq!(fake.0.elevation_calls.get(), 2, "{kind}: the retry is allowed");
        assert_eq!((resumed.state, codes(&resumed)), (RunState::PendingRestart, vec!["platform-unproven"]), "{kind}");
        resume_native(&fake, &executor, &run);
        assert_eq!(fake.0.elevation_calls.get(), 2, "{kind}: never after exit 0");
    }
}
