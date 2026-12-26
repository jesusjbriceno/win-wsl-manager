//! What the window can ask for. Everything is embedded in the executable. The answers here are
//! read-only; the only action, backing up every distro, lives in [`backup_ui`].

use win_wsl_manager_engine::host::{detect_host, Host};

pub mod backup_ui;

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
