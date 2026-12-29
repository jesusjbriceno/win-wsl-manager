//! The analysis part of the window (T5a window part, W1-W8), tested against a fake host on
//! any system: the engine's lists and script answer are faked in the same UTF the real
//! `wsl.exe` writes, never a real `wsl.exe`. Requests travel through the same public
//! `App::reply` the window uses, and the backup and the analysis share one busy place (W6).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use win_wsl_manager::analysis_ui::App as AnalysisApp;
use win_wsl_manager::backup_ui::{App as BackupApp, Drive, Glue, Request};
use win_wsl_manager::Busy;
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID_A: &str = "11111111-1111-1111-1111-111111111111";
const GUID_B: &str = "22222222-2222-2222-2222-222222222222";
const ALPHA: &str = "Alpha";
const BETA: &str = "Beta";
const DOCKER: &str = "docker-desktop";

/// What the fake answers to one analysis script inside a distro.
enum Script {
    /// Plain UTF-8 text, like the real script's answer.
    Text(String),
    /// Signals the script gate, then answers only once cancelled, like a script whose
    /// `wsl.exe` child is killed (W6).
    UntilCancel(String),
    /// Panics (W6: a panic ends as an error, never as a stuck screen).
    Panic,
}

/// What the fake does for one `--export`, for the backup side of the shared busy place.
enum Export {
    /// Writes the first 1234 bytes, signals the export gate, waits for the release, writes
    /// the rest: a run that holds the busy place (W6).
    Slow,
}

struct Inner {
    registry: Vec<(String, String)>,
    /// Names that `--list --running --quiet` reports; empty means everything is stopped.
    running: Vec<String>,
    registry_failures: u32,
    registry_panics: bool,
    scripts: BTreeMap<String, Script>,
    acl_until_cancel: BTreeMap<String, String>,
    exports: BTreeMap<String, Export>,
    /// The names of every distro the analysis script was asked in, in order.
    script_calls: Vec<String>,
    /// Signals `script_gate.0` when an until-cancelled script starts.
    script_gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    /// Signals `export_gate.0` when a slow export starts.
    export_gate: Option<Arc<(AtomicBool, AtomicBool)>>,
}

#[derive(Default)]
struct Fake(Mutex<Inner>);

impl Default for Inner {
    fn default() -> Self {
        Self {
            registry: Vec::new(),
            running: Vec::new(),
            registry_failures: 0,
            registry_panics: false,
            scripts: BTreeMap::new(),
            acl_until_cancel: BTreeMap::new(),
            exports: BTreeMap::new(),
            script_calls: Vec::new(),
            script_gate: None,
            export_gate: None,
        }
    }
}

impl Fake {
    fn with_distro(&self, guid: &str, name: &str) -> &Self {
        self.0.lock().unwrap().registry.push((guid.to_string(), name.to_string()));
        self
    }

    fn running(&self, names: &[&str]) -> &Self {
        self.0.lock().unwrap().running = names.iter().map(|name| name.to_string()).collect();
        self
    }

    fn script(&self, name: &str, answer_text: &str) -> &Self {
        self.0.lock().unwrap().scripts.insert(name.to_string(), Script::Text(answer_text.to_string()));
        self
    }

    fn script_until_cancel(&self, name: &str, answer_text: &str, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.scripts.insert(name.to_string(), Script::UntilCancel(answer_text.to_string()));
        inner.script_gate = Some(gate);
        drop(inner);
        self
    }

    fn script_panics(&self, name: &str) -> &Self {
        self.0.lock().unwrap().scripts.insert(name.to_string(), Script::Panic);
        self
    }

    /// An ACL search of the backup's planning that only ends when cancelled, so the preview
    /// holds the busy place until the test cancels it.
    fn acl_until_cancel(&self, name: &str, answer_text: &str, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.acl_until_cancel.insert(name.to_string(), answer_text.to_string());
        drop(inner);
        // The ACL search of the backup reuses the script gate: only one of the two can hold
        // the busy place in these tests.
        self.0.lock().unwrap().script_gate = Some(gate);
        self
    }

    fn export(&self, name: &str, behavior: Export, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.exports.insert(name.to_string(), behavior);
        inner.export_gate = Some(gate);
        drop(inner);
        self
    }

    fn script_calls(&self) -> Vec<String> {
        self.0.lock().unwrap().script_calls.clone()
    }

    /// UTF-16 with a BOM, the way the real `wsl.exe` writes its lists.
    fn list(names: &[String]) -> CommandOutput {
        let text = names.join("\r\n");
        let mut bytes = vec![0xFFu8, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        CommandOutput { exit_code: Some(0), stdout: bytes, stderr: Vec::new(), timed_out: false, truncated: false }
    }
}

impl Host for Fake {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        let mut inner = self.0.lock().unwrap();
        if inner.registry_panics {
            drop(inner);
            panic!("registry");
        }
        if inner.registry_failures > 0 {
            inner.registry_failures -= 1;
            return Err("busy".into());
        }
        Ok(inner
            .registry
            .iter()
            .map(|(guid, name)| Registered { guid: guid.clone(), name: name.clone() })
            .collect())
    }
    fn run_attached(&self, _: &[String]) -> Result<CommandOutput, String> {
        Err("refused".into())
    }
    fn run_read_only(&self, args: &[String], timeout: Duration) -> Result<CommandOutput, String> {
        self.run_read_only_until_cancelled(args, timeout, &Cancel::default())
    }
    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        _: Duration,
        cancel: &Cancel,
    ) -> Result<CommandOutput, String> {
        if args == ["--list", "--quiet"] {
            let names: Vec<String> = self.0.lock().unwrap().registry.iter().map(|(_, name)| name.clone()).collect();
            return Ok(Self::list(&names));
        }
        if args == ["--list", "--running", "--quiet"] {
            return Ok(Self::list(&self.0.lock().unwrap().running));
        }
        // One command inside a distro: the analysis script (with `--exec`) or the backup's ACL
        // search (without it).
        if args.first().map(String::as_str) == Some("-d") {
            let name = args.get(1).cloned().unwrap_or_default();
            let is_script = args.contains(&"--exec".to_string());
            let (script, until) = {
                let mut inner = self.0.lock().unwrap();
                let script = if is_script {
                    inner.scripts.remove(&name)
                } else {
                    inner.acl_until_cancel.remove(&name).map(Script::UntilCancel)
                };
                (script, inner.script_gate.clone())
            };
            if let Some(script) = script {
                if is_script {
                    self.0.lock().unwrap().script_calls.push(name.clone());
                }
                return match script {
                    Script::Text(text) => Ok(CommandOutput {
                        exit_code: Some(0),
                        stdout: text.into_bytes(),
                        stderr: Vec::new(),
                        timed_out: false,
                        truncated: false,
                    }),
                    Script::UntilCancel(text) => {
                        if let Some(gate) = until {
                            gate.0.store(true, Ordering::SeqCst);
                        }
                        while !cancel.is_cancelled() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok(CommandOutput {
                            exit_code: Some(0),
                            stdout: text.into_bytes(),
                            stderr: Vec::new(),
                            timed_out: false,
                            truncated: false,
                        })
                    }
                    Script::Panic => panic!("command inside a distro"),
                };
            }
        }
        Err("refused".into())
    }
    fn run_stdin(&self, _: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        Err("refused".into())
    }
    fn disk_size(&self, _: &str) -> Result<u64, String> {
        Ok(1000)
    }
    fn free_space(&self, _: &Path) -> Result<u64, String> {
        Ok(1_000_000)
    }
    fn distro_drive(&self, _: &str) -> Option<String> {
        Some("C:".into())
    }
    fn export(&self, distro: &str, target: &Path, _: &Cancel) -> Result<CommandOutput, String> {
        let behavior = self.0.lock().unwrap().exports.remove(distro);
        let ok = CommandOutput { exit_code: Some(0), stdout: Vec::new(), stderr: Vec::new(), timed_out: false, truncated: false };
        match behavior {
            Some(Export::Slow) => {
                fs::write(target, b"tar-partial").unwrap();
                let gate = self.0.lock().unwrap().export_gate.clone().expect("an export gate is set");
                gate.0.store(true, Ordering::SeqCst);
                let start = std::time::Instant::now();
                while !gate.1.load(Ordering::SeqCst) {
                    assert!(start.elapsed() < Duration::from_secs(10), "the export gate was never released");
                    std::thread::sleep(Duration::from_millis(2));
                }
                fs::write(target, b"tar-partial").unwrap();
                Ok(ok)
            }
            None => Err("no export prepared".into()),
        }
    }
}

impl SystemProbe for Fake {
    fn os(&self) -> String {
        "windows".into()
    }
    fn env_var(&self, _: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _: &str) -> Result<bool, String> {
        Ok(true)
    }
    fn read_text_bounded(&self, _: &str, _: usize) -> Result<String, String> {
        Err("no such file".into())
    }
    fn run_bounded(&self, program: &str, args: &[&str], _: Duration, _: usize) -> Result<CommandOutput, String> {
        Err(format!("refused {program} {args:?}"))
    }
}

/// A whole script answer: one line per fact plus the final `WWM-END` count. Anything without
/// the end line is rejected whole by the engine, which these tests rely on.
fn answer(lines: &[&str]) -> String {
    let mut lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    let count = lines.len();
    lines.push(format!("WWM-END\t{count}"));
    lines.join("\n")
}

/// The analysis answer of a ready `bash` 5.2.1 coming from apt, with a Homebrew copy.
fn bash_ready() -> String {
    answer(&["user\t-\t1000", "shell\t-\tok", "where\tbash\t-", "ver\tbash\t5.2.1", "apt\tbash\ty", "copy\tbash\tbrew"])
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One analysis app and one backup app over the same fake host and the same busy place, the
/// way the window builds them (W6).
struct Fixture {
    _temp: Temp,
    analysis: Arc<AnalysisApp>,
    backup: Arc<BackupApp>,
    fake: Arc<Fake>,
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("wwm-analysis-ui-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let temp = Temp(base);
    let fake = Arc::new(Fake::default());
    let busy = Busy::shared();
    let analysis = Arc::new(AnalysisApp::new(fake.clone(), busy.clone()));
    let backup = Arc::new(BackupApp::with_busy(
        fake.clone(),
        glue(&temp.0),
        PathBuf::from(r"C:\WinWslManager\wwm.exe"),
        busy,
    ));
    Fixture { _temp: temp, analysis, backup, fake }
}

fn glue(base: &Path) -> Glue {
    let base = base.to_path_buf();
    Glue {
        drives: Box::new(|| vec![Drive { letter: "C:".into(), free: 100 }]),
        stamp: Box::new(|| "2026-02-14-153004".into()),
        now: Arc::new(std::time::Instant::now),
        // A real drive root always exists; the fake one is created on demand.
        path_for: Box::new(move |display| {
            let path = base.join(display.replace('\\', "/"));
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            path
        }),
        keep_awake: Arc::new(|_| ()),
        notify: Arc::new(|_, _| ()),
    }
}

fn get(app: &AnalysisApp) -> (u16, String) {
    let answer = app.reply(Request { method: "GET", path: "/api/analysis/state", origin: None, token: None, body: &[] });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn post(app: &AnalysisApp, path: &str, body: &str, token: Option<&str>, origin: Option<&str>) -> (u16, String) {
    let answer = app.reply(Request { method: "POST", path, origin, token, body: body.as_bytes() });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn backup_post(app: &BackupApp, path: &str, body: &str, token: Option<&str>, origin: Option<&str>) -> (u16, String) {
    let answer = app.reply(Request { method: "POST", path, origin, token, body: body.as_bytes() });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

/// The first string value of `key` in a small JSON answer, without unescaping.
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

fn token(app: &AnalysisApp) -> String {
    let (_, json) = get(app);
    field(&json, "token").expect("the analysis state carries the token")
}

fn backup_token(app: &BackupApp) -> String {
    let answer = app.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
    field(&String::from_utf8(answer.body).unwrap(), "token").expect("the backup state carries the token")
}

/// Waits until the analysis phase is one of `until` (or the wait times out).
fn poll(app: &AnalysisApp, from: &str, until: &[&str], seconds: u64) -> String {
    let start = std::time::Instant::now();
    loop {
        let (_, json) = get(app);
        let phase = field(&json, "phase").unwrap_or_default();
        if until.contains(&phase.as_str()) {
            return json;
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            panic!("still {from} after {seconds}s: {json}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Starts the analysis of `guid` with `allowStart`, exactly as the page sends it: the GUID,
/// known ids and the consent, and nothing else (W7).
fn start(app: &AnalysisApp, guid: &str, allow_start: bool) -> String {
    post(
        app,
        "/api/analysis/start",
        &format!("{{\"guid\":\"{guid}\",\"ids\":[\"bash\"],\"allowStart\":{allow_start}}}"),
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
    .1
}

/// A gate pair: `.0` is signalled by the fake, `.1` is set by the test.
fn gate() -> Arc<(AtomicBool, AtomicBool)> {
    Arc::new((AtomicBool::new(false), AtomicBool::new(false)))
}

/// Waits until the fake signalled `gate.0`.
fn wait_started(gate: &(AtomicBool, AtomicBool), what: &str) {
    let start = std::time::Instant::now();
    while !gate.0.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(5), "{what} never started");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// --- W4/N8: a stopped environment needs the user's consent, for that request and that GUID --

#[test]
fn a_stopped_environment_is_analysed_only_after_the_consent_of_that_request() {
    let f = fixture("w4-consent");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.script(ALPHA, &bash_ready());
    // Nothing runs: the engine answers `needs-start` and the page must ask first (W4).
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    assert_eq!(field(&json, "phase").as_deref(), Some("done"), "{json}");
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"state\":\"needs-start\""), "{result}");
    assert!(result.contains("\"started\":false"), "{result}");
    assert!(f.fake.script_calls().is_empty(), "a stopped environment was entered without consent");

    // With the consent of THIS request the analysis runs, and says that it started the
    // environment (N8).
    assert_eq!(start(&f.analysis, GUID_A, true), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"state\":\"analysed\""), "{result}");
    assert!(result.contains("\"started\":true"), "{result}");
    assert!(result.contains("\"state\":\"ready\""), "{result}");
    assert!(result.contains("\"version\":\"5.2.1\""), "{result}");
    assert!(result.contains("\"origin\":\"apt\""), "{result}");
    assert_eq!(f.fake.script_calls(), vec![ALPHA.to_string()]);
}

/// The consent travels with one request for one environment: it is never stored (W4).
#[test]
fn the_consent_is_valid_for_one_request_and_one_environment() {
    let f = fixture("w4-one-consent");
    f.fake.with_distro(GUID_A, ALPHA).with_distro(GUID_B, BETA);
    f.fake.script(ALPHA, &bash_ready());
    f.fake.script(BETA, &bash_ready());
    f.fake.running(&[ALPHA]);
    // Alpha runs, so the consent of its request is spent on it.
    assert_eq!(start(&f.analysis, GUID_A, true), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
    // Beta is stopped: the consent of the previous request does not carry over.
    assert_eq!(start(&f.analysis, GUID_B, false), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"state\":\"needs-start\""), "{result}");
    assert_eq!(f.fake.script_calls(), vec![ALPHA.to_string()]);
    // And one more request without consent asks again, even for the same environment.
    assert_eq!(start(&f.analysis, GUID_B, false), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    assert!(json.contains("\"state\":\"needs-start\""), "{json}");
}

// --- W6: cancel, panic, one at a time ----------------------------------------

#[test]
fn cancelling_the_analysis_returns_to_idle_without_an_error_and_frees_the_busy() {
    let f = fixture("w6-cancel");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    let gate = gate();
    f.fake.script_until_cancel(ALPHA, &bash_ready(), gate.clone());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    wait_started(&gate, "the analysis");
    let answer = post(&f.analysis, "/api/analysis/cancel", "{}", Some(&token(&f.analysis)), None);
    assert_eq!(answer.1, "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["idle"], 5);
    assert!(json.contains("\"error\":null"), "a cancel must not end as an error: {json}");
    assert!(!json.contains("\"result\":{"), "a cancelled analysis must not show a result: {json}");
    // The busy place is free again: a new analysis starts at once.
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
}

#[test]
fn a_panic_ends_as_an_error_never_as_a_stuck_check() {
    let f = fixture("w6-panic");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    f.fake.script_panics(ALPHA);
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["error"], 5);
    assert_eq!(field(&json, "phase").as_deref(), Some("error"), "{json}");
    assert!(json.contains("\"error\":{\"code\":\"internal-error\"}"), "{json}");
    // The busy place is free again.
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
}

/// While an analysis runs, the backup cannot prepare a preview, and while a backup runs, the
/// analysis cannot start — in both directions, on the same busy place (W6).
#[test]
fn an_analysis_refuses_a_backup_and_a_backup_refuses_an_analysis() {
    let f = fixture("w6-both-directions");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);

    // Direction 1: the analysis holds the busy place, the backup is refused.
    let script_gate = gate();
    f.fake.script_until_cancel(ALPHA, &bash_ready(), script_gate.clone());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    wait_started(&script_gate, "the analysis");
    let answer = backup_post(&f.backup, "/api/backup/preview", "{\"drive\":\"C\"}", Some(&backup_token(&f.backup)), None);
    assert_eq!(answer.1, "{\"ok\":false,\"code\":\"busy\"}", "{answer:?}");
    post(&f.analysis, "/api/analysis/cancel", "{}", Some(&token(&f.analysis)), None);
    poll(&f.analysis, "checking", &["idle"], 5);

    // Direction 2: a backup run holds the busy place, the analysis is refused.
    let export_gate = gate();
    f.fake.export(ALPHA, Export::Slow, export_gate.clone());
    let preview = backup_post(&f.backup, "/api/backup/preview", "{\"drive\":\"C\"}", Some(&backup_token(&f.backup)), None);
    assert_eq!(preview.1, "{\"ok\":true}");
    let json = poll_backup_phase(&f.backup, "ready", 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").expect("a preview");
    let answer = backup_post(
        &f.backup,
        "/api/backup/start",
        &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"),
        Some(&backup_token(&f.backup)),
        None,
    );
    assert_eq!(answer.1, "{\"ok\":true}");
    wait_started(&export_gate, "the export");
    assert_eq!(field(&String::from_utf8(f.backup.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] }).body).unwrap(), "phase").as_deref(), Some("running"));
    let (_, body) = post(
        &f.analysis,
        "/api/analysis/start",
        &format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"bash\"],\"allowStart\":false}}"),
        Some(&token(&f.analysis)),
        None,
    );
    assert_eq!(body, "{\"ok\":false,\"code\":\"busy\"}", "{body}");
    // Release the run and let everything end: the analysis is free again.
    export_gate.1.store(true, Ordering::SeqCst);
    poll_backup_phase(&f.backup, "finished", 10);
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
}

fn poll_backup_phase(app: &BackupApp, until: &str, seconds: u64) -> String {
    let start = std::time::Instant::now();
    loop {
        let answer = app.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
        let json = String::from_utf8(answer.body).unwrap();
        if field(&json, "phase").as_deref() == Some(until) {
            return json;
        }
        assert!(start.elapsed() < Duration::from_secs(seconds), "the backup never reached {until}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Eight requests, backup and analysis mixed, arriving at the same moment: exactly one
/// starts, decided under one lock (W6).
#[test]
fn at_the_same_moment_only_one_of_backup_or_analysis_starts() {
    for round in 0..10 {
        let f = fixture(&format!("w6-race-{round}"));
        f.fake.with_distro(GUID_A, ALPHA);
        f.fake.running(&[ALPHA]);
        // Both contenders hold the busy place until the test cancels them: the winner of the
        // race must still hold it while the losers ask.
        let shared_gate = gate();
        f.fake.script_until_cancel(ALPHA, &bash_ready(), shared_gate.clone());
        f.fake.acl_until_cancel(ALPHA, "WWM-ACL 0 0", shared_gate.clone());
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let analysis_token = token(&f.analysis);
        let btoken = backup_token(&f.backup);
        let analysis_body = format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"bash\"],\"allowStart\":false}}");
        let results = std::thread::scope(|scope| {
            let mut tries = Vec::new();
            for index in 0..8 {
                let barrier = barrier.clone();
                let kind: &'static str;
                let path: &'static str;
                let body: String;
                let one_token: String;
                let app: Arc<dyn Fn(Request) -> win_wsl_manager::Reply + Send + Sync>;
                if index % 2 == 0 {
                    kind = "backup";
                    path = "/api/backup/preview";
                    body = "{\"drive\":\"C\"}".to_string();
                    one_token = btoken.clone();
                    let backup_app = f.backup.clone();
                    app = Arc::new(move |request| backup_app.reply(request));
                } else {
                    kind = "analysis";
                    path = "/api/analysis/start";
                    body = analysis_body.clone();
                    one_token = analysis_token.clone();
                    let analysis_app = f.analysis.clone();
                    app = Arc::new(move |request| analysis_app.reply(request));
                }
                tries.push(scope.spawn(move || {
                    barrier.wait();
                    let request = Request { method: "POST", path, origin: Some("http://wwm.localhost"), token: Some(&one_token), body: body.as_bytes() };
                    (kind, String::from_utf8(app(request).body).unwrap())
                }));
            }
            tries.into_iter().map(|one| one.join().unwrap()).collect::<Vec<_>>()
        });
        let started = results.iter().filter(|(_, answer)| answer == "{\"ok\":true}").count();
        assert_eq!(started, 1, "round {round}: {results:?}");
        let busy = results.iter().filter(|(_, answer)| answer == "{\"ok\":false,\"code\":\"busy\"}").count();
        assert_eq!(busy, 7, "round {round}: {results:?}");
        // Clean up: cancel whichever holds the busy place, and let it end.
        let _ = post(&f.analysis, "/api/analysis/cancel", "{}", Some(&token(&f.analysis)), None);
        let _ = backup_post(&f.backup, "/api/backup/cancel", "{}", Some(&btoken), None);
        poll(&f.analysis, "checking", &["idle", "done", "error"], 5);
    }
}

// --- W7: safety, exactly like the backup --------------------------------------

#[test]
fn wrong_token_origin_method_and_size_are_refused_and_start_nothing() {
    let f = fixture("w7-guarded");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    f.fake.script(ALPHA, &bash_ready());
    let good = format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"bash\"],\"allowStart\":false}}");
    // Wrong token.
    let (status, body) = post(&f.analysis, "/api/analysis/start", &good, Some("wrong"), None);
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("\"code\":\"refused\""), "{body}");
    // A foreign origin.
    let (status, body) = post(&f.analysis, "/api/analysis/start", &good, Some(&token(&f.analysis)), Some("http://evil.example"));
    assert_eq!(status, 403, "{body}");
    // GET on a changing route.
    let answer = f.analysis.reply(Request { method: "GET", path: "/api/analysis/start", origin: None, token: None, body: &[] });
    assert_eq!(answer.status, 405);
    // A body far bigger than any request the page can make.
    let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(64_000));
    let (status, body) = post(&f.analysis, "/api/analysis/start", &big, Some(&token(&f.analysis)), None);
    assert_eq!(status, 403, "{body}");
    // Nothing started: still idle, and no script ran.
    assert_eq!(field(&get(&f.analysis).1, "phase").as_deref(), Some("idle"));
    assert!(f.fake.script_calls().is_empty(), "{:?}", f.fake.script_calls());
}

/// The page only sends known ids: unknown ones, an empty choice and an unknown environment are
/// refused before anything runs at all (E1, N3, W7).
#[test]
fn unknown_components_an_empty_choice_and_an_unknown_environment_are_refused_before_anything_runs() {
    let f = fixture("w7-ids");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    for (ids, code) in [("[\"bash\",\"nope\"]", "unknown-id"), ("[]", "nothing-chosen")] {
        let (_, body) = post(
            &f.analysis,
            "/api/analysis/start",
            &format!("{{\"guid\":\"{GUID_A}\",\"ids\":{ids},\"allowStart\":false}}"),
            Some(&token(&f.analysis)),
            None,
        );
        assert!(body.contains(&format!("\"code\":\"{code}\"")), "{body}");
    }
    let (_, body) = post(
        &f.analysis,
        "/api/analysis/start",
        "{\"guid\":\"99999999-9999-9999-9999-999999999999\",\"ids\":[\"bash\"],\"allowStart\":false}",
        Some(&token(&f.analysis)),
        None,
    );
    assert_eq!(body, "{\"ok\":true}", "{body}");
    // The engine refuses it on its own thread; the page reads the code from the state.
    let json = poll(&f.analysis, "checking", &["error"], 5);
    assert!(json.contains("\"error\":{\"code\":\"unknown-distro\"}"), "{json}");
    // Nothing ran: no script was ever asked, and the phase shows the refusal.
    assert!(f.fake.script_calls().is_empty(), "{:?}", f.fake.script_calls());
    assert_eq!(field(&get(&f.analysis).1, "phase").as_deref(), Some("error"));
    // And a refusal leaves the part ready for a real request (the busy place was released).
    f.fake.running(&[ALPHA]);
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
}

#[test]
fn the_state_answer_carries_no_paths_and_no_wsl_words() {
    let f = fixture("w7-clean");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    // A result full of notes, configs and copies — none of which may carry a path.
    f.fake.script(
        ALPHA,
        &answer(&[
            "user\t-\t1000",
            "shell\t-\tok",
            "where\tneovim\t-",
            "ver\tneovim\t0.10.2",
            "origin\tneovim\tuser",
            "copy\tneovim\tbrew",
            "configs\tneovim\tmy-setup",
            "where\tgit\t-",
            "ver\tgit\t2.43.0",
            "apt\tgit\ty",
            "gitname\tgit\tn",
            "gitemail\tgit\tn",
            "none\tjq\t-",
            "known\tfd\t-",
        ]),
    );
    let body = format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"git\",\"jq\",\"fd\",\"neovim\",\"wget\"],\"allowStart\":false}}");
    let (_, body) = post(&f.analysis, "/api/analysis/start", &body, Some(&token(&f.analysis)), None);
    assert_eq!(body, "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    for bad in ["\\", "/mnt/", "/home/", "C:", "wsl.exe", "/usr/bin/"] {
        assert!(!json.contains(bad), "the answer carries {bad}: {json}");
    }
    // And the whole result is there for the page's plain words (W5).
    let result = &json[json.find("\"result\":").unwrap()..];
    for expected in [
        "\"state\":\"ready\"",
        "\"state\":\"missing\"",
        "\"state\":\"not-checked\"",
        "\"state\":\"not-found-by-terminal\"",
        "\"configs\":[\"my-setup\"]",
        "\"notes\":[\"git-no-name\",\"git-no-email\"]",
        "\"copies\":[\"Homebrew\"]",
        "\"origin\":\"user folder\"",
    ] {
        assert!(result.contains(expected), "missing {expected} in {result}");
    }
}

// --- W6: the shared busy place frees only for its owner -------------------------------------

#[test]
fn the_busy_place_frees_only_for_its_owner() {
    let busy = Busy::shared();
    assert!(busy.claim("analysis"), "a free place claims");
    assert!(!busy.claim("backup"), "a held place refuses another owner");
    // A release from someone else changes nothing (Q9).
    busy.release("backup");
    assert!(!busy.claim("backup"), "the place is still held");
    busy.release("analysis");
    assert!(busy.claim("backup"), "the owner's release frees it");
}

// --- W4: the stopped answer carries the components the user chose (engine), so the page can
// resend them with the consent of one request (W4) ------------------------------------------

#[test]
fn the_needs_start_answer_keeps_the_chosen_components() {
    let f = fixture("w4-tools");
    f.fake.with_distro(GUID_A, ALPHA);
    // The engine builds the tools of the analysis before its needs-start return
    // (engine/src/analysis.rs), so the stopped answer always carries the chosen ids.
    let (_, body) = post(
        &f.analysis,
        "/api/analysis/start",
        &format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"bash\",\"neovim\"],\"allowStart\":false}}"),
        Some(&token(&f.analysis)),
        None,
    );
    assert_eq!(body, "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"id\":\"bash\",\"group\":\"basic\",\"state\":\"not-checked\""), "{result}");
    assert!(result.contains("\"id\":\"neovim\",\"group\":\"editor\",\"state\":\"not-checked\""), "{result}");
    assert!(result.contains("\"state\":\"needs-start\""), "{result}");
}

// --- W6: a cancel that arrives when the result is already shown -----------------------------

#[test]
fn a_cancel_after_the_result_returns_to_idle_and_the_part_keeps_working() {
    let f = fixture("w6-late-cancel");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    assert!(json.contains("\"state\":\"analysed\""), "{json}");
    // The cancel arrives when the phase is already done: the result is cleared, nothing breaks.
    assert_eq!(post(&f.analysis, "/api/analysis/cancel", "{}", Some(&token(&f.analysis)), None).1, "{\"ok\":true}");
    assert_eq!(field(&get(&f.analysis).1, "phase").as_deref(), Some("idle"));
    // A second cancel with nothing running is as harmless.
    assert_eq!(post(&f.analysis, "/api/analysis/cancel", "{}", Some(&token(&f.analysis)), None).1, "{\"ok\":true}");
    assert_eq!(field(&get(&f.analysis).1, "phase").as_deref(), Some("idle"));
    // And a new analysis runs as before: the busy place was released by the thread, not by the
    // cancel.
    f.fake.script(ALPHA, &bash_ready());
    assert_eq!(start(&f.analysis, GUID_A, false), "{\"ok\":true}");
    poll(&f.analysis, "checking", &["done"], 5);
}

// --- W2/N2: the environments the page may offer -------------------------------

#[test]
fn the_environments_list_marks_the_programs_of_others_and_survives_a_failure() {
    let f = fixture("w2-environments");
    f.fake.with_distro(GUID_A, ALPHA).with_distro(GUID_B, DOCKER);
    let answer = f.analysis.reply(Request { method: "GET", path: "/api/analysis/environments", origin: None, token: None, body: &[] });
    assert_eq!(answer.status, 200);
    let json = String::from_utf8(answer.body).unwrap();
    assert!(json.contains(&format!("\"guid\":\"{GUID_A}\",\"name\":\"{ALPHA}\",\"other\":false")), "{json}");
    assert!(json.contains(&format!("\"guid\":\"{GUID_B}\",\"name\":\"{DOCKER}\",\"other\":true")), "{json}");
    // An unreadable registry is said, never guessed.
    f.fake.0.lock().unwrap().registry_failures = 1;
    let answer = f.analysis.reply(Request { method: "GET", path: "/api/analysis/environments", origin: None, token: None, body: &[] });
    let json = String::from_utf8(answer.body).unwrap();
    assert!(json.contains("\"unreadable\":true"), "{json}");
    // A panic in the registry read is an unreadable answer, not a crash.
    f.fake.0.lock().unwrap().registry_panics = true;
    let answer = f.analysis.reply(Request { method: "GET", path: "/api/analysis/environments", origin: None, token: None, body: &[] });
    let json = String::from_utf8(answer.body).unwrap();
    assert!(json.contains("\"unreadable\":true"), "{json}");
}

// --- W5: the result carries every state the engine can say --------------------

#[test]
fn the_result_carries_every_state_and_the_page_gets_the_groups() {
    let f = fixture("w5-states");
    f.fake.with_distro(GUID_A, ALPHA);
    f.fake.running(&[ALPHA]);
    f.fake.script(
        ALPHA,
        &answer(&[
            "user\t-\t1000",
            "shell\t-\tok",
            "where\tgit\t-",
            "ver\tgit\t2.43.0",
            "none\tcurl\t-",
            "known\twget\t-",
            "none\tjq\t-",
        ]),
    );
    let body = format!("{{\"guid\":\"{GUID_A}\",\"ids\":[\"bash\",\"git\",\"curl\",\"wget\",\"jq\"],\"allowStart\":false}}");
    let (_, body) = post(&f.analysis, "/api/analysis/start", &body, Some(&token(&f.analysis)), None);
    assert_eq!(body, "{\"ok\":true}");
    let json = poll(&f.analysis, "checking", &["done"], 5);
    let result = &json[json.find("\"result\":").unwrap()..];
    // bash has no answer at all: not checked, never missing (N5). git is ready, curl and jq
    // are missing, wget is in a known place but not on the terminal's PATH.
    assert!(result.contains("\"id\":\"git\",\"group\":\"basic\",\"state\":\"ready\""), "{result}");
    assert!(result.contains("\"id\":\"curl\",\"group\":\"basic\",\"state\":\"missing\""), "{result}");
    assert!(result.contains("\"id\":\"wget\",\"group\":\"basic\",\"state\":\"not-found-by-terminal\""), "{result}");
    assert!(result.contains("\"id\":\"jq\",\"group\":\"basic\",\"state\":\"missing\""), "{result}");
    assert!(result.contains("\"id\":\"bash\",\"group\":\"basic\",\"state\":\"not-checked\""), "{result}");
    // The groups of the page, with the engine's own ids and defaults (W2).
    assert!(json.contains("\"groups\":[{\"id\":\"basic\",\"default\":true,\"tools\":[\"bash\",\"git\",\"curl\",\"wget\",\"jq\"]}"), "{json}");
    assert!(json.contains("{\"id\":\"terminal\",\"default\":false,\"tools\":[\"ripgrep\",\"fd\",\"fzf\",\"zoxide\",\"eza\",\"starship\",\"lazygit\",\"delta\",\"fastfetch\",\"ghostty\",\"nerd-font\"]}"), "{json}");
    assert!(json.contains("{\"id\":\"development\",\"default\":false,\"tools\":[\"node\",\"npm\",\"python3\",\"pip3\",\"go\",\"dotnet\",\"opencode\"]}"), "{json}");
    assert!(json.contains("{\"id\":\"editor\",\"default\":false,\"tools\":[\"neovim\"]}"), "{json}");
}
