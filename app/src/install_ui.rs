//! The state machine and the routes of the install step of the page (T5b window, X1-X12).
//! Everything that can be decided lives here and is tested on any system against a fake
//! host whose visible console is a recording gate — nothing real ever runs; the Windows
//! glue (`window.rs`) only brings the thread that draws the window and the notification.
//!
//! The engine is not changed here: `win_wsl_manager_engine::install` owns the read-only
//! preview and `win_wsl_manager_engine::install_run` owns the run in the user's terminal.
//! This module only carries requests between the page and them. The page sends only a
//! GUID, tool ids it was shown, the preview id it was shown, the consent tick and the
//! language — never package names or versions, which the engine derives from its own
//! constant table (X1, X12). The preview lives on its own thread, cancellable while it is
//! computed (X2); the run lives on its own thread and cannot be cancelled from here at
//! all, because the application never ends an installation that has started (X9, J10).
//! One job at a time, together with the backup and the analysis, decided under one lock
//! over one shared busy place (X8). A panic ends as an error, never as a stuck screen.
//! Closing the window is refused while the terminal is open (X9). An error's detail never
//! travels to the page: only the code, whose plain words live in the page (X12).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use win_wsl_manager_engine::analysis::Limits;
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::Host;
use win_wsl_manager_engine::install::{self, Preview};
use win_wsl_manager_engine::install_run::{self, InstallResult, Reason, ToolOutcome};

use crate::analysis_ui::{ids_of, known_id};
use crate::backup_ui::{json_code, json_reply, json_string, json_true, ok_json, write_json_string, Request, RunEnd};
use crate::Busy;

/// The owner name of this part inside the shared busy place (X8).
const BUSY_OWNER: &str = "install";

/// The largest body this part reads: the page sends a GUID, some tool ids, a preview id,
/// one flag and the language, which is a few hundred bytes. Anything bigger is refused and
/// nothing starts (X12).
const BODY_LIMIT: usize = 8192;

/// What the window's platform brings to the logic. Everything else is in this module.
pub struct Glue {
    /// The monotonic clock, so tests can advance the time. Shared because the run thread
    /// reads the final elapsed seconds with it (X2, V9a).
    pub now: Arc<dyn Fn() -> Instant + Send + Sync>,
    /// Called exactly once when a run ends, however it ends (result, refused by the engine
    /// at start, panic), with the kind and the page's language (X11). It is called after
    /// the state shows the end and never while the state lock is held; a panic in it must
    /// not change the end. Previews and refusals before a run never call it. Shared
    /// because the run thread owns a clone.
    pub notify: Arc<dyn Fn(RunEnd, &str) + Send + Sync>,
}

/// What the install step is doing right now.
enum Phase {
    /// Nothing started, or the last run is over and a new preview may start.
    Idle,
    /// A preview is being computed on its own thread; it can be cancelled (X2).
    Planning { started: Instant },
    /// A preview is shown and waits for the user's consent tick (X6).
    Ready { preview: Box<Preview> },
    /// The run is on in the user's terminal; nothing here can cancel it (X9, J10).
    Running { started: Instant, close_requested: bool },
    /// The run ended; the page shows the fresh analysis per tool (X10).
    Finished { result: Box<InstallResult>, elapsed: u64 },
    /// The preview or the run was refused; the page shows the code's plain words (X4, X12).
    Error { code: String },
}

/// The whole install state of the process, shared by the page's requests and the threads.
struct Shared {
    phase: Phase,
    /// True while this part holds the shared busy place (X8); the thread that ends the
    /// preview or the run releases it, whatever the end.
    busy_claimed: bool,
    /// Cancel was asked while the preview was being computed: whatever arrives is
    /// discarded and the page returns to idle without a preview or an error (X2).
    cancel_pending: bool,
    /// The cancel of the preview being computed (X2).
    planning_cancel: Option<Arc<Cancel>>,
    /// True once the window has accepted closing (both parts agreed): a start that was
    /// waiting must be refused and open nothing. A refusal does not set it.
    closing: bool,
}

/// The state is replaced whole, so a thread that panicked while holding it left it valid;
/// a poisoned lock must not take the window down with it.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts a worker with `Builder::spawn`, so a failure to create the thread is a value
/// (a result, never a panic). The seam lets tests force that failure without exhausting
/// real threads.
fn spawn_thread(
    fail: &Arc<AtomicBool>,
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> Result<(), ()> {
    if fail.load(Ordering::SeqCst) {
        return Err(());
    }
    std::thread::Builder::new().name(name.to_string()).spawn(work).map(|_| ()).map_err(|_| ())
}

/// The install part of the application.
pub struct App {
    host: Arc<dyn Host + Send + Sync>,
    glue: Glue,
    token: String,
    busy: Arc<Busy>,
    shared: Arc<Mutex<Shared>>,
    /// Test seam: when set, starting a preview or run thread fails before a thread exists.
    fail_spawn: Arc<AtomicBool>,
}

/// Every code the install part can answer with (X12): the page carries plain words for
/// each of them, in Spanish and in English, plus its own `refused`, `busy`,
/// `internal-error` and `no-connection`. Kept here so the window's tests can pin the list.
pub const INSTALL_CODES: &[&str] = &[
    "refused",
    "busy",
    "internal-error",
    "no-connection",
    "consent-missing",
    "no-preview",
    "preview-stale",
    "nothing-chosen",
    "unknown-id",
    "unknown-distro",
    "other-program-distro",
    "registry-unreadable",
    "state-unreadable",
    "distro-changed",
    "cancelled",
    "nothing-offered",
    "no-privileges",
    "privileges-unknown",
    "removal-reported",
    "simulation-failed",
    "extra-third-party",
    "would-downgrade",
    "unknown-note",
    "bad-language",
    "console-refused",
    "closing",
];

impl App {
    /// Builds the install part over the real host, the busy place shared with the backup
    /// and the analysis (X8), and the window's glue.
    pub fn new(host: Arc<dyn Host + Send + Sync>, busy: Arc<Busy>, glue: Glue) -> Self {
        Self {
            host,
            glue,
            token: crate::backup_ui::token_of(),
            busy,
            shared: Arc::new(Mutex::new(Shared {
                phase: Phase::Idle,
                busy_claimed: false,
                cancel_pending: false,
                planning_cancel: None,
                closing: false,
            })),
            fail_spawn: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Test seam: makes the next thread starts fail without exhausting real threads.
    pub fn set_spawn_failure(&self, fail: bool) {
        self.fail_spawn.store(fail, Ordering::SeqCst);
    }

    /// True when the window may close now; an open terminal refuses it and the page says
    /// to go on in that window (X9). Accepting sets the closing flag under the same lock the
    /// starts take; a refusal leaves it false so the window keeps working.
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

    /// Answers one request. The read-only route needs no guard; the changing ones are POST,
    /// from the page's own origin, with the token and a bounded body (X12).
    pub fn reply(&self, request: Request) -> crate::Reply {
        let post_only =
            matches!(request.path, "/api/install/preview" | "/api/install/start" | "/api/install/cancel");
        match (request.method, request.path) {
            ("GET", "/api/install/state") => self.state_reply(),
            (_, path) if post_only && request.method == "POST" => self.post(path, &request),
            (_, _) if post_only => crate::Reply { status: 405, content_type: "text/plain; charset=utf-8", body: Vec::new() },
            _ => crate::Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Guards a changing request: the page's own origin and the per-process token, and a
    /// body no bigger than any request the page can make (X12, like the analysis).
    fn guarded(&self, request: &Request) -> Option<crate::Reply> {
        let origin_ok = match request.origin {
            Some(origin) => crate::backup_ui::own_origin(origin),
            // WebView2 may not pass the header on; the token alone proves the page, since
            // no other origin can read it.
            None => true,
        };
        if !origin_ok || request.token != Some(self.token.as_str()) || request.body.len() > BODY_LIMIT {
            return Some(json_reply(403, "{\"ok\":false,\"code\":\"refused\"}"));
        }
        None
    }

    fn post(&self, path: &str, request: &Request) -> crate::Reply {
        if let Some(refused) = self.guarded(request) {
            return refused;
        }
        let body = String::from_utf8_lossy(request.body);
        match path {
            "/api/install/preview" => self.post_preview(&body),
            "/api/install/start" => self.post_start(&body),
            "/api/install/cancel" => self.post_cancel(),
            _ => crate::Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }
}

impl App {
    /// Starts computing the preview of the chosen tools on its own thread (X2). The page
    /// sends a GUID, known ids and the consent for a stopped environment; refusals happen
    /// before anything runs at all, so no thread starts for a request that cannot run.
    fn post_preview(&self, body: &str) -> crate::Reply {
        let guid = json_string(body, "guid").unwrap_or_default();
        let ids = ids_of(body);
        let allow_start = json_true(body, "allowStart");
        if guid.trim().is_empty() {
            return json_code("unknown-distro");
        }
        if ids.is_empty() {
            return json_code("nothing-chosen");
        }
        if ids.iter().any(|id| !known_id(id)) {
            return json_code("unknown-id");
        }
        let cancel = Arc::new(Cancel::default());
        // Held until the phase is `Planning`, so two requests at once cannot start two jobs,
        // and a close accepted meanwhile is seen under the same install lock (R4-002).
        let mut state = lock(&self.shared);
        if state.closing {
            return json_code("closing");
        }
        if matches!(state.phase, Phase::Planning { .. } | Phase::Running { .. }) {
            return json_code("busy");
        }
        // One busy place with the backup and the analysis (X8): the claim, taken under this
        // lock, is the final arbiter.
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        let previous = std::mem::replace(&mut state.phase, Phase::Planning { started: (self.glue.now)() });
        let previous_cancel_pending = std::mem::replace(&mut state.cancel_pending, false);
        let previous_planning_cancel = std::mem::replace(&mut state.planning_cancel, Some(cancel.clone()));
        state.busy_claimed = true;
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let spawned = spawn_thread(&self.fail_spawn, "install-preview", move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                install::preview(&*host, &guid, &ids, allow_start, Limits::default(), &cancel)
            }));
            let next = match result {
                Ok(Ok(preview)) => Phase::Ready { preview: Box::new(preview) },
                // The engine's codes travel, its detail never does (X12); a panic is this
                // program's own failure.
                Ok(Err(error)) => Phase::Error { code: error.code.to_string() },
                Err(_) => Phase::Error { code: "internal-error".to_string() },
            };
            let mut state = lock(&shared);
            state.planning_cancel = None;
            // A cancel asked while the preview ran: whatever arrived is discarded (X2), and
            // the page returns to idle without a preview or an error.
            state.phase = if state.cancel_pending {
                state.cancel_pending = false;
                Phase::Idle
            } else {
                next
            };
            // Whatever the end of the preview, the busy place is free again (X8).
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
        });
        if spawned.is_err() {
            // R4-001: the thread never started. Put the phase and the busy place back and
            // answer internal-error; the window stays able to close and work.
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.cancel_pending = previous_cancel_pending;
            state.planning_cancel = previous_planning_cancel;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
    }

    /// Starts the run of the shown preview (X6, X7): the page sends the preview id it was
    /// shown, its consent tick and the language. Anything that does not repeat the shown
    /// preview exactly refuses before the terminal opens, and nothing runs (J8).
    fn post_start(&self, body: &str) -> crate::Reply {
        let guid = json_string(body, "guid").unwrap_or_default();
        let ids = ids_of(body);
        let preview_id = json_string(body, "previewId").unwrap_or_default();
        let lang = json_string(body, "lang").unwrap_or_default();
        let allow_start = json_true(body, "allowStart");
        if guid.trim().is_empty() {
            return json_code("unknown-distro");
        }
        if ids.is_empty() {
            return json_code("nothing-chosen");
        }
        if ids.iter().any(|id| !known_id(id)) {
            return json_code("unknown-id");
        }
        // The engine's script only speaks es or en; refused before anything runs.
        if lang != "es" && lang != "en" {
            return json_code("bad-language");
        }
        // The consent tick is the only consent (X6): without it, nothing starts.
        if !json_true(body, "consent") {
            return json_code("consent-missing");
        }
        // Held until the phase is `Running`, so two requests at once cannot start two runs,
        // and an accepted close is seen under the same install lock (R4-002).
        let mut state = lock(&self.shared);
        if state.closing {
            return json_code("closing");
        }
        let shown = match &state.phase {
            Phase::Ready { preview } => preview.id.clone(),
            Phase::Planning { .. } | Phase::Running { .. } => return json_code("busy"),
            _ => return json_code("no-preview"),
        };
        // The consent is bound to this preview id (X6): another id refuses and starts
        // nothing, and the shown preview stays for its own id.
        if preview_id != shown {
            return json_code("preview-stale");
        }
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        state.busy_claimed = true;
        let previous_cancel_pending = std::mem::replace(&mut state.cancel_pending, false);
        let started = (self.glue.now)();
        let previous = std::mem::replace(&mut state.phase, Phase::Running { started, close_requested: false });
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let glue_now = self.glue.now.clone();
        let notify = self.glue.notify.clone();
        let spawned = spawn_thread(&self.fail_spawn, "install-run", move || {
            // The application never cancels an installation that has started (J10): the
            // cancel handed to the engine is one that is never cancelled, so the engine's
            // own pre-console refusals still work but nothing here pulls it.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                install_run::run(&*host, &preview_id, &guid, &ids, &lang, allow_start, Limits::default(), &Cancel::default())
            }));
            // Success is only said when the run ended well AND every attempted tool is
            // installed (X10); anything else, including a refusal or a panic, did not
            // finish (X11).
            let end = match &result {
                Ok(Ok(outcome)) => {
                    if outcome.reason == Reason::Done
                        && outcome.tools.iter().all(|tool| tool.outcome == ToolOutcome::Installed)
                    {
                        RunEnd::Done
                    } else {
                        RunEnd::Failed
                    }
                }
                _ => RunEnd::Failed,
            };
            let elapsed = (glue_now)().saturating_duration_since(started).as_secs();
            let next = match result {
                Ok(Ok(outcome)) => Phase::Finished { result: Box::new(outcome), elapsed },
                Ok(Err(error)) => Phase::Error { code: error.code.to_string() },
                // A panic must end as an error, never as a stuck "running".
                Err(_) => Phase::Error { code: "internal-error".to_string() },
            };
            let mut state = lock(&shared);
            state.phase = next;
            // Whatever the end of the run, the busy place is free again (X8); then the lock
            // is dropped before the notification: the callback may take as long as it likes
            // and must never deadlock the page's polls (X11).
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
            drop(state);
            // A panic in the callback must not change the end, which the state already
            // shows (X11).
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| notify(end, &lang)));
        });
        if spawned.is_err() {
            // R4-001: no thread started, so nothing opened and no notification is due. Put
            // the shown preview and the busy place back; the window can close and work.
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.cancel_pending = previous_cancel_pending;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
    }

    /// Cancels the preview while it is computed (X2) or discards the shown preview with its
    /// consent (X6). While the terminal is open there is nothing to cancel here: the
    /// application never ends an installation that has started (X9, J10), and the user
    /// goes on in that window.
    fn post_cancel(&self) -> crate::Reply {
        let mut state = lock(&self.shared);
        match &state.phase {
            Phase::Planning { .. } => {
                state.cancel_pending = true;
                if let Some(cancel) = &state.planning_cancel {
                    cancel.cancel();
                }
            }
            Phase::Ready { .. } | Phase::Finished { .. } | Phase::Error { .. } => state.phase = Phase::Idle,
            Phase::Running { .. } | Phase::Idle => {}
        }
        ok_json()
    }

    /// The whole state for the page's poll: the phase, the elapsed seconds, whether closing
    /// was refused, the shown preview or the result whole, and the code of an end (X12).
    fn state_reply(&self) -> crate::Reply {
        let mut out = String::from("{\"token\":");
        write_json_string(&mut out, &self.token);
        let state = lock(&self.shared);
        let (phase, elapsed, close_requested) = match &state.phase {
            Phase::Idle => ("idle", 0, false),
            Phase::Planning { started } => {
                ("planning", (self.glue.now)().saturating_duration_since(*started).as_secs(), false)
            }
            Phase::Ready { .. } => ("ready", 0, false),
            Phase::Running { started, close_requested } => {
                ("running", (self.glue.now)().saturating_duration_since(*started).as_secs(), *close_requested)
            }
            Phase::Finished { elapsed, .. } => ("finished", *elapsed, false),
            Phase::Error { .. } => ("error", 0, false),
        };
        let _ = write!(out, ",\"phase\":\"{phase}\",\"elapsed\":{elapsed},\"closeRequested\":{close_requested}");
        // The three answer fields are always there, null when they have nothing to say, so
        // the page reads one shape whatever the phase (like the backup's state).
        let mut preview_json = None;
        let mut result_json = None;
        let mut error_json = None;
        match &state.phase {
            Phase::Ready { preview } => {
                // The engine's own JSON, whole: facts, counts, notes and the preview id the
                // page sends back (X3, X12). It carries no paths and no raw apt text.
                preview_json = Some(preview.to_json());
            }
            Phase::Finished { result, .. } => {
                result_json = Some(result.to_json());
            }
            Phase::Error { code } => {
                let mut code_json = String::from("{\"code\":");
                write_json_string(&mut code_json, code);
                code_json.push('}');
                error_json = Some(code_json);
            }
            _ => {}
        }
        out.push_str(",\"preview\":");
        match preview_json {
            Some(json) => out.push_str(&json),
            None => out.push_str("null"),
        }
        out.push_str(",\"result\":");
        match result_json {
            Some(json) => out.push_str(&json),
            None => out.push_str("null"),
        }
        out.push_str(",\"error\":");
        match error_json {
            Some(json) => out.push_str(&json),
            None => out.push_str("null"),
        }
        out.push('}');
        json_reply(200, &out)
    }
}
