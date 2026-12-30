//! The install run (T5b; rules J4-J11, L115-L116).
//!
//! [`run`] takes a preview id the page already showed (J8), makes a FRESH preview with the
//! same inputs, and refuses unless everything repeats exactly: the same id, something
//! offered, no removals, no failed simulation, no third-party extras, and a default user
//! that is root or has sudo (J1, J5, J8). Only then it opens the visible console (J4) —
//! after that point nothing can be cancelled from the app (J10). When the window's exit
//! code is in, a FRESH analysis decides per tool: installed, still missing or not checked
//! (J9). The exit code only explains why, with a small fixed set of reasons; an exit 0
//! never means installed by itself.
//!
//! [`INSTALL_SCRIPT`] is the outer visible-console wrapper: it prints the translated
//! password notice, validates sudo once, and runs [`INSTALL_BODY`] (a fixed `/bin/sh`
//! body with the validated arguments as argv) in ONE privileged context — directly when
//! the default user is root, or through one `sudo /bin/sh` when sudo is needed — so
//! `apt-get update`, the post-update simulation/source checks and the real install share
//! the same UID and effective APT configuration/environment. It never upgrades,
//! autoremoves, purges, adds repositories or kills another apt or dpkg; it installs with
//! `apt-get install --no-remove --` and NO `-y`, so apt shows its list and asks in the
//! user's language (J6). A failure of the privileged shell fails closed with exit 14 and
//! never falls back to installing as the default user.

use crate::analysis::{self, Limits};
use crate::apply::Cancel;
use crate::host::Host;
use crate::install::{self, OfferState};
use crate::store::StoreError;

/// The fixed privileged body of the install script (J6). Runs in ONE `/bin/sh` process
/// as root so `apt-get update`, the post-update simulation/source checks and the install
/// use the same UID and effective APT configuration. argv: `<lang> <packages...>`.
macro_rules! wwm_install_body_text {
    () => {
        concat!(
            r##"## Win WSL Manager: install body (T5b).
## Runs as root in ONE /bin/sh process: apt-get update, the post-update simulation and
## source checks, and the real install all share this UID and effective APT configuration.
## argv: <lang> <packages...>; package=version strings are validated argv, never code.

lang=$1; shift
if [ "$#" -eq 0 ]; then
  printf 'Win WSL Manager: no packages were named; nothing was installed.\n'
  exit 12
fi
if [ "$lang" != es ]; then
  lang=en
fi

## Keeps the window open until the user has read what happened.
wait_enter() {
  if [ "$lang" = es ]; then
    printf 'Pulsa Enter para cerrar esta ventana... '
  else
    printf 'Press Enter to close this window... '
  fi
  read dummy || true
}

"##,
            crate::wwm_source_classifier!(),
            r##"
if ! command -v apt-get >/dev/null 2>&1; then
  if [ "$lang" = es ]; then
    printf '\nNo se encontró apt-get; no se instaló nada.\n'
  else
    printf '\napt-get was not found; nothing was installed.\n'
  fi
  wait_enter
  exit 11
fi

if [ "$lang" = es ]; then
  printf 'Actualizando las listas de paquetes (apt-get update)...\n'
else
  printf 'Updating the package lists (apt-get update)...\n'
fi
apt-get update
rc=$?
if [ "$rc" -ne 0 ]; then
  if [ "$lang" = es ]; then
    printf '\napt-get update falló (código %s). Suele ser la conexión a internet, o un repositorio que añadió otro programa y que ya no responde. No se instaló nada.\n' "$rc"
  else
    printf '\napt-get update failed (code %s). It is usually the internet connection, or a repository added by another program that no longer answers. Nothing was installed.\n' "$rc"
  fi
  wait_enter
  exit 11
fi

## apt-get update refreshed the lists: apt may now choose another version or source
## than the previewed one. The arguments are `package=version`, so apt fails here when
## that exact version is gone. It simulates again BEFORE asking or installing; LC_ALL=C
## only for this reading, so the answer shape does not follow the user's language.
## Every package apt actually plans to install - dependencies and upgrades included - is
## then classified from ALL its policy sources for that exact version, using apt's own
## index records: official only when at least one source is official and no other
## downloadable source exists; a vendor source, an unmatched/failed/incomplete answer, a
## removal or a downgrade refuses (exit 13). Everything here is in this ONE privileged
## shell, so UID and effective APT configuration are identical to the install below.
tab=$(printf '\t')
nl='
'
changed=0
simrc=0
simout=$(LC_ALL=C apt-get -s install --no-remove -- "$@" 2>&1) || simrc=$?
case $simout in
  ## apt lists downgrades under this heading, dependencies included.
  *'Remv '*|*'DOWNGRADED:'*) changed=1 ;;
esac
if [ "$simrc" -ne 0 ]; then
  changed=1
fi
if [ "$changed" = 0 ]; then
  sim_pairs=
  pair_count=0
  bad_inst=0
  oldifs=$IFS
  IFS=$nl
  set -f
  for line in $simout; do
    case $line in
      'Inst '*)
        inner=${line#Inst }
        pkg=${inner%% *}
        case "$inner" in
          *'('*) ;;
          *) bad_inst=1; continue ;;
        esac
        inner=${inner#*"("}
        inner=${inner%\)*}
        inner=${inner% \[*}
        ver=${inner%% *}
        if [ -z "$pkg" ] || [ -z "$ver" ]; then
          bad_inst=1
        else
          sim_pairs="$sim_pairs$pkg$tab$ver$nl"
          pair_count=$((pair_count + 1))
        fi ;;
    esac
  done
  set +f
  IFS=$oldifs
  if [ "$bad_inst" = 1 ] || [ "$pair_count" -eq 0 ]; then
    changed=1
  else
    wwm_load_index
    classes=$(printf '%s' "$sim_pairs" | wwm_classify_sources)
    oldifs=$IFS
    IFS=$nl
    set -f
    got=0
    for line in $classes; do
      got=$((got + 1))
      state=${line%%"$tab"*}
      if [ "$state" != official ]; then
        changed=1
      fi
    done
    set +f
    IFS=$oldifs
    if [ "$got" -ne "$pair_count" ]; then
      changed=1
    fi
  fi
fi
if [ "$changed" = 1 ]; then
  if [ "$lang" = es ]; then
    printf '\nAl actualizar las listas, la instalación prevista ha cambiado: hay otra versión, algún paquete vendría de un origen que no es oficial, habría que quitar o rebajar algún programa, o no se pudo comprobar. No se instaló nada. Vuelve a la aplicación y revisa la nueva vista previa.\n'
  else
    printf '\nAfter updating the lists, the planned installation has changed: there is another version, some package would come from a non-official source, some program would have to be removed or downgraded, or it could not be checked. Nothing was installed. Go back to the application and review the new preview.\n'
  fi
  wait_enter
  exit 13
fi

if [ "$lang" = es ]; then
  printf '\nInstalando: %s\n' "$*"
  printf 'apt puede preguntarte antes de seguir; su lista muestra los paquetes.\n\n'
else
  printf '\nInstalling: %s\n' "$*"
  printf 'apt may ask you before it goes on; its list shows the packages.\n\n'
fi
## apt must never remove anything to make room, and the user sees the list and answers
## (no -y). The `--` ends the options before the package names.
apt-get install --no-remove -- "$@"
rc=$?
if [ "$rc" -ne 0 ]; then
  if [ "$lang" = es ]; then
    printf '\nLa instalación no terminó (código %s). Suele ser porque respondiste que no o porque falló la conexión a internet. Puedes repetirla desde la aplicación cuando quieras; nada se desinstala por su cuenta.\n' "$rc"
  else
    printf '\nThe installation did not finish (code %s). It is usually because you answered no or the internet connection failed. You can repeat it from the application at any time; nothing is uninstalled on its own.\n' "$rc"
  fi
  wait_enter
  exit 12
fi

if [ "$lang" = es ]; then
  printf '\nListo. Vuelve a la aplicación para comprobar qué quedó instalado.\n'
else
  printf '\nDone. Back in the application, it checks what was actually installed.\n'
fi
wait_enter
exit 0
"##
        )
    };
}

pub const INSTALL_BODY: &str = wwm_install_body_text!();

/// The constant install script (J6). argv: `<lang> <packages...>`, run as the distro's
/// DEFAULT user through `wsl.exe -d NAME --cd / --exec /bin/sh -c <this> sh <lang>
/// <packages...>` in its own visible console (J4). The user's language is never forced,
/// so apt shows its list and asks in it. Exit codes (the small fixed set `run` maps):
/// 0 done; 10 no privileges, wrong password or sudo refused; 11 update failed;
/// 12 install failed, answered no or no packages; 13 planned install changed; 14 the
/// privileged shell was interrupted, so how far it got is not known (never a fallback
/// install; sudo refusing to launch it stays 10). Observed on
/// this machine (apt 3.2, man apt-get): apt exits 0 or 100; a lock it cannot open was
/// seen as exit 100; a declined prompt prints `Abort.` and, per the man page's `100 on
/// error`, leaves the non-zero range — whatever non-zero comes back lands in 12, and the
/// fresh analysis after the window decides the truth (J9).
pub const INSTALL_SCRIPT: &str = concat!(
    r##"## Win WSL Manager: install what is missing (T5b).
## Outer wrapper: runs as the distro's DEFAULT user in its visible console. It prints the
## heading and translated password notice, validates sudo once, then runs the fixed body
## in ONE privileged /bin/sh (directly as root, or through one sudo /bin/sh when sudo is
## needed). Only fixed text is code; validated args travel as argv after `sh`. No fallback
## install ever runs as the default user.

lang=$1; shift
if [ "$#" -eq 0 ]; then
  printf 'Win WSL Manager: no packages were named; nothing was installed.\n'
  exit 12
fi

## Keeps the window open until the user has read what happened.
wait_enter() {
  if [ "$lang" = es ]; then
    printf 'Pulsa Enter para cerrar esta ventana... '
  else
    printf 'Press Enter to close this window... '
  fi
  read dummy || true
}

if [ "$lang" = es ]; then
  printf '\n== Win WSL Manager: instalar las herramientas que faltan ==\n\n'
else
  lang=en
  printf '\n== Win WSL Manager: installing the missing tools ==\n\n'
fi

if [ "$(id -u)" = 0 ]; then
  RUN=
  if [ "$lang" = es ]; then
    printf 'El usuario por defecto es root: no hace falta sudo ni contraseña.\n\n'
  else
    printf 'The default user is root: no sudo and no password needed.\n\n'
  fi
elif command -v sudo >/dev/null 2>&1; then
  RUN=sudo
  if [ "$lang" = es ]; then
    printf 'Cuando sudo la pida, escribe aquí tu contraseña: no se ve mientras la escribes, y la aplicación nunca la ve.\n\n'
  else
    printf 'When sudo asks, type your password here: it is not shown while you type it, and the application never sees it.\n\n'
  fi
  if ! sudo -v; then
    if [ "$lang" = es ]; then
      printf '\nNo hay privilegios (contraseña incorrecta o sudo denegado); no se instaló nada.\n'
    else
      printf '\nNo privileges (wrong password or sudo refused); nothing was installed.\n'
    fi
    wait_enter
    exit 10
  fi
else
  if [ "$lang" = es ]; then
    printf '\nNo hay sudo en este entorno y el usuario no es root; no se instaló nada.\n'
  else
    printf '\nThere is no sudo in this environment and the user is not root; nothing was installed.\n'
  fi
  wait_enter
  exit 10
fi

## Fixed body read from a quoted here-document into a variable; no user/page string is
## embedded as code. The body and the validated arguments are passed to the one /bin/sh.
nl='
'
body=
while IFS= read -r line; do
  body="$body$line$nl"
done <<'WWM_INSTALL_BODY'
"##,
    wwm_install_body_text!(),
    r##"WWM_INSTALL_BODY

if [ -n "$RUN" ]; then
  "$RUN" /bin/sh -c "$body" sh "$lang" "$@"
  rc=$?
  if [ "$rc" -eq 1 ]; then
    if [ "$lang" = es ]; then
      printf '\nNo hay privilegios: sudo no pudo iniciar la shell con privilegios (código %s); no se instaló nada.\n' "$rc"
    else
      printf '\nNo privileges: sudo could not start the privileged shell (code %s); nothing was installed.\n' "$rc"
    fi
    wait_enter
    exit 10
  fi
else
  /bin/sh -c "$body" sh "$lang" "$@"
  rc=$?
fi
case $rc in
  0|10|11|12|13) exit "$rc" ;;
esac
if [ "$lang" = es ]; then
  printf '\nLa instalación se interrumpió (código %s). No se sabe si se llegó a instalar algo: la aplicación lo comprobará ahora.\n' "$rc"
else
  printf '\nThe installation was interrupted (code %s). It is not known whether anything was installed: the application will check it now.\n' "$rc"
fi
wait_enter
exit 14
"##
);

/// Why the window ended (J9): the small fixed set. `Done` means the script itself reported
/// done — the tools still come from the fresh analysis, never from this code (J9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Done,
    ClosedWindow,
    NoPrivileges,
    UpdateFailed,
    NotFinished,
    /// After the update, apt would no longer do the same install (R6).
    ChangedAfterUpdate,
    /// The privileged shell was interrupted: how far the installation got is not known
    /// (L123, the script's own exit 14).
    Interrupted,
    Unknown,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Done => "done",
            Reason::ClosedWindow => "closed-window",
            Reason::NoPrivileges => "no-privileges",
            Reason::UpdateFailed => "update-failed",
            Reason::NotFinished => "not-finished",
            Reason::ChangedAfterUpdate => "changed-after-update",
            Reason::Interrupted => "interrupted",
            Reason::Unknown => "unknown",
        }
    }
}

/// What the fresh analysis says about one tool after the window closed (J9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolOutcome {
    Installed,
    StillMissing,
    NotChecked,
}

impl ToolOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolOutcome::Installed => "installed",
            ToolOutcome::StillMissing => "still-missing",
            ToolOutcome::NotChecked => "not-checked",
        }
    }
}

/// One tool's outcome for the page.
#[derive(Clone, Debug)]
pub struct RunTool {
    pub id: &'static str,
    pub group: &'static str,
    pub outcome: ToolOutcome,
}

/// The result of one install run: why the window ended, and the fresh analysis' verdict
/// for the tools whose packages were sent to apt. Chosen tools that were not offered are
/// named in `not_attempted` (R3) — they never read as installed. The JSON carries no
/// paths and no raw apt text (E2).
#[derive(Clone, Debug)]
pub struct InstallResult {
    pub guid: String,
    pub name: String,
    pub exit_code: Option<i32>,
    pub reason: Reason,
    /// The fresh analysis started the distro to ask (N8).
    pub started: bool,
    pub tools: Vec<RunTool>,
    /// Chosen ids that were not offered (R3): ready beforehand, not in the archive,
    /// third-party — nothing was attempted for them.
    pub not_attempted: Vec<String>,
}

impl InstallResult {
    pub fn to_json(&self) -> String {
        let mut json = String::from("{\"guid\":");
        crate::analysis::json_str(&mut json, &self.guid);
        json.push_str(",\"name\":");
        crate::analysis::json_str(&mut json, &self.name);
        json.push_str(&format!(
            ",\"exitCode\":{},\"reason\":\"{}\",\"started\":{},\"tools\":[",
            match self.exit_code {
                Some(code) => code.to_string(),
                None => "null".to_string(),
            },
            self.reason.as_str(),
            self.started,
        ));
        for (index, tool) in self.tools.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"id\":\"{}\",\"group\":\"{}\",\"outcome\":\"{}\"}}",
                tool.id,
                tool.group,
                tool.outcome.as_str()
            ));
        }
        json.push_str("],\"notAttempted\":[");
        for (index, id) in self.not_attempted.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            crate::analysis::json_str(&mut json, id);
        }
        json.push_str("]}");
        json
    }
}

fn cancelled() -> StoreError {
    StoreError::new("cancelled", "the install run was cancelled")
}

/// Every note the fresh preview carries must be known and accepted; anything else refuses
/// (R4, safe by default). `would-downgrade` is the preview's own proof that apt would
/// lower a version (L115-L116).
pub fn refuse_notes(notes: &[&'static str]) -> Result<(), StoreError> {
    for note in notes {
        match *note {
            "would-remove" => {
                return Err(StoreError::new(
                    "removal-reported",
                    "apt would remove packages; the install is refused",
                ))
            }
            "simulation-failed" => {
                return Err(StoreError::new(
                    "simulation-failed",
                    "apt's own simulation failed; the install is refused",
                ))
            }
            "extra-third-party" => {
                return Err(StoreError::new(
                    "extra-third-party",
                    "third-party extras would come in; the install is refused",
                ))
            }
            "would-downgrade" => {
                return Err(StoreError::new(
                    "would-downgrade",
                    "apt would use an older version than the one installed; the install is refused",
                ))
            }
            other => {
                return Err(StoreError::new(
                    "unknown-note",
                    format!("the preview reports something unknown ({other}); the install is refused"),
                ))
            }
        }
    }
    Ok(())
}

/// The install run (J4-J11). `preview_id` is the id the page's preview showed (J8); a
/// fresh preview decides whether everything still repeats exactly. `lang` is `es` or
/// `en`. The console cannot be cancelled once it is open (J10); the fresh analysis after
/// the window decides per tool (J9).
pub fn run(
    host: &dyn Host,
    preview_id: &str,
    guid: &str,
    ids: &[String],
    lang: &str,
    allow_start: bool,
    limits: Limits,
    cancel: &Cancel,
) -> Result<InstallResult, StoreError> {
    if lang != "es" && lang != "en" {
        return Err(StoreError::new("bad-language", "the install window only speaks es or en"));
    }
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    // A fresh preview, with the same inputs: only IT decides what would be installed (J8).
    let preview = install::preview(host, guid, ids, allow_start, limits, cancel)?;
    if preview.id != preview_id {
        return Err(StoreError::new(
            "preview-stale",
            "the preview changed; open the page again and read the new one",
        ));
    }
    let offered: Vec<&install::PreviewTool> =
        preview.tools.iter().filter(|tool| tool.state == OfferState::Offered).collect();
    if offered.is_empty() {
        return Err(StoreError::new(
            "nothing-offered",
            "the official archive offers nothing to install for the chosen tools",
        ));
    }
    refuse_notes(&preview.notes)?;
    // J5: only root, or a user with sudo, may go on. Anything unproven refuses.
    match (preview.root, preview.sudo) {
        (Some(true), _) | (Some(false), Some(true)) => {}
        (Some(false), Some(false)) => {
            return Err(StoreError::new(
                "no-privileges",
                "the default user is not root and there is no sudo; nothing can be installed",
            ));
        }
        _ => {
            return Err(StoreError::new(
                "privileges-unknown",
                "the preview could not tell whether sudo would work; read a new preview",
            ));
        }
    }
    // Last chance to cancel: from here on the console is the user's (J10).
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    // `package=version`, exactly as previewed: apt then neither matches a similar name nor
    // takes another version that a source brings after the update; it stops with 13. New
    // dependencies are chosen by apt, which lists them and asks.
    let mut packages = Vec::new();
    for tool in &offered {
        match (&tool.package, &tool.version) {
            (Some(package), Some(version)) => packages.push(format!("{package}={version}")),
            _ => return Err(StoreError::new("preview-stale", "the preview names no exact version")),
        }
    }
    let mut args: Vec<String> = [
        "-d",
        preview.name.as_str(),
        "--cd",
        "/",
        "--exec",
        "/bin/sh",
        "-c",
        INSTALL_SCRIPT,
        "sh",
        lang,
    ]
    .iter()
    .map(|part| part.to_string())
    .collect();
    args.extend(packages);
    let output = match host.run_console(&args) {
        Ok(output) => output,
        Err(error) => return Err(StoreError::new("console-refused", error)),
    };
    // The window is over: no cancellation here — the fresh analysis decides (J9, J10).
    let reason = match output.exit_code {
        Some(0) => Reason::Done,
        Some(10) => Reason::NoPrivileges,
        Some(11) => Reason::UpdateFailed,
        Some(12) => Reason::NotFinished,
        Some(13) => Reason::ChangedAfterUpdate,
        // The script's own interrupted code: how far it got is not known (L123).
        Some(14) => Reason::Interrupted,
        // Windows ends a closed console or Ctrl+C with STATUS_CONTROL_C_EXIT
        // (0xC000013A, negative as i32); a real `None` stays closed-window too (R1).
        Some(-1073741510) => Reason::ClosedWindow,
        Some(_) => Reason::Unknown,
        None => Reason::ClosedWindow,
    };
    // Only the tools whose packages were sent to apt are reported (R3); the chosen ones
    // that were not offered are named separately, never read as installed.
    let attempted_ids: Vec<&str> = offered.iter().map(|tool| tool.id).collect();
    let not_attempted: Vec<String> = ids
        .iter()
        .filter(|id| !attempted_ids.contains(&id.as_str()))
        .cloned()
        .collect();
    // The final analysis runs with a FRESH cancel: a late cancel of the caller's cancel
    // must not lose the result of an install that did happen (R2, J10). The distro was
    // entered with consent moments ago, so it may be started to ask (N8).
    let analysis_cancel = Cancel::default();
    let fresh = match analysis::analyse(host, guid, ids, true, limits, &analysis_cancel) {
        Ok(fresh) => fresh,
        // The install did happen; losing its result to an analysis error would lie.
        // Every attempted tool stays not-checked, never an error (R2, J9).
        Err(_) => {
            return Ok(InstallResult {
                guid: preview.guid.clone(),
                name: preview.name.clone(),
                exit_code: output.exit_code,
                reason,
                started: preview.started,
                tools: offered
                    .iter()
                    .map(|tool| RunTool {
                        id: tool.id,
                        group: tool.group,
                        outcome: ToolOutcome::NotChecked,
                    })
                    .collect(),
                not_attempted,
            });
        }
    };
    let tools = fresh
        .tools
        .iter()
        .filter(|tool| attempted_ids.contains(&tool.id))
        .map(|tool| RunTool {
            id: tool.id,
            group: tool.group,
            outcome: match tool.state {
                analysis::ToolState::Ready
                | analysis::ToolState::Old
                | analysis::ToolState::NotFoundByTerminal => ToolOutcome::Installed,
                analysis::ToolState::Missing => ToolOutcome::StillMissing,
                analysis::ToolState::NotChecked => ToolOutcome::NotChecked,
            },
        })
        .collect();
    Ok(InstallResult {
        guid: fresh.guid,
        name: fresh.name,
        exit_code: output.exit_code,
        reason,
        started: fresh.started,
        tools,
        not_attempted,
    })
}
