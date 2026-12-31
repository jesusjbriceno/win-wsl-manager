//! The install part of the window (T5b window, X1-X12), tested against a fake host on any
//! system: the analysis and preview scripts answer canned facts in the exact UTF the real
//! `wsl.exe` writes, and the visible console (`run_console`) is a recording gate — nothing
//! real ever runs, and the real distro of this machine is never asked. Requests travel
//! through the same public `App::reply` the window uses, and the backup, the analysis and
//! the install share one busy place (X8), the way the window builds them.


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use win_wsl_manager::analysis_ui::App as AnalysisApp;
use win_wsl_manager::backup_ui::{App as BackupApp, Drive, Glue, Request, RunEnd};
use win_wsl_manager::install_ui::{App as InstallApp, Glue as InstallGlue};
use win_wsl_manager::create_ui::{App as CreateApp, Glue as CreateGlue};
use win_wsl_manager::{may_close, Busy};
use win_wsl_manager_engine::analysis::ANALYSIS_SCRIPT;
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::install::PREVIEW_SCRIPT;
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID: &str = "11111111-1111-1111-1111-111111111111";
const NAME: &str = "Alpha";
const TOOL: &str = "jq";

/// What the NEXT preview script run does; `UntilCancel` and `Panic` are one-shot, and any
/// run after them answers the text again (the tests re-arm with `offers` when they need it).
#[derive(Clone)]
enum PreviewMode {
    /// Answers the canned text.
    Normal,
    /// Signals the gate, then answers the canned text only once cancelled (X2).
    UntilCancel(Arc<(AtomicBool, AtomicBool)>),
    /// Panics (W6: a panic ends as an error, never as a stuck screen).
    Panic,
}

struct Inner {
    registry: Vec<(String, String)>,
    running: Vec<String>,
    /// The analysis answer while nothing has been installed yet.
    before: String,
    /// The analysis answer after the console opened (J9: the fresh analysis decides).
    after: String,
    /// The canned preview answer, reused for every preview script run: the page's preview
    /// and the fresh preview the run makes again before opening the console (J8).
    preview_text: String,
    /// What the next preview script run does.
    preview_mode: Mutex<PreviewMode>,
    /// The visible console: recorded arguments, the exit code to answer, an optional gate
    /// (`.0` signalled when it opens, `.1` set by the test to let it end) and a panic flag.
    console: Mutex<Vec<Vec<String>>>,
    console_exit: Option<Option<i32>>,
    console_gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    console_panics: bool,
    /// The backup's export blocks on this gate, so a backup run is Running for close tests.
    export_gate: Option<Arc<(AtomicBool, AtomicBool)>>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            registry: Vec::new(),
            running: Vec::new(),
            before: String::new(),
            after: String::new(),
            preview_text: String::new(),
            preview_mode: Mutex::new(PreviewMode::Normal),
            console: Mutex::new(Vec::new()),
            console_exit: Some(Some(0)),
            console_gate: None,
            console_panics: false,
            export_gate: None,
        }
    }
}

#[derive(Default)]
struct Fake(Mutex<Inner>);

impl Fake {
    fn with_distro(&self, guid: &str, name: &str) -> &Self {
        self.0.lock().unwrap().registry.push((guid.to_string(), name.to_string()));
        self
    }

    fn running(&self, names: &[&str]) -> &Self {
        self.0.lock().unwrap().running = names.iter().map(|name| name.to_string()).collect();
        self
    }

    /// The analysis answer before anything is installed: it stays the answer after the
    /// console too, unless `installed` says otherwise.
    fn missing(&self) -> &Self {
        let text = answer(&["user\t-\t1000", "shell\t-\tok", &format!("none\t{TOOL}\t-")]);
        let mut inner = self.0.lock().unwrap();
        inner.before = text.clone();
        inner.after = text;
        drop(inner);
        self
    }

    /// The analysis answer after the console opened: the tool was installed.
    fn installed(&self) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.after = answer(&[
            "user\t-\t1000",
            "shell\t-\tok",
            &format!("where\t{TOOL}\t-"),
            &format!("ver\t{TOOL}\t1.2.3"),
            &format!("apt\t{TOOL}\ty"),
        ]);
        drop(inner);
        self
    }

    /// The preview script's answer: the official archive offers the package, for every run
    /// until something else is armed.
    fn offers(&self) -> &Self {
        let text = answer_lines(vec![
            "aptget\t1".to_string(),
            "aptcache\t1".to_string(),
            "root\t0".to_string(),
            "sudo\t1".to_string(),
            "offlist\t1".to_string(),
            format!("offer\t{TOOL}\t{TOOL}\t1.0-1"),
            "sim\t1\t0\t0\t0".to_string(),
        ]);
        let mut inner = self.0.lock().unwrap();
        inner.preview_text = text;
        *inner.preview_mode.lock().unwrap() = PreviewMode::Normal;
        drop(inner);
        self
    }

    /// The next preview script run only answers once cancelled (X2); later runs answer
    /// normally again.
    fn preview_until_cancel(&self, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        let mut inner = self.0.lock().unwrap();
        if inner.preview_text.is_empty() {
            inner.preview_text = answer_lines(vec![
                "aptget\t1".to_string(),
                "aptcache\t1".to_string(),
                "root\t0".to_string(),
                "sudo\t1".to_string(),
                "offlist\t1".to_string(),
                format!("offer\t{TOOL}\t{TOOL}\t1.0-1"),
                "sim\t1\t0\t0\t0".to_string(),
            ]);
        }
        *inner.preview_mode.lock().unwrap() = PreviewMode::UntilCancel(gate);
        drop(inner);
        self
    }

    /// Sets the raw preview script answer, for an unusable answer from apt/wsl (engine: every
    /// asked tool unknown, root/sudo/counts null).
    fn preview_raw(&self, text: &str) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.preview_text = text.to_string();
        *inner.preview_mode.lock().unwrap() = PreviewMode::Normal;
        drop(inner);
        self
    }

    /// The NEXT preview script run panics (W6); later runs answer normally again.
    fn preview_panics(&self) -> &Self {
        *self.0.lock().unwrap().preview_mode.lock().unwrap() = PreviewMode::Panic;
        self
    }

    /// The backup's export holds until the test releases the gate.
    fn export_gate(&self, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        self.0.lock().unwrap().export_gate = Some(gate);
        self
    }

    /// The visible console holds until the test releases the gate (X8, X9).
    fn console_gate(&self, gate: Arc<(AtomicBool, AtomicBool)>) -> &Self {
        self.0.lock().unwrap().console_gate = Some(gate);
        self
    }

    /// The fresh analysis after the console still finds the tool missing (J9: the code
    /// never decides by itself).
    fn still_missing(&self) -> &Self {
        self.0.lock().unwrap().after =
            answer(&["user\t-\t1000", "shell\t-\tok", &format!("none\t{TOOL}\t-")]);
        self
    }

    fn console_exit(&self, code: Option<Option<i32>>) -> &Self {
        self.0.lock().unwrap().console_exit = code;
        self
    }

    fn console_panics(&self) -> &Self {
        self.0.lock().unwrap().console_panics = true;
        self
    }

    fn console_runs(&self) -> Vec<Vec<String>> {
        self.0.lock().unwrap().console.lock().unwrap().clone()
    }
}

impl Host for Fake {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        Ok(self
            .0
            .lock()
            .unwrap()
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
        let inner = self.0.lock().unwrap();
        if args.iter().any(|arg| arg == ANALYSIS_SCRIPT) {
            // The fresh analysis after the console sees the tool installed (J9).
            let text = if inner.console.lock().unwrap().is_empty() { inner.before.clone() } else { inner.after.clone() };
            return Ok(plain(Some(0), &text));
        }
        if args.iter().any(|arg| arg == PREVIEW_SCRIPT) {
            let text = inner.preview_text.clone();
            // UntilCancel and Panic are one-shot: answering resets the mode to Normal.
            let mode = {
                let mut slot = inner.preview_mode.lock().unwrap();
                std::mem::replace(&mut *slot, PreviewMode::Normal)
            };
            drop(inner);
            return match mode {
                PreviewMode::Normal => Ok(plain(Some(0), &text)),
                PreviewMode::UntilCancel(gate) => {
                    gate.0.store(true, Ordering::SeqCst);
                    while !cancel.is_cancelled() {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Ok(plain(Some(0), &text))
                }
                PreviewMode::Panic => panic!("preview command inside a distro"),
            };
        }
        Err("refused".into())
    }
    fn run_stdin(&self, _: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        Err("refused".into())
    }
    /// The visible console (J4): recorded, gated, never real.
    fn run_console(&self, args: &[String]) -> Result<CommandOutput, String> {
        let inner = self.0.lock().unwrap();
        if inner.console_panics {
            drop(inner);
            panic!("the console could not be opened");
        }
        inner.console.lock().unwrap().push(args.to_vec());
        let (exit, gate) = (inner.console_exit, inner.console_gate.clone());
        drop(inner);
        if let Some(gate) = gate {
            gate.0.store(true, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while !gate.1.load(Ordering::SeqCst) {
                assert!(start.elapsed() < Duration::from_secs(10), "the console gate was never released");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(CommandOutput { exit_code: exit.flatten(), stdout: Vec::new(), stderr: Vec::new(), timed_out: false, truncated: false })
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
    fn export(&self, _: &str, _: &Path, _: &Cancel) -> Result<CommandOutput, String> {
        let gate = self.0.lock().unwrap().export_gate.clone();
        if let Some(gate) = gate {
            gate.0.store(true, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while !gate.1.load(Ordering::SeqCst) {
                assert!(start.elapsed() < Duration::from_secs(10), "the export gate was never released");
                std::thread::sleep(Duration::from_millis(2));
            }
            return Err("stopped by the test".into());
        }
        Err("no export prepared".into())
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

fn plain(exit_code: Option<i32>, stdout: &str) -> CommandOutput {
    CommandOutput { exit_code, stdout: stdout.as_bytes().to_vec(), stderr: Vec::new(), timed_out: false, truncated: false }
}

/// UTF-16 with a BOM, the way the real `wsl.exe` writes its lists.
impl Fake {
    fn list(names: &[String]) -> CommandOutput {
        let text = names.join("\r\n");
        let mut bytes = vec![0xFFu8, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        CommandOutput { exit_code: Some(0), stdout: bytes, stderr: Vec::new(), timed_out: false, truncated: false }
    }
}

/// A whole script answer from owned lines.
fn answer_lines(lines: Vec<String>) -> String {
    let count = lines.len();
    let mut lines = lines;
    lines.push(format!("WWM-END\t{count}"));
    lines.join("\n")
}

/// A whole script answer: one line per fact plus the final `WWM-END` count.
fn answer(lines: &[&str]) -> String {
    let mut lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    let count = lines.len();
    lines.push(format!("WWM-END\t{count}"));
    lines.join("\n")
}

// --- The fixture: the three changing parts over one fake host and one busy place (X8) ----

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the notification glue recorded: one entry per run end, with the language.
type Notes = Arc<Mutex<Vec<(RunEnd, String)>>>;

struct Fixture {
    _temp: Temp,
    install: Arc<InstallApp>,
    analysis: Arc<AnalysisApp>,
    backup: Arc<BackupApp>,
    fake: Arc<Fake>,
    notes: Notes,
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("wwm-install-ui-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let temp = Temp(base);
    let fake = Arc::new(Fake::default());
    fake.with_distro(GUID, NAME).missing().installed().offers();
    fake.running(&[NAME]);
    let busy = Busy::shared();
    let notes: Notes = Arc::new(Mutex::new(Vec::new()));
    let recorded = notes.clone();
    let glue = InstallGlue {
        now: Arc::new(std::time::Instant::now),
        notify: Arc::new(move |end, lang| recorded.lock().unwrap().push((end, lang.to_string()))),
    };
    let install = Arc::new(InstallApp::new(fake.clone(), busy.clone(), glue));
    let analysis = Arc::new(AnalysisApp::new(fake.clone(), busy.clone()));
    let backup = Arc::new(BackupApp::with_busy(
        fake.clone(),
        backup_glue(&temp.0),
        PathBuf::from(r"C:\WinWslManager\wwm.exe"),
        busy,
    ));
    Fixture { _temp: temp, install, analysis, backup, fake, notes }
}

fn backup_glue(base: &Path) -> Glue {
    let base = base.to_path_buf();
    Glue {
        drives: Box::new(|| vec![Drive { letter: "C:".into(), free: 100 }]),
        stamp: Box::new(|| "2026-02-14-153004".into()),
        now: Arc::new(std::time::Instant::now),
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

fn get(app: &InstallApp) -> (u16, String) {
    let answer = app.reply(Request { method: "GET", path: "/api/install/state", origin: None, token: None, body: &[] });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn post(app: &InstallApp, path: &str, body: &str, token: Option<&str>, origin: Option<&str>) -> (u16, String) {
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

fn token(app: &InstallApp) -> String {
    field(&get(app).1, "token").expect("the install state carries the token")
}

/// Waits with a deadline for the notification callback, which runs after the phase change
/// the poll already saw; returns once the expected entries are all there.
fn wait_notes(notes: &Notes, expected: &[(RunEnd, &str)], what: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let want: Vec<(RunEnd, String)> = expected.iter().map(|(end, lang)| (*end, lang.to_string())).collect();
    loop {
        let got = notes.lock().unwrap().clone();
        if got.len() >= want.len() {
            assert_eq!(got, want, "{what}");
            return;
        }
        if std::time::Instant::now() > deadline {
            panic!("{what}: the notification never arrived: {got:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits until the install phase is one of `until` (or the wait times out).
fn poll(app: &InstallApp, from: &str, until: &[&str], seconds: u64) -> String {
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

/// Asks for the preview exactly as the page does: GUID, known ids and the consent of a
/// stopped environment, and nothing else (X12).
fn ask_preview(app: &InstallApp) -> String {
    post(
        app,
        "/api/install/preview",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"allowStart\":false}}"),
        Some(&token(app)),
        Some("http://wwm.localhost"),
    )
    .1
}

/// Starts the run of the shown preview, exactly as the page does: the preview id it was
/// shown, the consent tick, the language, and never a package name or version (X1, X6, X12).
fn start_run(app: &InstallApp, preview_id: &str) -> String {
    post(
        app,
        "/api/install/start",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"previewId\":\"{preview_id}\",\"consent\":true,\"lang\":\"en\",\"allowStart\":false}}"),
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

/// The whole conversation up to a shown preview: its id is what the page would send back.
fn ready(app: &InstallApp) -> String {
    assert_eq!(ask_preview(app), "{\"ok\":true}");
    let json = poll(app, "planning", &["ready", "error"], 5);
    assert_eq!(field(&json, "phase").as_deref(), Some("ready"), "{json}");
    field(&json[json.find("\"preview\":").unwrap()..], "previewId").expect("the preview carries its id")
}

// --- X12: the guard, and refusals before anything runs at all ------------------

#[test]
fn wrong_token_origin_method_and_size_are_refused_and_start_nothing() {
    let f = fixture("x12-guarded");
    let good = format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"allowStart\":false}}");
    // Wrong token.
    let (status, body) = post(&f.install, "/api/install/preview", &good, Some("wrong"), None);
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("\"code\":\"refused\""), "{body}");
    // A foreign origin.
    let (status, body) = post(&f.install, "/api/install/preview", &good, Some(&token(&f.install)), Some("http://evil.example"));
    assert_eq!(status, 403, "{body}");
    // GET on a changing route.
    let answer = f.install.reply(Request { method: "GET", path: "/api/install/start", origin: None, token: None, body: &[] });
    assert_eq!(answer.status, 405);
    // A body far bigger than any request the page can make (X12).
    let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(64_000));
    let (status, body) = post(&f.install, "/api/install/start", &big, Some(&token(&f.install)), None);
    assert_eq!(status, 403, "{body}");
    // Nothing started: still idle, and nothing was asked inside the distro.
    assert_eq!(field(&get(&f.install).1, "phase").as_deref(), Some("idle"));
    assert!(f.fake.console_runs().is_empty(), "a refused request opened the console");
}

#[test]
fn preview_refusals_before_anything_runs() {
    let f = fixture("x12-refusals");
    let t = token(&f.install);
    for (body, code) in [
        ("{\"guid\":\"\",\"ids\":[\"jq\"],\"allowStart\":false}", "unknown-distro"),
        ("{\"guid\":\"  \",\"ids\":[\"jq\"],\"allowStart\":false}", "unknown-distro"),
        (&format!("{{\"guid\":\"{GUID}\",\"ids\":[],\"allowStart\":false}}"), "nothing-chosen"),
        (&format!("{{\"guid\":\"{GUID}\",\"ids\":[\"bash\",\"nope\"],\"allowStart\":false}}"), "unknown-id"),
    ] {
        let (_, body) = post(&f.install, "/api/install/preview", body, Some(&t), None);
        assert!(body.contains(&format!("\"code\":\"{code}\"")), "{code}: {body}");
    }
    // Nothing ran: the phase is idle and no script reached the distro (X1: the install step
    // starts from the page's ids only).
    assert_eq!(field(&get(&f.install).1, "phase").as_deref(), Some("idle"));
    assert!(f.fake.console_runs().is_empty());
    // And the busy place was not taken: a real preview starts at once.
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
}

// --- X2, X3, X6, X10: the preview, the consent and the run ---------------------

#[test]
fn the_preview_is_shown_with_its_facts_and_the_run_reports_the_fresh_analysis() {
    let f = fixture("x3-preview");
    let preview_id = ready(&f.install);
    let (_, json) = get(&f.install);
    // The preview is relayed whole for the page's plain words (X3): version, counts, tools,
    // and its id, which is the only thing the page may send back (X1, X12).
    let preview = &json[json.find("\"preview\":").unwrap()..];
    assert!(preview.contains("\"previewId\":\""), "{preview}");
    assert!(preview.contains("\"version\":\"1.0-1\""), "{preview}");
    assert!(preview.contains("\"state\":\"offered\""), "{preview}");
    assert!(preview.contains("\"extraPackages\":1"), "{preview}");
    assert!(preview.contains("\"removePackages\":0"), "{preview}");
    assert!(preview.contains("\"updatedPackages\":0"), "{preview}");
    assert!(preview.contains("\"downgradedPackages\":0"), "{preview}");
    assert!(preview.contains("\"id\":\"jq\""), "{preview}");

    // The consent of THIS preview id starts the run; the console opens with the script and
    // the exact previewed version, and the page's language travels (X6, X7, J6).
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    let (_, json) = get(&f.install);
    assert_eq!(field(&json, "phase").as_deref(), Some("running"), "{json}");
    let runs = f.fake.console_runs();
    assert_eq!(runs.len(), 1, "exactly one console: {runs:?}");
    let args = &runs[0];
    assert!(args.iter().any(|arg| arg == "jq=1.0-1"), "the exact previewed version: {args:?}");
    assert!(args.iter().any(|arg| arg == "en"), "the page's language: {args:?}");
    assert!(args.iter().any(|arg| arg.contains("Win WSL Manager")), "the fixed script: {args:?}");
    // No package name or version was read from the page: the request carried only ids.
    let request = args.iter().position(|arg| arg == "jq=1.0-1").unwrap();
    assert!(args[..request].iter().all(|arg| !arg.contains("1.0-1")), "{args:?}");

    // While the terminal is open there is no cancel, and closing is refused (X9).
    assert!(!f.install.request_close(), "closing was allowed while the terminal is open");
    assert_eq!(post(&f.install, "/api/install/cancel", "{}", Some(&token(&f.install)), None).1, "{\"ok\":true}");
    let (_, json) = get(&f.install);
    assert_eq!(field(&json, "phase").as_deref(), Some("running"), "a cancel ended the install: {json}");
    assert!(json.contains("\"closeRequested\":true"), "{json}");

    // The window ends: the fresh analysis decides, and the notification is told once (X10, X11).
    console_gate.1.store(true, Ordering::SeqCst);
    let json = poll(&f.install, "running", &["finished"], 10);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"reason\":\"done\""), "{result}");
    assert!(result.contains("\"outcome\":\"installed\""), "{result}");
    assert!(result.contains("\"exitCode\":0"), "{result}");
    wait_notes(&f.notes, &[(RunEnd::Done, "en")], "done notification");
}

#[test]
fn a_start_with_another_preview_id_is_refused_and_starts_nothing() {
    let f = fixture("x6-stale");
    let _ = ready(&f.install);
    // The consent is bound to the preview id (X6): another id refuses before anything runs.
    let answer = start_run(&f.install, "0000000000000000000000000000000000000000000000000000000000000000");
    assert!(answer.contains("\"code\":\"preview-stale\""), "{answer}");
    assert!(f.fake.console_runs().is_empty(), "a refused start opened the console");
    assert_eq!(field(&get(&f.install).1, "phase").as_deref(), Some("ready"), "the shown preview was destroyed");
    // The busy place is free: the shown preview can still be started with its own id.
    let preview_id = field(&get(&f.install).1[get(&f.install).1.find("\"preview\":").unwrap()..], "previewId").unwrap();
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    poll(&f.install, "running", &["finished"], 10);
}

#[test]
fn start_refusals_never_open_the_console() {
    let f = fixture("x6-consent");
    let t = token(&f.install);
    // With nothing prepared (idle), a start refuses instead of inventing a preview.
    let (_, body) = post(
        &f.install,
        "/api/install/start",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"previewId\":\"any\",\"consent\":true,\"lang\":\"en\",\"allowStart\":false}}"),
        Some(&t),
        None,
    );
    assert!(body.contains("\"code\":\"no-preview\""), "{body}");
    let preview_id = ready(&f.install);
    // Without the tick nothing starts (X6).
    let (_, body) = post(
        &f.install,
        "/api/install/start",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"previewId\":\"{preview_id}\",\"consent\":false,\"lang\":\"en\",\"allowStart\":false}}"),
        Some(&t),
        None,
    );
    assert!(body.contains("\"code\":\"consent-missing\""), "{body}");
    // A language the window does not speak is refused before anything runs.
    let (_, body) = post(
        &f.install,
        "/api/install/start",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"previewId\":\"{preview_id}\",\"consent\":true,\"lang\":\"fr\",\"allowStart\":false}}"),
        Some(&t),
        None,
    );
    assert!(body.contains("\"code\":\"bad-language\""), "{body}");
    // An unknown environment, an unknown id and an empty choice refuse before anything runs.
    for (guid, ids, code) in [
        ("", format!("[\"{TOOL}\"]"), "unknown-distro"),
        (GUID, "[]".to_string(), "nothing-chosen"),
        (GUID, "[\"nope\"]".to_string(), "unknown-id"),
    ] {
        let (_, body) = post(
            &f.install,
            "/api/install/start",
            &format!("{{\"guid\":\"{guid}\",\"ids\":{ids},\"previewId\":\"{preview_id}\",\"consent\":true,\"lang\":\"en\",\"allowStart\":false}}"),
            Some(&t),
            None,
        );
        assert!(body.contains(&format!("\"code\":\"{code}\"")), "{code}: {body}");
    }
    assert!(f.fake.console_runs().is_empty(), "a refused start opened the console");
    // The preview survived every refusal: it can still be started.
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    poll(&f.install, "running", &["finished"], 10);
}

// --- X8, X9: one job at a time, cancel only outside the run ---------------------

#[test]
fn one_job_at_a_time_across_the_three_parts() {
    let f = fixture("x8-busy");
    let preview_id = ready(&f.install);
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    let t = token(&f.install);
    // A second install job is refused while one runs (X8).
    let (_, body) = post(&f.install, "/api/install/preview", &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"allowStart\":false}}"), Some(&t), None);
    assert!(body.contains("\"code\":\"busy\""), "{body}");
    let (_, body) = post(
        &f.install,
        "/api/install/start",
        &format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"previewId\":\"{preview_id}\",\"consent\":true,\"lang\":\"en\",\"allowStart\":false}}"),
        Some(&t),
        None,
    );
    assert!(body.contains("\"code\":\"busy\""), "{body}");
    // The backup and the analysis stay blocked meanwhile, in both directions (X8, W6).
    let btoken = field(&{
        let a = f.backup.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
        String::from_utf8(a.body).unwrap()
    }, "token").unwrap();
    let answer = f.backup.reply(Request { method: "POST", path: "/api/backup/preview", origin: Some("http://wwm.localhost"), token: Some(&btoken), body: b"{\"drive\":\"C\"}" });
    let body = String::from_utf8(answer.body).unwrap();
    assert_eq!(body, "{\"ok\":false,\"code\":\"busy\"}", "the backup was not refused while the install ran: {body}");
    let analysis_json = format!("{{\"guid\":\"{GUID}\",\"ids\":[\"{TOOL}\"],\"allowStart\":false}}");
    let answer = f.analysis.reply(Request {
        method: "POST",
        path: "/api/analysis/start",
        origin: Some("http://wwm.localhost"),
        token: Some(&field(&{
            let a = f.analysis.reply(Request { method: "GET", path: "/api/analysis/state", origin: None, token: None, body: &[] });
            String::from_utf8(a.body).unwrap()
        }, "token").unwrap()),
        body: analysis_json.as_bytes(),
    });
    let body = String::from_utf8(answer.body).unwrap();
    assert_eq!(body, "{\"ok\":false,\"code\":\"busy\"}", "the analysis was not refused while the install ran: {body}");
    // The install ends, and the other parts are free again.
    console_gate.1.store(true, Ordering::SeqCst);
    poll(&f.install, "running", &["finished"], 10);
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
}

#[test]
fn cancelling_the_preview_discards_it_but_never_the_running_install() {
    let f = fixture("x9-cancel");
    // Cancelling while the preview is being computed: the answer is discarded, whatever it
    // found, and the page returns to idle without a preview or an error (X2).
    let preview_gate = gate();
    f.fake.preview_until_cancel(preview_gate.clone());
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    wait_started(&preview_gate, "the preview");
    assert_eq!(post(&f.install, "/api/install/cancel", "{}", Some(&token(&f.install)), None).1, "{\"ok\":true}");
    let json = poll(&f.install, "planning", &["idle"], 5);
    assert!(json.contains("\"preview\":null"), "a cancelled preview stayed: {json}");
    assert!(json.contains("\"error\":null"), "{json}");
    // The busy place is free: a new preview starts at once.
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    let preview_id = poll(&f.install, "planning", &["ready"], 5);
    let preview_id = field(&preview_id[preview_id.find("\"preview\":").unwrap()..], "previewId").unwrap();
    // Cancelling a shown preview discards it and its consent (X6).
    assert_eq!(post(&f.install, "/api/install/cancel", "{}", Some(&token(&f.install)), None).1, "{\"ok\":true}");
    assert_eq!(field(&get(&f.install).1, "phase").as_deref(), Some("idle"));
    // And the shown preview cannot be started any more: nothing is known about it.
    let body = start_run(&f.install, &preview_id);
    assert!(body.contains("\"code\":\"no-preview\""), "{body}");
    // While the terminal is open, cancel changes nothing: the app never ends an
    // installation (X9, J10); the user goes on in that window.
    let preview_id = ready(&f.install);
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    assert_eq!(post(&f.install, "/api/install/cancel", "{}", Some(&token(&f.install)), None).1, "{\"ok\":true}");
    console_gate.1.store(true, Ordering::SeqCst);
    let json = poll(&f.install, "running", &["finished"], 10);
    assert!(json.contains("\"reason\":\"done\""), "{json}");
}

// --- W6/X: a panic ends as an error, never as a stuck screen --------------------

#[test]
fn a_panic_ends_as_an_error_and_frees_the_busy() {
    let f = fixture("x-panic");
    // A panic while the preview is computed.
    f.fake.preview_panics();
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    let json = poll(&f.install, "planning", &["error"], 5);
    assert!(json.contains("\"error\":{\"code\":\"internal-error\"}"), "{json}");
    // The busy place is free again (the fake answers the preview again).
    f.fake.offers();
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
    // A panic while the run is on: the notification says it did not finish (X11).
    f.fake.offers();
    f.fake.console_panics();
    let preview_id = field(&get(&f.install).1[get(&f.install).1.find("\"preview\":").unwrap()..], "previewId").unwrap();
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    let json = poll(&f.install, "running", &["error"], 10);
    assert!(json.contains("\"error\":{\"code\":\"internal-error\"}"), "{json}");
    wait_notes(&f.notes, &[(RunEnd::Failed, "en")], "panic notification");
    // And the busy place is free again.
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
}

// --- X9: closing the window ----------------------------------------------------

#[test]
fn the_window_cannot_close_while_the_terminal_is_open() {
    let f = fixture("x9-close");
    let preview_id = ready(&f.install);
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    // Refused, and the state says so, so the page can explain it (X9).
    assert!(!f.install.request_close());
    assert!(get(&f.install).1.contains("\"closeRequested\":true"));
    console_gate.1.store(true, Ordering::SeqCst);
    poll(&f.install, "running", &["finished"], 10);
    assert!(f.install.request_close(), "a finished install must not refuse closing");
    assert!(get(&f.install).1.contains("\"closeRequested\":false"));
    // An idle install and a shown preview also accept closing, each on its own window.
    let idle = fixture("x9-close-idle");
    assert!(idle.install.request_close(), "an idle install must not refuse closing");
    let shown = fixture("x9-close-preview");
    let _ = ready(&shown.install);
    assert!(shown.install.request_close(), "a shown preview must not refuse closing");
}

// --- X10, X11: a bad end never reads as success --------------------------------

#[test]
fn a_bad_end_never_reads_as_success() {
    // The window exited with 12 (answered no or apt failed) although the tool is there:
    // the reason is said, the tool is "found", and the notification is not "done" (X10).
    let f = fixture("x10-exit12");
    f.fake.console_exit(Some(Some(12)));
    let preview_id = ready(&f.install);
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    let json = poll(&f.install, "running", &["finished"], 10);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"reason\":\"not-finished\""), "{result}");
    assert!(result.contains("\"outcome\":\"installed\""), "{result}");
    wait_notes(&f.notes, &[(RunEnd::Failed, "en")], "exit 12 notification");
    // Exit 14 is the script's own interrupted code, with its own reason (L123).
    let f = fixture("x10-exit14");
    f.fake.console_exit(Some(Some(14)));
    let preview_id = ready(&f.install);
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    let json = poll(&f.install, "running", &["finished"], 10);
    assert!(json[json.find("\"result\":").unwrap()..].contains("\"reason\":\"interrupted\""), "{json}");
    wait_notes(&f.notes, &[(RunEnd::Failed, "en")], "exit 14 notification");
    // Exit 0 but the tool is still missing: the fresh analysis decides, never the code (J9).
    let f = fixture("x10-still-missing");
    f.fake.still_missing();
    f.fake.console_exit(Some(Some(0)));
    let preview_id = ready(&f.install);
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    let json = poll(&f.install, "running", &["finished"], 10);
    let result = &json[json.find("\"result\":").unwrap()..];
    assert!(result.contains("\"reason\":\"done\""), "{result}");
    assert!(result.contains("\"outcome\":\"still-missing\""), "{result}");
    wait_notes(&f.notes, &[(RunEnd::Failed, "en")], "still-missing notification");
}

// --- X2, V9a: the elapsed time, measured with the injected clock ----------------

#[test]
fn the_elapsed_time_is_measured_during_the_preview_the_run_and_kept() {
    let f = fixture("x2-elapsed");
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    // While the preview is computed the page can show how long it takes (X2).
    let planning = field(&get(&f.install).1, "elapsed").expect("planning carries the elapsed time");
    assert!(planning.parse::<u64>().is_ok(), "{planning}");
    let json = poll(&f.install, "planning", &["ready"], 5);
    let preview_id = field(&json[json.find("\"preview\":").unwrap()..], "previewId").unwrap();
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    std::thread::sleep(Duration::from_millis(1100));
    let running = field(&get(&f.install).1, "elapsed").expect("running carries the elapsed time");
    assert!(running.parse::<u64>().unwrap() >= 1, "the run elapsed time does not grow: {running}");
    console_gate.1.store(true, Ordering::SeqCst);
    let finished = poll(&f.install, "running", &["finished"], 10);
    let kept = field(&finished, "elapsed").expect("the result keeps the elapsed time");
    assert!(kept.parse::<u64>().unwrap() >= running.parse::<u64>().unwrap(), "{kept} < {running}");
}

// --- X12, E2: no paths, no raw words ------------------------------------------

#[test]
fn the_answers_carry_no_paths_and_the_result_names_no_package_source() {
    let f = fixture("x12-clean");
    let preview_id = ready(&f.install);
    let (_, json) = get(&f.install);
    for bad in ["\\\\", "/mnt/", "C:", "wsl.exe", "/usr/"] {
        assert!(!json.contains(bad), "the preview answer carries {bad}: {json}");
    }
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    console_gate.1.store(true, Ordering::SeqCst);
    let json = poll(&f.install, "running", &["finished"], 10);
    for bad in ["\\\\", "/mnt/", "C:", "wsl.exe", "/usr/", "apt-cache"] {
        assert!(!json.contains(bad), "the result answer carries {bad}: {json}");
    }
}

// --- X3/X4/X12: the preview JSON and its notes are the engine's own -----------------------

#[test]
fn an_unusable_preview_answer_relays_null_root_sudo_and_counts() {
    let f = fixture("x-preview-unknown");
    // No WWM-END: the engine reads the whole answer as `no-answer` (E7), keeps every tool
    // unknown and reports root, sudo and the counts as null (never guessed, M6).
    f.fake.preview_raw("not a preview answer");
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    let json = poll(&f.install, "planning", &["ready"], 5);
    let preview = &json[json.find("\"preview\":").unwrap()..];
    assert!(preview.contains("\"root\":null"), "{preview}");
    assert!(preview.contains("\"sudo\":null"), "{preview}");
    assert!(preview.contains("\"aptGet\":null"), "{preview}");
    assert!(preview.contains("\"extraPackages\":null"), "{preview}");
    assert!(preview.contains("\"updatedPackages\":null"), "{preview}");
    assert!(preview.contains("\"downgradedPackages\":null"), "{preview}");
    assert!(preview.contains("\"removePackages\":null"), "{preview}");
    assert!(preview.contains("\"state\":\"unknown\""), "{preview}");
    assert!(preview.contains("\"reason\":\"no-answer\""), "{preview}");
    assert!(preview.contains("\"notes\":[]"), "{preview}");
    // The engine's own field name for the consent id is previewId (never `id`).
    assert!(preview.contains("\"previewId\":\"install-preview-"), "{preview}");
    assert!(!preview.contains("\"id\":\"install-preview-"), "{preview}");
}

#[test]
fn the_preview_relays_the_engine_notes_for_removal_and_downgrade_in_order() {
    let f = fixture("x-preview-notes");
    let lines = [
        "aptget\t1",
        "aptcache\t1",
        "root\t0",
        "sudo\t1",
        "offlist\t1",
        &format!("offer\t{TOOL}\t{TOOL}\t1.0-1"),
        // One removed and one downgraded: the engine adds would-remove then would-downgrade.
        "sim\t1\t0\t1\t1",
    ];
    let lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    f.fake.preview_raw(&answer_lines(lines));
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    let json = poll(&f.install, "planning", &["ready"], 5);
    let preview = &json[json.find("\"preview\":").unwrap()..];
    assert!(preview.contains("\"notes\":[\"would-remove\",\"would-downgrade\"]"), "{preview}");
    assert!(preview.contains("\"downgradedPackages\":1,\"removePackages\":1"), "{preview}");
}

// --- R4-002 closing flag, R4-001 spawn failure rollback, R2-* INSTALL_CODES -----

#[test]
fn an_accepted_close_refuses_a_waiting_start_and_opens_nothing() {
    let f = fixture("close-accepted");
    let preview_id = ready(&f.install);
    assert!(f.install.request_close(), "an idle install accepts closing");
    // The window has accepted closing: a start that arrives now is refused and opens nothing.
    let answer = start_run(&f.install, &preview_id);
    assert_eq!(answer, "{\"ok\":false,\"code\":\"closing\"}", "{answer}");
    assert!(f.fake.console_runs().is_empty(), "a start after accepted close opened the console");
    let answer = ask_preview(&f.install);
    assert_eq!(answer, "{\"ok\":false,\"code\":\"closing\"}", "{answer}");
    assert_eq!(field(&get(&f.install).1, "phase").as_deref(), Some("ready"), "the closing refusal changed the phase");
}

#[test]
fn a_refused_close_while_running_does_not_mark_the_install_as_closing() {
    let f = fixture("close-refused-running");
    let preview_id = ready(&f.install);
    let console_gate = gate();
    f.fake.console_gate(console_gate.clone());
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    wait_started(&console_gate, "the install console");
    // Refused while running: only the page warning, never the accepted-closing flag.
    assert!(!may_close(&f.backup, &f.install, &CreateApp::new(f.fake.clone(), Busy::shared(), CreateGlue { notify: Arc::new(|_, _| ()) }, Vec::new(), None)));
    assert!(get(&f.install).1.contains("\"closeRequested\":true"));
    console_gate.1.store(true, Ordering::SeqCst);
    poll(&f.install, "running", &["finished"], 10);
    // Closing was never accepted, so a new preview still starts at once.
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
    let install_token = field(&get(&f.install).1, "token").unwrap();
    assert_eq!(post(&f.install, "/api/install/cancel", "{}", Some(&install_token), None).1, "{\"ok\":true}");
    // The backup agreed to the refused close, and it still works.
    let backup = |method: &str, path: &str, token: Option<&str>, body: &str| {
        let answer = f.backup.reply(Request { method, path, origin: None, token, body: body.as_bytes() });
        String::from_utf8(answer.body).unwrap()
    };
    let token = field(&backup("GET", "/api/backup/state", None, ""), "token").unwrap();
    assert_eq!(backup("POST", "/api/backup/preview", Some(&token), "{\"drive\":\"C\"}"), "{\"ok\":true}");
}

#[test]
fn a_spawn_failure_restores_the_phase_and_the_busy_place() {
    // Preview spawn failure from idle: answer internal-error, phase idle, busy free, close ok.
    let f = fixture("spawn-fail-preview");
    f.install.set_spawn_failure(true);
    assert_eq!(ask_preview(&f.install), "{\"ok\":false,\"code\":\"internal-error\"}");
    let (_, json) = get(&f.install);
    assert_eq!(field(&json, "phase").as_deref(), Some("idle"), "{json}");
    assert!(json.contains("\"preview\":null"), "{json}");
    f.install.set_spawn_failure(false);
    let preview_id = ready(&f.install);
    // Preview spawn failure from ready: the shown preview stays, phase ready, busy free.
    f.install.set_spawn_failure(true);
    assert_eq!(ask_preview(&f.install), "{\"ok\":false,\"code\":\"internal-error\"}");
    let (_, json) = get(&f.install);
    assert_eq!(field(&json, "phase").as_deref(), Some("ready"), "{json}");
    assert!(json.contains(&format!("\"previewId\":\"{preview_id}\"")), "{json}");
    // Start spawn failure: no console opens, phase returns to ready, busy free, window closes.
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":false,\"code\":\"internal-error\"}");
    let (_, json) = get(&f.install);
    assert_eq!(field(&json, "phase").as_deref(), Some("ready"), "{json}");
    assert!(json.contains(&format!("\"previewId\":\"{preview_id}\"")), "{json}");
    assert!(f.fake.console_runs().is_empty(), "a failed spawn opened the console");
    f.install.set_spawn_failure(false);
    // The busy place is free: the same preview starts and finishes normally.
    assert_eq!(start_run(&f.install, &preview_id), "{\"ok\":true}");
    poll(&f.install, "running", &["finished"], 10);
    // Right after a failed spawn (before any retry) the window can still close.
    let closed_preview = fixture("spawn-fail-close-preview");
    closed_preview.install.set_spawn_failure(true);
    assert_eq!(ask_preview(&closed_preview.install), "{\"ok\":false,\"code\":\"internal-error\"}");
    assert!(closed_preview.install.request_close(), "a failed preview spawn left the window unable to close");
    let closed_start = fixture("spawn-fail-close-start");
    let pid = ready(&closed_start.install);
    closed_start.install.set_spawn_failure(true);
    assert_eq!(start_run(&closed_start.install, &pid), "{\"ok\":false,\"code\":\"internal-error\"}");
    assert!(closed_start.install.request_close(), "a failed start spawn left the window unable to close");
}

#[test]
fn a_refused_close_by_the_backup_does_not_mark_the_install_as_closing() {
    let f = fixture("close-backup-refuses");
    let export_gate = gate();
    f.fake.export_gate(export_gate.clone());
    let btoken = {
        let answer = f.backup.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
        field(&String::from_utf8(answer.body).unwrap(), "token").unwrap()
    };
    let backup_post = |path: &str, body: &str| {
        let answer = f.backup.reply(Request { method: "POST", path, origin: Some("http://wwm.localhost"), token: Some(&btoken), body: body.as_bytes() });
        String::from_utf8(answer.body).unwrap()
    };
    let backup_phase = || {
        let answer = f.backup.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
        String::from_utf8(answer.body).unwrap()
    };
    assert_eq!(backup_post("/api/backup/preview", "{\"drive\":\"C\"}"), "{\"ok\":true}");
    let plan = {
        let start = std::time::Instant::now();
        loop {
            let json = backup_phase();
            if field(&json, "phase").as_deref() == Some("ready") {
                break json;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "backup preview never ready: {json}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let backup_id = field(&plan[plan.find("\"preview\":").unwrap()..], "backupId").unwrap();
    assert_eq!(backup_post("/api/backup/start", &format!("{{\"backupId\":\"{backup_id}\",\"confirm\":true}}")), "{\"ok\":true}");
    wait_started(&export_gate, "the backup export");
    // The window asks the backup first; its refusal must leave the install unmarked.
    assert!(!may_close(&f.backup, &f.install, &CreateApp::new(f.fake.clone(), Busy::shared(), CreateGlue { notify: Arc::new(|_, _| ()) }, Vec::new(), None)), "closing was accepted while the backup ran");
    assert!(backup_phase().contains("\"closeRequested\":true"));
    export_gate.1.store(true, Ordering::SeqCst);
    let start = std::time::Instant::now();
    loop {
        let json = backup_phase();
        if field(&json, "phase").as_deref() == Some("finished") {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "backup never finished: {json}");
        std::thread::sleep(Duration::from_millis(10));
    }
    // The window stayed open and the install keeps working: not marked as closing.
    assert_eq!(ask_preview(&f.install), "{\"ok\":true}");
    poll(&f.install, "planning", &["ready"], 5);
}

/// Every code the install part can answer with has plain words in both languages.
#[test]
fn every_install_code_has_words_in_both_languages() {
    let script = include_str!("../ui/app.js");
    for code in win_wsl_manager::install_ui::INSTALL_CODES {
        let mut found = false;
        for line in script.lines() {
            let line = line.trim();
            if !(line.starts_with(&format!("'{code}':")) || line.starts_with(&format!("{code}:"))) {
                continue;
            }
            let rest = line.split_once(':').unwrap().1.trim();
            if !rest.starts_with('[') {
                continue;
            }
            if two_languages(rest) {
                found = true;
                break;
            }
        }
        assert!(found, "the install code {code} has no two-language words in the page");
    }
}

/// True when the JS array literal starts with two non-empty quoted strings.
fn two_languages(array: &str) -> bool {
    let mut rest = array.trim_start().trim_start_matches('[').trim_start();
    let mut count = 0;
    while let Some(quote) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') {
        let mut chars = rest[quote.len_utf8()..].chars();
        let mut value = String::new();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            } else if ch == quote {
                closed = true;
                break;
            } else {
                value.push(ch);
            }
        }
        if !closed || value.trim().is_empty() {
            return false;
        }
        count += 1;
        rest = chars.as_str().trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after.trim_start();
        } else {
            break;
        }
    }
    count >= 2
}
