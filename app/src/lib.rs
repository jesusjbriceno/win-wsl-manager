//! What the window can ask for. Everything is embedded in the executable. The answers here are
//! read-only; the other parts live in [`backup_ui`] (the copy of every distro),
//! [`analysis_ui`] (the read-only analysis of one distro), [`install_ui`] (installing what is
//! missing, in the user's own terminal) and [`create_ui`] (the preview and consented run of a
//! new distro), and share one busy place.

use std::sync::{Arc, Mutex, MutexGuard};

use win_wsl_manager_engine::host::{detect_host, Host};

use crate::backup_ui::RunEnd;

pub mod analysis_ui;
pub mod backup_ui;
pub mod create_ui;
#[cfg(windows)]
pub mod embedded_guest;
pub mod install_ui;

/// The one busy place shared by the four parts — the backup, the analysis, the install and
/// the creation part (W6, X8): a request claims it under one lock, so two requests that arrive
/// at the same moment cannot both start. Each part also keeps its own phase, but the claim is
/// the final arbiter across all four.
pub struct Busy {
    owner: Mutex<Option<&'static str>>,
}

impl Busy {
    /// A busy place of its own, for whoever builds the parts separately (tests).
    pub fn new() -> Self {
        Self { owner: Mutex::new(None) }
    }

    /// One busy place shared by the four parts of the window: backup, analysis, install and
    /// creation (W6, X8).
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

/// Which changing part ended, for the notification's own words (V9b, X11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Backup,
    Install,
}

/// The notification's plain words: only how the run ended, in the page's language, for the
/// backup or the install. Exhaustive over every combination: a wildcard could call itself.
/// No distro names, no paths, no WSL messages travel with them (V9c).
pub fn balloon_text(notice: Notice, end: RunEnd, lang: &str) -> (&'static str, &'static str) {
    let spanish = lang == "es";
    match (notice, end, spanish) {
        (Notice::Backup, RunEnd::Done, true) => ("Copia de seguridad", "La copia de seguridad terminó bien."),
        (Notice::Backup, RunEnd::Cancelled, true) => ("Copia de seguridad", "La copia de seguridad se canceló."),
        (Notice::Backup, RunEnd::Failed, true) => ("Copia de seguridad", "La copia de seguridad no terminó."),
        (Notice::Backup, RunEnd::Done, false) => ("Backup", "The backup finished well."),
        (Notice::Backup, RunEnd::Cancelled, false) => ("Backup", "The backup was cancelled."),
        (Notice::Backup, RunEnd::Failed, false) => ("Backup", "The backup did not finish."),
        (Notice::Install, RunEnd::Done, true) => ("Instalación", "La instalación terminó bien."),
        (Notice::Install, RunEnd::Cancelled, true) => ("Instalación", "La instalación no terminó."),
        (Notice::Install, RunEnd::Failed, true) => ("Instalación", "La instalación no terminó."),
        (Notice::Install, RunEnd::Done, false) => ("Install", "The installation finished well."),
        (Notice::Install, RunEnd::Cancelled, false) => ("Install", "The installation did not finish."),
        (Notice::Install, RunEnd::Failed, false) => ("Install", "The installation did not finish."),
    }
}

/// How a creation run ended, for the creation notification's five plain endings (L172.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreationEnding {
    Created,
    PlatformReady,
    RestartNeeded,
    Cancelled,
    NotFinished,
}

/// The creation notification's plain words, in the page's language. The match is exhaustive:
/// a wildcard could call an unknown ending finished (L172.2). No names, paths or codes travel.
pub fn creation_balloon_text(ending: CreationEnding, lang: &str) -> (&'static str, &'static str) {
    let spanish = lang == "es";
    match (ending, spanish) {
        (CreationEnding::Created, true) => ("Creación", "El entorno nuevo está listo."),
        (CreationEnding::PlatformReady, true) => {
            ("Creación", "WSL2 está listo. Falta crear el entorno: vuelve a la aplicación.")
        }
        (CreationEnding::RestartNeeded, true) => ("Creación", "Falta reiniciar Windows para seguir."),
        (CreationEnding::Cancelled, true) => ("Creación", "La creación se canceló."),
        (CreationEnding::NotFinished, true) => {
            ("Creación", "La creación no terminó. Abre la aplicación para ver qué pasó.")
        }
        (CreationEnding::Created, false) => ("Creation", "The new environment is ready."),
        (CreationEnding::PlatformReady, false) => (
            "Creation",
            "WSL2 is ready. The environment still has to be created: go back to the application.",
        ),
        (CreationEnding::RestartNeeded, false) => ("Creation", "Windows needs to restart to continue."),
        (CreationEnding::Cancelled, false) => ("Creation", "The creation was cancelled."),
        (CreationEnding::NotFinished, false) => {
            ("Creation", "The creation did not finish. Open the application to see what happened.")
        }
    }
}

/// Whether the window may close: the backup is asked first, then creation, then the install. A
/// refusal asks nobody after it. The backup does not remember an accepted close; creation does,
/// so it is withdrawn when the install refuses; nothing comes after the install.
pub fn may_close(
    backup: &backup_ui::App,
    install: &install_ui::App,
    create: &create_ui::App,
) -> bool {
    if !backup.request_close() {
        return false;
    }
    if !create.request_close() {
        return false;
    }
    if !install.request_close() {
        create.withdraw_close();
        return false;
    }
    true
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
