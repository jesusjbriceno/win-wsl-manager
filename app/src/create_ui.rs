//! The creation part of the window (T5c, S10, S14): backend only, with no page yet. Preview
//! and execution are decided here and tested on any system against a fake host; the Windows
//! glue (`window.rs`) injects the embedded guest bytes and the engine's normal host journal
//! folder and shares the busy place and close handling.
//!
//! `GET /api/create/state` is read-only and needs no guard. `POST /api/create/preview`,
//! `POST /api/create/start` and `POST /api/create/cancel` are guarded like the install part:
//! the page's own origin (or none, since WebView2 may omit it), the per-process token and a
//! bounded body. The preview body is exactly one JSON object with one `name` string; the start
//! body is exactly one with one `planId` string. Any extra or duplicate key, nested value,
//! malformed JSON, malformed escape or trailing data is refused before the busy place, the
//! host or the state is touched. The profile is always `wsl-base` and the release is always
//! `Ubuntu 26.04` (`provision::RELEASE`). Names are validated before anything probes the host.
//!
//! The preview runs on its own thread through `host::preview_windows` and stores only safe
//! structured facts derived from `Preparation`: the plan id, name, fixed profile and release,
//! status and blocked flag, problem and warning codes (never their raw host detail),
//! `replanAfter`, and each step's id with its administrator, restart and interactive facts.
//! Commands, file contents, host paths and error messages never travel to the page.
//!
//! `start` runs only when the shown preview is ready, unblocked and has exactly the sent
//! `planId`, consumes it so one consent starts one run, and refuses before Busy or state
//! changes with `no-preview`, `preview-blocked`, `preview-stale`, `busy`, `closing`,
//! `no-state-folder` or `unfinished-run` (also from the engine). It calls `Executor::apply_windows` with the stored
//! name, fixed profile and plan id, the injected guest bytes and the injected journal folder —
//! never apply, resume, close or remove. The run lives on its own thread; the state shows
//! `running` with per-step progress from `Event`, then `finished` with the run id, `RunState`
//! and stable code, or `error` with a stable code. A panic or a thread that cannot start ends
//! safely and releases the busy place. `cancel` only sets the engine's between-steps cancel and
//! reports that the request was accepted. Closing the window is refused while a creation runs.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{preview_windows, Event, Executor, Host, RunState};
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

/// One step of the run, updated from the executor's `Event`s.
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
    /// The consented plan is running on its own thread; progress comes from its events.
    Running {
        progress: Vec<StepProgress>,
        cancel: Arc<Cancel>,
        close_requested: bool,
    },
    /// The run ended (or the engine refused after creating a run); stable facts only.
    Finished {
        run: Option<String>,
        state: Option<RunState>,
        code: Option<String>,
    },
    /// The preview or the run could not be computed; only the code travels.
    Error { code: String },
}

struct Shared {
    phase: Phase,
    /// True while this part holds the shared busy place; the work thread releases it.
    busy_claimed: bool,
    /// True once the window has accepted closing: a start or preview arriving later is
    /// refused with `closing`. A refusal never sets it, and a later refusing part withdraws it.
    closing: bool,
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
            shared: Arc::new(Mutex::new(Shared { phase: Phase::Idle, busy_claimed: false, closing: false })),
            guest,
            journal,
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

    /// Answers one request. State is read-only; preview, start and cancel are POST only,
    /// guarded like install.
    pub fn reply(&self, request: Request) -> crate::Reply {
        let post_only = matches!(
            request.path,
            "/api/create/preview" | "/api/create/start" | "/api/create/cancel"
        );
        match (request.method, request.path) {
            ("GET", "/api/create/state") => self.state_reply(),
            (_, path) if post_only && request.method == "POST" => match path {
                "/api/create/preview" => self.post_preview(&request),
                "/api/create/start" => self.post_start(&request),
                "/api/create/cancel" => self.post_cancel(&request),
                _ => unreachable!(),
            },
            (_, _) if post_only => crate::Reply {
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
        if state.closing {
            return json_code("closing");
        }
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

    /// Starts the run of the shown, unblocked preview with exactly its `planId`; the
    /// preview is consumed so one consent starts one run. Every refusal happens before Busy,
    /// the state or the host is touched.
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
        let mut state = lock(&self.shared);
        if state.closing {
            return json_code("closing");
        }
        let (name, progress) = match &state.phase {
            Phase::Planning | Phase::Running { .. } => return json_code("busy"),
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
        let Some(journal) = self.journal.clone() else {
            return json_code("no-state-folder");
        };
        // An unsettled run blocks a new apply (D12); the check happens before Busy or state.
        let runs = match Executor::open(&journal).and_then(|executor| executor.runs()) {
            Ok(runs) => runs,
            Err(error) => return json_code(error.code),
        };
        if runs.iter().any(|run| {
            matches!(
                run.state,
                RunState::Interrupted | RunState::Uncertain | RunState::PendingRestart | RunState::RemovalIncomplete
            )
        }) {
            return json_code("unfinished-run");
        }
        let before_ids: Vec<String> = runs.into_iter().map(|run| run.id).collect();
        if !self.busy.claim(BUSY_OWNER) {
            return json_code("busy");
        }
        let cancel = Arc::new(Cancel::default());
        let previous = std::mem::replace(
            &mut state.phase,
            Phase::Running { progress, cancel: cancel.clone(), close_requested: false },
        );
        state.busy_claimed = true;
        drop(state);
        let host = self.host.clone();
        let shared = self.shared.clone();
        let busy = self.busy.clone();
        let guest = self.guest.clone();
        let apply_gate = self
            .apply_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let spawned = spawn_thread(&self.fail_spawn, "create-run", move || {
            if let Some(gate) = apply_gate {
                gate.0.store(true, Ordering::SeqCst);
                let start = Instant::now();
                while !gate.1.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let executor = Executor::open(&journal)?;
                let mut observe = |event: &Event| record_event(&shared, event);
                executor.apply_windows(
                    &*host,
                    &Catalog::builtin(),
                    PROFILE,
                    &name,
                    &plan_id,
                    &guest,
                    &cancel,
                    &mut observe,
                )
            }));
            let next = match result {
                Ok(Ok(outcome)) => {
                    let code = outcome.problems.first().map(|problem| problem.code.clone());
                    Phase::Finished { run: outcome.run, state: Some(outcome.state), code }
                }
                Ok(Err(error)) => {
                    // Refusals that create no run (including the engine's own unfinished-run
                    // refusal) keep their stable code; execution failures may name the run
                    // created before the failure with its durable state.
                    let created = if error.code == "unfinished-run" {
                        None
                    } else {
                        Executor::open(&journal).ok().and_then(|executor| executor.runs().ok()).and_then(|runs| {
                            runs.into_iter().rev().find(|run| !before_ids.contains(&run.id))
                        })
                    };
                    match created {
                        Some(run) => Phase::Finished {
                            run: Some(run.id),
                            state: Some(run.state),
                            code: Some(error.code.to_string()),
                        },
                        None => Phase::Error { code: error.code.to_string() },
                    }
                }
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
            let mut state = lock(&self.shared);
            state.phase = previous;
            state.busy_claimed = false;
            drop(state);
            self.busy.release(BUSY_OWNER);
            return json_code("internal-error");
        }
        ok_json()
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
            Phase::Running { progress, .. } => {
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
            Phase::Finished { run, state, code } => {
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
