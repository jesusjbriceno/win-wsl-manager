//! The state machine and the routes of the backup part of the page (T9, V1-V8). Everything that
//! can be decided lives here and is tested on any system against a fake host; the Windows glue
//! (`window.rs`) only brings the drive list, the local time, the keep-awake switch and the
//! thread that draws the window.
//!
//! The page polls [`App::reply`] with `GET /api/backup/state`; a reload during a run finds the
//! same state and returns to its progress. Anything that changes something is a `POST`, refused
//! unless it comes from the page's own origin with the per-process token (V8). The preview and
//! its `backupId` stay in this program: the page only sends a drive letter and the id it was
//! shown, so a page bug cannot start anything else (V3). A run lives on its own thread, one at
//! a time; a panic ends as a failed result, never as a stuck "running" (V4). While the preview
//! is being computed the page can cancel it (A5): the cancel reaches the ACL search, whose
//! `wsl.exe` child is killed, and the page returns to idle without a preview or an error.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::backup::{self, Acl, BackupEvent, BackupOutcome, BackupPlan, BackupProblem, BackupState};
use win_wsl_manager_engine::host::Host;

use crate::Busy;
use crate::Reply;

/// The owner name of this part inside the shared busy place (W6).
const BUSY_OWNER: &str = "backup";

/// One fixed drive the window offers, with its free bytes.
#[derive(Clone, Debug)]
pub struct Drive {
    /// Like `D:`.
    pub letter: String,
    pub free: u64,
}

/// How a run ended, for the window's notification (V9b). It carries no distro name, path or
/// WSL message (V9c): only the kind, plus the page's language told separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunEnd {
    Done,
    Failed,
    Cancelled,
}

/// What the window's platform brings to the logic. Everything else is in this module.
pub struct Glue {
    /// Reads the fixed drives of the computer and their free space now.
    pub drives: Box<dyn Fn() -> Vec<Drive> + Send + Sync>,
    /// The local date and time for the folder's name, like `2026-02-14-153004`.
    pub stamp: Box<dyn Fn() -> String + Send + Sync>,
    /// Maps a Windows-style folder (like `D:\folder`) to the real path it names. On Windows
    /// this is the identity; tests remap it to a private folder.
    pub path_for: Box<dyn Fn(&str) -> PathBuf + Send + Sync>,
    /// The monotonic clock, so tests can advance the time (the drive reading waits between
    /// attempts). On Windows this is `Instant::now`. Shared because the run thread reads the
    /// final elapsed seconds with it (V9a).
    pub now: Arc<dyn Fn() -> Instant + Send + Sync>,
    /// Keeps Windows awake while a run is on (V4): called with `true` when it starts and with
    /// `false` when it ends, whatever the end. Shared because the run thread owns a clone.
    pub keep_awake: Arc<dyn Fn(bool) + Send + Sync>,
    /// Called exactly once when a run ends, however it ends (done, failed, cancelled, refused
    /// by the engine at start, panic), with the kind and the page's language ("es" or "en",
    /// V9b). It is called after the state shows the result and never while the state lock is
    /// held; a panic in it must not change the result. Previews and refusals before a run
    /// never call it (V9c). Shared because the run thread owns a clone.
    pub notify: Arc<dyn Fn(RunEnd, &str) + Send + Sync>,
}

/// One request of the page, as the window's protocol handler sees it.
pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    /// The `Origin` header, when the request carries one.
    pub origin: Option<&'a str>,
    /// The `X-Wwm-Token` header, when the request carries one.
    pub token: Option<&'a str>,
    pub body: &'a [u8],
}

/// True when a request's `Origin` is one the page itself is served from (V8). Shared with the
/// analysis part, which must be exactly as strict (W7).
pub(crate) fn own_origin(origin: &str) -> bool {
    OWN_ORIGINS.contains(&origin.trim_end_matches('/'))
}

/// The origins the page can come from: the address WebView2 serves.
const OWN_ORIGINS: [&str; 2] = ["http://wwm.localhost", "wwm://localhost"];

/// Every code the backup answers with. The page carries plain words for each of them, in
/// Spanish and in English (V7).
pub const BACKUP_CODES: &[&str] = &[
    "program-inside-wsl",
    "refused",
    "busy",
    "no-preview",
    "no-drive",
    "confirm-missing",
    "authorization-stale",
    "internal-error",
    "parent-missing",
    "inside-wsl",
    "destination-inside-wsl",
    "invalid-path",
    "destination-exists",
    "registry-unreadable",
    "no-distros",
    "bad-name",
    "name-collision",
    "disk-size-unknown",
    "space-unknown",
    "not-enough-space",
    "distro-changed",
    "target-exists",
    "export-failed",
    "tar-empty",
    "tar-truncated",
    "tar-corrupt",
    "tar-missing-etc",
    "tar-missing",
    "tar-unreadable",
    "copy-unopenable",
    "copy-unsynced",
    "rename-failed",
    "manifest-unwritable",
];

/// True when the program's own file sits inside a distro (like `\\wsl.localhost\...`): the
/// export would stop the distro that holds the running program, so nothing may be backed up
/// and the page asks to copy the folder to Windows first (V6, L36).
pub fn program_inside_wsl(exe: &str) -> bool {
    let text = exe.replace('\\', "/").to_lowercase() + "/";
    text.contains("wsl.localhost/") || text.contains("wsl$/")
}

/// An incomplete reading of the distro drives is tried again after this long, not on every
/// one-second poll (L40 R4-002).
const DRIVE_RETRY: Duration = Duration::from_secs(30);

/// What the run or the preview is doing right now.
enum Phase {
    /// Nothing started, or the last run is over and a new preview may be asked for.
    Idle,
    /// A preview is being computed on its own thread.
    Planning,
    /// A preview is shown and waits for the user's consent.
    Ready { plan: Box<BackupPlan>, folder: String },
    /// A run is on its own thread, one at a time (V4).
    Running(RunState),
    /// The run ended; the page shows what was copied and what is missing (V7), plus the whole
    /// seconds the run took (V9a).
    Finished { outcome: Box<BackupOutcome>, folder: String, elapsed: u64 },
    /// The preview was refused; the page shows why and offers the drives again.
    PreviewError { code: String, detail: String },
}

/// The live progress of the running backup.
struct RunState {
    folder: String,
    /// The real folder the copies land in.
    real_folder: PathBuf,
    /// The partial file of the current distro; its size is the bytes written so far.
    partial: Option<PathBuf>,
    current: Option<String>,
    stage: &'static str,
    copied: Vec<String>,
    /// The estimated size of each copy, by distro.
    sizes: Vec<(String, u64)>,
    cancel: Arc<Cancel>,
    /// Set when the user asked to close the window during the run (V5).
    close_requested: bool,
    /// When the run started, from the injected clock; the whole seconds since then travel in
    /// the state (V9a).
    started: Instant,
}

/// The whole backup state of the process, shared by the page's requests and the run thread.
struct Shared {
    phase: Phase,
    /// Cancel was asked while the preview was being computed: whatever arrives is discarded.
    cancel_pending: bool,
    /// The cancel of the preview being computed: cancelling stops the ACL search promptly
    /// (A5), and the state goes back to idle without a preview or an error.
    planning_cancel: Option<Arc<Cancel>>,
    /// True while this part holds the shared busy place (W6); the thread that leaves the
    /// planning or the run releases it, whatever the end.
    busy_claimed: bool,
}

/// The state is replaced whole, so a thread that panicked while holding it left it valid; a
/// poisoned lock must not take the window down with it.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What is known about the drives that hold distros (V2). A complete reading is trusted from
/// then on; an incomplete one — a distro whose drive could not be read — is used but never
/// trusted, and is tried again after [`DRIVE_RETRY`], not on every one-second poll (L40 R4-002).
struct DriveKnowledge {
    drives: Vec<String>,
    complete: bool,
    last_attempt: Option<Instant>,
}

/// The backup part of the application.
pub struct App {
    host: Arc<dyn Host + Send + Sync>,
    glue: Glue,
    /// The program's own file is inside a distro, so it refuses to back up (V6).
    inside_wsl: bool,
    token: String,
    shared: Arc<Mutex<Shared>>,
    /// The drives that hold distros, as far as they have been readable so far.
    distro_drives: Mutex<DriveKnowledge>,
    /// The busy place this part claims before planning or running (W6). Its own unless
    /// [`App::share_busy`] was called before the first request, as the window does.
    busy: Arc<Busy>,
}

impl App {
    /// Records one event of the run into the live progress; the run thread's observer answers
    /// through this same code.
    pub fn observe(&self, event: &BackupEvent) {
        let mut state = lock(&self.shared);
        record_event(&mut state, event);
    }

    /// Builds the application over the real host and the window's glue.
    pub fn new(host: Arc<dyn Host + Send + Sync>, glue: Glue) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        Self::at(host, glue, exe)
    }

    /// The same, with an explicit program file (tests). Its busy place is its own; when the
    /// window builds several changing parts, [`App::with_busy`] shares one (W6).
    pub fn at(host: Arc<dyn Host + Send + Sync>, glue: Glue, exe: PathBuf) -> Self {
        Self::with_busy(host, glue, exe, Arc::new(Busy::new()))
    }

    /// The same, with the busy place shared with the other changing parts (W6): from then on,
    /// preparing, running and analysing are decided under one lock.
    pub fn with_busy(host: Arc<dyn Host + Send + Sync>, glue: Glue, exe: PathBuf, busy: Arc<Busy>) -> Self {
        // A mapped drive or a link hides the distro in the path, not in the real location.
        let real = std::fs::canonicalize(&exe).unwrap_or_default();
        let inside_wsl = [&exe, &real].iter().any(|path| program_inside_wsl(&path.to_string_lossy()));
        Self {
            host,
            glue,
            inside_wsl,
            token: token_of(),
            shared: Arc::new(Mutex::new(Shared { phase: Phase::Idle, cancel_pending: false, planning_cancel: None, busy_claimed: false })),
            distro_drives: Mutex::new(DriveKnowledge { drives: Vec::new(), complete: false, last_attempt: None }),
            busy,
        }
    }

    /// True when the window may close now; a run refuses it and the page says so (V5).
    pub fn request_close(&self) -> bool {
        let mut shared = lock(&self.shared);
        match &mut shared.phase {
            Phase::Running(state) => {
                state.close_requested = true;
                false
            }
            _ => true,
        }
    }

    /// Answers one request. The read-only routes are the same as before; the changing ones are
    /// POST, from the page's own origin, with the token (V8).
    pub fn reply(&self, request: Request) -> Reply {
        let post_only = matches!(request.path, "/api/backup/preview" | "/api/backup/start" | "/api/backup/cancel");
        match (request.method, request.path) {
            ("GET", "/") | ("GET", "/styles.css") | ("GET", "/app.js") | ("GET", "/app-icon.svg") | ("GET", "/api/inventory") => {
                crate::reply(&*self.host, request.method, request.path)
            }
            ("GET", "/api/backup/state") => self.state_reply(),
            (_, path) if post_only && request.method == "POST" => self.post(path, &request),
            (_, _) if post_only => Reply {
                status: 405,
                content_type: "text/plain; charset=utf-8",
                body: Vec::new(),
            },
            ("GET", _) | ("POST", _) => Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
            _ => Reply { status: 405, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Guards a changing request: the page's own origin and the per-process token (V8).
    fn guarded(&self, request: &Request) -> Option<Reply> {
        let origin_ok = match request.origin {
            Some(origin) => own_origin(origin),
            // WebView2 may not pass the header on; the token alone proves the page, since no
            // other origin can read it.
            None => true,
        };
        if !origin_ok || request.token != Some(self.token.as_str()) {
            return Some(json_reply(403, &format!("{{\"ok\":false,\"code\":\"{}\"}}", "refused")));
        }
        None
    }

    fn post(&self, path: &str, request: &Request) -> Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let body = String::from_utf8_lossy(request.body).into_owned();
        match path {
            "/api/backup/preview" => self.post_preview(&body),
            "/api/backup/start" => self.post_start(&body),
            "/api/backup/cancel" => self.post_cancel(),
            _ => Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Starts computing the preview of the chosen drive on its own thread (V2, V3).
    fn post_preview(&self, body: &str) -> Reply {
        if self.inside_wsl {
            return json_code("program-inside-wsl");
        }
        let Some(letter) = self.chosen_drive(body) else {
            return json_code("no-drive");
        };
        let display = format!("{letter}\\WinWslManager-backup-{}", (self.glue.stamp)());
        let real = (self.glue.path_for)(&display);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let cancel = Arc::new(Cancel::default());
        {
            let mut shared = lock(&self.shared);
            if matches!(shared.phase, Phase::Planning | Phase::Running(_)) {
                return json_code("busy");
            }
            // One busy place with the analysis (W6): the claim, taken under this lock, is the
            // final arbiter, so two requests at the same moment cannot both start.
            if !self.busy.claim(BUSY_OWNER) {
                return json_code("busy");
            }
            shared.phase = Phase::Planning;
            shared.busy_claimed = true;
            shared.planning_cancel = Some(cancel.clone());
        }
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| backup::plan(&*host, &real, &cancel)));
            // The next phase is decided whole, then a cancel asked during the planning replaces
            // it: it stops the search and the preview is discarded, whatever it found
            // (L40 R3-001). The page returns to idle, never to a preview or an error.
            let next = match result {
                Ok(Ok(plan)) => Phase::Ready { plan: Box::new(plan), folder: display },
                Ok(Err(error)) => Phase::PreviewError { code: error.code.to_string(), detail: error.detail },
                // A panic in the planning thread must not leave the page waiting forever.
                Err(_) => Phase::PreviewError {
                    code: "internal-error".to_string(),
                    detail: "the backup stopped unexpectedly".to_string(),
                },
            };
            let mut state = lock(&shared);
            state.planning_cancel = None;
            state.phase = if state.cancel_pending {
                state.cancel_pending = false;
                Phase::Idle
            } else {
                next
            };
            // Whatever the end of the planning, the busy place is free again (W6).
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
        });
        ok_json()
    }

    /// Starts the run of the shown `backupId`, on its own thread, one at a time (V3, V4).
    fn post_start(&self, body: &str) -> Reply {
        let confirm = json_true(body, "confirm");
        let backup_id = json_string(body, "backupId").unwrap_or_default();
        // Held until the phase is `Running`, so two requests at once cannot start two runs.
        let mut state = lock(&self.shared);
        let (plan, folder) = match &state.phase {
            Phase::Ready { plan, folder } => (plan.clone(), folder.clone()),
            Phase::Planning | Phase::Running(_) => return json_code("busy"),
            _ => return json_code("no-preview"),
        };
        if !confirm {
            return json_code("confirm-missing");
        }
        if backup_id != plan.id {
            return json_code("authorization-stale");
        }
        // One busy place with the analysis (W6): held until the run thread ends, whatever the
        // end, so a request that arrives at the same moment cannot also start.
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        state.busy_claimed = true;
        let real_folder = (self.glue.path_for)(&folder);
        let cancel = Arc::new(Cancel::default());
        let started = (self.glue.now)();
        let lang = language_of(body);
        state.phase = Phase::Running(RunState {
            folder: folder.clone(),
            real_folder,
            partial: None,
            current: None,
            stage: "exporting",
            copied: Vec::new(),
            sizes: plan.distros.iter().map(|distro| (distro.name.clone(), distro.size)).collect(),
            cancel: cancel.clone(),
            close_requested: false,
            started,
        });
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let keep_awake = self.glue.keep_awake.clone();
        let notify = self.glue.notify.clone();
        let now = self.glue.now.clone();
        std::thread::spawn(move || {
            keep_awake(true);
            let host = &*host;
            let mut observe = |event: &BackupEvent| {
                let mut state = lock(&shared);
                record_event(&mut state, event);
            };
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| backup::run(host, &plan, &plan.id, &cancel, &mut observe)));
            keep_awake(false);
            let end = match &result {
                Ok(Ok(outcome)) => match outcome.state {
                    BackupState::Done => RunEnd::Done,
                    BackupState::Failed => RunEnd::Failed,
                    BackupState::Cancelled => RunEnd::Cancelled,
                },
                // Refused by the engine at start, or panicked: the run did not finish (V9b).
                Ok(Err(_)) | Err(_) => RunEnd::Failed,
            };
            let elapsed = (now)().saturating_duration_since(started).as_secs();
            let mut state = lock(&shared);
            match result {
                Ok(Ok(outcome)) => {
                    state.phase = Phase::Finished { outcome: Box::new(outcome), folder, elapsed }
                }
                Ok(Err(error)) => {
                    state.phase = Phase::PreviewError { code: error.code.to_string(), detail: error.detail }
                }
                // A panic must end as a failed result, never as a stuck "running" (V4).
                Err(_) => {
                    let (copied, partial) = match &state.phase {
                        Phase::Running(run) => (run.copied.clone(), run.partial.as_ref().filter(|path| path.exists()).and(run.current.clone())),
                        _ => (Vec::new(), None),
                    };
                    let names = plan.distros.iter().map(|distro| distro.name.clone());
                    let missing = names.filter(|name| !copied.contains(name)).collect();
                    state.phase = Phase::Finished {
                        outcome: Box::new(BackupOutcome {
                            state: BackupState::Failed,
                            copied,
                            missing,
                            manifest: None,
                            problem: Some(BackupProblem {
                                distro: String::new(),
                                code: "internal-error".to_string(),
                                detail: "the backup stopped unexpectedly".to_string(),
                            }),
                            cleanup_failed: partial.into_iter().collect(),
                        }),
                        folder,
                        elapsed,
                    }
                }
            }
            // Whatever the end of the run, the busy place is free again (W6); then the lock is
            // dropped before the notification: the callback may take as long as it likes and
            // must never deadlock the page's polls (V9b).
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
            drop(state);
            // A panic in the callback must not change the result, which the state already
            // shows (V9b).
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| notify(end, lang)));
        });
        ok_json()
    }

    /// Cancels the running backup (V4), whose export the engine kills (B8), discards the
    /// preview on screen, or stops the planning and marks it so its result is discarded when
    /// it arrives (A5): the `wsl.exe` child of the ACL search is killed and no further distro
    /// is searched, and the page returns to idle without a preview or an error. Killing a
    /// search starts and stops no distro: the search only lists.
    fn post_cancel(&self) -> Reply {
        let mut shared = lock(&self.shared);
        match &shared.phase {
            Phase::Running(state) => state.cancel.cancel(),
            Phase::Ready { .. } => shared.phase = Phase::Idle,
            Phase::Planning => {
                shared.cancel_pending = true;
                if let Some(cancel) = &shared.planning_cancel {
                    cancel.cancel();
                }
            }
            _ => {}
        }
        ok_json()
    }

    /// The drive the page chose: one letter, with or without its colon (V2).
    fn chosen_drive(&self, body: &str) -> Option<String> {
        let raw = json_string(body, "drive")?;
        let letter = raw.trim().trim_end_matches(':').to_uppercase();
        if letter.len() != 1 || !letter.as_bytes()[0].is_ascii_uppercase() {
            return None;
        }
        let letter = format!("{letter}:");
        (self.glue.drives)().iter().any(|drive| drive.letter == letter).then_some(letter)
    }

    /// The drives the page may offer: those away from the distros first, by free space, and
    /// the one with most space recommended (V2). A drive with no distros is never hidden.
    fn drive_list(&self, distro_drives: &[String]) -> Vec<Drive> {
        let mut drives = (self.glue.drives)();
        drives.sort_by_key(|drive| (distro_drives.contains(&drive.letter), std::cmp::Reverse(drive.free)));
        drives
    }

    /// The drives that hold distros, read from the host: a complete reading is trusted from
    /// then on; an incomplete one is used, flagged as unknown, and tried again after the wait.
    fn distro_knowledge(&self) -> (Vec<String>, bool) {
        let mut known = self.distro_drives.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if known.complete {
            return (known.drives.clone(), true);
        }
        let now = (self.glue.now)();
        if let Some(at) = known.last_attempt {
            if now.saturating_duration_since(at) < DRIVE_RETRY {
                return (known.drives.clone(), false);
            }
        }
        // The page needs an answer whatever happens here; only a complete reading is kept as
        // the truth, and a partial one only adds what it did learn.
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let distros = self.host.registered().ok()?;
            let drives: Vec<Option<String>> = distros.iter().map(|entry| self.host.distro_drive(&entry.guid)).collect();
            Some((drives.iter().flatten().cloned().collect::<Vec<_>>(), drives.iter().all(|drive| drive.is_some())))
        }));
        match read {
            Ok(Some((drives, true))) => {
                known.drives = drives;
                known.complete = true;
            }
            Ok(Some((drives, false))) => {
                for drive in drives {
                    if !known.drives.contains(&drive) {
                        known.drives.push(drive);
                    }
                }
            }
            _ => {}
        }
        // Counted from the end: a reading may take as long as the wait itself.
        known.last_attempt = Some((self.glue.now)());
        (known.drives.clone(), known.complete)
    }

    fn state_reply(&self) -> Reply {
        // Everything slow or re-entrant is gathered before the lock: the drive order may need
        // the host, and the lock must never be taken twice.
        let (distro_drives, drives_known) = self.distro_knowledge();
        let order = self.drive_list(&distro_drives);
        let close_requested = self.close_requested();
        let mut out = String::from("{\"token\":");
        write_json_string(&mut out, &self.token);
        let shared = lock(&self.shared);
        match &shared.phase {
            Phase::Idle => {
                let _ = write!(out, ",\"phase\":\"idle\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                out.push_str(",\"preview\":null,\"progress\":null,\"result\":null,\"error\":null}");
            }
            Phase::Planning => {
                let _ = write!(out, ",\"phase\":\"planning\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                out.push_str(",\"preview\":null,\"progress\":null,\"result\":null,\"error\":null}");
            }
            Phase::PreviewError { code, detail } => {
                let _ = write!(out, ",\"phase\":\"error\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                out.push_str(",\"preview\":null,\"progress\":null,\"result\":null,\"error\":{\"code\":");
                write_json_string(&mut out, code);
                out.push_str(",\"detail\":");
                write_json_string(&mut out, detail);
                out.push_str("}}");
            }
            Phase::Ready { plan, folder } => {
                let _ = write!(out, ",\"phase\":\"ready\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                out.push_str(",\"preview\":{\"backupId\":");
                write_json_string(&mut out, &plan.id);
                out.push_str(",\"folder\":");
                write_json_string(&mut out, folder);
                let _ = write!(out, ",\"free\":{},\"stoppedWarning\":true,\"notImportedWarning\":true,\"privacyWarning\":true,\"distros\":[", plan.free_space);
                for (index, distro) in plan.distros.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    // The ACL search result of the distro (A3): a kind and a number, never a
                    // path, and an unknown is never shown as "none".
                    let (acl, acl_count) = acl_fields(&distro.acls);
                    out.push_str("{\"name\":");
                    write_json_string(&mut out, &distro.name);
                    let _ = write!(out, ",\"size\":{},\"acl\":\"{acl}\",\"aclCount\":{acl_count}}}", distro.size);
                }
                out.push_str("]},\"progress\":null,\"result\":null,\"error\":null}");
            }
            Phase::Running(run) => {
                let _ = write!(out, ",\"phase\":\"running\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                // The whole seconds since the run started, from the injected clock (V9a).
                let elapsed = (self.glue.now)().saturating_duration_since(run.started).as_secs();
                let _ = write!(out, ",\"elapsed\":{elapsed}");
                out.push_str(",\"preview\":null,\"progress\":{\"current\":");
                match &run.current {
                    Some(current) => write_json_string(&mut out, current),
                    None => out.push_str("null"),
                }
                let _ = write!(out, ",\"stage\":\"{}\"", run.stage);
                // The bytes written so far are the size of the partial file; it is progress,
                // not a share of a known total, so the page calls it estimated (V4).
                let bytes = run.partial.as_deref().and_then(|path| fs_size(path)).unwrap_or(0);
                let expected = run.sizes.iter().find(|(name, _)| Some(name) == run.current.as_ref()).map_or(0, |(_, size)| *size);
                let _ = write!(out, ",\"bytes\":{bytes},\"expected\":{expected},\"estimated\":true,\"copied\":[");
                for (index, name) in run.copied.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json_string(&mut out, name);
                }
                let _ = write!(out, "],\"folder\":");
                write_json_string(&mut out, &run.folder);
                out.push_str("},\"result\":null,\"error\":null}");
            }
            Phase::Finished { outcome, folder, elapsed } => {
                let _ = write!(out, ",\"phase\":\"finished\"");
                self.write_common(&mut out, &order, &distro_drives, drives_known, close_requested);
                let _ = write!(out, ",\"elapsed\":{elapsed}");
                out.push_str(",\"preview\":null,\"progress\":null,\"result\":{\"state\":");
                write_json_string(&mut out, outcome.state.label());
                out.push_str(",\"folder\":");
                write_json_string(&mut out, folder);
                out.push_str(",\"copied\":[");
                for (index, name) in outcome.copied.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json_string(&mut out, name);
                }
                out.push_str("],\"missing\":[");
                for (index, name) in outcome.missing.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json_string(&mut out, name);
                }
                out.push_str("],\"problem\":");
                match &outcome.problem {
                    Some(problem) => {
                        out.push_str("{\"distro\":");
                        write_json_string(&mut out, &problem.distro);
                        out.push_str(",\"code\":");
                        write_json_string(&mut out, &problem.code);
                        out.push_str(",\"detail\":");
                        write_json_string(&mut out, &problem.detail);
                        out.push('}');
                    }
                    None => out.push_str("null"),
                }
                out.push_str(",\"cleanupFailed\":[");
                for (index, name) in outcome.cleanup_failed.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json_string(&mut out, name);
                }
                out.push_str("]},\"error\":null}");
            }
        }
        json_reply(200, &out)
    }

    /// The fields every state carries: the drives (V2) and whether their reading is complete;
    /// an incomplete reading is reported so the page never presents a drive as safe (V2, L40).
    fn write_common(&self, out: &mut String, order: &[Drive], distro_drives: &[String], drives_known: bool, close_requested: bool) {
        let _ = write!(out, ",\"closeRequested\":{close_requested}");
        out.push_str(",\"drivesKnown\":");
        out.push_str(if drives_known { "true" } else { "false" });
        out.push_str(",\"blocked\":");
        if self.inside_wsl {
            out.push_str("{\"code\":\"program-inside-wsl\"}");
        } else {
            out.push_str("null");
        }
        out.push_str(",\"drives\":[");
        for (index, drive) in order.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"letter\":");
            write_json_string(out, &drive.letter);
            let _ = write!(out, ",\"free\":{},\"recommended\":{},\"holdsDistros\":{}}}", drive.free, index == 0, distro_drives.contains(&drive.letter));
        }
        out.push(']');
    }

    fn close_requested(&self) -> bool {
        matches!(&lock(&self.shared).phase, Phase::Running(state) if state.close_requested)
    }
}

fn fs_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|meta| meta.len())
}

/// The ACL search result of one distro, as the page reads it (A3): a kind and a count, never
/// a path.
fn acl_fields(acl: &Acl) -> (&'static str, u64) {
    match acl {
        Acl::NotChecked => ("unknown", 0),
        Acl::None => ("none", 0),
        Acl::InLogs(count) => ("logs", *count),
        Acl::Elsewhere(count) => ("elsewhere", *count),
    }
}

/// The page's language, told once with the start request: only "es" is Spanish, anything else
/// is English (V9b). Read here, once: changing the language later in the page may be ignored.
fn language_of(body: &str) -> &'static str {
    if json_string(body, "lang").as_deref() == Some("es") { "es" } else { "en" }
}

/// The effect of one backup event on the live progress.
fn record_event(shared: &mut Shared, event: &BackupEvent) {
    let Phase::Running(run) = &mut shared.phase else { return };
    match event {
        BackupEvent::Started(name) => {
            run.current = Some(name.clone());
            run.stage = "exporting";
            run.partial = Some(run.real_folder.join(format!("{name}.tar.partial")));
        }
        BackupEvent::Checking(name) => {
            run.current = Some(name.clone());
            run.stage = "checking";
        }
        BackupEvent::Checked(name) => {
            if !run.copied.contains(name) {
                run.copied.push(name.clone());
            }
            // Between two copies nothing is being written: the current name and the partial
            // are cleared, so the page never shows a "0 B" (L40 R3-003).
            run.current = None;
            run.partial = None;
        }
    }
}

pub(crate) fn ok_json() -> Reply {
    json_reply(200, "{\"ok\":true}")
}

pub(crate) fn json_code(code: &str) -> Reply {
    let mut out = String::from("{\"ok\":false,\"code\":");
    write_json_string(&mut out, code);
    out.push('}');
    json_reply(200, &out)
}

pub(crate) fn json_reply(status: u16, body: &str) -> Reply {
    Reply { status, content_type: "application/json; charset=utf-8", body: body.as_bytes().to_vec() }
}

/// Writes `text` as a JSON string, escaping every character that must not travel raw: names of
/// distros and folders, and whatever WSL said (V8, escape rule).
pub fn write_json_string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// The per-process token: unpredictable enough for its purpose, without any crate (V8).
pub(crate) fn token_of() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_nanos()).unwrap_or(0);
    let mixed = format!(
        "{}-{}-{}-{}",
        std::process::id(),
        nanos,
        &nanos as *const u128 as usize,
        format!("{:?}", std::thread::current().id())
    );
    win_wsl_manager_engine::store::sha256_hex(mixed.as_bytes())[..32].to_string()
}

/// The first string value of `key` in a small JSON object from the page.
pub(crate) fn json_string(body: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let at = body.find(&needle)? + needle.len();
    let rest = body[at..].strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(character) = chars.next() {
        match character {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                '"' => value.push('"'),
                '\\' => value.push('\\'),
                '/' => value.push('/'),
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    value.push(char::from_u32(code)?);
                }
                _ => return None,
            },
            other => value.push(other),
        }
    }
    None
}

/// Whether the page's object carries `"key":true` as a whole value, once. Anything ambiguous is
/// not a consent.
pub(crate) fn json_true(body: &str, key: &str) -> bool {
    let needle = format!("\"{key}\"");
    let mut found = body.match_indices(&needle);
    let (Some((at, _)), None) = (found.next(), found.next()) else {
        return false;
    };
    let value = body[at + needle.len()..].trim_start().strip_prefix(':').map(str::trim_start);
    let after = value.and_then(|value| value.strip_prefix("true")).map(str::trim_start);
    after.is_some_and(|after| after.starts_with([',', '}']))
}
