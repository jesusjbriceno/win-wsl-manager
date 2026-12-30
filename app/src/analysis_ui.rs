//! The state machine and the routes of the analysis part of the page (T5a window part,
//! W1-W8). Everything that can be decided lives here and is tested on any system against a
//! fake host; the Windows glue (`window.rs`) only brings the thread that draws the window.
//!
//! The engine is not changed here: `win_wsl_manager_engine::analysis` owns the component
//! groups, the read-only script and every fact; this module only carries requests between the
//! page and it, and gives the page its answers. The page polls [`App::reply`] with
//! `GET /api/analysis/state`; anything that changes something is a `POST`, refused unless it
//! comes from the page's own origin with the per-process token (W7, like the backup). The
//! page sends only a GUID, component ids it was shown, and the consent for a stopped
//! environment (W4, W7) — never names, never paths. The analysis lives on its own thread, one
//! at a time, and never together with the backup or its preparation: both parts claim one
//! busy place, decided under one lock, so two requests at the same moment cannot both start
//! (W6). A panic ends as an error, never as a stuck "checking" (W6). An error's detail never
//! travels to the page: only the code, whose plain words live in the page (W7).

use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use win_wsl_manager_engine::analysis::{self, Analysis, Limits};
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::Host;

use crate::backup_ui::{json_code, json_reply, json_string, json_true, ok_json, write_json_string, Request};
use crate::Busy;

/// The owner name of this part inside the shared busy place (W6).
const BUSY_OWNER: &str = "analysis";

/// The largest body this part reads: the page sends a GUID, some component ids and one flag,
/// which is a few hundred bytes. Anything bigger is refused and nothing starts (W7).
const BODY_LIMIT: usize = 8192;

/// What the analysis part is doing right now.
enum Phase {
    /// Nothing started, or the last analysis is over and a new one may start.
    Idle,
    /// An analysis runs on its own thread, one at a time (W6).
    Checking { cancel: Arc<Cancel>, guid: String },
    /// The analysis ended; the page shows the result per component (W5).
    Done { result: Box<Analysis> },
    /// The analysis was refused; the page shows the code's plain words (W7). The engine's
    /// detail never travels to the page: only the code (W7).
    Error { code: String },
}

/// The whole analysis state of the process, shared by the page's requests and the thread.
struct Shared {
    phase: Phase,
    /// True while this part holds the shared busy place (W6); the thread that ends the
    /// analysis releases it, whatever the end.
    busy_claimed: bool,
    /// Cancel was asked while the analysis ran: whatever arrives is discarded and the page
    /// returns to idle without a result or an error (W6, like the backup's preparation).
    cancel_pending: bool,
}

/// The state is replaced whole, so a thread that panicked while holding it left it valid; a
/// poisoned lock must not take the window down with it.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The analysis part of the application.
pub struct App {
    host: Arc<dyn Host + Send + Sync>,
    token: String,
    busy: Arc<Busy>,
    shared: Arc<Mutex<Shared>>,
}

impl App {
    /// Builds the analysis part over the real host and the busy place shared with the backup
    /// (W6). The window builds both parts with the same one.
    pub fn new(host: Arc<dyn Host + Send + Sync>, busy: Arc<Busy>) -> Self {
        Self { host, token: crate::backup_ui::token_of(), busy, shared: Arc::new(Mutex::new(Shared { phase: Phase::Idle, busy_claimed: false, cancel_pending: false })) }
    }

    /// Answers one request. The read-only routes need no guard; the changing ones are POST,
    /// from the page's own origin, with the token (W7).
    pub fn reply(&self, request: Request) -> crate::Reply {
        let post_only = matches!(request.path, "/api/analysis/start" | "/api/analysis/cancel");
        match (request.method, request.path) {
            ("GET", "/api/analysis/state") => self.state_reply(),
            ("GET", "/api/analysis/environments") => self.environments_reply(),
            (_, path) if post_only && request.method == "POST" => self.post(path, &request),
            (_, _) if post_only => crate::Reply {
                status: 405,
                content_type: "text/plain; charset=utf-8",
                body: Vec::new(),
            },
            _ => crate::Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Guards a changing request: the page's own origin and the per-process token, and a body
    /// no bigger than any request the page can make (W7).
    fn guarded(&self, request: &Request) -> Option<crate::Reply> {
        let origin_ok = match request.origin {
            Some(origin) => crate::backup_ui::own_origin(origin),
            // WebView2 may not pass the header on; the token alone proves the page, since no
            // other origin can read it.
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
        match path {
            "/api/analysis/start" => self.post_start(&String::from_utf8_lossy(request.body)),
            "/api/analysis/cancel" => self.post_cancel(),
            _ => crate::Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
        }
    }

    /// Starts the analysis of the chosen environment, on its own thread, one at a time (W6).
    /// The consent for a stopped environment travels with this one request for this one GUID
    /// (W4); nothing is stored, so the next request asks again.
    fn post_start(&self, body: &str) -> crate::Reply {
        let guid = json_string(body, "guid").unwrap_or_default();
        let ids = ids_of(body);
        let allow_start = json_true(body, "allowStart");
        // Refused before anything runs at all, on the page's own words (E1, N3, W7): the
        // engine would say the same, but here no thread starts for a request that cannot run.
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
        // Held until the phase is `Checking`, so two requests at once cannot start two runs.
        let mut state = lock(&self.shared);
        if matches!(state.phase, Phase::Checking { .. }) {
            return json_code("busy");
        }
        // One busy place with the backup (W6): the claim, taken under this lock, is the final
        // arbiter, so two requests at the same moment cannot both start.
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        state.phase = Phase::Checking { cancel: cancel.clone(), guid: guid.trim().to_string() };
        state.busy_claimed = true;
        state.cancel_pending = false;
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                analysis::analyse(&*host, &guid, &ids, allow_start, Limits::default(), &cancel)
            }));
            let next = match result {
                Ok(Ok(analysis)) => Phase::Done { result: Box::new(analysis) },
                // The engine's codes travel, its detail never does (W7); a panic is this
                // program's own failure (W6).
                Ok(Err(error)) => Phase::Error { code: error.code.to_string() },
                Err(_) => Phase::Error { code: "internal-error".to_string() },
            };
            let mut state = lock(&shared);
            // A cancel asked while the analysis ran: whatever arrived is discarded (W6).
            state.phase = if state.cancel_pending { Phase::Idle } else { next };
            state.cancel_pending = false;
            // Whatever the end of the analysis, the busy place is free again (W6).
            if state.busy_claimed {
                state.busy_claimed = false;
                busy.release(BUSY_OWNER);
            }
        });
        ok_json()
    }

    /// Cancels the running analysis (W6): the thread ends as if it had never answered, and
    /// the page returns to idle without a result or an error. With nothing running, cancel
    /// only clears a shown result or error, like going back.
    fn post_cancel(&self) -> crate::Reply {
        let mut state = lock(&self.shared);
        let cancel = match &state.phase {
            Phase::Checking { cancel, .. } => cancel.clone(),
            _ => {
                state.phase = Phase::Idle;
                return ok_json();
            }
        };
        state.cancel_pending = true;
        cancel.cancel();
        ok_json()
    }

    /// The environments the page may offer, with their GUIDs (W2): the chooser needs them,
    /// and the page sends back only a GUID (W7). The distros of other programs are marked, so
    /// the page keeps them apart (N2). An unreadable registry is said, never guessed; a panic
    /// in the read is an unreadable answer, not a crash.
    fn environments_reply(&self) -> crate::Reply {
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.host.registered()));
        let mut out = String::from("{\"ok\":true,\"unreadable\":");
        let entries = match read {
            Ok(Ok(entries)) => entries,
            _ => {
                out.push_str("true,\"environments\":[]}");
                return json_reply(200, &out);
            }
        };
        out.push_str("false,\"environments\":[");
        for (index, entry) in entries.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"guid\":");
            write_json_string(&mut out, &entry.guid);
            out.push_str(",\"name\":");
            write_json_string(&mut out, &entry.name);
            let _ = write!(out, ",\"other\":{}}}", analysis::other_program(&entry.name));
        }
        out.push_str("]}");
        json_reply(200, &out)
    }

    fn state_reply(&self) -> crate::Reply {
        let mut out = String::from("{\"token\":");
        write_json_string(&mut out, &self.token);
        let state = lock(&self.shared);
        match &state.phase {
            Phase::Idle => {
                out.push_str(",\"phase\":\"idle\"");
                write_common(&mut out);
                out.push_str(",\"result\":null,\"error\":null}");
            }
            Phase::Checking { guid, .. } => {
                out.push_str(",\"phase\":\"checking\"");
                write_common(&mut out);
                out.push_str(",\"result\":null,\"error\":null,\"checking\":");
                write_json_string(&mut out, guid);
                out.push('}');
            }
            Phase::Done { result } => {
                out.push_str(",\"phase\":\"done\"");
                write_common(&mut out);
                out.push_str(",\"result\":");
                out.push_str(&result.to_json());
                out.push_str(",\"error\":null}");
            }
            Phase::Error { code } => {
                out.push_str(",\"phase\":\"error\"");
                write_common(&mut out);
                out.push_str(",\"result\":null,\"error\":{\"code\":");
                write_json_string(&mut out, code);
                out.push_str("}}");
            }
        }
        json_reply(200, &out)
    }
}

/// The fields every state carries: the component groups the page ticks (W2), with the
/// engine's own ids, defaults and order. The page maps the ids to plain words; it sends only
/// ids back (N3, W7).
fn write_common(out: &mut String) {
    out.push_str(",\"groups\":[");
    for (index, group) in analysis::groups().iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"id\":");
        write_json_string(out, group.id);
        let _ = write!(out, ",\"default\":{},\"tools\":[", group.default);
        for (position, tool) in group.tools.iter().enumerate() {
            if position > 0 {
                out.push(',');
            }
            write_json_string(out, tool);
        }
        out.push_str("]}");
    }
    out.push(']');
}

/// True when the page asked for a component the engine knows (N3): the list lives in the
/// engine, and this only asks it. Shared with the install part, whose page sends the same
/// kind of ids (X1).
pub(crate) fn known_id(id: &str) -> bool {
    analysis::groups().iter().any(|group| group.tools.contains(&id))
}

/// The component ids of the page's request, in order, deduplicated: a repeated id asks for
/// one component, never for two answers of it (E1, like the engine's own refusal of a
/// list). Shared with the install part (X1).
pub(crate) fn ids_of(body: &str) -> Vec<String> {
    let needle = "\"ids\":";
    let Some(at) = body.find(needle) else { return Vec::new() };
    let Some(rest) = body[at + needle.len()..].trim_start().strip_prefix('[') else { return Vec::new() };
    let mut ids = Vec::new();
    let mut chars = rest.chars();
    while let Some(character) = chars.next() {
        match character {
            '"' => {
                let mut value = String::new();
                loop {
                    let Some(character) = chars.next() else { return Vec::new() };
                    match character {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('"') => value.push('"'),
                            Some('\\') => value.push('\\'),
                            Some('/') => value.push('/'),
                            _ => return Vec::new(),
                        },
                        other => value.push(other),
                    }
                }
                if !ids.contains(&value) {
                    ids.push(value);
                }
            }
            ']' => return ids,
            other if other.is_whitespace() || other == ',' => {}
            _ => return Vec::new(),
        }
    }
    ids
}

/// The engine's answer codes this part can pass on (W7): the page carries plain words for
/// each of them, in Spanish and in English, plus its own `refused`, `busy` and
/// `internal-error`. Kept here so the window's tests can pin the list.
pub const ANALYSIS_CODES: &[&str] = &[
    "refused",
    "busy",
    "internal-error",
    "no-connection",
    "nothing-chosen",
    "unknown-id",
    "unknown-distro",
    "registry-unreadable",
    "state-unreadable",
    "distro-changed",
    "cancelled",
];
