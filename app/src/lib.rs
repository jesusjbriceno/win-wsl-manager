//! What the window can ask for. Everything is embedded in the executable. The answers here are
//! read-only; the two changing parts live in [`backup_ui`] (the copy of every distro) and
//! [`analysis_ui`] (the read-only analysis of one distro), and share one busy place.

use std::sync::{Arc, Mutex, MutexGuard};

use win_wsl_manager_engine::host::{detect_host, Host};

pub mod analysis_ui;
pub mod backup_ui;

/// The one busy place shared by the backup and the analysis (W6): a request claims it under
/// one lock, so two requests that arrive at the same moment cannot both start. Each changing
/// part also keeps its own phase, but the claim is the final arbiter across both parts.
pub struct Busy {
    owner: Mutex<Option<&'static str>>,
}

impl Busy {
    /// A busy place of its own, for whoever builds the parts separately (tests).
    pub fn new() -> Self {
        Self { owner: Mutex::new(None) }
    }

    /// One busy place shared by every part of the window (W6).
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Claims the busy place for `owner`; false when another part holds it. A poisoned lock
    /// must not take the window down with it.
    pub fn claim(&self, owner: &'static str) -> bool {
        let mut slot = self.lock();
        if slot.is_some() {
            return false;
        }
        *slot = Some(owner);
        true
    }

    /// Releases the busy place, but only when `owner` holds it: a stray release from another
    /// part must never free someone else's place (W6).
    pub fn release(&self, owner: &'static str) {
        let mut slot = self.lock();
        if *slot == Some(owner) {
            *slot = None;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<&'static str>> {
        self.owner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The page may only load what the executable embeds.
pub const CONTENT_POLICY: &str =
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'";

#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl Reply {
    fn ok(content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self { status: 200, content_type, body: body.into() }
    }
}

/// Answers one request of the page. `/api/inventory` runs the read-only detection, which takes a
/// few seconds, so it must not be called from the thread that draws the window.
pub fn reply(host: &dyn Host, method: &str, path: &str) -> Reply {
    if method != "GET" {
        return Reply { status: 405, content_type: "text/plain; charset=utf-8", body: Vec::new() };
    }
    match path {
        "/" => Reply::ok("text/html; charset=utf-8", include_str!("../ui/index.html")),
        "/styles.css" => Reply::ok("text/css; charset=utf-8", include_str!("../ui/styles.css")),
        "/app.js" => Reply::ok("text/javascript; charset=utf-8", include_str!("../ui/app.js")),
        "/app-icon.svg" => Reply::ok("image/svg+xml", include_str!("../assets/app-icon.svg")),
        "/api/inventory" => Reply::ok("application/json; charset=utf-8", detect_host(host).to_json()),
        _ => Reply { status: 404, content_type: "text/plain; charset=utf-8", body: Vec::new() },
    }
}
