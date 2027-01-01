//! The creation preview backend (T5c, S10, S14), tested on any system through the public
//! routes against a fake host: nothing real is probed and no Windows or WSL command runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use win_wsl_manager::analysis_ui::App as AnalysisApp;
use win_wsl_manager::backup_ui::{App as BackupApp, Drive, Glue as BackupGlue, Request};
use win_wsl_manager::create_ui::{creation_ending, App, Glue as CreateGlue};
use win_wsl_manager::install_ui::{App as InstallApp, Glue as InstallGlue};
use win_wsl_manager::{may_close, Busy, CreationEnding};
use win_wsl_manager_engine::analysis::ANALYSIS_SCRIPT;
use win_wsl_manager_engine::guest::GUEST_INSTALL_PATH;
use win_wsl_manager_engine::host::{ElevatedError, Executor, Host, PlatformVerdict, Registered, RunState};
use win_wsl_manager_engine::install::PREVIEW_SCRIPT;
use win_wsl_manager_engine::store::{Journal, Store};
use win_wsl_manager_engine::{
    CommandOutput, SystemProbe, POWERSHELL_EXE, WSL_EXE, WSL_PACKAGE_EXE,
};

const GUEST_BYTES: &[u8] = b"fake wwm-guest bytes";
const OS_RELEASE: &str = "PRETTY_NAME=\"Ubuntu 26.04 LTS\"\nVERSION_ID=\"26.04\"\n";
const INSTALL_ANALYSIS: &str = "user\t-\t1000\nshell\t-\tok\nnone\tjq\t-\nWWM-END\t3\n";
const INSTALL_PREVIEW: &str = "aptget\t1\naptcache\t1\nroot\t0\nsudo\t1\nofflist\t1\noffer\tjq\tjq\t1.0-1\nsim\t1\t0\t0\t0\nWWM-END\t7\n";

struct Inner {
    installed: bool,
    version_ok: bool,
    distros: Vec<(String, String, bool)>,
    registry: Vec<(String, String)>,
    registry_error: Option<String>,
    probe_error: Option<String>,
    registry_panics: bool,
    gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    console_gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    probes: Vec<String>,
    mutations: Vec<String>,
    os: String,
    uid: Vec<(String, u32)>,
    conf: Vec<String>,
    terminated: Vec<String>,
    delivered: Vec<u8>,
    fail_distro: bool,
    fail_delivery: bool,
    console_error: bool,
    panic_console: bool,
    elevated_error: Option<ElevatedError>,
    elevated_calls: usize,
    cannot_start: bool,
    next_guid: u32,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            installed: true,
            version_ok: true,
            distros: Vec::new(),
            registry: Vec::new(),
            registry_error: None,
            probe_error: None,
            registry_panics: false,
            gate: None,
            console_gate: None,
            probes: Vec::new(),
            mutations: Vec::new(),
            os: "windows".into(),
            uid: Vec::new(),
            conf: Vec::new(),
            terminated: Vec::new(),
            delivered: Vec::new(),
            fail_distro: false,
            fail_delivery: false,
            console_error: false,
            panic_console: false,
            elevated_error: None,
            elevated_calls: 0,
            cannot_start: false,
            next_guid: 2,
        }
    }
}

#[derive(Default)]
struct Fake(Mutex<Inner>);

impl Fake {
    fn existing(&self, name: &str) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.distros = vec![(name.to_string(), "Stopped".into(), true)];
        inner.registry = vec![("11111111-1111-1111-1111-111111111111".into(), name.to_string())];
        drop(inner);
        self
    }

    fn missing_wsl(&self) -> &Self {
        self.0.lock().unwrap().installed = false;
        self
    }

    fn os(&self, os: &str) -> &Self {
        self.0.lock().unwrap().os = os.to_string();
        self
    }

    fn registry_error(&self, error: &str) -> &Self {
        self.0.lock().unwrap().registry_error = Some(error.to_string());
        self
    }

    fn probe_error(&self, error: &str) -> &Self {
        self.0.lock().unwrap().probe_error = Some(error.to_string());
        self
    }

    fn registry_panics(&self) -> &Self {
        self.0.lock().unwrap().registry_panics = true;
        self
    }

    fn gate(&self, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        self.0.lock().unwrap().gate = Some(gate);
        self
    }

    fn probes(&self) -> Vec<String> {
        self.0.lock().unwrap().probes.clone()
    }

    fn mutations(&self) -> Vec<String> {
        self.0.lock().unwrap().mutations.clone()
    }

    fn note_mutation(&self, what: &str) {
        self.0.lock().unwrap().mutations.push(what.to_string());
    }

    fn cannot_start(&self) -> &Self {
        self.0.lock().unwrap().cannot_start = true;
        self
    }

    fn fail_distro_create(&self) -> &Self {
        self.0.lock().unwrap().fail_distro = true;
        self
    }

    fn fail_delivery(&self) -> &Self {
        self.0.lock().unwrap().fail_delivery = true;
        self
    }

    fn delivery_works(&self) -> &Self {
        self.0.lock().unwrap().fail_delivery = false;
        self
    }

    fn wsl_ready(&self) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.installed = true;
        inner.version_ok = true;
        drop(inner);
        self
    }

    fn fail_console(&self) -> &Self {
        self.0.lock().unwrap().console_error = true;
        self
    }

    fn panic_console(&self) -> &Self {
        self.0.lock().unwrap().panic_console = true;
        self
    }

    fn add_distro(&self, name: &str) -> &Self {
        let mut inner = self.0.lock().unwrap();
        Fake::register_locked(&mut inner, name);
        drop(inner);
        self
    }

    fn console_gate(&self, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        self.0.lock().unwrap().console_gate = Some(gate);
        self
    }

    fn elevated_error(&self, error: ElevatedError) -> &Self {
        self.0.lock().unwrap().elevated_error = Some(error);
        self
    }

    fn elevated_calls(&self) -> usize {
        self.0.lock().unwrap().elevated_calls
    }

    fn delivered(&self) -> Vec<u8> {
        self.0.lock().unwrap().delivered.clone()
    }

    fn register_locked(inner: &mut Inner, name: &str) {
        let number = inner.next_guid;
        inner.next_guid += 1;
        let guid = format!("22222222-0000-0000-0000-{number:012}");
        inner.registry.push((guid, name.to_string()));
        inner.distros.push((name.to_string(), "Stopped".into(), false));
        inner.uid.push((name.to_string(), 0));
    }
}

fn out(exit_code: i32, text: &str) -> CommandOutput {
    plain(Some(exit_code), text)
}

fn list_utf16(names: &[String]) -> CommandOutput {
    let text = names.join("\r\n");
    let mut bytes = vec![0xFFu8, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    CommandOutput { exit_code: Some(0), stdout: bytes, stderr: Vec::new(), timed_out: false, truncated: false }
}

fn verbose_list(distros: &[(String, String, bool)]) -> String {
    let mut lines = Vec::new();
    for (name, state, is_default) in distros {
        let mark = if *is_default { "* " } else { "" };
        lines.push(format!("{mark}{name}    {state}    2"));
    }
    lines.join("\r\n")
}

fn plain(exit_code: Option<i32>, text: &str) -> CommandOutput {
    CommandOutput {
        exit_code,
        stdout: text.as_bytes().to_vec(),
        stderr: Vec::new(),
        timed_out: false,
        truncated: false,
    }
}

impl SystemProbe for Fake {
    fn os(&self) -> String {
        self.0.lock().unwrap().os.clone()
    }
    fn env_var(&self, _: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, path: &str) -> Result<bool, String> {
        let mut inner = self.0.lock().unwrap();
        inner.probes.push(format!("file {path}"));
        Ok(path == WSL_PACKAGE_EXE && inner.installed
            || (path == WSL_EXE && inner.installed)
            || path == POWERSHELL_EXE)
    }
    fn read_text_bounded(&self, _: &str, _: usize) -> Result<String, String> {
        Err("no such file".into())
    }
    fn run_bounded(
        &self,
        program: &str,
        args: &[&str],
        _: Duration,
        _: usize,
    ) -> Result<CommandOutput, String> {
        let (probe_error, distros) = {
            let mut inner = self.0.lock().unwrap();
            inner.probes.push(format!("run {program} {args:?}"));
            (inner.probe_error.clone(), inner.distros.clone())
        };
        if program == POWERSHELL_EXE {
            return Ok(plain(
                Some(0),
                "product_name=Windows 11 Pro\nedition=Professional\ndisplay_version=26H2\nbuild=26100.1\narchitecture=AMD64\n",
            ));
        }
        if program != WSL_EXE {
            return Err(format!("unexpected program {program}"));
        }
        if let Some(error) = probe_error {
            return Err(error);
        }
        match args {
            ["--version"] => Ok(plain(Some(0), "WSL version: 3.0.5.0\nKernel version: 6.6\n")),
            ["--list", "--verbose"] => {
                let mut lines = Vec::new();
                for (name, state, is_default) in distros {
                    let mark = if is_default { "* " } else { "" };
                    lines.push(format!("{mark}{name}    {state}    2"));
                }
                Ok(plain(Some(0), &lines.join("\r\n")))
            }
            ["--help"] => Ok(plain(
                Some(255),
                "Usage: wsl.exe\n--install\n  --name <name>\n  --no-launch\n  --version <version>\n--manage\n",
            )),
            ["--list", "--online"] => Ok(plain(Some(0), "Ubuntu-26.04\r\n")),
            _ => Err(format!("unexpected wsl arguments {args:?}")),
        }
    }
}

impl Host for Fake {
    fn platform_verdict(&self) -> PlatformVerdict {
        PlatformVerdict::Ready
    }
    fn registered(&self) -> Result<Vec<Registered>, String> {
        let (panics, error, registry, gate) = {
            let mut inner = self.0.lock().unwrap();
            inner.probes.push("registered".into());
            (
                std::mem::take(&mut inner.registry_panics),
                inner.registry_error.clone(),
                inner.registry.clone(),
                inner.gate.clone(),
            )
        };
        if panics {
            panic!("SECRET_RAW_PANIC");
        }
        if let Some(gate) = gate {
            gate.0.store(true, Ordering::SeqCst);
            let start = Instant::now();
            while !gate.1.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(registry
            .into_iter()
            .map(|(guid, name)| Registered { guid, name })
            .collect())
    }
    fn run_attached(&self, args: &[String]) -> Result<CommandOutput, String> {
        if self.0.lock().unwrap().cannot_start {
            return Err("SECRET_RAW_HOST cannot start wsl.exe".into());
        }
        self.note_mutation("attached");
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--install", "Ubuntu-26.04", "--name", name, "--no-launch", "--version", "2"] => {
                let mut inner = self.0.lock().unwrap();
                Fake::register_locked(&mut inner, name);
                let failed = inner.fail_distro;
                Ok(out(if failed { 1 } else { 0 }, ""))
            }
            ["--terminate", name] => {
                self.0.lock().unwrap().terminated.push(name.to_string());
                Ok(out(0, ""))
            }
            _ => Ok(out(1, "")),
        }
    }
    fn run_read_only(&self, args: &[String], _: Duration) -> Result<CommandOutput, String> {
        if self.0.lock().unwrap().cannot_start {
            return Err("SECRET_RAW_HOST cannot start wsl.exe".into());
        }
        let mut inner = self.0.lock().unwrap();
        inner.probes.push(format!("readonly {args:?}"));
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--version"] => {
                if inner.installed && inner.version_ok {
                    Ok(out(0, "WSL version: 3.0.5.0\nKernel version: 6.6\n"))
                } else {
                    Ok(out(1, ""))
                }
            }
            ["--list", "--verbose"] => Ok(out(0, &verbose_list(&inner.distros))),
            ["--distribution", name, "--exec", program, rest @ ..] => {
                let program: &str = program;
                let rest: &[&str] = rest;
                let uid = inner.uid.iter().find(|(known, _)| known == name).map(|(_, uid)| *uid).unwrap_or(0);
                let enabled = inner.conf.iter().any(|known| known == name);
                let terminated = inner.terminated.iter().any(|known| known == name);
                if program == "/usr/bin/id" && rest == ["-u"] {
                    Ok(out(0, &format!("{uid}\n")))
                } else if program == "/usr/bin/cat" && rest == ["/etc/os-release"] {
                    Ok(out(0, OS_RELEASE))
                } else if program == "/usr/bin/cat" && rest == ["/etc/wsl.conf"] && enabled {
                    Ok(out(0, "# >>> win-wsl-manager:wsl-boot\n[boot]\nsystemd=true\n"))
                } else if program == "/usr/bin/cat" && rest == ["/etc/wsl.conf"] {
                    Ok(out(1, ""))
                } else if program == "/usr/bin/ps" && enabled && terminated {
                    Ok(out(0, "systemd\n"))
                } else if program == "/usr/bin/ps" {
                    Ok(out(0, "init\n"))
                } else {
                    Ok(out(1, ""))
                }
            }
            _ => Ok(out(1, "")),
        }
    }
    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        timeout: Duration,
        _: &win_wsl_manager_engine::apply::Cancel,
    ) -> Result<CommandOutput, String> {
        if args == ["--list", "--quiet"] || args == ["--list", "--running", "--quiet"] {
            let names: Vec<String> = self.0.lock().unwrap().registry.iter().map(|(_, name)| name.clone()).collect();
            return Ok(list_utf16(&names));
        }
        if args.iter().any(|arg| arg == ANALYSIS_SCRIPT) {
            return Ok(out(0, INSTALL_ANALYSIS));
        }
        if args.iter().any(|arg| arg == PREVIEW_SCRIPT) {
            return Ok(out(0, INSTALL_PREVIEW));
        }
        self.run_read_only(args, timeout)
    }
    fn run_stdin(&self, args: &[String], stdin: &[u8], _: Duration) -> Result<CommandOutput, String> {
        if self.0.lock().unwrap().cannot_start {
            return Err("SECRET_RAW_HOST cannot start wsl.exe".into());
        }
        self.note_mutation("stdin");
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--distribution", name, "--user", "root", "--exec", "/usr/bin/install", "-D", "-m", "0755", "/dev/stdin", path]
                if *path == GUEST_INSTALL_PATH =>
            {
                let mut inner = self.0.lock().unwrap();
                inner.delivered = stdin.to_vec();
                let failed = inner.fail_delivery;
                Ok(out(if failed { 1 } else { 0 }, ""))
            }
            ["--distribution", name, "--user", "root", "--exec", path, arg]
                if *path == GUEST_INSTALL_PATH && arg == name =>
            {
                self.0.lock().unwrap().conf.push(name.to_string());
                Ok(out(0, "applied run-0000000000000-0-0\n"))
            }
            _ => Ok(out(1, "")),
        }
    }
    fn run_console(&self, args: &[String]) -> Result<CommandOutput, String> {
        if self.0.lock().unwrap().cannot_start {
            return Err("SECRET_RAW_HOST cannot start wsl.exe".into());
        }
        self.note_mutation("console");
        let gate = self.0.lock().unwrap().console_gate.clone();
        if let Some(gate) = gate {
            gate.0.store(true, Ordering::SeqCst);
            let start = Instant::now();
            while !gate.1.load(Ordering::SeqCst) {
                assert!(start.elapsed() < Duration::from_secs(10), "the console gate was never released");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if std::mem::take(&mut self.0.lock().unwrap().console_error) {
            return Err("SECRET_RAW_CONSOLE cannot start".into());
        }
        if std::mem::take(&mut self.0.lock().unwrap().panic_console) {
            panic!("SECRET_RAW_CONSOLE_PANIC");
        }
        if let ["--distribution", name] = args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            let mut inner = self.0.lock().unwrap();
            inner.uid.retain(|(known, _)| known != name);
            inner.uid.push((name.to_string(), 1000));
        }
        Ok(out(0, ""))
    }
    fn run_elevated_platform_install(&self) -> Result<CommandOutput, ElevatedError> {
        self.note_mutation("elevated");
        let mut inner = self.0.lock().unwrap();
        inner.elevated_calls += 1;
        if inner.cannot_start {
            return Err(ElevatedError::not_launched(None, "SECRET_RAW_ELEVATION cannot start"));
        }
        if let Some(error) = inner.elevated_error.take() {
            return Err(error);
        }
        Ok(out(0, ""))
    }
    fn export(
        &self,
        _: &str,
        _: &std::path::Path,
        _: &win_wsl_manager_engine::apply::Cancel,
    ) -> Result<CommandOutput, String> {
        self.note_mutation("export");
        Err("no".into())
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the notification glue recorded: one entry per run end, with the language.
type Notes = Arc<Mutex<Vec<(CreationEnding, String)>>>;

struct Fixture {
    _temp: Temp,
    app: Arc<App>,
    analysis: Arc<AnalysisApp>,
    backup: Arc<BackupApp>,
    install: Arc<InstallApp>,
    fake: Arc<Fake>,
    busy: Arc<Busy>,
    journal: PathBuf,
    notes: Notes,
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("wwm-create-ui-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let temp = Temp(base.clone());
    let fake = Arc::new(Fake::default());
    let busy = Busy::shared();
    let journal = base.join("host-journal");
    let notes: Notes = Arc::new(Mutex::new(Vec::new()));
    let recorded = notes.clone();
    let app = Arc::new(App::new(
        fake.clone(),
        busy.clone(),
        CreateGlue { notify: Arc::new(move |end, lang| recorded.lock().unwrap().push((end, lang.to_string()))) },
        GUEST_BYTES.to_vec(),
        Some(journal.clone()),
    ));
    let analysis = Arc::new(AnalysisApp::new(fake.clone(), busy.clone()));
    let install = Arc::new(InstallApp::new(
        fake.clone(),
        busy.clone(),
        InstallGlue { now: Arc::new(Instant::now), notify: Arc::new(|_, _| ()) },
    ));
    let backup_base = base.clone();
    let backup = Arc::new(BackupApp::with_busy(
        fake.clone(),
        BackupGlue {
            drives: Box::new(|| vec![Drive { letter: "C:".into(), free: 100 }]),
            stamp: Box::new(|| "2026-02-14-153004".into()),
            now: Arc::new(Instant::now),
            path_for: Box::new(move |display| backup_base.join(display.replace('\\', "/"))),
            keep_awake: Arc::new(|_| ()),
            notify: Arc::new(|_, _| ()),
        },
        PathBuf::from(r"C:\WinWslManager\wwm.exe"),
        busy.clone(),
    ));
    Fixture { _temp: temp, app, analysis, backup, install, fake, busy, journal, notes }
}

fn get(app: &App) -> (u16, String) {
    let answer = app.reply(Request {
        method: "GET",
        path: "/api/create/state",
        origin: None,
        token: None,
        body: &[],
    });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn post(app: &App, path: &str, body: &str, token: Option<&str>, origin: Option<&str>) -> (u16, String) {
    let answer = app.reply(Request {
        method: "POST",
        path,
        origin,
        token,
        body: body.as_bytes(),
    });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let at = json.find(&needle)? + needle.len();
    let rest = &json[at..];
    if let Some(rest) = rest.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(rest[..end].to_string());
    }
    let end = rest.find([',', '}'])?;
    Some(rest[..end].to_string())
}

fn token(app: &App) -> String {
    field(&get(app).1, "token").expect("the create state carries the token")
}

fn ask(app: &App, name: &str) -> (u16, String) {
    let body = format!("{{\"name\":\"{name}\"}}");
    post(
        app,
        "/api/create/preview",
        &body,
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
}

fn poll(app: &App, until: &[&str], seconds: u64) -> String {
    let start = Instant::now();
    loop {
        let (_, json) = get(app);
        let phase = field(&json, "phase").unwrap_or_default();
        if until.contains(&phase.as_str()) {
            return json;
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            panic!("still {phase} after {seconds}s: {json}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ready(app: &App, name: &str) -> String {
    assert_eq!(ask(app, name).1, "{\"ok\":true}");
    poll(app, &["ready", "error"], 5)
}

fn gate() -> Arc<(AtomicBool, AtomicBool)> {
    Arc::new((AtomicBool::new(false), AtomicBool::new(false)))
}

fn wait_started(gate: &Arc<(AtomicBool, AtomicBool)>) {
    let start = Instant::now();
    while !gate.0.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(5), "the fake was never entered");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits with a deadline for the notification callback, which runs after the phase change
/// the poll already saw; returns once the expected entries are all there and none extra.
fn wait_notes(notes: &Notes, expected: &[(CreationEnding, &str)], what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let want: Vec<(CreationEnding, String)> = expected.iter().map(|(end, lang)| (*end, lang.to_string())).collect();
    loop {
        let got = notes.lock().unwrap().clone();
        if got.len() >= want.len() {
            assert_eq!(got, want, "{what}");
            return;
        }
        assert!(Instant::now() < deadline, "{what}: the notification never arrived: {got:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn plan_id(json: &str) -> String {
    field(json, "planId").expect("the ready preview carries planId")
}

fn start_plan_lang(app: &App, id: &str, lang: &str) -> (u16, String) {
    post(
        app,
        "/api/create/start",
        &format!("{{\"planId\":\"{id}\",\"lang\":\"{lang}\"}}"),
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
}

fn start_plan(app: &App, id: &str) -> (u16, String) {
    start_plan_lang(app, id, "es")
}

fn cancel(app: &App) -> (u16, String) {
    post(app, "/api/create/cancel", "{}", Some(&token(app)), Some("http://wwm.localhost"))
}

fn resume_run_lang(app: &App, run: &str, lang: &str) -> (u16, String) {
    post(
        app,
        "/api/create/resume",
        &format!("{{\"run\":\"{run}\",\"lang\":\"{lang}\"}}"),
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
}

fn resume_run(app: &App, run: &str) -> (u16, String) {
    resume_run_lang(app, run, "es")
}

fn settle_run(app: &App, run: &str, ack: bool) -> (u16, String) {
    post(
        app,
        "/api/create/settle",
        &format!("{{\"run\":\"{run}\",\"acknowledged\":{ack}}}"),
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
}

fn unsettled_json(json: &str) -> String {
    let at = json.find("\"unsettled\":").expect("state carries unsettled");
    let rest = &json[at..];
    rest[..rest.find(",\"journalError\":").unwrap_or(rest.len())].to_string()
}

fn resumable_json(json: &str) -> String {
    let at = json.find("\"resumable\":").expect("state carries resumable");
    let rest = &json[at..];
    rest[..rest.find(",\"freshPreviewRequired\":").unwrap_or(rest.len())].to_string()
}

fn craft_unsettled(journal: &Path) {
    craft_unsettled_as(journal, "run-0000000000000-0-0");
}

fn craft_unsettled_as(journal: &Path, id: &str) {
    let _ = Store::open(journal).unwrap();
    let dir = journal.join("runs").join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut log = Journal::create(&dir.join("journal")).unwrap();
    log.append(&["begin", "host-1", "plan-id", "wsl-base", "wwm-lab", "hash", "0"]).unwrap();
    log.append(&["step", "0", "wsl2"]).unwrap();
    log.append(&["prepared", "0"]).unwrap();
}

/// A pending-restart journal carrying the exact problem code the engine recorded.
fn craft_unsettled_pending_with_code(journal: &Path, id: &str, code: &str) {
    let _ = Store::open(journal).unwrap();
    let dir = journal.join("runs").join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut log = Journal::create(&dir.join("journal")).unwrap();
    log.append(&["begin", "host-1", "plan-id", "wsl-base", "wwm-lab", "hash", "0"]).unwrap();
    log.append(&["step", "0", "wsl2"]).unwrap();
    log.append(&["prepared", "0"]).unwrap();
    log.append(&["failed", "0", code, "0"]).unwrap();
    log.append(&["end", "pending-restart", "0"]).unwrap();
}

fn count_runs(journal: &Path) -> usize {
    fs::read_dir(journal.join("runs")).map(|entries| entries.count()).unwrap_or(0)
}

fn wait_close_requested(app: &App) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if get(app).1.contains("\"closeRequested\":true") {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("closeRequested never became true: {}", get(app).1);
}

#[test]
fn the_routes_are_guarded_and_start_nothing() {
    let f = fixture("guard");
    let good = "{\"name\":\"wwm-lab\"}";
    let (status, body) = post(&f.app, "/api/create/preview", good, Some("wrong"), None);
    assert_eq!(status, 403, "{body}");
    assert_eq!(body, "{\"ok\":false,\"code\":\"refused\"}");
    let t = token(&f.app);
    let (status, body) = post(&f.app, "/api/create/preview", good, Some(&t), Some("http://evil.example"));
    assert_eq!(status, 403, "{body}");
    assert_eq!(body, "{\"ok\":false,\"code\":\"refused\"}");
    let big = format!("{{\"name\":\"wwm-lab\",\"pad\":\"{}\"}}", "x".repeat(16_000));
    let (status, body) = post(&f.app, "/api/create/preview", &big, Some(&t), None);
    assert_eq!(status, 403, "{body}");
    assert_eq!(body, "{\"ok\":false,\"code\":\"refused\"}");
    let get_preview = f.app.reply(Request {
        method: "GET",
        path: "/api/create/preview",
        origin: None,
        token: None,
        body: &[],
    });
    assert_eq!(get_preview.status, 405);
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("idle"), "{json}");
    assert!(json.contains("\"preview\":null") && json.contains("\"error\":null"), "{json}");
    assert!(f.fake.probes().is_empty(), "a guarded request probed: {:?}", f.fake.probes());
    // The changing routes share the guard; apply, close and remove do not exist.
    let start_body = "{\"planId\":\"x\",\"lang\":\"es\"}";
    let (status, body) = post(&f.app, "/api/create/start", start_body, Some("wrong"), None);
    assert_eq!((status, body.as_str()), (403, "{\"ok\":false,\"code\":\"refused\"}"));
    let (status, body) = post(&f.app, "/api/create/cancel", "{}", Some(&t), Some("http://evil.example"));
    assert_eq!((status, body.as_str()), (403, "{\"ok\":false,\"code\":\"refused\"}"));
    let get_start = f.app.reply(Request { method: "GET", path: "/api/create/start", origin: None, token: None, body: &[] });
    assert_eq!(get_start.status, 405);
    let get_cancel = f.app.reply(Request { method: "GET", path: "/api/create/cancel", origin: None, token: None, body: &[] });
    assert_eq!(get_cancel.status, 405);
    for path in ["/api/create/apply", "/api/create/close", "/api/create/remove"] {
        let (status, _) = post(&f.app, path, good, Some(&t), None);
        assert_eq!(status, 404, "{path}");
    }
    // Resume and settle exist, share the guard and are POST only.
    for path in ["/api/create/resume", "/api/create/settle"] {
        let (status, body) = post(&f.app, path, "{}", Some("wrong"), None);
        assert_eq!((status, body.as_str()), (403, "{\"ok\":false,\"code\":\"refused\"}"), "{path}");
        let get_answer = f.app.reply(Request { method: "GET", path, origin: None, token: None, body: &[] });
        assert_eq!(get_answer.status, 405, "{path}");
    }
    assert!(f.fake.probes().is_empty(), "a guarded request probed: {:?}", f.fake.probes());
    assert!(f.fake.mutations().is_empty());
}

#[test]
fn invalid_names_are_refused_before_probing() {
    let f = fixture("names");
    let long = "a".repeat(65);
    for name in [
        "",
        " ",
        "-starts-with-dash",
        ".hidden",
        "has space",
        "has/slash",
        "semi;colon",
        "ñandu",
        long.as_str(),
    ] {
        let (_, body) = ask(&f.app, name);
        assert_eq!(body, "{\"ok\":false,\"code\":\"invalid-distro-name\"}", "{name:?}: {body}");
    }
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("idle"), "{json}");
    assert!(f.fake.probes().is_empty(), "an invalid name probed: {:?}", f.fake.probes());
    assert!(f.fake.mutations().is_empty());
    // The boundary length and all allowed characters are accepted.
    let ok = format!("A1._-{}", "a".repeat(59));
    assert_eq!(ok.len(), 64);
    assert_eq!(ask(&f.app, &ok).1, "{\"ok\":true}");
    let json = poll(&f.app, &["ready", "error"], 5);
    assert!(json.contains(&format!("\"name\":\"{ok}\"")), "{json}");
}

#[test]
fn only_one_name_field_is_accepted_and_every_other_body_is_refused_before_any_work() {
    let f = fixture("body-contract");
    let t = token(&f.app);
    let reject = |body: &str| {
        let (status, answer) = post(&f.app, "/api/create/preview", body, Some(&t), Some("http://wwm.localhost"));
        assert_eq!(status, 200, "{body}: {answer}");
        assert_eq!(answer, "{\"ok\":false,\"code\":\"invalid-request\"}", "{body}");
    };
    // The old override body from the first version is now an explicit rejection.
    reject("{\"name\":\"wwm-lab\",\"profile\":\"devtop\",\"release\":\"Ubuntu-24.04\",\"user\":\"me\",\"password\":\"secret\"}");
    for body in [
        "{\"name\":\"wwm-lab\",\"profile\":\"devtop\"}",
        "{\"name\":\"wwm-lab\",\"release\":\"Ubuntu-24.04\"}",
        "{\"name\":\"wwm-lab\",\"apply\":true}",
        "{\"name\":\"wwm-lab\",\"unknown\":1}",
        "{\"name\":\"first\",\"name\":\"second\"}",
        "{\"name\":\"same\",\"name\":\"same\"}",
        "{\"profile\":\"wsl-base\",\"name\":\"wwm-lab\"}",
        "{\"distro\":\"wwm-lab\"}",
        "{}",
        "[]",
        "",
        "   ",
        "not json",
        "{",
        "{\"name\":}",
        "{\"name\":\"wwm-lab\"",
        "{\"name\":123}",
        "{\"name\":null}",
        "{\"name\":true}",
        "{\"name\":[\"wwm-lab\"]}",
        "{\"name\":{\"value\":\"wwm-lab\"}}",
        "{\"name\":\"wwm\nlab\"}",
        "{\"name\":\"wwm-lab\"} trailing",
        "{\"name\":\"wwm-lab\"}{}",
        "{\"name\":\"wwm-lab\"},",
    ] {
        reject(body);
    }
    let (status, bytes) = post(&f.app, "/api/create/preview", "", Some(&t), None);
    assert_eq!((status, bytes.as_str()), (200, "{\"ok\":false,\"code\":\"invalid-request\"}"));
    let invalid_utf8 = f.app.reply(Request {
        method: "POST",
        path: "/api/create/preview",
        origin: Some("http://wwm.localhost"),
        token: Some(&t),
        body: b"{\"name\":\"\xff\"}",
    });
    assert_eq!(invalid_utf8.status, 200);
    assert_eq!(String::from_utf8(invalid_utf8.body).unwrap(), "{\"ok\":false,\"code\":\"invalid-request\"}");
    // None of them touched the state, the host or the shared busy place.
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("idle"), "{json}");
    assert!(json.contains("\"preview\":null") && json.contains("\"error\":null"), "{json}");
    assert!(f.fake.probes().is_empty(), "a refused body probed: {:?}", f.fake.probes());
    assert!(f.fake.mutations().is_empty());
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    // A single valid name with legal JSON whitespace still works.
    let spaced = " \n\t{ \"name\" : \"wwm-lab\" } \r\n";
    assert_eq!(post(&f.app, "/api/create/preview", spaced, Some(&t), Some("http://wwm.localhost")).1, "{\"ok\":true}");
    let ready_json = poll(&f.app, &["ready", "error"], 5);
    let plan_id = field(&ready_json, "planId").expect("planId");
    assert!(ready_json.contains("\"name\":\"wwm-lab\""), "{ready_json}");
    // A refused body does not replace an already shown preview.
    let probes = f.fake.probes().len();
    reject("{\"name\":\"other\",\"profile\":\"devtop\"}");
    let (_, after) = get(&f.app);
    assert_eq!(field(&after, "phase").as_deref(), Some("ready"), "{after}");
    assert!(after.contains(&plan_id), "the shown preview changed: {after}");
    assert_eq!(f.fake.probes().len(), probes, "a refused body probed");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn first_distro_preview_is_ready_without_a_warning_and_safe_step_facts() {
    let f = fixture("first");
    // The first success body carries only the user's name.
    let body = "{\"name\":\"wwm-lab\"}";
    let t = token(&f.app);
    assert_eq!(
        post(&f.app, "/api/create/preview", body, Some(&t), Some("http://wwm.localhost".into())).1,
        "{\"ok\":true}"
    );
    let json = poll(&f.app, &["ready", "error"], 5);
    assert!(json.contains("\"phase\":\"ready\""), "{json}");
    let preview = &json[json.find("\"preview\":").unwrap()..];
    let plan_id = field(preview, "planId").expect("planId");
    assert_eq!(plan_id.len(), 64, "{plan_id}");
    assert!(plan_id.bytes().all(|b| b.is_ascii_hexdigit()), "{plan_id}");
    assert!(preview.contains("\"name\":\"wwm-lab\""), "{preview}");
    assert!(preview.contains("\"profile\":\"wsl-base\""), "{preview}");
    assert!(preview.contains("\"release\":\"Ubuntu-26.04\""), "{preview}");
    assert!(preview.contains("\"status\":\"ready\""), "{preview}");
    assert!(preview.contains("\"blocked\":false"), "{preview}");
    assert!(preview.contains("\"warnings\":[]"), "{preview}");
    assert!(preview.contains("\"problems\":[]"), "{preview}");
    assert!(preview.contains("\"replanAfter\":true"), "{preview}");
    assert!(preview.contains("\"interactive\":true"), "{preview}");
    assert!(preview.contains("\"needsAdmin\":false"), "{preview}");
    assert!(preview.contains("\"mayRestartWindows\":false"), "{preview}");
    for id in ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"] {
        assert!(preview.contains(&format!("\"id\":\"{id}\"")), "{id}: {preview}");
    }
    // Safe structured facts only: no commands, host paths, file contents or credentials.
    assert!(!preview.contains("command"), "{preview}");
    assert!(!preview.contains("wsl.exe"), "{preview}");
    assert!(!preview.contains("C:\\Windows") && !preview.contains("Windows 11"), "{preview}");
    assert!(!preview.contains("detail"), "{preview}");
    assert!(f.fake.mutations().is_empty(), "preview ran a mutation: {:?}", f.fake.mutations());
    // A different name changes the identifier, and a new preview replaces the old one.
    let first_id = plan_id;
    let json = ready(&f.app, "other-lab");
    assert_eq!(field(&json, "name").as_deref(), Some("other-lab"), "{json}");
    assert_ne!(field(&json, "planId").as_deref(), Some(first_id.as_str()), "{json}");
}

#[test]
fn existing_wsl2_is_ready_without_warnings_and_a_collision_is_blocked() {
    let f = fixture("blocked");
    f.fake.existing("Ubuntu-26.04");
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"status\":\"ready\""), "{json}");
    assert!(json.contains("\"blocked\":false"), "{json}");
    assert!(json.contains("\"warnings\":[]"), "{json}");
    assert!(json.contains("\"problems\":[]"), "{json}");
    assert!(json.contains("\"steps\":["), "{json}");
    // The existing name is blocked, reported with codes only and no steps.
    for name in ["Ubuntu-26.04", "ubuntu-26.04"] {
        let json = ready(&f.app, name);
        assert!(json.contains("\"status\":\"blocked\""), "{json}");
        assert!(json.contains("\"blocked\":true"), "{json}");
        assert!(json.contains("\"problems\":[\"distro-exists\"]"), "{json}");
        assert!(json.contains("\"warnings\":[]"), "{json}");
        assert!(json.contains("\"steps\":[]"), "{json}");
        assert!(json.contains(&format!("\"name\":\"{name}\"")), "{json}");
        assert!(field(&json, "planId").is_some(), "{json}");
    }
    assert!(f.fake.mutations().is_empty());
}

#[test]
fn missing_wsl_preview_reports_admin_and_restart_facts_without_running_them() {
    let f = fixture("missing-wsl");
    f.fake.missing_wsl();
    let json = ready(&f.app, "fresh-lab");
    assert!(json.contains("\"status\":\"ready\""), "{json}");
    assert!(json.contains("\"blocked\":false"), "{json}");
    assert!(json.contains("\"warnings\":[]"), "{json}");
    assert!(json.contains("\"problems\":[]"), "{json}");
    assert!(json.contains("\"replanAfter\":true"), "{json}");
    let preview = &json[json.find("\"preview\":").unwrap()..];
    assert_eq!(preview.matches("\"id\":\"").count(), 1, "{preview}");
    assert!(preview.contains("\"id\":\"wsl2\""), "{preview}");
    assert!(preview.contains("\"needsAdmin\":true"), "{preview}");
    assert!(preview.contains("\"mayRestartWindows\":true"), "{preview}");
    assert!(preview.contains("\"interactive\":false"), "{preview}");
    assert!(f.fake.mutations().is_empty(), "missing-WSL preview ran: {:?}", f.fake.mutations());
}

#[test]
fn host_failures_become_codes_without_raw_errors() {
    let f = fixture("registry-error");
    f.fake.registry_error("SECRET_RAW_REGISTRY C:\\Users\\someone");
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"status\":\"blocked\""), "{json}");
    assert!(json.contains("\"blocked\":true"), "{json}");
    assert!(json.contains("\"problems\":[\"registry-unreadable\"]"), "{json}");
    assert!(!json.contains("SECRET_RAW"), "raw registry error travelled: {json}");
    assert!(!json.contains("detail"), "{json}");
    assert!(json.contains("\"steps\":[]"), "{json}");

    let f = fixture("probe-error");
    f.fake.probe_error("SECRET_RAW_PROBE failed with path C:\\secret");
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"status\":\"blocked\""), "{json}");
    assert!(json.contains("\"wsl-unknown\""), "{json}");
    assert!(json.contains("\"problems\":["), "{json}");
    assert!(!json.contains("SECRET_RAW"), "raw probe error travelled: {json}");
    assert!(!json.contains("detail"), "{json}");
}

#[test]
fn planning_is_nonblocking_and_uses_the_shared_busy_place() {
    let f = fixture("busy");
    let g = gate();
    f.fake.gate(g.clone());
    let start = Instant::now();
    assert_eq!(ask(&f.app, "slow-lab").1, "{\"ok\":true}");
    assert!(start.elapsed() < Duration::from_secs(1), "the preview request blocked the page");
    wait_started(&g);
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("planning"), "{json}");
    assert!(json.contains("\"preview\":null"), "{json}");
    // The same part and the other parts sharing Busy are refused while it runs.
    let (_, body) = ask(&f.app, "other-lab");
    assert_eq!(body, "{\"ok\":false,\"code\":\"busy\"}");
    let analysis_token = field(
        &String::from_utf8(
            f.analysis
                .reply(Request { method: "GET", path: "/api/analysis/state", origin: None, token: None, body: &[] })
                .body,
        )
        .unwrap(),
        "token",
    )
    .unwrap();
    let answer = f.analysis.reply(Request {
        method: "POST",
        path: "/api/analysis/start",
        origin: Some("http://wwm.localhost"),
        token: Some(&analysis_token),
        body: b"{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"bash\"],\"allowStart\":false}",
    });
    assert_eq!(String::from_utf8(answer.body).unwrap(), "{\"ok\":false,\"code\":\"busy\"}");
    assert!(!f.busy.claim("backup"), "the shared busy place was free while create planned");
    g.1.store(true, Ordering::SeqCst);
    poll(&f.app, &["ready"], 5);
    // Once finished the busy place is free again, in both directions.
    assert!(f.busy.claim("backup"));
    let before = f.fake.probes().len();
    assert_eq!(ask(&f.app, "other-lab").1, "{\"ok\":false,\"code\":\"busy\"}");
    assert_eq!(f.fake.probes().len(), before, "a busy refusal probed");
    f.busy.release("backup");
    let json = ready(&f.app, "other-lab");
    assert!(json.contains("\"name\":\"other-lab\""), "{json}");
}

#[test]
fn a_new_preview_replaces_the_shown_one_and_never_leaves_a_stale_answer() {
    let f = fixture("stale");
    let first = ready(&f.app, "first-lab");
    let first_id = field(&first, "planId").unwrap();
    let g = gate();
    f.fake.gate(g.clone());
    assert_eq!(ask(&f.app, "second-lab").1, "{\"ok\":true}");
    wait_started(&g);
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("planning"), "{json}");
    assert!(json.contains("\"preview\":null"), "the old preview stayed while planning: {json}");
    assert!(!json.contains(&first_id), "{json}");
    g.1.store(true, Ordering::SeqCst);
    let json = poll(&f.app, &["ready"], 5);
    assert!(json.contains("\"name\":\"second-lab\""), "{json}");
    assert!(!json.contains("first-lab"), "{json}");
    assert_ne!(field(&json, "planId").as_deref(), Some(first_id.as_str()), "{json}");
}

#[test]
fn panics_spawn_failures_and_non_windows_hosts_are_errors_and_free_busy() {
    // A panic while planning ends as internal-error, with no raw panic text.
    let f = fixture("panic");
    f.fake.registry_panics();
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"phase\":\"error\""), "{json}");
    assert!(json.contains("\"error\":{\"code\":\"internal-error\"}"), "{json}");
    assert!(!json.contains("SECRET_RAW"), "{json}");
    // The busy place is free and the next preview works.
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"phase\":\"ready\""), "{json}");

    // A thread that cannot start restores the previous phase and releases Busy.
    let f = fixture("spawn");
    f.app.set_spawn_failure(true);
    assert_eq!(ask(&f.app, "wwm-lab").1, "{\"ok\":false,\"code\":\"internal-error\"}");
    assert!(f.notes.lock().unwrap().is_empty(), "a preview that never started notified");
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("idle"), "{json}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    f.app.set_spawn_failure(false);
    let shown = ready(&f.app, "first-lab");
    let first_id = field(&shown, "planId").unwrap();
    f.app.set_spawn_failure(true);
    assert_eq!(ask(&f.app, "wwm-lab").1, "{\"ok\":false,\"code\":\"internal-error\"}");
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "phase").as_deref(), Some("ready"), "{json}");
    assert!(json.contains(&first_id), "the shown preview was lost: {json}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    f.app.set_spawn_failure(false);
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"name\":\"wwm-lab\""), "{json}");

    // A non-Windows host is refused with its code only.
    let f = fixture("not-windows");
    f.fake.os("darwin");
    let json = ready(&f.app, "wwm-lab");
    assert!(json.contains("\"phase\":\"error\""), "{json}");
    assert!(json.contains("\"error\":{\"code\":\"not-native-windows\"}"), "{json}");
    assert!(!json.contains("Windows inventory"), "{json}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

// --- T5c unit 1: running the consented creation preview ----------------------

#[test]
fn an_accepted_preview_runs_to_done_with_progress_and_injected_guest_and_journal() {
    let f = fixture("accepted");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"phase\":\"finished\""), "{done}");
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"done\""), "{finished}");
    assert!(finished.contains("\"code\":null"), "{finished}");
    let run = field(finished, "run").expect("finished carries the run id");
    assert!(run.starts_with("run-"), "{run}");
    assert!(done.contains("\"preview\":null"), "{done}");
    // The injected bytes and journal folder were used, never the WebView data folder.
    assert_eq!(f.fake.delivered(), GUEST_BYTES);
    assert!(f.journal.join("runs").join(&run).join("journal").is_file());
    let mutations = f.fake.mutations();
    assert!(mutations.iter().any(|m| m == "attached"), "{mutations:?}");
    assert!(mutations.iter().any(|m| m == "console"), "{mutations:?}");
    assert!(mutations.iter().any(|m| m == "stdin"), "{mutations:?}");
    assert!(!mutations.iter().any(|m| m == "elevated" || m == "export"), "{mutations:?}");
    // The preview was consumed: the same consent starts nothing a second time.
    let probes = f.fake.probes().len();
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"no-preview\"}");
    assert_eq!(f.fake.probes().len(), probes, "a reused planId probed the host");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn start_refuses_extra_wrong_stale_blocked_and_guarded_bodies_before_host_or_state() {
    let f = fixture("refusals");
    let shown = ready(&f.app, "wwm-lab");
    let first = plan_id(&shown);
    let probes = f.fake.probes().len();
    let mutations = f.fake.mutations().len();
    let t = token(&f.app);
    let reject_guard = |body: &str| {
        let (status, answer) = post(&f.app, "/api/create/start", body, Some("wrong"), Some("http://wwm.localhost"));
        assert_eq!((status, answer.as_str()), (403, "{\"ok\":false,\"code\":\"refused\"}"));
    };
    reject_guard(&format!("{{\"planId\":\"{first}\",\"lang\":\"es\"}}"));
    let big = format!("{{\"planId\":\"{}\",\"lang\":\"es\",\"pad\":\"{}\"}}", first, "x".repeat(16_000));
    let (status, answer) = post(&f.app, "/api/create/start", &big, Some(&t), None);
    assert_eq!((status, answer.as_str()), (403, "{\"ok\":false,\"code\":\"refused\"}"));
    let reject = |body: &str| {
        let (_, answer) = post(&f.app, "/api/create/start", body, Some(&t), Some("http://wwm.localhost"));
        assert_eq!(answer, "{\"ok\":false,\"code\":\"invalid-request\"}", "{body}: {answer}");
    };
    for body in [
        format!("{{\"planId\":\"{first}\",\"lang\":\"es\",\"extra\":1}}"),
        format!("{{\"planId\":\"{first}\",\"lang\":\"es\",\"name\":\"wwm-lab\"}}"),
        format!("{{\"planId\":\"{first}\",\"planId\":\"{first}\",\"lang\":\"es\"}}"),
        format!("{{\"planId\":\"{first}\",\"lang\":\"es\",\"lang\":\"en\"}}"),
        format!("{{\"planId\":\"{first}\"}}"),
        "{\"lang\":\"es\"}".into(),
        "{\"name\":\"wwm-lab\"}".into(),
        "{\"planId\":123,\"lang\":\"es\"}".into(),
        format!("{{\"planId\":\"{first}\",\"lang\":true}}"),
        format!("{{\"planId\":[\"{first}\"],\"lang\":\"es\"}}"),
        format!("{{\"planId\":\"{first}\",\"lang\":\"es\"}} trailing"),
        "{}".into(),
        "".into(),
    ] {
        reject(&body);
    }
    let (_, answer) = post(&f.app, "/api/create/start", &format!("{{\"planId\":\"{first}\",\"lang\":\"fr\"}}"), Some(&t), Some("http://wwm.localhost"));
    assert_eq!(answer, "{\"ok\":false,\"code\":\"bad-language\"}");
    let (_, answer) = post(&f.app, "/api/create/start", &format!("{{\"planId\":\"x\",\"lang\":\"es\"}}"), Some(&t), Some("http://wwm.localhost"));
    assert_eq!(answer, "{\"ok\":false,\"code\":\"preview-stale\"}");
    // A different finished preview makes the old id stale and keeps the shown one.
    let other = ready(&f.app, "other-lab");
    let second = plan_id(&other);
    assert_ne!(first, second);
    let probes_before = f.fake.probes().len();
    let mutations_before = f.fake.mutations().len();
    assert_eq!(start_plan(&f.app, &first).1, "{\"ok\":false,\"code\":\"preview-stale\"}");
    let (_, json) = get(&f.app);
    assert!(json.contains(&second), "the shown preview changed: {json}");
    assert_eq!(f.fake.probes().len(), probes_before, "a stale start probed");
    assert_eq!(f.fake.mutations().len(), mutations_before);
    // A blocked preview refuses its own id and stays shown.
    f.fake.existing("wwm-lab");
    let blocked = ready(&f.app, "wwm-lab");
    let blocked_id = plan_id(&blocked);
    assert!(blocked.contains("\"blocked\":true"), "{blocked}");
    let probes_before = f.fake.probes().len();
    let mutations_before = f.fake.mutations().len();
    assert_eq!(start_plan(&f.app, &blocked_id).1, "{\"ok\":false,\"code\":\"preview-blocked\"}");
    let (_, json) = get(&f.app);
    assert!(json.contains(&blocked_id), "the blocked preview was consumed: {json}");
    assert_eq!(f.fake.probes().len(), probes_before, "a blocked start probed");
    assert_eq!(f.fake.mutations().len(), mutations_before);
    assert!(f.fake.probes().len() >= probes && f.fake.mutations().len() >= mutations);
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn busy_is_refused_both_ways_and_unsettled_or_engine_refusals_map_cleanly() {
    // Another part holds Busy: the start is refused without consuming the preview or probing.
    let f = fixture("busy-start");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let probes = f.fake.probes().len();
    let mutations = f.fake.mutations().len();
    assert!(f.busy.claim("backup"));
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"busy\"}");
    f.busy.release("backup");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    let (_, json) = get(&f.app);
    assert!(json.contains(&id), "a busy refusal consumed the preview: {json}");
    // While the creation runs, Busy is held both ways.
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    wait_started(&g);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"busy\"}");
    assert_eq!(ask(&f.app, "other-lab").1, "{\"ok\":false,\"code\":\"busy\"}");
    assert!(!f.busy.claim("backup"), "Busy was free while creation ran");
    g.1.store(true, Ordering::SeqCst);
    poll(&f.app, &["finished"], 10);
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");

    // A pending-restart run is unsettled: a new preview works, its start is refused.
    let pending = fixture("pending-restart");
    pending.fake.missing_wsl();
    let shown = ready(&pending.app, "wwm-lab");
    assert_eq!(start_plan(&pending.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&pending.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(done.contains("\"phase\":\"finished\""), "{done}");
    assert!(finished.contains("\"state\":\"pending-restart\""), "{finished}");
    assert!(finished.contains("\"code\":\"pending-restart\""), "{finished}");
    assert!(field(finished, "run").is_some(), "{finished}");
    let next = ready(&pending.app, "next-lab");
    let probes = pending.fake.probes().len();
    let mutations = pending.fake.mutations().len();
    assert_eq!(start_plan(&pending.app, &plan_id(&next)).1, "{\"ok\":false,\"code\":\"unfinished-run\"}");
    assert_eq!(pending.fake.probes().len(), probes, "an unsettled refusal probed");
    assert_eq!(pending.fake.mutations().len(), mutations);
    let (_, json) = get(&pending.app);
    assert!(json.contains(&plan_id(&next)) && json.contains("\"phase\":\"ready\""), "{json}");

    // The engine's own unfinished-run refusal also ends with its stable code.
    let engine = fixture("engine-unfinished");
    let shown = ready(&engine.app, "wwm-lab");
    let gate = gate();
    engine.app.set_apply_gate(Some(gate.clone()));
    assert_eq!(start_plan(&engine.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&gate);
    let probes = engine.fake.probes().len();
    let mutations = engine.fake.mutations().len();
    craft_unsettled(&engine.journal);
    gate.1.store(true, Ordering::SeqCst);
    let done = poll(&engine.app, &["error", "finished"], 5);
    assert!(done.contains("\"phase\":\"error\""), "{done}");
    assert!(done.contains("\"error\":{\"code\":\"unfinished-run\"}"), "{done}");
    assert_eq!(engine.fake.probes().len(), probes);
    assert_eq!(engine.fake.mutations().len(), mutations);
    assert!(engine.busy.claim("backup"));
    engine.busy.release("backup");
}

#[test]
fn command_pending_elevation_uncertain_and_delivery_failures_report_codes_only() {
    // A host command that cannot start: stable code, run id and RunState, no raw text.
    let f = fixture("command-failure");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.cannot_start();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(!done.contains("SECRET_RAW"), "raw host text travelled: {done}");
    assert!(!done.contains("wsl.exe"), "a path travelled: {done}");
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"code\":\"command-failed\""), "{done}");
    assert!(finished.contains("\"state\":\"interrupted\""), "{done}");
    assert!(field(finished, "run").is_some(), "{finished}");

    // An ambiguous elevated launch: run created, stable code, no repeated elevation.
    let f = fixture("elevated-ambiguous");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"phase\":\"finished\""), "{done}");
    assert!(!done.contains("SECRET_RAW"), "raw elevation text travelled: {done}");
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"code\":\"elevation-ambiguous\""), "{done}");
    assert!(field(finished, "run").is_some(), "{finished}");
    assert_eq!(f.fake.elevated_calls(), 1);

    // An unclean install that left a distro: uncertain and nothing adopted or entered.
    let f = fixture("uncertain");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_distro_create();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"uncertain\""), "{done}");
    assert!(finished.contains("\"code\":\"distro-unowned\""), "{done}");
    assert!(field(finished, "run").is_some(), "{finished}");
    assert!(!f.fake.mutations().iter().any(|m| m == "console" || m == "stdin"), "{:?}", f.fake.mutations());
    let run = field(finished, "run").unwrap();
    let journal = fs::read_to_string(f.journal.join("runs").join(&run).join("journal")).unwrap();
    assert!(!journal.contains("\towned\t") && !journal.starts_with("owned\t"), "the distro was adopted: {journal}");

    // A failed guest delivery ends partial with its stable code.
    let f = fixture("delivery-failure");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_delivery();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"partial\""), "{done}");
    assert!(finished.contains("\"code\":\"guest-delivery\""), "{done}");
    assert!(field(finished, "run").is_some(), "{finished}");
}

#[test]
fn cancel_between_steps_reports_requested_and_never_sends_the_guest() {
    let f = fixture("cancel");
    assert_eq!(cancel(&f.app).1, "{\"ok\":true,\"requested\":false}");
    let shown = ready(&f.app, "wwm-lab");
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&g);
    let deadline = Instant::now() + Duration::from_secs(5);
    let running = loop {
        let (_, json) = get(&f.app);
        if json.contains("\"id\":\"linux-user\",\"state\":\"started\"") {
            break json;
        }
        assert!(Instant::now() < deadline, "progress never showed linux-user started: {json}");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(running.contains("\"phase\":\"running\""), "{running}");
    assert!(running.contains("\"id\":\"wsl2\",\"state\":\"checked\""), "{running}");
    assert!(running.contains("\"id\":\"distro\",\"state\":\"checked\""), "{running}");
    assert!(running.contains("\"cancelRequested\":false"), "{running}");
    assert_eq!(cancel(&f.app).1, "{\"ok\":true,\"requested\":true}");
    let (_, json) = get(&f.app);
    assert!(json.contains("\"cancelRequested\":true"), "{json}");
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"cancelled\""), "{done}");
    assert!(finished.contains("\"code\":null"), "{done}");
    assert!(field(finished, "run").is_some(), "{finished}");
    assert!(f.fake.delivered().is_empty(), "the guest was sent after cancel");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn panic_and_spawn_failure_release_busy_and_keep_the_window_able_to_close() {
    let f = fixture("start-spawn");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let probes = f.fake.probes().len();
    let mutations = f.fake.mutations().len();
    f.app.set_spawn_failure(true);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"internal-error\"}");
    let (_, json) = get(&f.app);
    assert!(json.contains("\"phase\":\"ready\"") && json.contains(&id), "{json}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    assert!(f.app.request_close(), "a failed start spawn left the window unable to close");
    f.app.set_spawn_failure(false);

    let f = fixture("start-panic");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    f.fake.registry_panics();
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    let done = poll(&f.app, &["error", "finished"], 10);
    assert!(done.contains("\"phase\":\"error\""), "{done}");
    assert!(done.contains("\"error\":{\"code\":\"internal-error\"}"), "{done}");
    assert!(!done.contains("SECRET_RAW"), "{done}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    assert!(f.app.request_close(), "a panic left the window unable to close");
}

#[test]
fn close_refuses_while_creating_and_an_accepted_close_is_withdrawn_both_ways() {
    // Create is running: the window refuses, install is not marked closing.
    let f = fixture("close-create-running");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    wait_started(&g);
    assert!(!may_close(&f.backup, &f.install, &f.app));
    wait_close_requested(&f.app);
    // The install part was never asked to accept closing: it is busy, not closing.
    let itoken = field(
        &String::from_utf8(
            f.install
                .reply(Request { method: "GET", path: "/api/install/state", origin: None, token: None, body: &[] })
                .body,
        )
        .unwrap(),
        "token",
    )
    .unwrap();
    let install_preview = f.install.reply(Request {
        method: "POST",
        path: "/api/install/preview",
        origin: Some("http://wwm.localhost"),
        token: Some(&itoken),
        body: b"{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"jq\"],\"allowStart\":false}",
    });
    let answer = String::from_utf8(install_preview.body).unwrap();
    assert_eq!(answer, "{\"ok\":false,\"code\":\"busy\"}", "{answer}");
    g.1.store(true, Ordering::SeqCst);
    poll(&f.app, &["finished"], 10);
    assert!(may_close(&f.backup, &f.install, &f.app));
    assert_eq!(ask(&f.app, "other-lab").1, "{\"ok\":false,\"code\":\"closing\"}");

    // Install is running: create accepted closing first, then withdrew it when install refused.
    let f = fixture("close-install-running");
    f.fake.existing("Alpha");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let install_get = |path: &str| {
        let answer = f.install.reply(Request { method: "GET", path, origin: None, token: None, body: &[] });
        String::from_utf8(answer.body).unwrap()
    };
    let itoken = field(&install_get("/api/install/state"), "token").unwrap();
    let install_post = |path: &str, body: &str| {
        let answer = f.install.reply(Request {
            method: "POST",
            path,
            origin: Some("http://wwm.localhost"),
            token: Some(&itoken),
            body: body.as_bytes(),
        });
        String::from_utf8(answer.body).unwrap()
    };
    assert_eq!(
        install_post("/api/install/preview", "{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"jq\"],\"allowStart\":false}"),
        "{\"ok\":true}"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let preview_id = loop {
        let json = install_get("/api/install/state");
        if json.contains("\"phase\":\"ready\"") {
            break field(&json[json.find("\"preview\":").unwrap()..], "previewId").expect("preview id");
        }
        assert!(Instant::now() < deadline, "install preview never ready: {json}");
        std::thread::sleep(Duration::from_millis(10));
    };
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(
        install_post(
            "/api/install/start",
            &format!("{{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"jq\"],\"previewId\":\"{preview_id}\",\"consent\":true,\"lang\":\"en\",\"allowStart\":false}}")
        ),
        "{\"ok\":true}"
    );
    wait_started(&g);
    assert!(!may_close(&f.backup, &f.install, &f.app));
    assert!(install_get("/api/install/state").contains("\"closeRequested\":true"));
    // Create accepted closing before install refused: it must not stay in closing.
    let probes = f.fake.probes().len();
    g.1.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(10);
    while install_get("/api/install/state").contains("\"phase\":\"running\"") {
        assert!(Instant::now() < deadline, "install never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
    // The withdrawn closing lets the shown creation preview start (it refused "closing" before).
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"phase\":\"finished\""), "{done}");
    assert!(f.fake.probes().len() >= probes);
}

#[test]
fn without_a_journal_folder_nothing_starts() {
    let f = fixture("no-journal");
    let app = App::new(
        f.fake.clone(),
        f.busy.clone(),
        CreateGlue { notify: Arc::new(|_, _| ()) },
        GUEST_BYTES.to_vec(),
        None,
    );
    let t = token(&app);
    assert_eq!(post(&app, "/api/create/preview", r#"{"name":"lab"}"#, Some(&t), None).1, r#"{"ok":true}"#);
    let shown = poll(&app, &["ready"], 5);
    let plan_id = field(&shown, "planId").unwrap();
    let body = format!("{{\"planId\":\"{plan_id}\",\"lang\":\"es\"}}");
    let answer = post(&app, "/api/create/start", &body, Some(&t), None).1;
    assert_eq!(answer, r#"{"ok":false,"code":"no-state-folder"}"#);
    // The preview stays shown, nothing ran and the busy place is free.
    assert_eq!(get(&app).1, shown);
    assert!(f.fake.mutations().is_empty());
    assert!(f.busy.claim("backup"));
}

// --- T5c unit 2: finding, resuming and settling an unfinished creation ------------

fn run_journal(f: &Fixture, run: &str) -> PathBuf {
    f.journal.join("runs").join(run).join("journal")
}

fn start_until(f: &Fixture, name: &str, until: &[&str]) -> (String, String) {
    let shown = ready(&f.app, name);
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, until, 10);
    let finished = &done[done.find("\"finished\":").unwrap_or(done.len())..];
    (field(finished, "run").unwrap_or_default(), done)
}

#[test]
fn state_reports_the_unsettled_run_from_the_journal_without_touching_busy_or_host() {
    let f = fixture("unsettled-view");
    let probes = f.fake.probes().len();
    let mutations = f.fake.mutations().len();
    craft_unsettled(&f.journal);
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"run\":\"run-0000000000000-0-0\""), "{json}");
    assert!(unsettled.contains("\"distro\":\"wwm-lab\""), "{json}");
    assert!(unsettled.contains("\"state\":\"interrupted\""), "{json}");
    assert!(unsettled.contains("\"canResume\":true"), "{json}");
    assert!(unsettled.contains("\"canSettle\":true"), "{json}");
    assert!(unsettled.contains("\"needsRemoval\":false"), "{json}");
    assert!(unsettled.contains("\"elevationUncertain\":false"), "{json}");
    assert!(unsettled.contains("\"code\":null"), "{json}");
    assert!(json.contains("\"journalError\":null"), "{json}");
    assert!(json.contains("\"freshPreviewRequired\":false"), "{json}");
    assert_eq!(f.fake.probes().len(), probes, "reading the state probed the host");
    assert_eq!(f.fake.mutations().len(), mutations);
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn unsettled_state_reports_the_problem_code_for_new_pending_restart_cases() {
    for code in ["virtualization-off", "platform-unproven", "pending-restart"] {
        let f = fixture(&format!("unsettled-code-{code}"));
        let run = "run-0000000000000-0-0";
        craft_unsettled_pending_with_code(&f.journal, run, code);
        let (_, json) = get(&f.app);
        let unsettled = unsettled_json(&json);
        assert!(unsettled.contains(&format!("\"run\":\"{run}\"")), "{json}");
        assert!(unsettled.contains("\"state\":\"pending-restart\""), "{json}");
        assert!(unsettled.contains(&format!("\"code\":\"{code}\"")), "{json}");
        assert!(unsettled.contains("\"canResume\":true"), "{json}");
        assert!(unsettled.contains("\"elevationUncertain\":false"), "{json}");
    }
    // An interrupted journal with no recorded failure still carries a null code, never a made-up one.
    let f = fixture("unsettled-code-null");
    craft_unsettled(&f.journal);
    let unsettled = unsettled_json(&get(&f.app).1);
    assert!(unsettled.contains("\"code\":null"), "{unsettled}");
}

#[test]
fn a_damaged_journal_is_a_stable_code_and_never_nothing_pending() {
    let f = fixture("damaged-journal");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let path = run_journal(&f, run);
    fs::write(&path, b"begin\tbad\t0000000000000000\n").unwrap();
    let before = fs::read(&path).unwrap();
    for _ in 0..2 {
        let (_, json) = get(&f.app);
        assert!(json.contains("\"unsettled\":null"), "{json}");
        assert!(json.contains("\"journalError\":{\"code\":\"journal-corrupt\"}"), "{json}");
    }
    let probes = f.fake.probes().len();
    let mutations = f.fake.mutations().len();
    assert_eq!(resume_run(&f.app, run).1, "{\"ok\":false,\"code\":\"journal-corrupt\"}");
    assert_eq!(settle_run(&f.app, run, true).1, "{\"ok\":false,\"code\":\"journal-corrupt\"}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn resume_after_a_manual_restart_finishes_done_and_requires_a_fresh_preview() {
    let f = fixture("resume-pending");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    let first = plan_id(&shown);
    assert_eq!(start_plan(&f.app, &first).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    assert!(finished.contains("\"state\":\"pending-restart\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 1);
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains(&format!("\"run\":\"{run}\"")), "{json}");
    assert!(unsettled.contains("\"state\":\"pending-restart\""), "{json}");
    assert!(unsettled.contains("\"elevationUncertain\":false"), "{json}");

    f.fake.wsl_ready();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"done\""), "{done}");
    assert_eq!(field(finished, "run").as_deref(), Some(run.as_str()));
    assert_eq!(f.fake.elevated_calls(), 1, "the installer was never repeated");
    let (_, json) = get(&f.app);
    assert!(json.contains("\"unsettled\":null"), "{json}");
    assert!(json.contains("\"freshPreviewRequired\":true"), "{json}");
    assert!(!f.fake.mutations().iter().any(|m| m.contains("attached")), "creating a distro continued by itself");

    assert_eq!(start_plan(&f.app, &first).1, "{\"ok\":false,\"code\":\"no-preview\"}");
    let next = ready(&f.app, "wwm-lab");
    let second = plan_id(&next);
    assert_ne!(first, second);
    assert!(next.contains("\"id\":\"distro\""), "{next}");
    assert!(get(&f.app).1.contains("\"freshPreviewRequired\":false"));
    assert_eq!(start_plan(&f.app, &second).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(f.fake.mutations().iter().any(|m| m == "attached"), "{:?}", f.fake.mutations());
}

#[test]
fn resuming_while_still_pending_never_repeats_the_installer() {
    let f = fixture("resume-still-pending");
    f.fake.missing_wsl();
    let (run, _) = start_until(&f, "wwm-lab", &["finished", "error"]);
    assert_eq!(f.fake.elevated_calls(), 1);
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"pending-restart\""), "{done}");
    assert!(finished.contains("\"code\":\"pending-restart\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 1);
    let (_, json) = get(&f.app);
    assert!(unsettled_json(&json).contains("\"state\":\"pending-restart\""), "{json}");
    assert!(json.contains("\"freshPreviewRequired\":false"), "{json}");
}

#[test]
fn ambiguous_elevation_is_reported_and_resume_only_rechecks() {
    let f = fixture("resume-uncertain-elevation");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    assert!(finished.contains("\"code\":\"elevation-ambiguous\""), "{done}");
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"elevationUncertain\":true"), "{json}");
    assert!(unsettled.contains("\"state\":\"interrupted\""), "{json}");
    assert_eq!(f.fake.elevated_calls(), 1);
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"pending-restart\""), "{done}");
    assert!(finished.contains("\"code\":\"elevation-ambiguous\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 1, "resume launched a second installer");
    let (_, json) = get(&f.app);
    assert!(unsettled_json(&json).contains("\"elevationUncertain\":true"), "{json}");
    f.fake.wsl_ready();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 1);
}

#[test]
fn declined_elevation_is_retried_only_by_resume() {
    let f = fixture("resume-declined");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::not_launched(Some(1223), "elevation was declined"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    assert!(finished.contains("\"code\":\"command-failed\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 1);
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"elevationUncertain\":false"), "{json}");
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"pending-restart\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 2, "resume retired the declined elevation");
    f.fake.wsl_ready();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert_eq!(f.fake.elevated_calls(), 2);
}

#[test]
fn an_interrupted_distro_creation_resumes_to_done_without_reinstalling() {
    let f = fixture("resume-distro");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    assert!(finished.contains("\"state\":\"interrupted\""), "{done}");
    assert!(finished.contains("\"code\":\"command-failed\""), "{done}");
    assert!(!done.contains("SECRET_RAW"), "{done}");
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"distro\":\"wwm-lab\""), "{json}");
    assert!(unsettled.contains("\"state\":\"interrupted\""), "{json}");
    assert!(unsettled.contains("\"canResume\":true"), "{json}");
    let installs_before = f.fake.probes().iter().filter(|p| p.contains("--install Ubuntu-26.04")).count();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"done\""), "{done}");
    assert_eq!(field(finished, "run").as_deref(), Some(run.as_str()));
    let installs_after = f.fake.probes().iter().filter(|p| p.contains("--install Ubuntu-26.04")).count();
    assert_eq!(installs_after, installs_before, "the distro was installed again");
    assert_eq!(f.fake.delivered(), GUEST_BYTES);
}

#[test]
fn wrong_settled_and_removal_incomplete_run_ids_are_refused_without_side_effects() {
    // Wrong id against a real unsettled run: refused, journal bytes and host untouched.
    let f = fixture("resume-wrong");
    f.fake.missing_wsl();
    let (run, _) = start_until(&f, "wwm-lab", &["finished", "error"]);
    let path = run_journal(&f, &run);
    let before = fs::read(&path).unwrap();
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    assert_eq!(resume_run(&f.app, "run-9999999999999-1-1").1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    let t = token(&f.app);
    for body in [
        format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"extra\":1}}"),
        format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"run\":\"{run}\"}}"),
        format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"lang\":\"en\"}}"),
        format!("{{\"planId\":\"{run}\",\"lang\":\"es\"}}"),
        format!("{{\"run\":\"{run}\"}}"),
        "{\"lang\":\"es\"}".to_string(),
        "{\"run\":123,\"lang\":\"es\"}".to_string(),
        format!("{{\"run\":\"{run}\",\"lang\":1}}"),
        "{}".to_string(),
        format!("{{\"run\":\"{run}\",\"lang\":\"es\"}} trailing"),
    ] {
        let answer = post(&f.app, "/api/create/resume", &body, Some(&t), Some("http://wwm.localhost")).1;
        assert_eq!(answer, "{\"ok\":false,\"code\":\"invalid-request\"}", "{body}");
    }
    let answer = post(&f.app, "/api/create/resume", &format!("{{\"run\":\"{run}\",\"lang\":\"fr\"}}"), Some(&t), Some("http://wwm.localhost")).1;
    assert_eq!(answer, "{\"ok\":false,\"code\":\"bad-language\"}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert_eq!(fs::read(&path).unwrap(), before);

    // A settled (done) run id is not the reported unsettled creation run.
    let f = fixture("resume-settled");
    let (run, done) = start_until(&f, "wwm-lab", &["finished", "error"]);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(get(&f.app).1.contains("\"unsettled\":null"));
    let path = run_journal(&f, &run);
    let before = fs::read(&path).unwrap();
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert_eq!(fs::read(&path).unwrap(), before);

    // A run waiting for removal is reported but never resumed here.
    let f = fixture("resume-removal");
    let (run, _) = start_until(&f, "wwm-lab", &["finished", "error"]);
    let executor = Executor::open(&f.journal).unwrap();
    let removal = executor.removal(&*f.fake, &run).unwrap();
    let outcome = executor.remove(&*f.fake, &removal, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, RunState::RemovalIncomplete);
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"state\":\"removal-incomplete\""), "{json}");
    assert!(unsettled.contains("\"canResume\":false"), "{json}");
    assert!(unsettled.contains("\"canSettle\":true"), "{json}");
    assert!(unsettled.contains("\"needsRemoval\":true"), "{json}");
    let path = run_journal(&f, &run);
    let before = fs::read(&path).unwrap();
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":false,\"code\":\"not-resumable\"}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn settle_needs_acknowledgement_and_then_allows_a_new_start() {
    let f = fixture("settle");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let path = run_journal(&f, run);
    let before = fs::read(&path).unwrap();
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    let t = token(&f.app);
    assert_eq!(settle_run(&f.app, run, false).1, "{\"ok\":false,\"code\":\"acknowledgement-required\"}");
    let missing = post(&f.app, "/api/create/settle", &format!("{{\"run\":\"{run}\"}}"), Some(&t), Some("http://wwm.localhost")).1;
    assert_eq!(missing, "{\"ok\":false,\"code\":\"acknowledgement-required\"}");
    for body in [
        format!("{{\"run\":\"{run}\",\"acknowledged\":true,\"extra\":1}}"),
        format!("{{\"run\":\"{run}\",\"acknowledged\":true,\"run\":\"{run}\"}}"),
        format!("{{\"acknowledged\":true}}"),
        format!("{{\"run\":123,\"acknowledged\":true}}"),
        format!("{{\"run\":\"{run}\",\"acknowledged\":\"true\"}}"),
        format!("{{\"run\":\"{run}\",\"acknowledged\":true}} trailing"),
    ] {
        assert_eq!(
            post(&f.app, "/api/create/settle", &body, Some(&t), Some("http://wwm.localhost")).1,
            "{\"ok\":false,\"code\":\"invalid-request\"}",
            "{body}"
        );
    }
    assert_eq!(settle_run(&f.app, "run-9999999999999-1-1", true).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert_eq!(f.fake.probes().len(), probes);
    assert_eq!(f.fake.mutations().len(), mutations);
    assert_eq!(fs::read(&path).unwrap(), before);

    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"unfinished-run\"}");
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    assert_eq!(settle_run(&f.app, run, true).1, "{\"ok\":true}");
    assert_eq!(f.fake.probes().len(), probes, "settling probed the host");
    assert_eq!(f.fake.mutations().len(), mutations, "settling changed a distro");
    let records = Journal::read(&path).unwrap();
    assert_eq!(records.last().unwrap().iter().take(2).map(String::as_str).collect::<Vec<_>>(), ["end", "closed"]);
    let (_, json) = get(&f.app);
    assert!(json.contains("\"unsettled\":null"), "{json}");
    assert!(json.contains("\"journalError\":null"), "{json}");
    assert!(json.contains(&id), "the shown preview was kept: {json}");
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert_eq!(count_runs(&f.journal), 2);
    assert_eq!(settle_run(&f.app, run, true).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
}

#[test]
fn closing_busy_cancel_and_spawn_failure_during_resume_follow_the_start_rules() {
    let f = fixture("resume-busy");
    f.fake.missing_wsl();
    let (run, _) = start_until(&f, "wwm-lab", &["finished", "error"]);
    let resume_gate = gate();
    f.app.set_apply_gate(Some(resume_gate.clone()));
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    wait_started(&resume_gate);
    assert!(!may_close(&f.backup, &f.install, &f.app));
    wait_close_requested(&f.app);
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":false,\"code\":\"busy\"}");
    assert_eq!(ask(&f.app, "other-lab").1, "{\"ok\":false,\"code\":\"busy\"}");
    assert!(!f.busy.claim("backup"), "Busy was free while a resume ran");
    assert_eq!(cancel(&f.app).1, "{\"ok\":true,\"requested\":true}");
    assert!(get(&f.app).1.contains("\"cancelRequested\":true"));
    resume_gate.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(
        done.contains("\"state\":\"pending-restart\""),
        "cancel never settles a dispatched platform step: {done}"
    );
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");

    // Spawn failure restores the phase and releases Busy without touching the journal.
    let f = fixture("resume-spawn");
    f.fake.missing_wsl();
    let (run, _) = start_until(&f, "wwm-lab", &["finished", "error"]);
    let path = run_journal(&f, &run);
    let before = fs::read(&path).unwrap();
    let notes = f.notes.lock().unwrap().len();
    f.app.set_spawn_failure(true);
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":false,\"code\":\"internal-error\"}");
    assert_eq!(f.notes.lock().unwrap().len(), notes, "a resume that never started notified");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    assert!(f.app.request_close());
    f.app.set_spawn_failure(false);

    // A panic during resume names that run, keeps progress and releases Busy and closing.
    let f = fixture("resume-panic");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    f.fake.panic_console();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert_eq!(field(finished, "run").as_deref(), Some(run.as_str()), "{done}");
    assert!(finished.contains("\"code\":\"internal-error\""), "{done}");
    assert!(!done.contains("SECRET_RAW"), "{done}");
    assert!(done.contains("\"progress\":["), "{done}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
    assert!(f.app.request_close());
}

#[test]
fn a_panic_after_creation_names_our_run_and_final_progress_keeps_the_failed_step() {
    let f = fixture("panic-run");
    let shown = ready(&f.app, "wwm-lab");
    let panic_gate = gate();
    f.fake.console_gate(panic_gate.clone());
    f.fake.panic_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&panic_gate);
    let our_run = fs::read_dir(f.journal.join("runs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    panic_gate.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert_eq!(field(finished, "run").as_deref(), Some(our_run.as_str()), "{done}");
    assert!(finished.contains("\"code\":\"internal-error\""), "{done}");
    assert!(!done.contains("SECRET_RAW"), "{done}");
    assert!(done.contains("\"progress\":["), "final progress was dropped: {done}");
    assert!(done.contains("\"id\":\"linux-user\",\"state\":\"started\""), "{done}");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");

    // Another process's newer run is never reported as the run our failed start created.
    let f = fixture("other-run");
    let shown = ready(&f.app, "wwm-lab");
    let other_gate = gate();
    f.fake.console_gate(other_gate.clone());
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&other_gate);
    let ours = fs::read_dir(f.journal.join("runs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    craft_unsettled_as(&f.journal, "run-9999999999999-9-9");
    f.fake.fail_console();
    other_gate.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert_eq!(field(finished, "run").as_deref(), Some(ours.as_str()), "{done}");
    assert!(!finished.contains("run-9999999999999-9-9"), "{done}");

    // A failed step stays in the final progress once finished.
    let f = fixture("final-progress");
    let (_, done) = {
        let shown = ready(&f.app, "wwm-lab");
        f.fake.fail_delivery();
        assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
        let done = poll(&f.app, &["finished", "error"], 10);
        (String::new(), done)
    };
    assert!(done.contains("\"state\":\"partial\""), "{done}");
    assert!(done.contains("\"id\":\"wsl-conf\",\"state\":\"failed\",\"code\":\"guest-delivery\""), "{done}");
    let (_, again) = get(&f.app);
    assert!(again.contains("\"id\":\"wsl-conf\",\"state\":\"failed\",\"code\":\"guest-delivery\""), "{again}");
}

#[test]
fn extra_probes_without_preview_concurrent_starts_stale_host_and_busy_while_creating() {
    // Refusals without a preview, and closing accepted during planning keeps refusing new work.
    let f = fixture("probe-refusals");
    let probes = f.fake.probes().len();
    assert_eq!(start_plan(&f.app, "x").1, "{\"ok\":false,\"code\":\"no-preview\"}");
    assert_eq!(resume_run(&f.app, "run-0000000000000-0-0").1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert_eq!(settle_run(&f.app, "run-0000000000000-0-0", true).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert_eq!(f.fake.probes().len(), probes);
    let g = gate();
    f.fake.gate(g.clone());
    assert_eq!(ask(&f.app, "slow-lab").1, "{\"ok\":true}");
    wait_started(&g);
    assert!(f.app.request_close(), "closing during planning was refused");
    assert_eq!(ask(&f.app, "other-lab").1, "{\"ok\":false,\"code\":\"closing\"}");
    g.1.store(true, Ordering::SeqCst);
    let json = poll(&f.app, &["ready"], 5);
    assert!(json.contains("\"phase\":\"ready\""), "{json}");
    assert_eq!(start_plan(&f.app, &plan_id(&json)).1, "{\"ok\":false,\"code\":\"closing\"}");

    // Eight concurrent starts make exactly one run.
    let f = fixture("probe-concurrent");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let t = token(&f.app);
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let mut threads = Vec::new();
    for _ in 0..8 {
        let app = f.app.clone();
        let id = id.clone();
        let t = t.clone();
        let barrier = barrier.clone();
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            post(&app, "/api/create/start", &format!("{{\"planId\":\"{id}\",\"lang\":\"es\"}}"), Some(&t), Some("http://wwm.localhost")).1
        }));
    }
    let answers: Vec<String> = threads.into_iter().map(|thread| thread.join().unwrap()).collect();
    assert_eq!(answers.iter().filter(|answer| *answer == "{\"ok\":true}").count(), 1, "{answers:?}");
    for answer in &answers {
        assert!(
            answer == "{\"ok\":true}" || answer.contains("\"busy\"") || answer.contains("\"no-preview\""),
            "{answer}"
        );
    }
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert_eq!(count_runs(&f.journal), 1);

    // The host changes after the preview: refused with no mutation and no run.
    for (change, expected) in [(false, "plan-blocked"), (true, "authorization-stale")] {
        let f = fixture(if change { "probe-stale" } else { "probe-blocked" });
        if change {
            f.fake.existing("Ubuntu-26.04");
        }
        let shown = ready(&f.app, "wwm-lab");
        if change {
            f.fake.add_distro("extra-lab");
            let mut inner = f.fake.0.lock().unwrap();
            for (name, _, is_default) in &mut inner.distros {
                *is_default = name == "extra-lab";
            }
        } else {
            f.fake.existing("wwm-lab");
        }
        let mutations = f.fake.mutations().len();
        assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
        let done = poll(&f.app, &["finished", "error"], 10);
        assert!(done.contains("\"phase\":\"error\""), "{expected}: {done}");
        assert!(done.contains(&format!("\"error\":{{\"code\":\"{expected}\"}}")), "{expected}: {done}");
        assert_eq!(f.fake.mutations().len(), mutations, "{expected}: mutated");
        assert_eq!(count_runs(&f.journal), 0, "{expected}: created a run");
    }

    // Backup, analysis and install answer busy while a creation runs.
    let f = fixture("probe-busy-all");
    let shown = ready(&f.app, "wwm-lab");
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&g);
    let backup_token = field(
        &String::from_utf8(
            f.backup
                .reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] })
                .body,
        )
        .unwrap(),
        "token",
    )
    .unwrap();
    let backup = f.backup.reply(Request {
        method: "POST",
        path: "/api/backup/preview",
        origin: Some("http://wwm.localhost"),
        token: Some(&backup_token),
        body: b"{\"drive\":\"C\"}",
    });
    assert_eq!(String::from_utf8(backup.body).unwrap(), "{\"ok\":false,\"code\":\"busy\"}");
    let analysis_token = field(
        &String::from_utf8(
            f.analysis
                .reply(Request { method: "GET", path: "/api/analysis/state", origin: None, token: None, body: &[] })
                .body,
        )
        .unwrap(),
        "token",
    )
    .unwrap();
    let analysis = f.analysis.reply(Request {
        method: "POST",
        path: "/api/analysis/start",
        origin: Some("http://wwm.localhost"),
        token: Some(&analysis_token),
        body: b"{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"bash\"],\"allowStart\":false}",
    });
    assert_eq!(String::from_utf8(analysis.body).unwrap(), "{\"ok\":false,\"code\":\"busy\"}");
    let install_token = field(
        &String::from_utf8(
            f.install
                .reply(Request { method: "GET", path: "/api/install/state", origin: None, token: None, body: &[] })
                .body,
        )
        .unwrap(),
        "token",
    )
    .unwrap();
    let install = f.install.reply(Request {
        method: "POST",
        path: "/api/install/preview",
        origin: Some("http://wwm.localhost"),
        token: Some(&install_token),
        body: b"{\"guid\":\"11111111-1111-1111-1111-111111111111\",\"ids\":[\"jq\"],\"allowStart\":false}",
    });
    assert_eq!(String::from_utf8(install.body).unwrap(), "{\"ok\":false,\"code\":\"busy\"}");
    g.1.store(true, Ordering::SeqCst);
    poll(&f.app, &["finished", "error"], 10);
}

/// WSL alone is not the distro: whatever state the platform-only run comes from, finishing it
/// asks for a fresh preview, and finishing a run that created the distro does not.
#[test]
fn a_platform_only_run_that_ends_done_always_asks_for_a_fresh_preview() {
    let f = fixture("platform-only-done");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = field(&done[done.find("\"finished\":").unwrap()..], "run").unwrap();
    f.fake.wsl_ready();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(done.contains("\"freshPreviewRequired\":true"), "{done}");
    let (_, done) = start_until(&f, "wwm-lab", &["finished", "error"]);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(done.contains("\"freshPreviewRequired\":false"), "{done}");
}

#[test]
fn waiting_for_a_restart_is_not_shown_as_a_failed_step() {
    let f = fixture("waiting-step");
    f.fake.missing_wsl();
    let (run, done) = start_until(&f, "wwm-lab", &["finished", "error"]);
    let waiting = "\"id\":\"wsl2\",\"state\":\"waiting\",\"code\":\"pending-restart\"";
    assert!(done.contains(waiting), "{done}");
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains(waiting), "{done}");
}


#[test]
fn cancelling_an_uncertain_resume_never_drops_the_run() {
    for (ambiguous, use_gate) in [(true, true), (false, true), (true, false), (false, false)] {
        let name = format!("cancel-resume-{ambiguous}-{use_gate}");
        let f = fixture(&name);
        f.fake.missing_wsl();
        if ambiguous {
            f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
        }
        let shown = ready(&f.app, "wwm-lab");
        assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
        let done = poll(&f.app, &["finished", "error"], 10);
        let finished = &done[done.find("\"finished\":").unwrap()..];
        let run = field(finished, "run").expect("run id");
        assert_eq!(f.fake.elevated_calls(), 1);
        let g = gate();
        if use_gate {
            f.app.set_apply_gate(Some(g.clone()));
        }
        assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
        if use_gate {
            wait_started(&g);
        }
        let answer = cancel(&f.app).1;
        assert!(answer == "{\"ok\":true,\"requested\":true}" || answer == "{\"ok\":true,\"requested\":false}", "{answer}");
        if use_gate {
            g.1.store(true, Ordering::SeqCst);
        }
        let done = poll(&f.app, &["finished", "error"], 10);
        assert!(!done.contains("\"state\":\"cancelled\""), "{ambiguous}/{use_gate}: {done}");
        assert!(done.contains("\"state\":\"pending-restart\""), "{ambiguous}/{use_gate}: {done}");
        let (_, json) = get(&f.app);
        let unsettled = unsettled_json(&json);
        assert!(unsettled.contains(&format!("\"run\":\"{run}\"")), "{ambiguous}/{use_gate}: {json}");
        assert!(unsettled.contains("\"state\":\"pending-restart\""), "{ambiguous}/{use_gate}: {json}");
        assert!(unsettled.contains(&format!("\"elevationUncertain\":{ambiguous}")), "{ambiguous}/{use_gate}: {json}");
        let next = ready(&f.app, "next-lab");
        let next_id = plan_id(&next);
        let probes = f.fake.probes().len();
        let mutations = f.fake.mutations().len();
        assert_eq!(
            start_plan(&f.app, &next_id).1,
            "{\"ok\":false,\"code\":\"unfinished-run\"}",
            "{ambiguous}/{use_gate}"
        );
        assert_eq!(f.fake.probes().len(), probes);
        assert_eq!(f.fake.mutations().len(), mutations);
        assert_eq!(f.fake.elevated_calls(), 1, "{ambiguous}/{use_gate}: second installer");
    }
}

#[test]
fn a_partial_run_can_be_resumed_from_the_window() {
    let f = fixture("partial-resume");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_delivery();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    let run = field(finished, "run").expect("run id");
    assert!(finished.contains("\"state\":\"partial\""), "{done}");
    assert!(finished.contains("\"code\":\"guest-delivery\""), "{done}");
    let (_, json) = get(&f.app);
    assert!(json.contains("\"unsettled\":null"), "{json}");
    let resumable = resumable_json(&json);
    assert!(resumable.contains(&format!("\"run\":\"{run}\"")), "{json}");
    assert!(resumable.contains("\"distro\":\"wwm-lab\""), "{json}");
    assert!(resumable.contains("\"state\":\"partial\""), "{json}");
    assert!(resumable.contains("\"step\":\"wsl-conf\""), "{json}");
    assert!(resumable.contains("\"code\":\"guest-delivery\""), "{json}");
    // While an unsettled run exists, only that one can be resumed.
    let other = "run-9999999999999-8-8";
    craft_unsettled_as(&f.journal, other);
    let (_, json) = get(&f.app);
    assert!(unsettled_json(&json).contains(other), "{json}");
    assert!(resumable_json(&json).contains(&run), "{json}");
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert_eq!(settle_run(&f.app, other, true).1, "{\"ok\":true}");
    // close does not accept partial runs, so settle refuses them (engine close unchanged).
    assert_eq!(settle_run(&f.app, &run, true).1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    f.fake.delivery_works();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let finished = &done[done.find("\"finished\":").unwrap()..];
    assert!(finished.contains("\"state\":\"done\""), "{done}");
    assert_eq!(field(finished, "run").as_deref(), Some(run.as_str()), "{done}");
    assert_eq!(f.fake.delivered(), GUEST_BYTES);
    let (_, json) = get(&f.app);
    assert!(resumable_json(&json).contains("[]"), "{json}");
}

#[test]
fn resuming_keeps_completed_steps_checked_not_pending() {
    let f = fixture("resume-progress");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = field(&done[done.find("\"finished\":").unwrap()..], "run").expect("run id");
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(done.contains("\"id\":\"wsl2\",\"state\":\"checked\""), "{done}");
    assert!(done.contains("\"id\":\"distro\",\"state\":\"checked\""), "{done}");
    assert!(!done.contains("\"state\":\"pending\""), "completed steps stayed pending: {done}");
}

#[test]
fn engine_errors_mark_the_started_step_failed_and_elevation_ambiguous_waiting() {
    let f = fixture("error-progress");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(
        done.contains("\"id\":\"linux-user\",\"state\":\"failed\",\"code\":\"command-failed\""),
        "{done}"
    );
    assert!(!done.contains("\"id\":\"linux-user\",\"state\":\"started\""), "{done}");

    let f = fixture("ambiguous-progress");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(
        done.contains("\"id\":\"wsl2\",\"state\":\"waiting\",\"code\":\"elevation-ambiguous\""),
        "{done}"
    );
    assert!(!done.contains("\"id\":\"wsl2\",\"state\":\"failed\""), "{done}");
    assert!(!done.contains("SECRET_RAW"), "{done}");
}

#[test]
fn a_run_held_by_another_process_shows_interrupted_and_resume_answers_locked() {
    let f = fixture("locked-run");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let held = Store::open(&f.journal).unwrap().lock().unwrap();
    let (_, json) = get(&f.app);
    let unsettled = unsettled_json(&json);
    assert!(unsettled.contains("\"state\":\"interrupted\""), "{json}");
    assert_eq!(resume_run(&f.app, run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"phase\":\"finished\""), "{done}");
    assert!(done.contains("\"code\":\"locked\""), "{done}");
    drop(held);
}


#[test]
fn settle_refuses_closing_while_in_progress_and_panic_releases_busy_and_transition() {
    let f = fixture("settle-gate");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let gate = gate();
    f.app.set_settle_gate(Some(gate.clone()));
    let app = f.app.clone();
    let handle = std::thread::spawn(move || settle_run(&app, run, true).1);
    wait_started(&gate);
    assert!(!may_close(&f.backup, &f.install, &f.app), "window closed while settle was in progress");
    assert!(!f.busy.claim("backup"), "Busy free while settle was in progress");
    gate.1.store(true, Ordering::SeqCst);
    assert_eq!(handle.join().unwrap(), "{\"ok\":true}");
    f.app.set_settle_gate(None);
    assert!(f.app.request_close());

    let f = fixture("settle-panic");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let path = run_journal(&f, run);
    let before = fs::read(&path).unwrap();
    f.app.set_settle_panic(true);
    let answer = settle_run(&f.app, run, true).1;
    assert_eq!(answer, "{\"ok\":false,\"code\":\"internal-error\"}");
    assert!(!answer.contains("SECRET_RAW"), "{answer}");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(f.busy.claim("backup"), "Busy stayed claimed after settle panic");
    f.busy.release("backup");
    assert!(f.app.request_close(), "transitioning stayed set after settle panic");
}


#[test]
fn state_never_shows_our_own_running_run_as_unsettled() {
    let f = fixture("state-own-running");
    let shown = ready(&f.app, "wwm-lab");
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&g);
    let (_, json) = get(&f.app);
    assert!(json.contains("\"phase\":\"running\""), "{json}");
    assert_eq!(unsettled_json(&json), "\"unsettled\":null");
    assert!(resumable_json(&json).starts_with("\"resumable\":[]"), "{json}");
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
}

fn finished_run(done: &str) -> String {
    field(&done[done.find("\"finished\":").unwrap()..], "run").expect("run id")
}

#[test]
fn a_repeated_engine_error_on_resume_marks_the_step_failed() {
    let f = fixture("resume-error-again");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let run = finished_run(&poll(&f.app, &["finished", "error"], 10));
    f.fake.fail_console();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"id\":\"distro\",\"state\":\"checked\""), "{done}");
    assert!(done.contains("\"id\":\"linux-user\",\"state\":\"failed\",\"code\":\"command-failed\""), "{done}");
}

#[test]
fn a_second_declined_elevation_marks_the_platform_step_failed() {
    let f = fixture("resume-declined-again");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::not_launched(Some(1223), "declined"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let run = finished_run(&poll(&f.app, &["finished", "error"], 10));
    f.fake.elevated_error(ElevatedError::not_launched(Some(1223), "declined"));
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"id\":\"wsl2\",\"state\":\"failed\",\"code\":\"command-failed\""), "{done}");
}

#[test]
fn a_resume_refused_or_cancelled_before_a_step_blames_none() {
    let f = fixture("resume-no-blame");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let run = finished_run(&poll(&f.app, &["finished", "error"], 10));

    // Another process holds the journal: refused before any step runs.
    let g = gate();
    f.app.set_apply_gate(Some(g.clone()));
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    wait_started(&g);
    let held = win_wsl_manager_engine::store::Store::open(&f.journal).unwrap();
    let lock = held.lock().unwrap();
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    drop(lock);
    assert!(done.contains("\"code\":\"locked\""), "{done}");
    assert!(done.contains("\"id\":\"linux-user\",\"state\":\"pending\",\"code\":null"), "{done}");

    // Cancelled before the first pending step: nothing failed and nothing is still running.
    let g = gate();
    f.app.set_apply_gate(Some(g.clone()));
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    wait_started(&g);
    cancel(&f.app);
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    f.app.set_apply_gate(None);
    assert!(done.contains("\"state\":\"cancelled\""), "{done}");
    assert!(done.contains("\"id\":\"linux-user\",\"state\":\"pending\",\"code\":null"), "{done}");
}

#[test]
fn a_damaged_unrelated_journal_does_not_block_a_readable_unsettled_run() {
    let f = fixture("damaged-neighbour");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let other = run_journal(&f, "run-9999999999999-0-0");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, b"begin\tbad\t0000000000000000\n").unwrap();
    let (_, json) = get(&f.app);
    assert!(unsettled_json(&json).contains(run), "{json}");
    assert_eq!(settle_run(&f.app, run, true).1, "{\"ok\":true}");
    // With nothing else pending the damage is reported, never read as nothing pending.
    let (_, json) = get(&f.app);
    assert!(json.contains("\"journalError\":{\"code\":\"journal-corrupt\"}"), "{json}");
}

#[test]
fn another_process_advancing_a_resumed_run_leaves_no_step_started() {
    let f = fixture("resume-two-process-display");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = finished_run(&done);
    assert!(done.contains("\"id\":\"linux-user\",\"state\":\"failed\",\"code\":\"command-failed\""), "{done}");
    // Pause our resume before the engine opens the journal.
    f.fake.fail_delivery();
    let g = gate();
    f.app.set_apply_gate(Some(g.clone()));
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    wait_started(&g);
    // Another process advances the same run meanwhile: linux-user passes and wsl-conf fails.
    let cancel = win_wsl_manager_engine::apply::Cancel::default();
    let outcome = Executor::open(&f.journal)
        .unwrap()
        .resume_windows(&*f.fake, &run, GUEST_BYTES, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!(outcome.state, RunState::Partial, "{outcome:?}");
    assert_eq!(outcome.problems.first().map(|problem| problem.step.as_str()), Some("wsl-conf"));
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    f.app.set_apply_gate(None);
    assert!(done.contains("\"state\":\"partial\""), "{done}");
    assert!(done.contains("\"id\":\"wsl-conf\",\"state\":\"failed\",\"code\":\"guest-delivery\""), "{done}");
    assert!(
        done.contains("\"id\":\"linux-user\",\"state\":\"pending\",\"code\":null"),
        "the step another process already checked stayed started: {done}"
    );
    assert!(!done.contains("\"id\":\"linux-user\",\"state\":\"started\""), "{done}");
}

#[test]
fn a_running_resumed_step_shows_as_started() {
    let f = fixture("resume-shows-started");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let run = finished_run(&poll(&f.app, &["finished", "error"], 10));
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    wait_started(&g);
    let (_, json) = get(&f.app);
    assert!(json.contains("\"id\":\"linux-user\",\"state\":\"started\""), "{json}");
    g.1.store(true, Ordering::SeqCst);
    assert!(poll(&f.app, &["finished", "error"], 10).contains("\"state\":\"done\""));
}

/// D5, D6: a run that cannot claim an environment never adopts it: continuing only checks again.
/// Closing it then forgets that ending, so a reload does not show a closed run as unfinished.
#[test]
fn continuing_an_unowned_run_changes_nothing_and_closing_forgets_its_ending() {
    let f = fixture("continue-unowned");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_distro_create();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = field(&done[done.find("\"finished\":").unwrap()..], "run").unwrap();
    let before = f.fake.mutations().len();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"uncertain\",\"code\":\"distro-unowned\""), "{done}");
    assert_eq!(f.fake.mutations().len(), before);
    assert_eq!(settle_run(&f.app, &run, true).1, "{\"ok\":true}");
    let closed = poll(&f.app, &["idle", "finished"], 10);
    assert!(closed.contains("\"phase\":\"idle\""), "{closed}");
    assert!(!closed.contains(&run), "{closed}");
    assert_eq!(f.fake.mutations().len(), before);
}


// --- T5c unit 5: creation end notification and strict language bodies ---------------

/// The pure decision of how a creation ended, from state, code and whether the run had the
/// distro step. Uncertain elevation is never "restart needed".
#[test]
fn creation_ending_has_exactly_five_endings_and_never_overclaims() {
    use win_wsl_manager_engine::host::RunState as S;
    assert_eq!(creation_ending(Some(S::Done), None, true), CreationEnding::Created);
    assert_eq!(creation_ending(Some(S::Done), None, false), CreationEnding::PlatformReady);
    assert_eq!(creation_ending(Some(S::PendingRestart), Some("pending-restart"), true), CreationEnding::RestartNeeded);
    assert_eq!(creation_ending(Some(S::PendingRestart), None, false), CreationEnding::RestartNeeded);
    assert_eq!(creation_ending(Some(S::Cancelled), None, true), CreationEnding::Cancelled);
    // An uncertain elevation is "anything else", never restart needed.
    assert_eq!(
        creation_ending(Some(S::PendingRestart), Some("elevation-ambiguous"), false),
        CreationEnding::NotFinished
    );
    for (state, code, had_distro) in [
        (Some(S::Partial), Some("command-failed"), true),
        (Some(S::Interrupted), Some("elevation-ambiguous"), true),
        (Some(S::Uncertain), Some("distro-unowned"), false),
        (Some(S::RemovalIncomplete), Some("removal-incomplete"), true),
        (Some(S::Closed), None, false),
        (Some(S::Removed), None, true),
        (Some(S::Done), Some("internal-error"), true),
        (Some(S::Cancelled), Some("internal-error"), true),
        (Some(S::PendingRestart), Some("command-failed"), true),
        (Some(S::PendingRestart), Some("virtualization-off"), true),
        (Some(S::PendingRestart), Some("platform-unproven"), false),
        (Some(S::Partial), Some("pending-restart"), true),
        (Some(S::Partial), Some("platform-not-enabled"), true),
        (Some(S::Partial), Some("virtualization-off"), true),
        (Some(S::Partial), Some("distro-install-failed"), true),
        (Some(S::Partial), Some("distro-missing"), true),
        (None, Some("internal-error"), true),
        (None, None, false),
    ] {
        assert_eq!(
            creation_ending(state, code, had_distro),
            CreationEnding::NotFinished,
            "{state:?} {code:?} {had_distro}"
        );
    }
}

#[test]
fn each_of_the_five_creation_endings_notifies_once_in_the_page_language() {
    // Created.
    let f = fixture("note-created");
    let shown = ready(&f.app, "wwm-lab");
    assert_eq!(start_plan_lang(&f.app, &plan_id(&shown), "es").1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::Created, "es")], "created");
    // Polling and waiting do not produce a second notification for the same run.
    let _ = get(&f.app);
    let _ = get(&f.app);
    std::thread::sleep(Duration::from_millis(60));
    wait_notes(&f.notes, &[(CreationEnding::Created, "es")], "created once");

    // Platform ready only: done without the distro step, after a resume in English.
    let f = fixture("note-platform");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan_lang(&f.app, &plan_id(&shown), "es").1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"interrupted\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::NotFinished, "es")], "uncertain elevation start");
    let run = finished_run(&done);
    f.fake.wsl_ready();
    assert_eq!(resume_run_lang(&f.app, &run, "en").1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(done.contains("\"freshPreviewRequired\":true"), "{done}");
    wait_notes(
        &f.notes,
        &[(CreationEnding::NotFinished, "es"), (CreationEnding::PlatformReady, "en")],
        "platform ready only",
    );

    // Restart needed.
    let f = fixture("note-restart");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    assert_eq!(start_plan_lang(&f.app, &plan_id(&shown), "en").1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"pending-restart\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::RestartNeeded, "en")], "restart needed");

    // Cancelled: the cancel request itself does not notify; the run end does, once.
    let f = fixture("note-cancelled");
    let shown = ready(&f.app, "wwm-lab");
    let g = gate();
    f.fake.console_gate(g.clone());
    assert_eq!(start_plan_lang(&f.app, &plan_id(&shown), "es").1, "{\"ok\":true}");
    wait_started(&g);
    assert!(f.notes.lock().unwrap().is_empty(), "the running run notified early");
    assert_eq!(cancel(&f.app).1, "{\"ok\":true,\"requested\":true}");
    assert!(f.notes.lock().unwrap().is_empty(), "a cancel request notified by itself");
    g.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"cancelled\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::Cancelled, "es")], "cancelled");

    // Anything else: a partial run is not finished.
    let f = fixture("note-partial");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_delivery();
    assert_eq!(start_plan_lang(&f.app, &plan_id(&shown), "en").1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"partial\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::NotFinished, "en")], "partial");
}

#[test]
fn uncertain_elevation_engine_errors_and_panics_notify_once_as_not_finished() {
    // Uncertain elevation, both when it starts and when it is resumed, is not restart needed.
    let f = fixture("note-elevation");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    f.fake.elevated_error(ElevatedError::ambiguous(Some(258), "SECRET_RAW_ELEVATION detail"));
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"interrupted\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::NotFinished, "es")], "uncertain elevation start");
    let run = finished_run(&done);
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"pending-restart\""), "{done}");
    assert!(done.contains("\"code\":\"elevation-ambiguous\""), "{done}");
    wait_notes(
        &f.notes,
        &[(CreationEnding::NotFinished, "es"), (CreationEnding::NotFinished, "es")],
        "uncertain elevation resume",
    );
    assert!(f.notes.lock().unwrap().iter().all(|(end, _)| *end != CreationEnding::RestartNeeded));
    assert_eq!(f.fake.elevated_calls(), 1);

    // An engine error after an accepted start notifies once as not finished.
    let f = fixture("note-engine-error");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.existing("wwm-lab");
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"phase\":\"error\""), "{done}");
    assert!(done.contains("\"code\":\"plan-blocked\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::NotFinished, "es")], "engine error");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");

    // A panic during an accepted run notifies once as not finished.
    let f = fixture("note-panic");
    let shown = ready(&f.app, "wwm-lab");
    let panic_gate = gate();
    f.fake.console_gate(panic_gate.clone());
    f.fake.panic_console();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    wait_started(&panic_gate);
    panic_gate.1.store(true, Ordering::SeqCst);
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"code\":\"internal-error\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::NotFinished, "es")], "panic");
    assert!(f.busy.claim("backup"));
    f.busy.release("backup");
}

#[test]
fn previews_refusals_cancel_requests_and_settle_never_notify() {
    let f = fixture("note-none");
    let _shown = ready(&f.app, "wwm-lab");
    assert!(f.notes.lock().unwrap().is_empty(), "a preview notified");
    let t = token(&f.app);
    // Refused start bodies.
    let (_, answer) = post(&f.app, "/api/create/start", "{\"planId\":\"x\"}", Some(&t), Some("http://wwm.localhost"));
    assert_eq!(answer, "{\"ok\":false,\"code\":\"invalid-request\"}");
    let (_, answer) = post(&f.app, "/api/create/start", "{\"planId\":\"x\",\"lang\":\"fr\"}", Some(&t), Some("http://wwm.localhost"));
    assert_eq!(answer, "{\"ok\":false,\"code\":\"bad-language\"}");
    // Busy refusal.
    assert!(f.busy.claim("backup"));
    let shown = get(&f.app).1;
    let id = plan_id(&shown);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"busy\"}");
    f.busy.release("backup");
    // Spawn failure: no run started, so nothing to notify.
    f.app.set_spawn_failure(true);
    assert_eq!(start_plan(&f.app, &id).1, "{\"ok\":false,\"code\":\"internal-error\"}");
    f.app.set_spawn_failure(false);
    // Stale start.
    let (_, answer) = post(&f.app, "/api/create/start", "{\"planId\":\"other\",\"lang\":\"es\"}", Some(&t), Some("http://wwm.localhost"));
    assert_eq!(answer, "{\"ok\":false,\"code\":\"preview-stale\"}");
    // Refused resume.
    assert_eq!(resume_run(&f.app, "run-0000000000000-0-0").1, "{\"ok\":false,\"code\":\"not-unsettled\"}");
    assert!(f.notes.lock().unwrap().is_empty(), "a refusal or preview notified");

    // Settle never notifies.
    let f = fixture("note-settle");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    assert_eq!(settle_run(&f.app, run, true).1, "{\"ok\":true}");
    std::thread::sleep(Duration::from_millis(40));
    assert!(f.notes.lock().unwrap().is_empty(), "settle notified");
}

/// Builds a standalone creation App with the notification callback the test chooses.
fn standalone(name: &str, notify: Arc<dyn Fn(CreationEnding, &str) + Send + Sync>) -> (Temp, Arc<Fake>, Arc<Busy>, PathBuf, Arc<App>) {
    let base = std::env::temp_dir().join(format!("wwm-create-ui-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let temp = Temp(base.clone());
    let fake = Arc::new(Fake::default());
    let busy = Busy::shared();
    let journal = base.join("host-journal");
    let app = Arc::new(App::new(fake.clone(), busy.clone(), CreateGlue { notify }, GUEST_BYTES.to_vec(), Some(journal.clone())));
    (temp, fake, busy, journal, app)
}

#[test]
fn the_notifier_runs_with_the_final_state_visible_and_busy_free() {
    let base = std::env::temp_dir().join(format!("wwm-create-ui-{}-note-moment", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let _temp = Temp(base.clone());
    let fake = Arc::new(Fake::default());
    let busy = Busy::shared();
    let journal = base.join("host-journal");
    let slot: Arc<Mutex<Option<Arc<App>>>> = Arc::new(Mutex::new(None));
    let seen: Arc<Mutex<Vec<(CreationEnding, String, bool, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let slot_cb = slot.clone();
    let seen_cb = seen.clone();
    let busy_cb = busy.clone();
    let notify: Arc<dyn Fn(CreationEnding, &str) + Send + Sync> = Arc::new(move |end, lang| {
        let app = slot_cb.lock().unwrap().clone().expect("the app was set before the run");
        let (_, json) = get(&app);
        let state_visible = json.contains("\"phase\":\"finished\"")
            && json[best_finished_at(&json)..].contains("\"state\":\"done\"");
        let busy_free = busy_cb.claim("probe");
        if busy_free {
            busy_cb.release("probe");
        }
        seen_cb.lock().unwrap().push((end, lang.to_string(), state_visible, busy_free));
    });
    let app = Arc::new(App::new(
        fake.clone(),
        busy.clone(),
        CreateGlue { notify },
        GUEST_BYTES.to_vec(),
        Some(journal.clone()),
    ));
    *slot.lock().unwrap() = Some(app.clone());
    let shown = ready(&app, "wwm-lab");
    assert_eq!(start_plan_lang(&app, &plan_id(&shown), "es").1, "{\"ok\":true}");
    let done = poll(&app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if !seen.lock().unwrap().is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "the notifier never ran");
        std::thread::sleep(Duration::from_millis(10));
    }
    let got = seen.lock().unwrap().clone();
    assert_eq!(got, vec![(CreationEnding::Created, "es".to_string(), true, true)]);
}

/// Finds the `finished` field in the state JSON, or the end when it is absent.
fn best_finished_at(json: &str) -> usize {
    json.find("\"finished\":").unwrap_or(json.len())
}

#[test]
fn a_panicking_notifier_leaves_busy_and_the_final_state_right() {
    let attempted = Arc::new(AtomicBool::new(false));
    let attempted_cb = attempted.clone();
    let notify: Arc<dyn Fn(CreationEnding, &str) + Send + Sync> = Arc::new(move |_, _| {
        attempted_cb.store(true, Ordering::SeqCst);
        panic!("SECRET_NOTIFIER_PANIC");
    });
    let (_temp, fake, busy, _journal, app) = standalone("note-panic-callback", notify);
    let shown = ready(&app, "wwm-lab");
    assert_eq!(start_plan_lang(&app, &plan_id(&shown), "es").1, "{\"ok\":true}");
    let done = poll(&app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !attempted.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the panicking notifier never ran");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(40));
    assert!(busy.claim("backup"), "Busy was left held after a panic in the notifier");
    busy.release("backup");
    let (_, json) = get(&app);
    assert!(json.contains("\"phase\":\"finished\""), "{json}");
    assert!(json[best_finished_at(&json)..].contains("\"state\":\"done\""), "{json}");
    assert!(!json.contains("SECRET"), "{json}");
    assert!(app.request_close(), "a panicking notifier left the window unable to close");
    let _ = fake;
}

#[test]
fn strict_start_and_resume_bodies_refuse_missing_wrong_duplicate_and_extra_lang_touching_nothing() {
    // Start refusals keep the shown preview, the host, the busy place and the notifier untouched.
    let f = fixture("strict-start-bodies");
    let shown = ready(&f.app, "wwm-lab");
    let id = plan_id(&shown);
    let t = token(&f.app);
    let before = get(&f.app).1;
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    let cases = [
        (format!("{{\"planId\":\"{id}\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"fr\"}}"), "bad-language"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"ES\"}}"), "bad-language"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"\"}}"), "bad-language"),
        (format!("{{\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":true}}"), "invalid-request"),
        (format!("{{\"planId\":1,\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"planId\":\"{id}\",\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"es\",\"lang\":\"en\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"es\",\"extra\":1}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"es\",\"name\":\"x\"}}"), "invalid-request"),
        (format!("{{\"planId\":\"{id}\",\"lang\":\"es\"}} trailing"), "invalid-request"),
    ];
    for (body, code) in &cases {
        let (_, answer) = post(&f.app, "/api/create/start", body, Some(&t), Some("http://wwm.localhost"));
        assert_eq!(answer, format!("{{\"ok\":false,\"code\":\"{code}\"}}"), "{body}");
        assert_eq!(get(&f.app).1, before, "a refused start body changed the state: {body}");
        assert_eq!(f.fake.probes().len(), probes, "a refused start body probed: {body}");
        assert_eq!(f.fake.mutations().len(), mutations, "a refused start body mutated: {body}");
        assert!(f.notes.lock().unwrap().is_empty(), "a refused start body notified: {body}");
        assert!(f.busy.claim("backup"));
        f.busy.release("backup");
    }
    // The accepted form works in either key order and sends its language.
    let (_, answer) = post(
        &f.app,
        "/api/create/start",
        &format!("{{\"lang\":\"en\",\"planId\":\"{id}\"}}"),
        Some(&t),
        Some("http://wwm.localhost"),
    );
    assert_eq!(answer, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    wait_notes(&f.notes, &[(CreationEnding::Created, "en")], "reversed key order start");

    // Resume refusals keep the unsettled run, its journal bytes, the host, Busy and the notifier.
    let f = fixture("strict-resume-bodies");
    craft_unsettled(&f.journal);
    let run = "run-0000000000000-0-0";
    let path = run_journal(&f, run);
    let journal_before = fs::read(&path).unwrap();
    let before = get(&f.app).1;
    let t = token(&f.app);
    let (probes, mutations) = (f.fake.probes().len(), f.fake.mutations().len());
    let cases = [
        (format!("{{\"run\":\"{run}\"}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"fr\"}}"), "bad-language"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"EN\"}}"), "bad-language"),
        (format!("{{\"run\":\"{run}\",\"lang\":null}}"), "invalid-request"),
        (format!("{{\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"run\":\"{run}\",\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"lang\":\"en\"}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"extra\":1}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"es\",\"lang\":\"es\"}}"), "invalid-request"),
        (format!("{{\"run\":\"{run}\",\"lang\":\"es\"}} trailing"), "invalid-request"),
    ];
    for (body, code) in &cases {
        let (_, answer) = post(&f.app, "/api/create/resume", body, Some(&t), Some("http://wwm.localhost"));
        assert_eq!(answer, format!("{{\"ok\":false,\"code\":\"{code}\"}}"), "{body}");
        assert_eq!(get(&f.app).1, before, "a refused resume body changed the state: {body}");
        assert_eq!(fs::read(&path).unwrap(), journal_before, "a refused resume changed the journal: {body}");
        assert_eq!(f.fake.probes().len(), probes, "a refused resume body probed: {body}");
        assert_eq!(f.fake.mutations().len(), mutations, "a refused resume body mutated: {body}");
        assert!(f.notes.lock().unwrap().is_empty(), "a refused resume body notified: {body}");
        assert!(f.busy.claim("backup"));
        f.busy.release("backup");
    }
}


#[test]
fn a_refused_close_keeps_the_run_ending() {
    let f = fixture("refused-close-ending");
    let shown = ready(&f.app, "wwm-lab");
    f.fake.fail_distro_create();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = finished_run(&done);
    assert!(done.contains("\"state\":\"uncertain\""), "{done}");
    let held = Store::open(&f.journal).unwrap().lock().unwrap();
    let (_, answer) = settle_run(&f.app, &run, true);
    assert!(answer.contains("\"code\":\"locked\""), "{answer}");
    drop(held);
    let (_, json) = get(&f.app);
    assert!(json.contains("\"phase\":\"finished\""), "a refused close dropped the ending: {json}");
    assert!(json[best_finished_at(&json)..].contains("\"state\":\"uncertain\""), "{json}");
    assert!(json.contains(&run), "{json}");
}

#[test]
fn closing_another_run_keeps_the_ending_and_the_fresh_preview_notice() {
    let f = fixture("close-other-run-ending");
    f.fake.missing_wsl();
    let shown = ready(&f.app, "wwm-lab");
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let run = finished_run(&done);
    assert!(done.contains("\"state\":\"pending-restart\""), "{done}");
    f.fake.wsl_ready();
    assert_eq!(resume_run(&f.app, &run).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    assert!(done.contains("\"state\":\"done\""), "{done}");
    assert!(done.contains("\"freshPreviewRequired\":true"), "{done}");
    craft_unsettled(&f.journal);
    let other = "run-0000000000000-0-0";
    assert_eq!(settle_run(&f.app, other, true).1, "{\"ok\":true}");
    let (_, json) = get(&f.app);
    assert!(json.contains("\"phase\":\"finished\""), "closing another run dropped the ending: {json}");
    assert!(json.contains("\"freshPreviewRequired\":true"), "{json}");
    assert!(json[best_finished_at(&json)..].contains("\"state\":\"done\""), "{json}");
    assert!(json.contains(&run), "{json}");
}


#[test]
fn two_resumable_runs_are_listed_oldest_first_for_the_page_to_reverse() {
    let f = fixture("resumable-order");
    let shown = ready(&f.app, "oldest-lab");
    f.fake.fail_delivery();
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let oldest = finished_run(&done);
    assert!(done.contains("\"state\":\"partial\""), "{done}");
    let shown = ready(&f.app, "newest-lab");
    assert_eq!(start_plan(&f.app, &plan_id(&shown)).1, "{\"ok\":true}");
    let done = poll(&f.app, &["finished", "error"], 10);
    let newest = finished_run(&done);
    assert!(done.contains("\"state\":\"partial\""), "{done}");
    assert_ne!(oldest, newest);
    let (_, json) = get(&f.app);
    let resumable = resumable_json(&json);
    let oldest_at = resumable
        .find(&format!("\"run\":\"{oldest}\""))
        .unwrap_or_else(|| panic!("the oldest run is missing: {resumable}"));
    let newest_at = resumable
        .find(&format!("\"run\":\"{newest}\""))
        .unwrap_or_else(|| panic!("the newest run is missing: {resumable}"));
    assert!(oldest_at < newest_at, "the state must list resumable runs oldest first: {resumable}");
    let oldest_name = resumable.find("\"distro\":\"oldest-lab\"").unwrap();
    let newest_name = resumable.find("\"distro\":\"newest-lab\"").unwrap();
    assert!(oldest_name < newest_name, "{resumable}");
}

#[test]
fn the_unsettled_cause_is_the_last_failure_still_standing() {
    let f = fixture("unsettled-code-order");
    let run = "run-0000000000000-0-0";
    craft_unsettled_pending_with_code(&f.journal, run, "virtualization-off");
    let path = f.journal.join("runs").join(run).join("journal");
    Journal::reopen(&path).unwrap().append(&["checked", "0", "0"]).unwrap();
    let unsettled = unsettled_json(&get(&f.app).1);
    assert!(unsettled.contains("\"code\":null"), "a failure that passed later is no cause: {unsettled}");
}

#[test]
fn a_checked_step_that_fails_again_shows_its_cause() {
    let f = fixture("unsettled-code-again");
    let run = "run-0000000000000-0-0";
    craft_unsettled_pending_with_code(&f.journal, run, "pending-restart");
    let path = f.journal.join("runs").join(run).join("journal");
    let mut log = Journal::reopen(&path).unwrap();
    log.append(&["checked", "0", "0"]).unwrap();
    log.append(&["failed", "0", "virtualization-off", "0"]).unwrap();
    log.append(&["end", "pending-restart", "0"]).unwrap();
    drop(log);
    let unsettled = unsettled_json(&get(&f.app).1);
    assert!(unsettled.contains("\"code\":\"virtualization-off\""), "{unsettled}");
}

#[test]
fn the_unsettled_cause_follows_the_record_order_of_each_step() {
    let cases: [(&str, &[&str], &str); 3] = [
        // A later failure replaces the earlier one.
        ("later", &["failed", "0", "virtualization-off", "0"], "\"code\":\"virtualization-off\""),
        // Another step passing does not settle this failure.
        ("other", &["checked", "1", "0"], "\"code\":\"platform-unproven\""),
        // A skipped step settles it like a checked one.
        ("skipped", &["skipped", "0", "0"], "\"code\":null"),
    ];
    for (name, record, want) in cases {
        let f = fixture(&format!("unsettled-code-{name}"));
        let run = "run-0000000000000-0-0";
        craft_unsettled_pending_with_code(&f.journal, run, "platform-unproven");
        let mut log = Journal::reopen(&f.journal.join("runs").join(run).join("journal")).unwrap();
        log.append(record).unwrap();
        log.append(&["end", "pending-restart", "0"]).unwrap();
        drop(log);
        let unsettled = unsettled_json(&get(&f.app).1);
        assert!(unsettled.contains(want), "{name}: {unsettled}");
    }
}
