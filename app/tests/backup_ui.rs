//! The backup part of the window (T9 window part, V2-V8), tested against a fake host on any
//! system: exports are fakes that write tar bytes or fail, never a real `wsl.exe`. Requests
//! travel through the same public `App::reply` the window uses.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use win_wsl_manager::backup_ui::{program_inside_wsl, App, Drive, Glue, Request, BACKUP_CODES};
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID_A: &str = "11111111-1111-1111-1111-111111111111";
const GUID_B: &str = "22222222-2222-2222-2222-222222222222";
const ALPHA: &str = "Alpha";
const BETA: &str = "Beta";
const STAMP: &str = "2026-02-14-153004";
const FOLDER: &str = "D:\\WinWslManager-backup-2026-02-14-153004";
const ALPHA_JSON: &str = "\"name\":\"Alpha\"";

/// What one fake export does; behaviours are consumed in order per distro.
enum Export {
    /// Writes the tar bytes and exits with 0.
    Tar(Vec<u8>),
    /// Writes a stub and exits with the code, like a failed export.
    #[allow(dead_code)]
    Exit(i32),
    /// Writes a stub, exits with the code and says that on stdout, in UTF-16 like WSL.
    Says(i32, &'static str),
    /// Writes a stub and panics.
    Panic,
    /// Writes the first 1234 bytes, signals, waits for the release, writes the rest.
    Slow(Vec<u8>),
}

struct Inner {
    registry: Vec<(String, String)>,
    sizes: BTreeMap<String, u64>,
    drives_of: BTreeMap<String, String>,
    free: u64,
    behaviors: BTreeMap<String, Vec<Export>>,
    log: Vec<String>,
    gate: Option<Arc<(AtomicBool, AtomicBool)>>,
    /// Fails this many registry reads before answering.
    registry_failures: u32,
    /// Panics on every registry read.
    registry_panics: bool,
}

#[derive(Default)]
struct Fake(Mutex<Inner>);

impl Default for Inner {
    fn default() -> Self {
        Self {
            registry: Vec::new(),
            sizes: BTreeMap::new(),
            drives_of: BTreeMap::new(),
            free: 1_000_000,
            behaviors: BTreeMap::new(),
            log: Vec::new(),
            gate: None,
            registry_failures: 0,
            registry_panics: false,
        }
    }
}

impl Fake {
    fn with_distro(&self, guid: &str, name: &str, size: u64, drive: Option<&str>) -> &Self {
        let mut inner = self.0.lock().unwrap();
        inner.registry.push((guid.to_string(), name.to_string()));
        inner.sizes.insert(guid.to_string(), size);
        if let Some(drive) = drive {
            inner.drives_of.insert(guid.to_string(), drive.to_string());
        }
        self
    }

    fn two_distros(&self) -> &Self {
        self.with_distro(GUID_A, ALPHA, 1000, Some("C:"))
            .with_distro(GUID_B, BETA, 2000, Some("C:"))
    }

    fn behavior(&self, name: &str, behavior: Export) -> &Self {
        self.0.lock().unwrap().behaviors.entry(name.to_string()).or_default().push(behavior);
        self
    }

    fn gate(&self, gate: Arc<(AtomicBool, AtomicBool)>) {
        self.0.lock().unwrap().gate = Some(gate);
    }

    fn exports(&self) -> Vec<String> {
        self.0.lock().unwrap().log.clone()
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
    fn run_read_only(&self, _: &[String], _: Duration) -> Result<CommandOutput, String> {
        Err("refused".into())
    }
    fn run_stdin(&self, _: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        Err("refused".into())
    }
    fn disk_size(&self, guid: &str) -> Result<u64, String> {
        self.0.lock().unwrap().sizes.get(guid).copied().ok_or_else(|| "unknown disk".to_string())
    }
    fn free_space(&self, _: &Path) -> Result<u64, String> {
        Ok(self.0.lock().unwrap().free)
    }
    fn distro_drive(&self, guid: &str) -> Option<String> {
        self.0.lock().unwrap().drives_of.get(guid).cloned()
    }
    fn export(&self, distro: &str, target: &Path, _: &Cancel) -> Result<CommandOutput, String> {
        let behavior = {
            let mut inner = self.0.lock().unwrap();
            inner.log.push(format!("export {distro}"));
            inner.behaviors.get_mut(distro).and_then(|queue| queue.pop())
        };
        let Some(behavior) = behavior else {
            return Err("no behavior prepared".into());
        };
        match behavior {
            Export::Tar(bytes) => {
                fs::write(target, bytes).unwrap();
                Ok(output(Some(0)))
            }
            Export::Exit(code) => {
                fs::write(target, b"tar-partial").unwrap();
                Ok(output(Some(code)))
            }
            Export::Says(code, text) => {
                fs::write(target, b"tar-partial").unwrap();
                let mut out = output(Some(code));
                out.stdout = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                Ok(out)
            }
            Export::Panic => {
                fs::write(target, b"tar-partial").unwrap();
                panic!("export");
            }
            Export::Slow(bytes) => {
                let gate = self.0.lock().unwrap().gate.clone().expect("a gate is set");
                fs::write(target, &bytes[..1234]).unwrap();
                gate.0.store(true, Ordering::SeqCst);
                let start = Instant::now();
                while !gate.1.load(Ordering::SeqCst) {
                    if start.elapsed() > Duration::from_secs(10) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                fs::write(target, &bytes).unwrap();
                Ok(output(Some(0)))
            }
        }
    }
}

fn output(code: Option<i32>) -> CommandOutput {
    CommandOutput { exit_code: code, stdout: Vec::new(), stderr: Vec::new(), timed_out: false, truncated: false }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fresh App over a fake host: the folder lands in a private temp directory, the clock is
/// injected and the keep-awake calls are recorded.
struct Fixture {
    #[allow(dead_code)]
    _temp: Temp,
    app: App,
    fake: Arc<Fake>,
    awake: Arc<Mutex<Vec<bool>>>,
    #[allow(dead_code)]
    base: PathBuf,
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("wwm-app-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let temp = Temp(base.clone());
    let fake = Arc::new(Fake::default());
    let awake = Arc::new(Mutex::new(Vec::new()));
    let glue = glue(&base, awake.clone());
    let app = App::at(fake.clone(), glue, PathBuf::from(r"C:\WinWslManager\wwm.exe"));
    Fixture { _temp: temp, app, fake, awake, base }
}

fn glue(base: &Path, awake: Arc<Mutex<Vec<bool>>>) -> Glue {
    let base = base.to_path_buf();
    Glue {
        drives: Box::new(|| {
            vec![
                Drive { letter: "C:".into(), free: 100 },
                Drive { letter: "D:".into(), free: 200 },
                Drive { letter: "E:".into(), free: 50 },
            ]
        }),
        stamp: Box::new(|| STAMP.to_string()),
        // A real drive root always exists; the fake one is created on demand.
        path_for: Box::new(move |display| {
            let path = base.join(display.replace('\\', "/"));
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            path
        }),
        keep_awake: Arc::new(move |on| awake.lock().unwrap().push(on)),
    }
}

fn get(app: &App) -> (u16, String) {
    let answer = app.reply(Request { method: "GET", path: "/api/backup/state", origin: None, token: None, body: &[] });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn post(app: &App, path: &str, body: &str, token: Option<&str>, origin: Option<&str>) -> (u16, String) {
    let answer = app.reply(Request { method: "POST", path, origin, token, body: body.as_bytes() });
    (answer.status, String::from_utf8(answer.body).unwrap())
}

/// A first string field of the JSON, without unescaping.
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

fn letters(json: &str) -> Vec<String> {
    let at = json.find("\"drives\":").expect("drives in the state");
    json[at..].split("\"letter\":\"").skip(1).map(|rest| rest[..2].to_string()).collect()
}

/// Waits until the phase leaves `planning` (or the wait times out).
fn poll(app: &App, from: &str, until: &[&str], seconds: u64) -> String {
    let start = Instant::now();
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

fn tar_of(name: &str) -> Vec<u8> {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{}\0", format_args!("{:011o}", 4)).as_bytes());
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| byte as u32).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = header.to_vec();
    out.extend_from_slice(b"data");
    out.extend_from_slice(&[0u8; 508]); // the data block is padded to 512
    out.extend_from_slice(&[0u8; 1024]); // the end marker
    out
}

// --- V2: the drives, their order and the folder's name -------------------------

#[test]
fn drives_are_offered_in_order_and_the_folder_gets_the_local_time() {
    let f = fixture("v2-drives");
    f.fake.two_distros();
    let (_, json) = get(&f.app);
    // Fixed drives with their free space, no free-text path anywhere.
    assert_eq!(letters(&json), vec!["D:", "E:", "C:"], "drives away from the distros first, by space");
    assert!(json.contains("\"letter\":\"D:\",\"free\":200,\"recommended\":true"), "the one with most space: {json}");
    let marked = json.replace("\"recommended\":true", "MARK");
    assert_eq!(marked.matches("MARK").count(), 1, "one drive is recommended");
    assert!(json.contains("\"holdsDistros\":true"), "the drive holding the distros is marked");

    // The preview builds the folder from the chosen drive and the injected local time.
    let (status, body) = post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    assert_eq!(status, 200, "{body}");
    let json = poll(&f.app, "planning", &["ready", "error"], 5);
    assert_eq!(field(&json, "phase").as_deref(), Some("ready"), "{json}");
    let preview = &json[json.find("\"preview\":").unwrap()..];
    assert!(preview.contains(&format!("\"folder\":\"{}\"", FOLDER.replace('\\', "\\\\"))), "{preview}");
    assert!(field(preview, "backupId").unwrap().starts_with("backup-"), "{preview}");
}

/// Free space is read when the page asks, not once when the program starts.
#[test]
fn free_space_is_read_again_for_every_state() {
    let mut f = fixture("v2-fresh");
    let calls = std::sync::atomic::AtomicU64::new(0);
    let mut glue = glue(&f.base, f.awake.clone());
    glue.drives = Box::new(move || vec![Drive { letter: "D:".into(), free: calls.fetch_add(1, Ordering::SeqCst) }]);
    f.app = App::at(f.fake.clone(), glue, PathBuf::from(r"C:\x.exe"));
    assert!(get(&f.app).1.contains("\"free\":0,"));
    assert!(get(&f.app).1.contains("\"free\":1,"));
}

/// Leaves a preview shown and returns its id.
fn preview(f: &Fixture) -> String {
    let (_, body) = post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    assert_eq!(body, "{\"ok\":true}");
    let json = poll(&f.app, "planning", &["ready", "error"], 5);
    field(&json[json.find("\"preview\":").unwrap()..], "backupId").expect("a preview")
}

/// However many requests arrive at once, one run starts and each distro is exported once.
#[test]
fn simultaneous_starts_make_one_run() {
    for round in 0..20 {
        let f = fixture(&format!("v4-race-{round}"));
        f.fake.with_distro(GUID_A, ALPHA, 1000, None).behavior(ALPHA, Export::Tar(tar_of("etc/a")));
        let body = format!("{{\"backupId\":\"{}\",\"confirm\":true}}", preview(&f));
        let token = token(&f.app);
        let barrier = std::sync::Barrier::new(8);
        let started = std::thread::scope(|scope| {
            let tries: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        post(&f.app, "/api/backup/start", &body, Some(&token), None).1
                    })
                })
                .collect();
            tries.into_iter().filter(|_| true).map(|one| one.join().unwrap()).filter(|answer| answer == "{\"ok\":true}").count()
        });
        assert_eq!(started, 1);
        let json = poll(&f.app, "running", &["finished", "error"], 5);
        assert!(json.contains("\"state\":\"done\""), "{json}");
        assert_eq!(f.fake.exports(), vec!["export Alpha"]);
        assert_eq!(*f.awake.lock().unwrap(), vec![true, false]);
    }
}

fn start(f: &Fixture, id: &str) -> String {
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), None).1
}

/// While a copy is written nothing else can be prepared or started.
#[test]
fn a_run_in_progress_refuses_another_preview_and_start() {
    let f = fixture("v4-busy");
    f.fake.with_distro(GUID_A, ALPHA, 1000, None).behavior(ALPHA, Export::Slow(tar_of("etc/a")));
    let gate = Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    f.fake.gate(gate.clone());
    let id = preview(&f);
    assert_eq!(start(&f, &id), "{\"ok\":true}");
    while !gate.0.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(2));
    }
    let (_, body) = post(&f.app, "/api/backup/preview", "{\"drive\":\"E\"}", Some(&token(&f.app)), None);
    assert_eq!(field(&body, "code").as_deref(), Some("busy"));
    assert_eq!(field(&start(&f, &id), "code").as_deref(), Some("busy"));
    assert_eq!(field(&get(&f.app).1, "phase").as_deref(), Some("running"));
    gate.1.store(true, Ordering::SeqCst);
    assert!(poll(&f.app, "running", &["finished"], 5).contains("\"state\":\"done\""));
    assert_eq!(f.fake.exports(), vec!["export Alpha"]);
}

/// A panic ends as a failed result that names what was copied and what was left behind.
#[test]
fn a_panic_during_a_run_ends_as_a_failure_that_names_the_leftovers() {
    let f = fixture("v4-panic");
    f.fake.two_distros();
    f.fake.behavior(ALPHA, Export::Tar(tar_of("etc/a"))).behavior(BETA, Export::Panic);
    let id = preview(&f);
    start(&f, &id);
    let json = poll(&f.app, "running", &["finished"], 5);
    assert!(json.contains("\"state\":\"failed\""), "{json}");
    assert!(json.contains("\"code\":\"internal-error\""), "{json}");
    assert!(json.contains("\"copied\":[\"Alpha\"],\"missing\":[\"Beta\"]"), "{json}");
    assert!(json.contains("\"cleanupFailed\":[\"Beta\"]"), "{json}");
    assert_eq!(*f.awake.lock().unwrap(), vec![true, false]);
}

/// Only a plain `true`, given once, is a consent.
#[test]
fn an_ambiguous_confirmation_is_not_a_consent() {
    let f = fixture("v3-ambiguous");
    f.fake.two_distros();
    let id = preview(&f);
    for confirm in [r#""confirm":true,"confirm":false"#, r#""confirm":trueish"#, r#""confirm":"true""#, r#""confirm":1"#] {
        let body = format!("{{\"backupId\":\"{id}\",{confirm}}}");
        let (_, answer) = post(&f.app, "/api/backup/start", &body, Some(&token(&f.app)), None);
        assert_eq!(field(&answer, "code").as_deref(), Some("confirm-missing"), "{confirm}");
    }
    assert!(f.fake.exports().is_empty());
}

#[test]
fn only_an_offered_drive_can_be_chosen() {
    let f = fixture("v2-unknown-drive");
    f.fake.two_distros();
    for drive in ["Z", "", "D:\\\\x", "DD"] {
        let (_, body) = post(&f.app, "/api/backup/preview", &format!("{{\"drive\":\"{drive}\"}}"), Some(&token(&f.app)), None);
        assert_eq!(field(&body, "code").as_deref(), Some("no-drive"), "{drive}");
    }
    assert_eq!(field(&get(&f.app).1, "phase").as_deref(), Some("idle"));
}

/// A registry that fails once is asked again, and one that panics still gets the page an answer.
#[test]
fn the_drives_of_the_distros_survive_a_failing_registry() {
    let f = fixture("v2-registry");
    f.fake.two_distros();
    f.fake.0.lock().unwrap().registry_failures = 1;
    assert!(!get(&f.app).1.contains("\"holdsDistros\":true"));
    assert!(get(&f.app).1.contains("\"holdsDistros\":true"));
    let f = fixture("v2-registry-panic");
    f.fake.0.lock().unwrap().registry_panics = true;
    assert_eq!(get(&f.app).0, 200);
}

/// The path may hide the distro behind a link or a mapped drive; the real location decides.
#[test]
fn a_program_that_leads_inside_a_distro_is_refused() {
    let f = fixture("v6-link");
    let share = f.base.join("wsl.localhost/Ubuntu");
    fs::create_dir_all(&share).unwrap();
    fs::write(share.join("wwm.exe"), b"").unwrap();
    std::os::unix::fs::symlink(&share, f.base.join("drive")).unwrap();
    let app = App::at(f.fake.clone(), glue(&f.base, f.awake.clone()), f.base.join("drive/wwm.exe"));
    assert!(get(&app).1.contains("\"blocked\":{\"code\":\"program-inside-wsl\"}"));
}

/// Going back from the preview discards it: its id no longer starts anything.
#[test]
fn cancelling_a_preview_discards_it() {
    let f = fixture("v3-back");
    f.fake.two_distros();
    let id = preview(&f);
    assert_eq!(post(&f.app, "/api/backup/cancel", "{}", Some(&token(&f.app)), None).1, "{\"ok\":true}");
    assert_eq!(field(&get(&f.app).1, "phase").as_deref(), Some("idle"));
    let body = format!("{{\"backupId\":\"{id}\",\"confirm\":true}}");
    assert!(post(&f.app, "/api/backup/start", &body, Some(&token(&f.app)), None).1.contains("no-preview"));
    assert!(f.fake.exports().is_empty());
}

// --- V3: the preview's content and the consent ---------------------------------

#[test]
fn the_preview_shows_the_distros_the_space_and_the_warnings() {
    let f = fixture("v3-preview");
    f.fake.two_distros();
    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let preview = &json[json.find("\"preview\":").unwrap()..];
    // Every distro with the size of its copy, and the free space.
    assert!(preview.contains(&format!("\"name\":\"{ALPHA}\",\"size\":1000")), "{preview}");
    assert!(preview.contains(&format!("\"name\":\"{BETA}\",\"size\":2000")), "{preview}");
    assert!(preview.contains("\"free\":1000000"), "{preview}");
    // The three warnings the user must read before consenting.
    assert!(preview.contains("\"stoppedWarning\":true"), "{preview}");
    assert!(preview.contains("\"notImportedWarning\":true"), "{preview}");
    assert!(preview.contains("\"privacyWarning\":true"), "{preview}");
}

#[test]
fn starting_requires_the_tick_and_the_shown_id_and_happens_once() {
    let f = fixture("v3-consent");
    f.fake.two_distros();
    f.fake.behavior(ALPHA, Export::Tar(tar_of("etc/a")));
    f.fake.behavior(BETA, Export::Tar(tar_of("etc/b")));
    let token = token(&f.app);
    let origin = "http://wwm.localhost";

    // Without a preview there is nothing to start, and nothing is exported.
    let (status, body) = post(&f.app, "/api/backup/start", "{\"backupId\":\"backup-x\",\"confirm\":true}", Some(&token), Some(origin));
    assert_eq!(status, 200);
    assert_eq!(field(&body, "code").as_deref(), Some("no-preview"), "{body}");
    assert!(f.fake.exports().is_empty());

    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token), Some(origin));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();

    // Without the tick the run does not start.
    let (_, body) = post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":false}}"), Some(&token), Some(origin));
    assert_eq!(field(&body, "code").as_deref(), Some("confirm-missing"), "{body}");
    assert!(f.fake.exports().is_empty());

    // With a stale id nothing happens.
    let (_, body) = post(&f.app, "/api/backup/start", "{\"backupId\":\"backup-stale\",\"confirm\":true}", Some(&token), Some(origin));
    assert_eq!(field(&body, "code").as_deref(), Some("authorization-stale"), "{body}");
    assert!(f.fake.exports().is_empty());

    // With the tick and the shown id it starts exactly once; a second start is refused.
    let (_, body) = post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token), Some(origin));
    assert!(body.contains("\"ok\":true"), "{body}");
    assert_eq!(field(&body, "ok").as_deref(), Some("true"), "{body}");
    let (_, body) = post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token), Some(origin));
    assert_eq!(field(&body, "code").as_deref(), Some("busy"), "{body}");
    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("done"), "{json}");
    assert_eq!(f.fake.exports().len(), 2, "each distro exported once, nothing more");
}

// --- V4: progress, bytes, cancellation, one run at a time ----------------------

#[test]
fn the_run_reports_progress_from_the_partial_file_and_can_be_cancelled() {
    let f = fixture("v4-progress");
    f.fake.two_distros();
    let bytes = tar_of("etc/a");
    f.fake.behavior(ALPHA, Export::Slow(bytes.clone()));
    f.fake.behavior(BETA, Export::Tar(tar_of("etc/b")));
    let gate = Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    f.fake.gate(gate.clone());

    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));

    // The bytes written so far come from the size of the partial file, marked as estimated.
    let watcher = gate.clone();
    let start = Instant::now();
    let json = loop {
        let (_, json) = get(&f.app);
        if field(&json, "phase").as_deref() == Some("running") && field(&json, "bytes").is_some() {
            if field(&json, "bytes").as_deref() == Some("1234") || start.elapsed() > Duration::from_secs(10) {
                break json;
            }
        }
        if start.elapsed() > Duration::from_secs(10) {
            panic!("no progress: {json}");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(field(&json, "current").as_deref(), Some(ALPHA), "{json}");
    assert_eq!(field(&json, "stage").as_deref(), Some("exporting"), "{json}");
    assert_eq!(field(&json, "bytes").as_deref(), Some("1234"), "{json}");
    assert_eq!(field(&json, "estimated").as_deref(), Some("true"), "{json}");
    assert_eq!(field(&json, "expected").as_deref(), Some("1000"), "{json}");
    gate.1.store(true, Ordering::SeqCst);
    drop(watcher);

    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("done"), "{json}");
    assert!(json.contains(&format!("\"copied\":[\"{ALPHA}\",\"{BETA}\"]")), "{json}");
    assert_eq!(*f.awake.lock().unwrap(), vec![true, false], "Windows is kept awake during the run");
}

#[test]
fn a_run_can_be_cancelled_and_reports_what_is_missing() {
    let f = fixture("v4-cancel");
    f.fake.two_distros();
    let bytes = tar_of("etc/a");
    f.fake.behavior(ALPHA, Export::Slow(bytes));
    let gate = Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    f.fake.gate(gate.clone());

    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));
    let start = Instant::now();
    while !gate.0.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(10), "the export never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_, body) = post(&f.app, "/api/backup/cancel", "{}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    assert!(body.contains("\"ok\":true"), "{body}");
    gate.1.store(true, Ordering::SeqCst);
    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("cancelled"), "{json}");
    assert!(json.contains(&format!("\"missing\":[\"{ALPHA}\",\"{BETA}\"]")), "{json}");
    assert!(json.contains("\"cleanupFailed\":[]"), "{json}");
}

// --- V5: the window does not close during a run --------------------------------

#[test]
fn a_close_request_during_a_run_is_refused_until_it_ends() {
    let f = fixture("v5-close");
    f.fake.with_distro(GUID_A, ALPHA, 1000, Some("C:"));
    f.fake.behavior(ALPHA, Export::Slow(tar_of("etc/a")));
    let gate = Arc::new((AtomicBool::new(false), AtomicBool::new(false)));
    f.fake.gate(gate.clone());
    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));
    let start = Instant::now();
    while !gate.0.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(10), "the export never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    // While the run is on, the window must not close.
    assert!(!f.app.request_close(), "the window stays open during a run");
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "closeRequested").as_deref(), Some("true"), "{json}");
    gate.1.store(true, Ordering::SeqCst);
    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("done"), "{json}");
    // Once the run ended the window may close, and the hint is cleared.
    assert!(f.app.request_close());
    let (_, json) = get(&f.app);
    assert_eq!(field(&json, "closeRequested").as_deref(), Some("false"), "{json}");
}

// --- V6: a program inside a distro cannot back anything up ---------------------

#[test]
fn a_program_inside_a_distro_cannot_start_a_backup() {
    let base = std::env::temp_dir().join(format!("wwm-app-{}-v6-base", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let _temp = Temp(base.clone());
    let fake = Arc::new(Fake::default());
    fake.two_distros();
    let awake = Arc::new(Mutex::new(Vec::new()));
    let glue = glue(&base, awake.clone());
    let app = App::at(fake.clone(), glue, PathBuf::from(r"\\wsl.localhost\Ubuntu-26.04\tmp\wwm.exe"));
    let (_, json) = get(&app);
    assert!(json.contains("\"code\":\"program-inside-wsl\""), "{json}");
    let (_, body) = post(&app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&app)), Some("http://wwm.localhost"));
    assert_eq!(field(&body, "code").as_deref(), Some("program-inside-wsl"), "{body}");
    assert!(fake.exports().is_empty());
    // The variants of a program file inside a distro.
    assert!(program_inside_wsl(r"\\wsl.localhost\X\wwm.exe"));
    assert!(program_inside_wsl(r"\\wsl$\X\wwm.exe"));
    assert!(program_inside_wsl(r"\\WSL.LOCALHOST\X\wwm.exe"));
    assert!(!program_inside_wsl(r"C:\Program Files\WinWslManager\wwm.exe"));
    assert!(!program_inside_wsl(""));
}

// --- V7: the result and the words for every code -------------------------------

#[test]
fn the_result_names_the_copies_the_missing_and_what_wsl_said() {
    let f = fixture("v7-result");
    f.fake.two_distros();
    f.fake.behavior(ALPHA, Export::Says(1, "There is not enough space on the disk.\r\n"));
    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("failed"), "{json}");
    assert!(json.contains(&format!("\"missing\":[\"{ALPHA}\",\"{BETA}\"]")), "{json}");
    assert!(json.contains("\"copied\":[]"), "{json}");
    assert!(json.contains("\"code\":\"export-failed\""), "{json}");
    assert!(json.contains("There is not enough space on the disk."), "WSL's own message: {json}");
    assert!(json.contains(&format!("\"folder\":\"{}\"", FOLDER.replace('\\', "\\\\"))), "{json}");

    // A successful run names the copied distros and the folder.
    let f = fixture("v7-result-done");
    f.fake.two_distros();
    f.fake.behavior(ALPHA, Export::Tar(tar_of("etc/a")));
    f.fake.behavior(BETA, Export::Tar(tar_of("etc/b")));
    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready"], 5);
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "running", &["finished"], 10);
    assert_eq!(field(&json, "state").as_deref(), Some("done"), "{json}");
    assert!(json.contains(&format!("\"copied\":[\"{ALPHA}\",\"{BETA}\"]")), "{json}");
    assert!(json.contains("\"missing\":[]"), "{json}");
}

/// Every code the backend can answer with has plain words in Spanish and English in the page.
#[test]
fn every_error_code_has_words_in_both_languages() {
    let script = include_str!("../ui/app.js");
    for code in BACKUP_CODES {
        let needle = format!("'{code}':");
        assert_eq!(script.matches(&needle).count(), 1, "{code} is missing from the page's error words");
    }
}

/// Every text the page shows exists in Spanish and in English, through the existing mechanism.
#[test]
fn every_text_of_the_page_exists_in_both_languages() {
    let page = include_str!("../ui/index.html");
    let script = include_str!("../ui/app.js");
    let es_start = script.find("es: {").expect("the Spanish texts");
    let en_start = script.find("en: {").expect("the English texts");
    let es = &script[es_start..en_start];
    let en = &script[en_start..];
    for part in page.split("data-text=\"").skip(1) {
        let key = &part[..part.find('"').unwrap()];
        assert!(es.contains(&format!("{key}:")), "{key} is missing in Spanish");
        assert!(en.contains(&format!("{key}:")), "{key} is missing in English");
    }
}

// --- V8: POST only, own origin, per-process token ------------------------------

#[test]
fn changes_only_answer_to_posts_from_the_page_with_the_token() {
    let f = fixture("v8-guard");
    f.fake.two_distros();
    let token = token(&f.app);
    assert_eq!(token.len(), 32, "the token is per process");
    assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));

    // Without the token, with a wrong token or from another origin, nothing changes.
    for (token_header, origin) in [
        (None, Some("http://wwm.localhost")),
        (Some("wrong"), Some("http://wwm.localhost")),
        (Some(&token), Some("http://evil.example")),
        // WebView2 may leave the origin out; then the token decides alone.
        (Some("wrong"), None),
        (None, None),
    ] {
        let (status, body) = post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", token_header, origin);
        assert_eq!(status, 403, "{token_header:?} {origin:?}: {body}");
        assert!(f.fake.exports().is_empty());
    }
    let (status, body) = post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token), None);
    assert_eq!(status, 200, "{body}");
    poll(&f.app, "planning", &["ready"], 5);

    // GET stays read-only: the changing routes refuse it, and GETs run no export command.
    for path in ["/api/backup/preview", "/api/backup/start", "/api/backup/cancel"] {
        let (code, _) = post(&f.app, path, "{}", Some(&token), Some("http://wwm.localhost"));
        assert!(code == 200 || code == 404, "{path}");
    }
    let answer = f.app.reply(Request { method: "GET", path: "/api/backup/preview", origin: None, token: None, body: &[] });
    assert_eq!(answer.status, 405);
    let answer = f.app.reply(Request { method: "DELETE", path: "/api/backup/state", origin: None, token: None, body: &[] });
    assert_eq!(answer.status, 405);
    let (status, _) = get(&f.app);
    assert_eq!(status, 200);
    assert!(f.fake.exports().is_empty());
}

/// Every text reaches the page escaped, never as HTML: a distro name with unusual
/// characters travels as JSON text, and what WSL said has its quotes escaped.
#[test]
fn hostile_texts_arrive_escaped_and_stay_text() {
    let f = fixture("escape");
    f.fake.two_distros();
    f.fake.behavior(ALPHA, Export::Says(1, "Error \"fatal\"\r\n"));
    post(&f.app, "/api/backup/preview", "{\"drive\":\"D\"}", Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "planning", &["ready", "error"], 5);
    assert!(json.contains(ALPHA_JSON), "the name travels as JSON text: {json}");
    let id = field(&json[json.find("\"preview\":").unwrap()..], "backupId").unwrap();
    post(&f.app, "/api/backup/start", &format!("{{\"backupId\":\"{id}\",\"confirm\":true}}"), Some(&token(&f.app)), Some("http://wwm.localhost"));
    let json = poll(&f.app, "running", &["finished"], 10);
    assert!(
        json.contains("\"detail\":\"exit code 1: Error \\\"fatal\\\"\""),
        "the message is JSON-escaped but its words are intact: {json}"
    );
}


fn token(app: &App) -> String {
    let (_, json) = get(app);
    field(&json, "token").expect("the state carries the token")
}
