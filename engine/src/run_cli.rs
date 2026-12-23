//! The `wwm-run` command: starts, continues, settles or removes an execution of a consented plan.
//! Consent is always an identifier printed beforehand, never a yes/no answer.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::apply::Cancel;
use crate::host::{Event, Executor, Host, Outcome, RunState};
use crate::plan::Catalog;
use crate::provision::valid_distro_name;
use crate::store::StoreError;

pub const HELP: &str = "wwm-run 0.1.0 — run a plan that wwm-plan showed
English / Español

THIS COMMAND CHANGES WSL. / ESTE COMANDO MODIFICA WSL.

Usage / Uso:
  wwm-run --profile <name> --new-distro <distro> --plan <planId>
                              Run the plan with that planId. It is planned again
                              first and refused if anything changed.
                              Ejecuta el plan con ese planId. Antes se vuelve a
                              planificar y se rechaza si algo ha cambiado.
  wwm-run --list              Show past executions. / Muestra las ejecuciones.
  wwm-run --resume <run>      Continue an unfinished one. / Continúa una sin terminar.
  wwm-run --close <run>       Settle one without touching WSL.
                              La da por resuelta sin tocar WSL.
  wwm-run --remove <run>      Show what removing its distro would delete, and the
                              identifier that confirms it. Deletes nothing.
                              Muestra qué borraría y el identificador que lo
                              confirma. No borra nada.
  wwm-run --remove <run> --confirm <identifier>
                              DELETE that distro and everything inside it.
                              BORRA esa distro y todo su contenido.
  wwm-run --help              Show this help. / Muestra esta ayuda.

Only a distro created by one of these executions can be removed.
Solo se puede eliminar una distro creada por una de estas ejecuciones.
";

/// Where executions are recorded: outside every distro that could be removed when on Windows.
pub fn default_state(windows: bool, env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |key: &str| env(key).filter(|value| !value.is_empty()).map(PathBuf::from);
    if windows {
        return var("LOCALAPPDATA").map(|dir| dir.join("WinWslManager"));
    }
    var("XDG_STATE_HOME")
        .filter(|dir| dir.is_absolute())
        .or_else(|| var("HOME").map(|home| home.join(".local/state")))
        .map(|dir| dir.join("win-wsl-manager"))
}

/// Runs one command line. `guest` is read only when a run needs it. Returns the exit code:
/// 0 finished, 1 stopped or refused, 2 wrong usage.
pub fn run(
    args: &[String],
    host: &dyn Host,
    state: &Path,
    guest: &dyn Fn() -> io::Result<Vec<u8>>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["--help" | "-h"] => {
            write!(out, "{HELP}")?;
            return Ok(0);
        }
        ["--list"] => list(state),
        ["--profile", profile, "--new-distro", distro, "--plan", plan]
            if valid_distro_name(distro) && Catalog::builtin().resolve_order(profile).is_ok() =>
        {
            start(host, state, profile, distro, plan, guest, out)
        }
        ["--resume", run] => resume(host, state, run, guest, out),
        ["--close", run] => Executor::open(state).and_then(|executor| executor.close(run)).map(Report::Outcome),
        ["--remove", run] => describe(host, state, run),
        ["--remove", run, "--confirm", guid] => remove(host, state, run, guid, out),
        _ => {
            write!(err, "{HELP}")?;
            return Ok(2);
        }
    };
    match result {
        Ok(Report::Text(text)) => {
            write!(out, "{text}")?;
            Ok(0)
        }
        Ok(Report::Outcome(outcome)) => {
            writeln!(out, "{} {}", outcome.state.label(), outcome.run.as_deref().unwrap_or("-"))?;
            Ok(u8::from(!matches!(outcome.state, RunState::Done | RunState::Removed | RunState::Closed)))
        }
        Err(error) => {
            writeln!(err, "{error}")?;
            Ok(1)
        }
    }
}

enum Report {
    Text(String),
    Outcome(Outcome),
}

type Reported = Result<Report, StoreError>;

fn list(state: &Path) -> Reported {
    let runs = Executor::open(state)?.runs()?;
    Ok(Report::Text(runs.iter().map(|run| format!("{} {} {}\n", run.id, run.state.label(), run.distro)).collect()))
}

/// Progress lines are informative: a closed output must not stop a run halfway.
fn progress(out: &mut dyn Write, event: &Event) {
    let _ = match event {
        Event::Started(step) => writeln!(out, "started {step}"),
        Event::Checked(step) => writeln!(out, "checked {step}"),
        Event::Skipped(step) => writeln!(out, "skipped {step}"),
        Event::Failed(step, code) => writeln!(out, "failed {step} {code}"),
    };
    let _ = out.flush();
}

fn read_guest(guest: &dyn Fn() -> io::Result<Vec<u8>>) -> Result<Vec<u8>, StoreError> {
    guest().map_err(|error| StoreError::new("guest-missing", format!("cannot read wwm-guest: {}", error.kind())))
}

fn start(
    host: &dyn Host,
    state: &Path,
    profile: &str,
    distro: &str,
    plan: &str,
    guest: &dyn Fn() -> io::Result<Vec<u8>>,
    out: &mut dyn Write,
) -> Reported {
    let guest = read_guest(guest)?;
    Executor::open(state)?
        .apply(host, &Catalog::builtin(), profile, distro, plan, &guest, &Cancel::default(), &mut |event| {
            progress(out, event)
        })
        .map(Report::Outcome)
}

fn resume(
    host: &dyn Host,
    state: &Path,
    run: &str,
    guest: &dyn Fn() -> io::Result<Vec<u8>>,
    out: &mut dyn Write,
) -> Reported {
    let guest = read_guest(guest)?;
    Executor::open(state)?
        .resume(host, run, &guest, &Cancel::default(), &mut |event| progress(out, event))
        .map(Report::Outcome)
}

fn describe(host: &dyn Host, state: &Path, run: &str) -> Reported {
    let removal = Executor::open(state)?.removal(host, run)?;
    Ok(Report::Text(format!(
        "{}\nwwm-run --remove {run} --confirm {}\n",
        removal.describe(),
        removal.guid()
    )))
}

fn remove(host: &dyn Host, state: &Path, run: &str, guid: &str, out: &mut dyn Write) -> Reported {
    let executor = Executor::open(state)?;
    let removal = executor.removal(host, run)?;
    if !removal.guid().eq_ignore_ascii_case(guid) {
        return Err(StoreError::new("authorization-stale", "that identifier does not confirm this removal"));
    }
    executor.remove(host, &removal, &mut |event| progress(out, event)).map(Report::Outcome)
}
