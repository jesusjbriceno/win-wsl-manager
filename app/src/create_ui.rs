//! The read-only creation preview of the window (T5c, S10, S14): backend only, with no page
//! and no execution. Everything that can be decided lives here and is tested on any system
//! against a fake host; the Windows glue (`window.rs`) only shares the busy place and routes
//! this part's requests.
//!
//! `GET /api/create/state` is read-only and needs no guard. `POST /api/create/preview` is
//! guarded like the install part: the page's own origin (or none, since WebView2 may omit it),
//! the per-process token and a bounded body. The body must be exactly one JSON object with
//! one `name` string: any extra or duplicate key, nested value, malformed JSON or trailing
//! data is refused before the busy place or a probe is touched. The profile is always
//! `wsl-base` and the release is always `Ubuntu 26.04` (`provision::RELEASE`). Names are
//! validated before anything probes the host. The preview runs on its own thread through
//! `host::preview_windows`, never through the executor, so it can neither start, apply nor
//! remove anything and never asks for credentials.
//!
//! A preview is stored only as safe structured facts derived from `Preparation`: the plan id,
//! name, fixed profile and release, status and blocked flag, problem and warning codes (never
//! their raw host detail), `replanAfter`, and each step's id with its administrator, restart
//! and interactive facts. Commands, file contents, host paths and error messages never travel
//! to the page. Only one preview runs at a time, on the shared `Busy` place; a new request
//! replaces any shown preview, a panic ends as `internal-error`, and a thread that cannot
//! start restores the previous state and releases the busy place.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use win_wsl_manager_engine::host::{preview_windows, Host};
use win_wsl_manager_engine::plan::Catalog;
use win_wsl_manager_engine::provision::{self, Preparation};

use crate::backup_ui::{json_code, json_reply, ok_json, write_json_string, Request};
use crate::Busy;

/// The owner name of this part inside the shared busy place.
const BUSY_OWNER: &str = "create";

/// The only profile this preview plans. Fixed here, never taken from the page.
const PROFILE: &str = "wsl-base";

/// The largest body this part reads: the page sends only a distro name, a few dozen bytes.
const BODY_LIMIT: usize = 8192;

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

/// What the creation preview is doing right now.
enum Phase {
    /// Nothing shown yet, or the last preview was replaced and has not finished.
    Idle,
    /// A preview is being computed on its own thread.
    Planning,
    /// A preview is shown; its `blocked` flag and codes tell warnings from blockers.
    Ready { preview: Box<Preview> },
    /// The preview could not be computed or the host refused it; only the code travels.
    Error { code: String },
}

struct Shared {
    phase: Phase,
    /// True while this part holds the shared busy place; the preview thread releases it.
    busy_claimed: bool,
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
    let bytes = text.as_bytes();
    let mut at = 0;
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b'{') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    if parse_string(text, &mut at)? != "name" {
        return None;
    }
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b':') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    let name = parse_string(text, &mut at)?;
    skip_ws(bytes, &mut at);
    if bytes.get(at).copied() != Some(b'}') {
        return None;
    }
    at += 1;
    skip_ws(bytes, &mut at);
    (at == bytes.len()).then_some(name)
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
    /// Test seam: when set, starting a preview thread fails before a thread exists.
    fail_spawn: Arc<AtomicBool>,
}

impl App {
    /// Builds the creation preview part over the host and the busy place shared with the
    /// backup, the analysis and the install.
    pub fn new(host: Arc<dyn Host + Send + Sync>, busy: Arc<Busy>) -> Self {
        Self {
            host,
            token: crate::backup_ui::token_of(),
            busy,
            shared: Arc::new(Mutex::new(Shared { phase: Phase::Idle, busy_claimed: false })),
            fail_spawn: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Test seam: makes the next thread start fail without exhausting real threads.
    pub fn set_spawn_failure(&self, fail: bool) {
        self.fail_spawn.store(fail, Ordering::SeqCst);
    }

    /// Answers one request. State is read-only; preview is POST only, guarded like install.
    pub fn reply(&self, request: Request) -> crate::Reply {
        match (request.method, request.path) {
            ("GET", "/api/create/state") => self.state_reply(),
            ("POST", "/api/create/preview") => self.post_preview(&request),
            (_, "/api/create/preview") => crate::Reply {
                status: 405,
                content_type: "text/plain; charset=utf-8",
                body: Vec::new(),
            },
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
        if matches!(state.phase, Phase::Planning) {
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
                Ok(Err(error)) => Phase::Error { code: error.code },
                Err(_) => Phase::Error { code: "internal-error".to_string() },
            };
            let mut state = lock(&shared);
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

    fn state_reply(&self) -> crate::Reply {
        let mut out = String::from("{\"token\":");
        write_json_string(&mut out, &self.token);
        let state = lock(&self.shared);
        match &state.phase {
            Phase::Idle => out.push_str(",\"phase\":\"idle\""),
            Phase::Planning => out.push_str(",\"phase\":\"planning\""),
            Phase::Ready { .. } => out.push_str(",\"phase\":\"ready\""),
            Phase::Error { .. } => out.push_str(",\"phase\":\"error\""),
        }
        out.push_str(",\"preview\":");
        match &state.phase {
            Phase::Ready { preview } => out.push_str(&preview.to_json()),
            _ => out.push_str("null"),
        }
        out.push_str(",\"error\":");
        match &state.phase {
            Phase::Error { code } => {
                out.push_str("{\"code\":");
                write_json_string(&mut out, code);
                out.push('}');
            }
            _ => out.push_str("null"),
        }
        out.push('}');
        json_reply(200, &out)
    }
}
