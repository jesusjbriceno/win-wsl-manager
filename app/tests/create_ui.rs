//! The creation preview backend (T5c, S10, S14), tested on any system through the public
//! routes against a fake host: nothing real is probed and no Windows or WSL command runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use win_wsl_manager::analysis_ui::App as AnalysisApp;
use win_wsl_manager::backup_ui::Request;
use win_wsl_manager::create_ui::App;
use win_wsl_manager::Busy;
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::{
    CommandOutput, SystemProbe, POWERSHELL_EXE, WSL_EXE, WSL_PACKAGE_EXE,
};

struct Inner {
    installed: bool,
    distros: Vec<(String, String, bool)>,
    registry: Vec<(String, String)>,
    registry_error: Option<String>,
    probe_error: Option<String>,
    registry_panics: bool,
    gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    probes: Vec<String>,
    mutations: Vec<String>,
    os: String,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            installed: true,
            distros: Vec::new(),
            registry: Vec::new(),
            registry_error: None,
            probe_error: None,
            registry_panics: false,
            gate: None,
            probes: Vec::new(),
            mutations: Vec::new(),
            os: "windows".into(),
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
    fn run_attached(&self, _: &[String]) -> Result<CommandOutput, String> {
        self.note_mutation("attached");
        Err("no".into())
    }
    fn run_read_only(&self, _: &[String], _: Duration) -> Result<CommandOutput, String> {
        Err("no".into())
    }
    fn run_stdin(&self, _: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        self.note_mutation("stdin");
        Err("no".into())
    }
    fn run_console(&self, _: &[String]) -> Result<CommandOutput, String> {
        self.note_mutation("console");
        Err("no".into())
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

struct Fixture {
    app: Arc<App>,
    analysis: Arc<AnalysisApp>,
    fake: Arc<Fake>,
    busy: Arc<Busy>,
}

fn fixture(_name: &str) -> Fixture {
    let fake = Arc::new(Fake::default());
    let busy = Busy::shared();
    let app = Arc::new(App::new(fake.clone(), busy.clone()));
    let analysis = Arc::new(AnalysisApp::new(fake.clone(), busy.clone()));
    Fixture { app, analysis, fake, busy }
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
    // No start, apply or remove route exists.
    for path in ["/api/create/start", "/api/create/apply", "/api/create/remove"] {
        let (status, _) = post(&f.app, path, good, Some(&t), None);
        assert_eq!(status, 404, "{path}");
    }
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
fn first_distro_preview_is_ready_with_a_warning_and_safe_step_facts() {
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
    assert!(preview.contains("\"warnings\":[\"wsl2-unproven\"]"), "{preview}");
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
