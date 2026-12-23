//! The `wwm-guest` program: runs inside the new distro as root and applies the managed
//! `/etc/wsl.conf` block through the durable core (G2). It answers one fixed line so the host
//! journal can record the result without seeing any command output.

use std::fs;
use std::path::Path;

use crate::apply::{Cancel, RunState, Workspace};
use crate::provision::{wsl_conf, WslConf};

/// Where the program installs itself inside the distro.
pub const GUEST_INSTALL_PATH: &str = "/usr/local/lib/win-wsl-manager/wwm-guest";
/// Where the durable core keeps its state inside the distro.
pub const GUEST_STATE: &str = "/var/lib/win-wsl-manager";
/// The file the guest may change, relative to the distro root.
pub const CONF_TARGET: &str = "etc/wsl.conf";
/// The id of the managed block the guest writes.
pub const CONF_BLOCK: &str = "wsl-conf";

/// The one fixed line the guest answers. Nothing else is ever printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// systemd was already enabled; nothing was written.
    Kept,
    /// The durable core wrote the block in the named G2 run.
    Applied(String),
    /// A `[boot]` section with another intent: a person decides. Nothing was written.
    Review,
    /// Refused or failed with a stable code.
    Error(&'static str),
}

impl Answer {
    pub fn line(&self) -> String {
        match self {
            Self::Kept => "kept".to_string(),
            Self::Applied(id) => format!("applied {id}"),
            Self::Review => "review".to_string(),
            Self::Error(code) => format!("error {code}"),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Error(_) => 1,
            _ => 0,
        }
    }
}

/// Runs the guest. `root` is the distro root (`/` in production); `state` is where the durable
/// core keeps its journal. `env_distro` is `WSL_DISTRO_NAME`. The distro name is checked before
/// anything is opened: a guest started in the wrong distro touches nothing.
pub fn run(distro: &str, env_distro: Option<&str>, root: &Path, state: &Path) -> Answer {
    if env_distro.map(|name| name == distro) != Some(true) {
        return Answer::Error("distro-mismatch");
    }
    let workspace = match Workspace::open(root, state) {
        Ok(workspace) => workspace,
        Err(error) => return Answer::Error(error.code),
    };
    // An interrupted run of a previous attempt is settled first, so the file state is known.
    if let Err(error) = settle(&workspace) {
        return Answer::Error(error.code);
    }
    let current = match fs::read_to_string(root.join(CONF_TARGET)) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Answer::Error("read-conf"),
    };
    match wsl_conf(current.as_deref()) {
        // systemd is already enabled: report our own earlier run if this very program wrote it.
        WslConf::Keep => applied_before(&workspace),
        // Another intent in [boot]: a person decides; the file is left alone.
        WslConf::Review => Answer::Review,
        WslConf::Change(step) => apply_block(&workspace, &[step]),
    }
}

/// Resumes the run an earlier crash left unfinished, if there is one.
fn settle(workspace: &Workspace) -> crate::store::Result<()> {
    for run in workspace.runs()? {
        if run.state == RunState::Interrupted {
            let outcome = workspace.resume(&run.id, &Cancel::default(), &mut |_| {})?;
            if outcome.state == RunState::Interrupted {
                return Err(crate::store::StoreError::new("unfinished-run", "the interrupted run could not be settled"));
            }
        }
    }
    Ok(())
}

/// Reports the newest completed durable-core run that wrote the config block, if any. This is
/// what makes the answer repeatable after a crash: the run is still reported.
fn applied_before(workspace: &Workspace) -> Answer {
    let runs = match workspace.runs() {
        Ok(runs) => runs,
        Err(error) => return Answer::Error(error.code),
    };
    let mut last = None;
    for run in runs {
        if run.state != RunState::Done {
            continue;
        }
        match workspace.run_steps(&run.id) {
            Ok(steps) if steps.iter().any(|id| id == CONF_BLOCK) => last = Some(run.id),
            Ok(_) => {}
            Err(error) => return Answer::Error(error.code),
        }
    }
    last.map_or(Answer::Kept, Answer::Applied)
}

/// Applies the planned block through the durable core and answers with its run.
fn apply_block(workspace: &Workspace, steps: &[crate::apply::FileStep]) -> Answer {
    let preview = match workspace.preview(steps) {
        Ok(preview) => preview,
        Err(error) => return Answer::Error(error.code),
    };
    let authorization = match preview.authorize(&[]) {
        Ok(authorization) => authorization,
        Err(error) => return Answer::Error(error.code),
    };
    let outcome = workspace.apply(steps, &authorization, &Cancel::default(), &mut |_| {});
    match outcome {
        Ok(outcome) if outcome.state == RunState::Done => {
            Answer::Applied(outcome.run.unwrap_or_default())
        }
        Ok(outcome) => {
            let code = outcome.problems.first().map_or("apply", |problem| problem.code);
            Answer::Error(code)
        }
        Err(error) => Answer::Error(error.code),
    }
}
