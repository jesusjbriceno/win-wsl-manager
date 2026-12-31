//! The creation part of the window (T5c, S10, S14): backend only, with no page yet. Preview,
//! execution, finding, resuming and settling are decided here and tested on any system against
//! a fake host; the Windows glue (`window.rs`) injects the embedded guest bytes and the
//! engine's normal host journal folder and shares the busy place and close handling.
//!
//! `GET /api/create/state` is read-only and needs no guard. It also reports the unsettled run
//! from the host journal, if any: its id, distro, `RunState`, whether resume or settle apply,
//! whether removal is needed and whether an elevated install may still be running. Journal
//! reads happen outside the shared state lock and are cached between frequent polls, while a
//! damaged journal answers a stable `journalError` code instead of "nothing pending".
//!
//! `POST /api/create/preview`, `POST /api/create/start`, `POST /api/create/cancel`,
//! `POST /api/create/resume` and `POST /api/create/settle` are guarded like the install part:
//! the page's own origin (or none, since WebView2 may omit it), the per-process token and a
//! bounded body. The preview body is exactly one JSON object with one `name` string; start
//! carries exactly `planId`, resume exactly `run`, and settle exactly `run` plus
//! `acknowledged: true`. Any extra or duplicate key, nested value, malformed JSON, malformed
//! escape or trailing data is refused before the busy place, the host or the state is touched.
//! The profile is always `wsl-base` and the release is always `Ubuntu 26.04`
//! (`provision::RELEASE`). Names are validated before anything probes the host.
//!
//! The preview runs on its own thread through `host::preview_windows` and stores only safe
//! structured facts derived from `Preparation`: the plan id, name, fixed profile and release,
//! status and blocked flag, problem and warning codes (never their raw host detail),
//! `replanAfter`, and each step's id with its administrator, restart and interactive facts.
//! Commands, file contents, host paths and error messages never travel to the page.
//!
//! `start` runs only when the shown preview is ready, unblocked and has exactly the sent
//! `planId`, consumes it so one consent starts one run, and refuses with `no-preview`,
//! `preview-blocked`, `preview-stale`, `busy`, `closing`, `no-state-folder`, a stable journal
//! error code or `unfinished-run` when the fresh journal already has an unsettled run; those
//! refusals happen before claiming Busy or changing state. It calls
//! `Executor::apply_windows_created` with the stored name, fixed profile and plan id, the
//! injected guest bytes and the injected journal folder, so it names only the exact run the
//! engine created. `resume` accepts only the reported unsettled run and calls
//! `Executor::resume_windows` with the injected guest (never the generic resume); a run
//! waiting for removal is refused with `not-resumable`. `settle` requires
//! `acknowledged: true` and calls `Executor::close`, never touching a distro. Both run on
//! their own threads under the same Busy, progress, cancel, panic, spawn-failure and close
//! rules as start; a thread that cannot start restores the phase and frees Busy. When a
//! run that only prepared WSL finishes done, the state says `freshPreviewRequired`: creating the
//! distro needs a new preview and a new `planId`. A step that waits for a restart shows
//! `waiting`, not `failed`. A run lives on its own thread; the state
//! shows `running` with per-step progress from `Event`, then `finished` with the run id,
//! `RunState`, stable code and the final progress (including any failed step), or `error`
//! with a stable code. `cancel` only sets the engine's between-steps cancel and reports that
//! the request was accepted. Closing the window is refused while a creation or resume runs.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{preview_windows, Event, Executor, Host, Outcome, RunState, UnsettledRun};
use win_wsl_manager_engine::store::StoreError;
use win_wsl_manager_engine::plan::Catalog;
use win_wsl_manager_engine::provision::{self, Preparation};

use crate::backup_ui::{json_code, json_reply, ok_json, write_json_string, Request};
use crate::Busy;

/// The owner name of this part inside the shared busy place.
const BUSY_OWNER: &str = "create";

/// The only profile this preview plans. Fixed here, never taken from the page.
const PROFILE: &str = "wsl-base";

/// The engine's step that creates the distro. A plan without it only prepares WSL.
const DISTRO_STEP: &str = "distro";

/// The largest body this part reads: the page sends only a distro name, a run id, a few dozen bytes.
const BODY_LIMIT: usize = 8192;

/// How long a journal scan is reused on frequent polls; our own actions invalidate it at once.
const JOURNAL_RECHECK: Duration = Duration::from_secs(30);

struct StepFacts {
    id: &'static str,
    needs_admin: bool,
    may_restart_windows: bool,
    interactive: bool,
}

/// The safe, structured view of one preparation: codes only, never `Problem::detail`.
struct Preview {
    plan_id: String,
    name: String,
    blocked: bool,
    problems: Vec<&'static str>,
    warnings: Vec<&'static str>,
    steps: Vec<StepFacts>,
    replan: bool,
}

impl Preview {
    fn from_preparation(preparation: Preparation) -> Self {
        let plan_id = preparation.plan_id();
        let blocked = !preparation.problems.is_empty();
        Self {
            plan_id,
            name: preparation.distro,
            blocked,
            problems: preparation.problems.iter().map(|problem| problem.code).collect(),
            warnings: preparation.warnings.iter().map(|problem| problem.code).collect(),
            steps: preparation
                .steps
                .iter()
                .map(|step| StepFacts {
                    id: step.id,
                    needs_admin: step.needs_admin,
                    may_restart_windows: step.may_restart_windows,
                    interactive: step.interactive,
                })
                .collect(),
            replan: preparation.replan,
        }
    }

    fn to_json(&self) -> String {
        let mut out = String::from("{\"planId\":");
        write_json_string(&mut out, &self.plan_id);
        out.push_str(",\"name\":");
        write_json_string(&mut out, &self.name);
        out.push_str(",\"profile\":");
        write_json_string(&mut out, PROFILE);
        out.push_str(",\"release\":");
        write_json_string(&mut out, provision::RELEASE);
        out.push_str(",\"status\":");
        write_json_string(&mut out, if self.blocked { "blocked" } else { "ready" });
        let _ = write!(out, ",\"blocked\":{},\"replanAfter\":{},\"warnings\":[", self.blocked, self.replan);
        for (index, code) in self.warnings.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_json_string(&mut out, code);
        }
        out.push_str("],\"problems\":[");
        for (index, code) in self.problems.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_json_string(&mut out, code);
        }
        out.push_str("],\"steps\":[");
        for (index, step) in self.steps.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            write_json_string(&mut out, step.id);
            let _ = write!(
                out,
                ",\"needsAdmin\":{},\"mayRestartWindows\":{},\"interactive\":{}}}",
                step.needs_admin, step.may_restart_windows, step.interactive
            );
        }
        out.push_str("]}");
        out
    }
}

/// One step of the run, updated from the executor's `Event`s.
#[derive(Clone)]
struct StepProgress {
    id: String,
    state: &'static str,
    code: Option<String>,
}

impl StepProgress {
    fn to_json(&self) -> String {
        let mut out = String::from("{\"id\":");
        write_json_string(&mut out, &self.id);
        out.push_str(",\"state\":");
        write_json_string(&mut out, self.state);
        out.push_str(",\"code\":");
        match &self.code {
            Some(code) => write_json_string(&mut out, code),
            None => out.push_str("null"),
        }
        out.push('}');
        out
    }
}

/// What the creation preview is doing right now.
enum Phase {
    /// Nothing shown yet, or the last preview was replaced and has not finished.
    Idle,
    /// A preview is being computed on its own thread.
    Planning,
    /// A preview is shown; its `blocked` flag and codes tell warnings from blockers.
    Ready { preview: Box<Preview> },
    /// The consented plan or resume is running on its own thread; progress comes from its events.
    Running {
        progress: Vec<StepProgress>,
        cancel: Arc<Cancel>,
        close_requested: bool,
        /// Set as soon as the engine creates the run, so a panic can still name it.
        run: Option<String>,
    },
    /// The run ended (or the engine refused after creating a run); stable facts and final progress.
    Finished {
        run: Option<String>,
        state: Option<RunState>,
        code: Option<String>,
        progress: Vec<StepProgress>,
    },
    /// The preview or the run could not be computed; only the code travels.
    Error {
        code: String,
        progress: Vec<StepProgress>,
    },
}

struct Shared {
    phase: Phase,
    /// True while this part holds the shared busy place; the work thread releases it.
    busy_claimed: bool,
    /// True once the window has accepted closing: a start or preview arriving later is
    /// refused with `closing`. A refusal never sets it, and a later refusing part withdraws it.
    closing: bool,
    /// True while a start, resume or settle is between validating and claiming Busy.
    transitioning: bool,
    /// Set when a run that only prepared WSL finishes done; cleared when a fresh preview is ready.
    fresh_preview_required: bool,
}

/// A cached journal scan, reused by frequent polls. Never read while holding `shared`.
struct JournalSnapshot {
    signature: u64,
    scanned_at: Instant,
    result: Result<Option<UnsettledRun>, String>,
}

struct JournalCache {
    generation: u64,
    snapshot: Option<JournalSnapshot>,
}

fn lock_cache(cache: &Mutex<JournalCache>) -> MutexGuard<'_, JournalCache> {
    cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A cheap fingerprint of every run's journal name, size and modification time: enough to
/// notice a settled, created or damaged journal without reading any journal contents on a poll.
fn journal_signature(journal: &Path) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    let entries = match fs::read_dir(journal.join("runs")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            0u8.hash(&mut hasher);
            return hasher.finish();
        }
        Err(_) => {
            1u8.hash(&mut hasher);
            return hasher.finish();
        }
    };
    2u8.hash(&mut hasher);
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let mut item = (entry.file_name().to_string_lossy().into_owned(), 0u64, 0u64, 0u32);
        if let Ok(metadata) = fs::metadata(entry.path().join("journal")) {
            item.1 = metadata.len();
            if let Some(duration) = metadata.modified().ok().and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok()) {
                item.2 = duration.as_secs();
                item.3 = duration.subsec_nanos();
            }
        }
        items.push(item);
    }
    items.sort();
    items.hash(&mut hasher);
    hasher.finish()
}

/// Reads the journal outside every app lock. A missing runs folder is simply no unsettled run;
/// any unreadable or damaged journal is a stable error code, never "nothing pending".
fn read_journal(journal: &Path) -> Result<Option<UnsettledRun>, String> {
    match fs::metadata(journal.join("runs")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => {}
    }
    Executor::open(journal)
        .and_then(|executor| executor.unsettled())
        .map_err(|error| error.code.to_string())
}

/// The state is replaced whole, so a poisoned lock must not take the window down with it.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts a worker with `Builder::spawn`, so a failed thread start is a value, not a panic.
/// The seam lets tests force that failure without exhausting real threads.
fn spawn_thread(
    fail: &Arc<AtomicBool>,
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> Result<(), ()> {
    if fail.load(Ordering::SeqCst) {
        return Err(());
    }
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(work)
        .map(|_| ())
        .map_err(|_| ())
}

/// Parses the only accepted body: exactly one JSON object with one `name` string, with
/// optional JSON whitespace. Any other key, duplicate key, non-string, nested value,
/// malformed escape, control character or trailing data returns `None`.
fn parse_name_only(text: &str) -> Option<String> {
    parse_string_field(text, "name")
}

/// Parses the only accepted shape for one string field: exactly one JSON object with that
/// key and a string value, with optional JSON whitespace. Any other key, duplicate key,
/// non-string, nested value, malformed escape, control character or trailing data refuses.
fn parse_string_field(text: &str, key: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut at = 0;
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b'{') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    if parse_string(text, &mut at)? != key {
        return None;
    }
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b':') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    let value = parse_string(text, &mut at)?;
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b'}') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    (at == bytes.len()).then_some(value)
}

/// Parses the only accepted settle shape: a JSON object with one `run` string and optional
/// `acknowledged` boolean. Extra or duplicate keys, other values, malformed JSON or trailing
/// data return `None`; a missing or false acknowledgement returns `(run, false)`.
fn parse_settle(text: &str) -> Option<(String, bool)> {
    let bytes = text.as_bytes();
    let mut at = 0;
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b'{') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    let mut run: Option<String> = None;
    let mut acknowledged = false;
    let mut saw_acknowledged = false;
    if bytes.get(at).copied() == Some(b'}') {
        at += 1;
    } else {
        loop {
            skip_ws(bytes, &mut at);
            let key = parse_string(text, &mut at)?;
            skip_ws(bytes, &mut at);
            if bytes.get(at).copied() != Some(b':') {
                return None;
            }
            at += 1;
            skip_ws(bytes, &mut at);
            match key.as_str() {
                "run" => {
                    if run.is_some() {
                        return None;
                    }
                    run = Some(parse_string(text, &mut at)?);
                }
                "acknowledged" => {
                    if saw_acknowledged {
                        return None;
                    }
                    saw_acknowledged = true;
                    let rest = text.get(at..)?;
                    if rest.starts_with("true") {
                        acknowledged = true;
                        at += 4;
                    } else if rest.starts_with("false") {
                        acknowledged = false;
                        at += 5;
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
            skip_ws(bytes, &mut at);
            match bytes.get(at).copied() {
                Some(b',') => {
                    at += 1;
                }
                Some(b'}') => {
                    at += 1;
                    break;
                }
                _ => return None,
            }
        }
    }
    skip_ws(bytes, &mut at);
    (at == bytes.len()).then_some((run?, acknowledged))
}

fn skip_ws(bytes: &[u8], at: &mut usize) {
    while matches!(bytes.get(*at).copied(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        *at += 1;
    }
}

fn parse_string(text: &str, at: &mut usize) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.get(*at).copied() != Some(b'"') {
        return None;
    }
    *at += 1;
    let mut out = String::new();
    loop {
        let byte = *bytes.get(*at)?;
        match byte {
            b'"' => {
                *at += 1;
                return Some(out);
            }
            b'\\' => {
                *at += 1;
                match *bytes.get(*at)? {
                    b'"' => { out.push('"'); *at += 1; }
                    b'\\' => { out.push('\\'); *at += 1; }
                    b'/' => { out.push('/'); *at += 1; }
                    b'b' => { out.push('\u{8}'); *at += 1; }
                    b'f' => { out.push('\u{c}'); *at += 1; }
                    b'n' => { out.push('\n'); *at += 1; }
                    b'r' => { out.push('\r'); *at += 1; }
                    b't' => { out.push('\t'); *at += 1; }
                    b'u' => {
                        *at += 1;
                        let first = hex4(bytes, at)?;
                        let code = if (0xD800..=0xDBFF).contains(&first) {
                            if bytes.get(*at).copied() != Some(b'\\')
                                || bytes.get(*at + 1).copied() != Some(b'u')
                            {
                                return None;
                            }
                            *at += 2;
                            let second = hex4(bytes, at)?;
                            if !(0xDC00..=0xDFFF).contains(&second) {
                                return None;
                            }
                            0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                        } else if (0xDC00..=0xDFFF).contains(&first) {
                            return None;
                        } else {
                            first
                        };
                        out.push(char::from_u32(code)?);
                    }
                    _ => return None,
                }
            }
            control if control < 0x20 => return None,
            _ => {
                let character = text[*at..].chars().next()?;
                out.push(character);
                *at += character.len_utf8();
            }
        }
    }
}

fn hex4(bytes: &[u8], at: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    for _ in 0..4 {
        let byte = *bytes.get(*at)?;
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        *at += 1;
        value = value * 16 + u32::from(digit);
    }
    Some(value)
}

/// The creation preview part of the application.
pub struct App {
    host: Arc<dyn Host + Send + Sync>,
    token: String,
    busy: Arc<Busy>,
    shared: Arc<Mutex<Shared>>,
    /// The embedded guest bytes, sent to the new distro over stdin by the engine.
    guest: Vec<u8>,
    /// The engine's normal host journal folder; never the WebView data folder. `None` when the
    /// system does not name it: then nothing starts.
    journal: Option<PathBuf>,
    /// Cached journal scan for polls and a separate lock that serializes scans, never `shared`.
    journal_cache: Arc<Mutex<JournalCache>>,
    journal_scan: Arc<Mutex<()>>,
    /// Test seam: when set, starting a preview or run thread fails before a thread exists.
    fail_spawn: Arc<AtomicBool>,
    /// Test seam: when set, a started run pauses before applying so tests can change the
    /// journal deterministically.
    apply_gate: Mutex<Option<Arc<(AtomicBool, AtomicBool)>>>,
}

impl App {
    /// Builds the creation part over the host, the busy place shared with the backup, the
    /// analysis and the install, the guest bytes and the host journal folder.
    pub fn new(
        host: Arc<dyn Host + Send + Sync>,
        busy: Arc<Busy>,
        guest: Vec<u8>,
        journal: Option<PathBuf>,
    ) -> Self {
        Self {
            host,
            token: crate::backup_ui::token_of(),
            busy,
            shared: Arc::new(Mutex::new(Shared {
                phase: Phase::Idle,
                busy_claimed: false,
                closing: false,
                transitioning: false,
                fresh_preview_required: false,
            })),
            guest,
            journal,
            journal_cache: Arc::new(Mutex::new(JournalCache { generation: 0, snapshot: None })),
            journal_scan: Arc::new(Mutex::new(())),
            fail_spawn: Arc::new(AtomicBool::new(false)),
            apply_gate: Mutex::new(None),
        }
    }

    /// Test seam: makes the next thread start fail without exhausting real threads.
    pub fn set_spawn_failure(&self, fail: bool) {
        self.fail_spawn.store(fail, Ordering::SeqCst);
    }

    /// Test seam: pauses a run after its thread starts and before the engine applies.
    pub fn set_apply_gate(&self, gate: Option<Arc<(AtomicBool, AtomicBool)>>) {
        *self.apply_gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = gate;
    }

    /// Drops the cached journal scan so the next read looks again.
    fn invalidate_journal(&self) {
        let mut cache = lock_cache(&self.journal_cache);
        cache.generation = cache.generation.wrapping_add(1);
        cache.snapshot = None;
    }

    /// Cached journal view for frequent polls; disk access happens outside `shared` and outside
    /// the cache lock.
    fn journal_view(&self) -> Result<Option<UnsettledRun>, String> {
        let Some(journal) = self.journal.clone() else { return Err("no-state-folder".to_string()) };
        let signature = journal_signature(&journal);
        {
            let cache = lock_cache(&self.journal_cache);
            if let Some(snapshot) = &cache.snapshot {
                if snapshot.signature == signature && snapshot.scanned_at.elapsed() < JOURNAL_RECHECK {
                    return snapshot.result.clone();
                }
            }
        }
        let _scan = self.journal_scan.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let signature = journal_signature(&journal);
        {
            let cache = lock_cache(&self.journal_cache);
            if let Some(snapshot) = &cache.snapshot {
                if snapshot.signature == signature && snapshot.scanned_at.elapsed() < JOURNAL_RECHECK {
                    return snapshot.result.clone();
                }
            }
        }
        let generation = lock_cache(&self.journal_cache).generation;
        let result = read_journal(&journal);
        let signature = journal_signature(&journal);
        let mut cache = lock_cache(&self.journal_cache);
        if cache.generation == generation {
            cache.snapshot = Some(JournalSnapshot { signature, scanned_at: Instant::now(), result: result.clone() });
        }
        result
    }

    /// Forces a fresh journal read before a changing action, outside every shared lock.
    fn journal_fresh(&self) -> Result<Option<UnsettledRun>, String> {
        let Some(journal) = self.journal.clone() else { return Err("no-state-folder".to_string()) };
        let _scan = self.journal_scan.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let generation = lock_cache(&self.journal_cache).generation;
        let result = read_journal(&journal);
        let signature = journal_signature(&journal);
        let mut cache = lock_cache(&self.journal_cache);
        if cache.generation == generation {
            cache.snapshot = Some(JournalSnapshot { signature, scanned_at: Instant::now(), result: result.clone() });
        }
        result
    }

    /// True when the window may close now; a running creation refuses it.
    pub fn request_close(&self) -> bool {
        let mut state = lock(&self.shared);
        match &mut state.phase {
            Phase::Running { close_requested, .. } => {
                *close_requested = true;
                false
            }
            _ => {
                state.closing = true;
                true
            }
        }
    }

    /// Takes back an accepted close when a later part refuses it, so this part does not stay
    /// in closing and its routes keep working.
    pub fn withdraw_close(&self) {
        lock(&self.shared).closing = false;
    }

    /// Answers one request: one explicit route table. State is read-only; preview, start,
    /// cancel, resume and settle are POST only, guarded like install.
    pub fn reply(&self, request: Request) -> crate::Reply {
        match (request.method, request.path) {
            ("GET", "/api/create/state") => self.state_reply(),
            ("POST", "/api/create/preview") => self.post_preview(&request),
            ("POST", "/api/create/start") => self.post_start(&request),
            ("POST", "/api/create/cancel") => self.post_cancel(&request),
            ("POST", "/api/create/resume") => self.post_resume(&request),
            ("POST", "/api/create/settle") => self.post_settle(&request),
            (
                _,
                "/api/create/state"
                | "/api/create/preview"
                | "/api/create/start"
                | "/api/create/cancel"
                | "/api/create/resume"
                | "/api/create/settle",
            ) => crate::Reply { status: 405, content_type: "text/plain; charset=utf-8", body: Vec::new() },
            _ => crate::Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Guards a changing request: the page's own origin and the per-process token, and a
    /// body no bigger than any request the page can make.
    fn guarded(&self, request: &Request) -> Option<crate::Reply> {
        let origin_ok = match request.origin {
            Some(origin) => crate::backup_ui::own_origin(origin),
            // WebView2 may not pass the header on; the token alone proves the page.
            None => true,
        };
        if !origin_ok || request.token != Some(self.token.as_str()) || request.body.len() > BODY_LIMIT {
            return Some(json_reply(403, "{\"ok\":false,\"code\":\"refused\"}"));
        }
        None
    }

    fn post_preview(&self, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let Some(body) = std::str::from_utf8(request.body).ok() else {
            return json_code("invalid-request");
        };
        // The name-only body is checked strictly before Busy, probes or state change.
        let Some(name) = parse_name_only(body) else {
            return json_code("invalid-request");
        };
        // Reject an invalid name before any probe or thread starts.
        if !provision::valid_distro_name(&name) {
            return json_code("invalid-distro-name");
        }
        let mut state = lock(&self.shared);
        if state.closing {
            return json_code("closing");
        }
        if state.transitioning || matches!(state.phase, Phase::Planning | Phase::Running { .. }) {
            return json_code("busy");
        }
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        let previous = std::mem::replace(&mut state.phase, Phase::Planning);
        state.busy_claimed = true;
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let spawned = spawn_thread(&self.fail_spawn, "create-preview", move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                preview_windows(&*host, &Catalog::builtin(), PROFILE, &name).map(Preview::from_preparation)
            }));
            // Engine errors carry only their code; a panic is this program's own failure.
            let next = match result {
                Ok(Ok(preview)) => Phase::Ready { preview: Box::new(preview) },
                Ok(Err(error)) => Phase::Error { code: error.code, progress: Vec::new() },
                Err(_) => Phase::Error { code: "internal-error".to_string(), progress: Vec::new() },
            };
            let mut state = lock(&shared);
            if matches!(next, Phase::Ready { .. }) {
                state.fresh_preview_required = false;
            }
            state.phase = next;
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
        });
        if spawned.is_err() {
            // No thread started: restore the previous phase and free the busy place.
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
    }

    /// Starts the run of the shown, unblocked preview with exactly its `planId`; the
    /// preview is consumed so one consent starts one run. The journal scan happens outside the
    /// shared lock; every refusal happens before Busy, state or host changes.
    fn post_start(&self, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let Some(body) = std::str::from_utf8(request.body).ok() else {
            return json_code("invalid-request");
        };
        let Some(plan_id) = parse_string_field(body, "planId") else {
            return json_code("invalid-request");
        };
        let (name, progress) = {
            let mut state = lock(&self.shared);
            if state.closing {
                return json_code("closing");
            }
            if state.transitioning || matches!(state.phase, Phase::Planning | Phase::Running { .. }) {
                return json_code("busy");
            }
            let (name, progress) = match &state.phase {
                Phase::Ready { preview } => {
                    if preview.blocked {
                        return json_code("preview-blocked");
                    }
                    if preview.plan_id != plan_id {
                        return json_code("preview-stale");
                    }
                    let progress = preview
                        .steps
                        .iter()
                        .map(|step| StepProgress { id: step.id.to_string(), state: "pending", code: None })
                        .collect();
                    (preview.name.clone(), progress)
                }
                _ => return json_code("no-preview"),
            };
            state.transitioning = true;
            (name, progress)
        };
        let Some(journal) = self.journal.clone() else {
            lock(&self.shared).transitioning = false;
            return json_code("no-state-folder");
        };
        match self.journal_fresh() {
            Err(code) => {
                lock(&self.shared).transitioning = false;
                return json_code(&code);
            }
            Ok(Some(_)) => {
                lock(&self.shared).transitioning = false;
                return json_code("unfinished-run");
            }
            Ok(None) => {}
        }
        let cancel = Arc::new(Cancel::default());
        let previous = {
            let mut state = lock(&self.shared);
            if state.closing {
                state.transitioning = false;
                return json_code("closing");
            }
            if !self.busy.claim(BUSY_OWNER) {
                state.transitioning = false;
                return json_code("busy");
            }
            let previous = std::mem::replace(
                &mut state.phase,
                Phase::Running {
                    progress,
                    cancel: cancel.clone(),
                    close_requested: false,
                    run: None,
                },
            );
            state.busy_claimed = true;
            state.transitioning = false;
            previous
        };
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let cache = self.journal_cache.clone();
        let guest = self.guest.clone();
        let apply_gate = self
            .apply_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let spawned = spawn_thread(&self.fail_spawn, "create-run", move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                wait_apply_gate(apply_gate);
                let executor = Executor::open(&journal)?;
                let mut observe = |event: &Event| record_event(&shared, event);
                let mut created = |id: &str| set_active_run(&shared, id);
                executor.apply_windows_created(
                    &*host,
                    &Catalog::builtin(),
                    PROFILE,
                    &name,
                    &plan_id,
                    &guest,
                    &cancel,
                    &mut observe,
                    &mut created,
                )
            }));
            finish_run(&shared, &busy, &cache, &journal, result);
        });
        if spawned.is_err() {
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
    }

    /// Resumes the reported unsettled creation run with the injected guest through the native
    /// `resume_windows` path. Only the reported run id is accepted; a run waiting for removal
    /// is refused. Same Busy, thread, progress, cancel, panic and close rules as start.
    fn post_resume(&self, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let Some(body) = std::str::from_utf8(request.body).ok() else {
            return json_code("invalid-request");
        };
        let Some(run_id) = parse_string_field(body, "run") else {
            return json_code("invalid-request");
        };
        {
            let mut state = lock(&self.shared);
            if state.closing {
                return json_code("closing");
            }
            if state.transitioning || matches!(state.phase, Phase::Planning | Phase::Running { .. }) {
                return json_code("busy");
            }
            state.transitioning = true;
        }
        let Some(journal) = self.journal.clone() else {
            lock(&self.shared).transitioning = false;
            return json_code("no-state-folder");
        };
        let unsettled = match self.journal_fresh() {
            Err(code) => {
                lock(&self.shared).transitioning = false;
                return json_code(&code);
            }
            Ok(None) => {
                lock(&self.shared).transitioning = false;
                return json_code("not-unsettled");
            }
            Ok(Some(run)) if run.id != run_id => {
                lock(&self.shared).transitioning = false;
                return json_code("not-unsettled");
            }
            Ok(Some(run)) if run.state == RunState::RemovalIncomplete => {
                lock(&self.shared).transitioning = false;
                return json_code("not-resumable");
            }
            Ok(Some(run)) => run,
        };
        let progress = progress_from_steps(&unsettled.steps);
        let cancel = Arc::new(Cancel::default());
        let previous = {
            let mut state = lock(&self.shared);
            if state.closing {
                state.transitioning = false;
                return json_code("closing");
            }
            if !self.busy.claim(BUSY_OWNER) {
                state.transitioning = false;
                return json_code("busy");
            }
            let previous = std::mem::replace(
                &mut state.phase,
                Phase::Running {
                    progress,
                    cancel: cancel.clone(),
                    close_requested: false,
                    run: Some(run_id.clone()),
                },
            );
            state.busy_claimed = true;
            state.transitioning = false;
            previous
        };
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let cache = self.journal_cache.clone();
        let guest = self.guest.clone();
        let apply_gate = self
            .apply_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let spawned = spawn_thread(&self.fail_spawn, "create-resume", move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                wait_apply_gate(apply_gate);
                let executor = Executor::open(&journal)?;
                let mut observe = |event: &Event| record_event(&shared, event);
                executor.resume_windows(&*host, &run_id, &guest, &cancel, &mut observe)
            }));
            finish_run(&shared, &busy, &cache, &journal, result);
        });
        if spawned.is_err() {
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
    }

    /// Ends the reported unsettled run with the engine's `close`, never touching a distro.
    /// Requires an explicit acknowledgement; refusal changes nothing.
    fn post_settle(&self, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let Some(body) = std::str::from_utf8(request.body).ok() else {
            return json_code("invalid-request");
        };
        let Some((run_id, acknowledged)) = parse_settle(body) else {
            return json_code("invalid-request");
        };
        if !acknowledged {
            return json_code("acknowledgement-required");
        }
        {
            let mut state = lock(&self.shared);
            if state.closing {
                return json_code("closing");
            }
            if state.transitioning || matches!(state.phase, Phase::Planning | Phase::Running { .. }) {
                return json_code("busy");
            }
            state.transitioning = true;
        }
        let Some(journal) = self.journal.clone() else {
            lock(&self.shared).transitioning = false;
            return json_code("no-state-folder");
        };
        match self.journal_fresh() {
            Err(code) => {
                lock(&self.shared).transitioning = false;
                return json_code(&code);
            }
            Ok(None) => {
                lock(&self.shared).transitioning = false;
                return json_code("not-unsettled");
            }
            Ok(Some(run)) if run.id != run_id => {
                lock(&self.shared).transitioning = false;
                return json_code("not-unsettled");
            }
            Ok(Some(_)) => {}
        }
        {
            let mut state = lock(&self.shared);
            if state.closing {
                state.transitioning = false;
                return json_code("closing");
            }
            if !self.busy.claim(BUSY_OWNER) {
                state.transitioning = false;
                return json_code("busy");
            }
            state.busy_claimed = true;
        }
        let result = Executor::open(&journal).and_then(|executor| executor.close(&run_id));
        {
            let mut state = lock(&self.shared);
            if state.busy_claimed {
                state.busy_claimed = false;
                self.busy.release(BUSY_OWNER);
            }
            state.transitioning = false;
        }
        self.invalidate_journal();
        match result {
            Ok(_) => ok_json(),
            Err(error) => json_code(error.code),
        }
    }

    /// Asks the engine to cancel between steps; the response only reports the request.
    fn post_cancel(&self, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let state = lock(&self.shared);
        let requested = match &state.phase {
            Phase::Running { cancel, .. } => {
                cancel.cancel();
                true
            }
            _ => false,
        };
        json_reply(200, &format!("{{\"ok\":true,\"requested\":{requested}}}"))
    }

    fn state_reply(&self) -> crate::Reply {
        // The journal is read outside the shared lock; a running own run is not an unsettled
        // run left from an earlier session.
        let running = matches!(lock(&self.shared).phase, Phase::Running { .. });
        let journal = if running { Ok(None) } else { self.journal_view() };
        let mut out = String::from("{\"token\":");
        write_json_string(&mut out, &self.token);
        let state = lock(&self.shared);
        let phase = match &state.phase {
            Phase::Idle => "idle",
            Phase::Planning => "planning",
            Phase::Ready { .. } => "ready",
            Phase::Running { .. } => "running",
            Phase::Finished { .. } => "finished",
            Phase::Error { .. } => "error",
        };
        let (close_requested, cancel_requested) = match &state.phase {
            Phase::Running { cancel, close_requested, .. } => (*close_requested, cancel.is_cancelled()),
            _ => (false, false),
        };
        let _ = write!(
            out,
            ",\"phase\":\"{phase}\",\"closeRequested\":{close_requested},\"cancelRequested\":{cancel_requested}"
        );
        out.push_str(",\"preview\":");
        match &state.phase {
            Phase::Ready { preview } => out.push_str(&preview.to_json()),
            _ => out.push_str("null"),
        }
        out.push_str(",\"progress\":");
        match &state.phase {
            Phase::Running { progress, .. }
            | Phase::Finished { progress, .. }
            | Phase::Error { progress, .. } => {
                out.push('[');
                for (index, step) in progress.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&step.to_json());
                }
                out.push(']');
            }
            _ => out.push_str("null"),
        }
        out.push_str(",\"finished\":");
        match &state.phase {
            Phase::Finished { run, state, code, .. } => {
                out.push_str("{\"run\":");
                match run {
                    Some(run) => write_json_string(&mut out, run),
                    None => out.push_str("null"),
                }
                out.push_str(",\"state\":");
                match state {
                    Some(state) => write_json_string(&mut out, state.label()),
                    None => out.push_str("null"),
                }
                out.push_str(",\"code\":");
                match code {
                    Some(code) => write_json_string(&mut out, code),
                    None => out.push_str("null"),
                }
                out.push('}');
            }
            _ => out.push_str("null"),
        }
        out.push_str(",\"error\":");
        match &state.phase {
            Phase::Error { code, .. } => {
                out.push_str("{\"code\":");
                write_json_string(&mut out, code);
                out.push('}');
            }
            _ => out.push_str("null"),
        }
        out.push_str(",\"unsettled\":");
        match &journal {
            Ok(Some(run)) => {
                let can_resume = matches!(
                    run.state,
                    RunState::Interrupted | RunState::Uncertain | RunState::PendingRestart
                );
                let needs_removal = run.state == RunState::RemovalIncomplete;
                out.push_str("{\"run\":");
                write_json_string(&mut out, &run.id);
                out.push_str(",\"distro\":");
                write_json_string(&mut out, &run.distro);
                let _ = write!(
                    out,
                    ",\"state\":\"{}\",\"canResume\":{can_resume},\"canSettle\":true,\"needsRemoval\":{needs_removal},\"elevationUncertain\":{}}}",
                    run.state.label(),
                    run.elevation_uncertain
                );
            }
            _ => out.push_str("null"),
        }
        out.push_str(",\"journalError\":");
        match &journal {
            Err(code) => {
                out.push_str("{\"code\":");
                write_json_string(&mut out, code);
                out.push('}');
            }
            Ok(_) => out.push_str("null"),
        }
        let _ = write!(out, ",\"freshPreviewRequired\":{}}}", state.fresh_preview_required);
        json_reply(200, &out)
    }
}

/// Initial progress for a resumed run: its recorded step ids, all pending until events arrive.
fn progress_from_steps(steps: &[String]) -> Vec<StepProgress> {
    steps
        .iter()
        .map(|id| StepProgress { id: id.clone(), state: "pending", code: None })
        .collect()
}

fn set_active_run(shared: &Mutex<Shared>, id: &str) {
    let mut state = lock(shared);
    if let Phase::Running { run, .. } = &mut state.phase {
        *run = Some(id.to_string());
    }
}

fn current_run(shared: &Mutex<Shared>) -> (Vec<StepProgress>, Option<String>) {
    let state = lock(shared);
    match &state.phase {
        Phase::Running { progress, run, .. } => (progress.clone(), run.clone()),
        _ => (Vec::new(), None),
    }
}

fn load_run_state(journal: &Path, id: &str) -> Option<RunState> {
    Executor::open(journal).ok()?.runs().ok()?.into_iter().find(|run| run.id == id).map(|run| run.state)
}

/// Test seam: waits for the gate, and fails loudly when the test never releases it.
fn wait_apply_gate(gate: Option<Arc<(AtomicBool, AtomicBool)>>) {
    let Some(gate) = gate else { return };
    gate.0.store(true, Ordering::SeqCst);
    let start = Instant::now();
    while !gate.1.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(10), "the apply gate was never released");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Publishes how a start or a resume ended, frees Busy and invalidates the journal cache.
/// `result` is what the engine answered, or the panic that stopped it. Only the run this part
/// created or resumed is named, never one found by looking.
fn finish_run(
    shared: &Mutex<Shared>,
    busy: &Busy,
    cache: &Mutex<JournalCache>,
    journal: &Path,
    result: std::thread::Result<Result<Outcome, StoreError>>,
) {
    let (mut progress, active) = current_run(shared);
    let mut fresh_preview_required = false;
    let next = match result {
        Ok(Ok(outcome)) => {
            // Waiting for a restart is not a failure of the step.
            let mark = if outcome.state == RunState::PendingRestart { "waiting" } else { "failed" };
            for problem in &outcome.problems {
                if let Some(item) = progress.iter_mut().find(|item| item.id == problem.step) {
                    item.state = mark;
                    item.code = Some(problem.code.clone());
                }
            }
            // A platform-only run leaves WSL ready and no distro: creating it needs a new
            // preview and consent (L147), whatever state the run came from.
            fresh_preview_required =
                outcome.state == RunState::Done && !progress.iter().any(|item| item.id == DISTRO_STEP);
            Phase::Finished {
                run: outcome.run.or(active),
                state: Some(outcome.state),
                code: outcome.problems.first().map(|problem| problem.code.clone()),
                progress,
            }
        }
        stopped => {
            let code = match stopped {
                Ok(Err(error)) => error.code.to_string(),
                _ => "internal-error".to_string(),
            };
            match active {
                Some(run) => {
                    let state = load_run_state(journal, &run);
                    Phase::Finished { run: Some(run), state, code: Some(code), progress }
                }
                None => Phase::Error { code, progress },
            }
        }
    };
    let mut state = lock(shared);
    state.phase = next;
    state.fresh_preview_required |= fresh_preview_required;
    if state.busy_claimed {
        state.busy_claimed = false;
        busy.release(BUSY_OWNER);
    }
    drop(state);
    let mut cache = lock_cache(cache);
    cache.generation = cache.generation.wrapping_add(1);
    cache.snapshot = None;
}

/// Records one executor event into the running step's progress.
fn record_event(shared: &Mutex<Shared>, event: &Event) {
    let mut state = lock(shared);
    let Phase::Running { progress, .. } = &mut state.phase else { return };
    let (step, kind, code) = match event {
        Event::Started(step) => (step, "started", None),
        Event::Checked(step) => (step, "checked", None),
        Event::Skipped(step) => (step, "skipped", None),
        Event::Failed(step, code) => (step, "failed", Some(code.clone())),
    };
    if let Some(item) = progress.iter_mut().find(|item| item.id == *step) {
        item.state = kind;
        item.code = code;
    } else {
        progress.push(StepProgress { id: step.clone(), state: kind, code });
    }
}
