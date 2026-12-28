//! The backup of every registered distro (T9, B1-B8): preview, run, check and verify.
//!
//! [`plan`] changes nothing and reports every distro, an estimate of the space each copy needs, the free
//! space, the new folder, the exact commands and a `backupId` that covers distros, folder and
//! commands, not sizes. [`run`] creates a folder that must not exist (L20: WSL overwrites),
//! re-checks the distros and the space, and exports each distro to `<name>.tar.partial`; the
//! copy is only renamed to `<name>.tar` once it passes the checks of [`check_tar`], streamed
//! from its first header to its end marker and hashed on the way. The manifest ([`Journal`],
//! written last) makes the backup complete, and [`verified`] re-checks it against the files.
//! Exporting stops every distro, so nothing here runs from inside WSL (B2), and cancelling
//! kills the export process (B8). Tested only against a simulated host; no CLI command yet.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::apply::Cancel;
use crate::host::{Host, Registered};
use crate::provision::WSL_PROGRAM;
use crate::{decode_windows_text, CommandOutput};
use crate::store::{now_ms, private_dir, sha256_hex, sync_dir, Journal, Result, Sha256, StoreError};

/// The manifest file, written last; without it the backup is not complete (B6).
const MANIFEST: &str = "manifest";
/// The final record of a valid manifest.
const MANIFEST_VERSION: &str = "backup-manifest-1";
/// Upper bound for the payload of a long-name or pax header; anything larger is corrupt.
const MAX_META_PAYLOAD: u64 = 1024 * 1024;
/// What the user is told before consenting (B3, L20).
pub const WARNING: &str = "every distro will be stopped and unsaved work will be lost; \
     each copy is checked, which does not prove that it can be imported";

/// The limits of the ACL search of the preview (A2): at most 60 seconds per running distro
/// and 120 seconds for the whole search, listing included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AclLimits {
    pub per_distro: Duration,
    pub total: Duration,
}

impl Default for AclLimits {
    fn default() -> Self {
        Self { per_distro: Duration::from_secs(60), total: Duration::from_secs(120) }
    }
}

/// How long each listing of the running distros may take, within the whole budget.
const RUNNING_TIMEOUT: Duration = Duration::from_secs(10);

/// The constant, read-only search for ACLs (A2, A3). It runs inside a distro as root through
/// `wsl.exe -d <name> -u root --exec /bin/sh -c <script> sh /`: the distro name is an
/// argument of wsl.exe, never part of the script, and `$1` is the root to scan (`/` in real
/// use, an invented tree in the tests). It prints exactly one fixed marker line with two
/// numbers — the ACLs (`+` marks of `ls -ldnb`) found in all, and those under
/// `/var/log/journal`, the system logs — or nothing when the result is "not
/// checked". Only GNU's own `ls` is trusted to show the mark, in this order: `gnuls` when it
/// is in `PATH` and its `--version` says GNU coreutils, then `ls` when its `--version` says
/// GNU coreutils; otherwise nothing is printed. The uutils build of coreutils marks any file
/// that has any extended attribute — not only ACLs — so its count would be wrong; a distro
/// that ships it and offers no GNU `ls` as `gnuls` is not checked. Files that vanish during the
/// search are normal and skipped. Any other error (no `find`, an unreadable folder, a killed
/// search, or the `awk` that reads the errors dying) or a search that listed nothing also
/// prints nothing, unless an ACL outside the logs was already seen: that warning is still
/// true. The error marker starts on a new line, so a line cut short by a killed `ls` cannot
/// hide it. `-b` keeps every name on its own line, so a file name with a newline or a `+`
/// cannot change the count: only lines whose first field is a full permission string of ten or
/// eleven characters with numeric links, uid, gid and size after it are counted, and the mark
/// must be that field's last character.
pub const ACL_SCRIPT: &str = r#"LS=
if command -v gnuls >/dev/null 2>&1; then
	case "$(gnuls --version 2>/dev/null | head -n 1)" in
	*"GNU coreutils"*) LS=gnuls ;;
	esac
fi
if [ -z "$LS" ]; then
	case "$(ls --version 2>/dev/null | head -n 1)" in
	*"GNU coreutils"*) LS=ls ;;
	*) exit 0 ;;
	esac
fi
LC_ALL=C
export LC_ALL
{
	{
		find "$1" -xdev -exec "$LS" -ldnb -- {} +
		[ $? -lt 128 ] || echo killed >&2
	} 2>&1 >&3 | awk '!/No such file or directory$/ { bad = 1 } END { if (bad) print "\nWWM-BAD" }' >&3 || printf '\nWWM-BAD\n' >&3
} 3>&1 | awk -v root="${1%/}" '
function ismode(m,   c, i) {
	if (length(m) != 10 && length(m) != 11) return 0
	c = substr(m, 1, 1)
	if (c != "-" && c != "b" && c != "c" && c != "d" && c != "l" && c != "p" && c != "s") return 0
	for (i = 2; i <= 10; i++) {
		c = substr(m, i, 1)
		if (c != "-" && c != "r" && c != "w" && c != "x" && c != "s" && c != "S" && c != "t" && c != "T" && c != ".") return 0
	}
	if (length(m) == 11 && substr(m, 11, 1) != "+") return 0
	return 1
}
function numeric(s) { return s ~ /^[0-9]+$/ }
BEGIN { prefix = root "/var/log/journal"; plen = length(prefix); seen = 0; total = 0; journal = 0 }
$0 == "WWM-BAD" { bad = 1; next }
{
	if (!ismode($1)) next
	if (!numeric($2) || !numeric($3) || !numeric($4) || !numeric($5)) next
	seen++
	if (substr($1, 11, 1) != "+") next
	total++
	path = $9
	for (i = 10; i <= NF; i++) path = path " " $i
	if (index(path, prefix) == 1 && (length(path) == plen || substr(path, plen + 1, 1) == "/")) journal++
}
END { if (seen && (!bad || total > journal)) print "WWM-ACL " total " " journal }
'"#;

/// One distro of a backup: its identifier, its name, the size of its virtual disk, which is
/// an estimate of the space its copy needs, not an upper bound (a tar can expand sparse
/// files), and what the ACL search found for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupDistro {
    pub guid: String,
    pub name: String,
    pub size: u64,
    /// What the ACL search found while planning (A3); never part of the `backupId` (A4).
    pub acls: Acl,
}

/// What the ACL search found for one distro (A3). Only numbers travel to the page, never
/// paths, and an unknown is never shown as "none".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acl {
    /// Not searched, or the search could not answer: the distro was stopped, the time ran
    /// out, the `ls` cannot show the mark, or the output was not the expected marker.
    NotChecked,
    /// No ACL anywhere the search could read.
    None,
    /// ACLs only under /var/log/journal; how many.
    InLogs(u64),
    /// ACLs outside /var/log/journal; how many. The page warns before the tick.
    Elsewhere(u64),
}

/// What a backup would do. `plan` builds it, `run` re-checks it against the real state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupPlan {
    /// Covers the distros (GUID and name), the folder and the commands, not the sizes (B3).
    pub id: String,
    /// A folder that must not exist when the backup runs (B4, L20).
    pub destination: PathBuf,
    /// Every registered distro, never a subset chosen silently (B1).
    pub distros: Vec<BackupDistro>,
    /// The exact export commands, one per distro (B3).
    pub commands: Vec<Vec<String>>,
    /// The free space of the folder's volume at planning time.
    pub free_space: u64,
    /// Exporting stops every distro and unsaved work is lost.
    pub warning: &'static str,
}

/// How a backup run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupState {
    /// Every distro exported and checked, and the manifest written.
    Done,
    /// A distro failed its export or its checks; the finished copies are kept (B6).
    Failed,
    /// Cancelled; the finished copies are kept and nothing partial is left (B6).
    Cancelled,
}

impl BackupState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Why a distro has no copy. Codes are stable, like the executor's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupProblem {
    /// Empty when the problem is the manifest, not one distro.
    pub distro: String,
    pub code: String,
    pub detail: String,
}

/// What a run left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupOutcome {
    pub state: BackupState,
    /// Distro names with a checked `<name>.tar`, in order.
    pub copied: Vec<String>,
    /// Distro names without a copy (B6).
    pub missing: Vec<String>,
    /// The manifest, only when the run finished completely (B6).
    pub manifest: Option<PathBuf>,
    pub problem: Option<BackupProblem>,
    /// Distro names whose partial file could not be removed (B6).
    pub cleanup_failed: Vec<String>,
}

/// Progress of the run, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupEvent {
    /// The export of this distro started.
    Started(String),
    /// The copy was written and is being checked (B5).
    Checking(String),
    /// The copy passed its checks and was renamed (B5).
    Checked(String),
}

/// One recorded copy of the manifest.
struct ManifestEntry {
    guid: String,
    name: String,
    file: String,
    size: u64,
    sha256: String,
    time: u128,
}

/// The preview (B3): changes nothing, refuses what cannot be backed up honestly. Cancelling
/// while the disks are measured is an error (`cancelled`); later it stops the ACL
/// search, and the result of the cancelled ones is "not checked", never "none".
pub fn plan(host: &dyn Host, destination: &Path, cancel: &Cancel) -> Result<BackupPlan> {
    plan_with_limits(host, destination, AclLimits::default(), cancel)
}

/// The same, with explicit ACL search limits (the tests use short ones).
pub fn plan_with_limits(host: &dyn Host, destination: &Path, limits: AclLimits, cancel: &Cancel) -> Result<BackupPlan> {
    refuse_inside_wsl(host)?;
    check_destination(destination)?;
    if fs::symlink_metadata(destination).is_ok() {
        return Err(StoreError::new(
            "destination-exists",
            "the backup folder already exists; WSL would overwrite the copies",
        ));
    }
    let registered = host
        .registered()
        .map_err(|error| StoreError::new("registry-unreadable", error))?;
    if registered.is_empty() {
        return Err(StoreError::new("no-distros", "there are no registered distros to back up"));
    }
    // Distro names become file names: refuse what Windows cannot use, and case collisions.
    let mut seen: HashSet<String> = HashSet::new();
    let mut files = Vec::with_capacity(registered.len());
    for entry in &registered {
        let file = file_name_of(&entry.name)
            .map_err(|code| StoreError::new(code, format!("the distro name {:?} cannot become a file name", entry.name)))?;
        if !seen.insert(file.to_lowercase()) {
            return Err(StoreError::new(
                "name-collision",
                format!("the name of {} collides with another distro ignoring case", entry.name),
            ));
        }
        files.push(file);
    }
    let mut distros = Vec::with_capacity(registered.len());
    let mut needed: u64 = 0;
    for entry in &registered {
        let size = measure(host, &entry.guid, &entry.name)?;
        needed = needed.saturating_add(size);
        distros.push(BackupDistro { guid: entry.guid.clone(), name: entry.name.clone(), size, acls: Acl::NotChecked });
        // Each measure can take seconds: a cancel is honoured between them.
        if cancel.is_cancelled() {
            return Err(StoreError::new("cancelled", "the preparation was cancelled"));
        }
    }
    let free = host
        .free_space(destination)
        .map_err(|error| StoreError::new("space-unknown", error))?;
    if free < needed {
        return Err(StoreError::new("not-enough-space", format!("the copies need {needed} bytes, only {free} are free")));
    }
    // The search for ACLs never blocks or fails the preview, and its result is not part of
    // the id (A4). Cancelling stops it: the searched ones keep their answer, the rest are
    // "not checked".
    let acls = search_acls(host, &registered, limits, cancel);
    for (distro, acl) in distros.iter_mut().zip(acls) {
        distro.acls = acl;
    }
    let mut commands = Vec::with_capacity(distros.len());
    for (distro, file) in distros.iter().zip(&files) {
        let partial = destination.join(format!("{file}.tar.partial"));
        commands.push(vec![
            WSL_PROGRAM.to_string(),
            "--export".to_string(),
            distro.name.clone(),
            partial.to_string_lossy().into_owned(),
        ]);
    }
    let id = backup_id_of(&distros, destination, &commands);
    Ok(BackupPlan {
        id,
        destination: destination.to_path_buf(),
        free_space: free,
        distros,
        commands,
        warning: WARNING,
    })
}

/// The run (B4-B8). Refuses a stale id or changed plan, creates the folder; exports, checks
/// and renames each copy; keeps finished copies on failure or cancellation, removes only the
/// partial file it created (and says so when it cannot), and writes the manifest last.
pub fn run(
    host: &dyn Host,
    plan: &BackupPlan,
    backup_id: &str,
    cancel: &Cancel,
    observe: &mut dyn FnMut(&BackupEvent),
) -> Result<BackupOutcome> {
    // The plan's fields are public: the id is recomputed from what it describes.
    if backup_id_of(&plan.distros, &plan.destination, &plan.commands) != plan.id || plan.id != backup_id {
        return Err(StoreError::new("authorization-stale", "the backup id does not match the plan contents"));
    }
    refuse_inside_wsl(host)?;
    check_destination(&plan.destination)?;
    let registered = host
        .registered()
        .map_err(|error| StoreError::new("registry-unreadable", error))?;
    let same = registered.len() == plan.distros.len()
        && plan.distros.iter().all(|planned| {
            registered
                .iter()
                .any(|entry| entry.guid == planned.guid && entry.name.eq_ignore_ascii_case(&planned.name))
        });
    if !same {
        return Err(StoreError::new(
            "authorization-stale",
            "the registered distros changed since the plan was consented",
        ));
    }
    if cancel.is_cancelled() {
        return Ok(BackupOutcome {
            state: BackupState::Cancelled,
            copied: Vec::new(),
            missing: plan.distros.iter().map(|d| d.name.clone()).collect(),
            manifest: None,
            problem: None,
            cleanup_failed: Vec::new(),
        });
    }
    // The disks may have grown since the preview, so the plan's sizes are not trusted.
    let mut needed: u64 = 0;
    for distro in &plan.distros {
        // Measuring can take a while: a cancellation is honoured between measures, and nothing
        // is created afterwards.
        if cancel.is_cancelled() {
            return Ok(cancelled_before_anything(plan));
        }
        needed = needed.saturating_add(measure(host, &distro.guid, &distro.name)?);
    }
    let free = host
        .free_space(&plan.destination)
        .map_err(|error| StoreError::new("space-unknown", error))?;
    if free < needed {
        return Err(StoreError::new("not-enough-space", format!("the copies need {needed} bytes, only {free} are free")));
    }
    if cancel.is_cancelled() {
        return Ok(cancelled_before_anything(plan));
    }
    private_dir(&plan.destination, false).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            StoreError::new("destination-exists", "the backup folder already exists; WSL would overwrite the copies")
        }
        _ => error.into(),
    })?;
    if let Some(parent) = plan.destination.parent() {
        sync_dir(parent)?;
    }
    let mut copied: Vec<ManifestEntry> = Vec::new();
    let mut cleanup_failed: Vec<String> = Vec::new();
    let mut state = BackupState::Done;
    let mut problem: Option<BackupProblem> = None;
    for planned in &plan.distros {
        // Cancelling acts before every export and while reading (B6, B8).
        if cancel.is_cancelled() {
            state = BackupState::Cancelled;
            break;
        }
        let file = file_name_of(&planned.name).map_err(|code| {
            StoreError::new(code, format!("the distro name {:?} cannot become a file name", planned.name))
        })?;
        // Before each export the name must still belong to the same GUID (B8).
        match host.registered() {
            Ok(listed) => {
                let still_there = listed
                    .iter()
                    .any(|entry| entry.guid == planned.guid && entry.name.eq_ignore_ascii_case(&planned.name));
                if !still_there {
                    state = BackupState::Failed;
                    problem = Some(BackupProblem {
                        distro: planned.name.clone(),
                        code: "distro-changed".to_string(),
                        detail: "the distro name no longer belongs to the same identifier".to_string(),
                    });
                    break;
                }
            }
            Err(error) => {
                state = BackupState::Failed;
                problem = Some(BackupProblem {
                    distro: planned.name.clone(),
                    code: "registry-unreadable".to_string(),
                    detail: error,
                });
                break;
            }
        }
        let partial = plan.destination.join(format!("{file}.tar.partial"));
        let finished = plan.destination.join(format!("{file}.tar"));
        // L20: WSL opens the target with CREATE_ALWAYS, so it would overwrite an existing file.
        if fs::symlink_metadata(&partial).is_ok() || fs::symlink_metadata(&finished).is_ok() {
            state = BackupState::Failed;
            problem = Some(BackupProblem {
                distro: planned.name.clone(),
                code: "target-exists".to_string(),
                detail: "the export target already exists".to_string(),
            });
            break;
        }
        if cancel.is_cancelled() {
            state = BackupState::Cancelled;
            break;
        }
        observe(&BackupEvent::Started(planned.name.clone()));
        let output = match host.export(&planned.name, &partial, cancel) {
            Ok(output) => output,
            Err(error) => {
                remove_partial(&partial, &planned.name, &mut cleanup_failed);
                state = BackupState::Failed;
                problem = Some(BackupProblem {
                    distro: planned.name.clone(),
                    code: "export-failed".to_string(),
                    detail: error,
                });
                break;
            }
        };
        if cancel.is_cancelled() {
            remove_partial(&partial, &planned.name, &mut cleanup_failed);
            state = BackupState::Cancelled;
            break;
        }
        if output.exit_code != Some(0) {
            remove_partial(&partial, &planned.name, &mut cleanup_failed);
            state = BackupState::Failed;
            problem = Some(BackupProblem {
                distro: planned.name.clone(),
                code: "export-failed".to_string(),
                detail: export_detail(&output),
            });
            break;
        }
        // The copy is only renamed once it passes its checks (B4, B5).
        observe(&BackupEvent::Checking(planned.name.clone()));
        let checked = match check_tar(&partial, cancel) {
            Ok(checked) => checked,
            Err(code) => {
                remove_partial(&partial, &planned.name, &mut cleanup_failed);
                if cancel.is_cancelled() {
                    state = BackupState::Cancelled;
                } else {
                    state = BackupState::Failed;
                    problem = Some(BackupProblem {
                        distro: planned.name.clone(),
                        code: code.to_string(),
                        detail: "the copy does not pass the checks; it does not prove it can be imported".to_string(),
                    });
                }
                break;
            }
        };
        if cancel.is_cancelled() {
            remove_partial(&partial, &planned.name, &mut cleanup_failed);
            state = BackupState::Cancelled;
            break;
        }
        // The copy reaches the disk before the manifest is written (B6).
        if let Err(code) = sync_copy(&partial) {
            remove_partial(&partial, &planned.name, &mut cleanup_failed);
            state = BackupState::Failed;
            problem = Some(BackupProblem {
                distro: planned.name.clone(),
                code: code.to_string(),
                detail: "the copy could not be flushed to disk".to_string(),
            });
            break;
        }
        if let Err(error) = fs::rename(&partial, &finished) {
            remove_partial(&partial, &planned.name, &mut cleanup_failed);
            state = BackupState::Failed;
            problem = Some(BackupProblem {
                distro: planned.name.clone(),
                code: "rename-failed".to_string(),
                detail: error.kind().to_string(),
            });
            break;
        }
        copied.push(ManifestEntry {
            guid: planned.guid.clone(),
            name: planned.name.clone(),
            file: format!("{file}.tar"),
            size: checked.bytes,
            sha256: checked.sha256,
            time: now_ms(),
        });
        observe(&BackupEvent::Checked(planned.name.clone()));
    }
    let copied_names: Vec<String> = copied.iter().map(|entry| entry.name.clone()).collect();
    let missing: Vec<String> = plan
        .distros
        .iter()
        .map(|distro| distro.name.clone())
        .filter(|name| !copied_names.contains(name))
        .collect();
    // A folder the run wrote nothing into is not left behind; a folder with content (finished
    // copies, a partial that could not be removed) is kept.
    if copied.is_empty() {
        remove_folder_if_empty(&plan.destination);
    }
    if state == BackupState::Done {
        // The manifest is written last; without it the backup is not complete (B6).
        let manifest_path = plan.destination.join(MANIFEST);
        match write_manifest(&manifest_path, &copied) {
            Ok(()) => {
                return Ok(BackupOutcome {
                    state,
                    copied: copied_names,
                    missing,
                    manifest: Some(manifest_path),
                    problem: None,
                    cleanup_failed,
                })
            }
            // The copies exist and must be reported, although the backup is not complete.
            Err(error) => {
                state = BackupState::Failed;
                problem = Some(BackupProblem {
                    distro: String::new(),
                    code: "manifest-unwritable".to_string(),
                    detail: error.to_string(),
                });
            }
        }
    }
    Ok(BackupOutcome { state, copied: copied_names, missing, manifest: None, problem, cleanup_failed })
}

/// The outcome of a run cancelled before it wrote anything.
fn cancelled_before_anything(plan: &BackupPlan) -> BackupOutcome {
    BackupOutcome {
        state: BackupState::Cancelled,
        copied: Vec::new(),
        missing: plan.distros.iter().map(|distro| distro.name.clone()).collect(),
        manifest: None,
        problem: None,
        cleanup_failed: Vec::new(),
    }
}

/// Removes the folder only when it is empty; anything inside it is kept.
fn remove_folder_if_empty(folder: &Path) {
    if let Ok(mut entries) = fs::read_dir(folder) {
        if entries.next().is_none() {
            drop(entries);
            let _ = fs::remove_dir(folder);
        }
    }
}

fn write_manifest(path: &Path, copied: &[ManifestEntry]) -> Result<()> {
    let mut journal = Journal::create(path)?;
    for entry in copied {
        let size = entry.size.to_string();
        let time = entry.time.to_string();
        journal.append(&["entry", &entry.guid, &entry.name, &entry.file, &size, &entry.sha256, &time])?;
    }
    journal.append(&["end", MANIFEST_VERSION])
}

/// The exit code and what WSL said, which is the only explanation of a failed export.
fn export_detail(output: &CommandOutput) -> String {
    let said = [&output.stdout, &output.stderr].map(|bytes| decode_windows_text(bytes).trim().to_string());
    let said = said.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
    let code = output.exit_code.map_or("no exit code".to_string(), |code| format!("exit code {code}"));
    if said.is_empty() { code } else { format!("{code}: {said}") }
}

/// True only when the manifest is valid and the file of `guid` still matches its recorded size
/// and SHA-256 (B7). Anything unreadable or damaged is false, never a guess.
pub fn verified(folder: &Path, guid: &str) -> bool {
    let records = match Journal::read(&folder.join(MANIFEST)) {
        Ok(records) => records,
        Err(_) => return false,
    };
    if !records
        .iter()
        .any(|record| record.len() == 2 && record[0] == "end" && record[1] == MANIFEST_VERSION)
    {
        return false;
    }
    let mut entry: Option<(String, u64, String)> = None;
    for record in &records {
        if record.len() == 7 && record[0] == "entry" && record[1] == guid {
            let Ok(size) = record[4].parse::<u64>() else { return false };
            let sha = &record[5];
            if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return false;
            }
            entry = Some((record[3].clone(), size, sha.clone()));
        }
    }
    let Some((file, size, sha)) = entry else { return false };
    // The file name comes from the manifest: only `<safe name>.tar` is accepted.
    let Some(base) = file.strip_suffix(".tar") else { return false };
    if file_name_of(base).is_err() {
        return false;
    }
    let path = folder.join(&file);
    let Ok(meta) = fs::symlink_metadata(&path) else { return false };
    if !meta.is_file() || meta.len() != size {
        return false;
    }
    let Ok(mut file) = fs::File::open(&path) else { return false };
    let mut hasher = Sha256::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => hasher.update(&chunk[..read]),
            Err(_) => return false,
        }
    }
    hasher.finish_hex() == sha
}

/// Refuses to run where an export would stop the distro the engine runs in (B2).
fn refuse_inside_wsl(host: &dyn Host) -> Result<()> {
    if host.os() != "windows" || host.env_var("WSL_DISTRO_NAME").is_some() {
        return Err(StoreError::new(
            "inside-wsl",
            "exporting stops every distro, so a backup cannot run from inside WSL",
        ));
    }
    Ok(())
}

/// The size of a distro's virtual disk; unknown is an error, never zero (B3).
fn measure(host: &dyn Host, guid: &str, name: &str) -> Result<u64> {
    host.disk_size(guid).map_err(|error| StoreError::new("disk-size-unknown", format!("{name}: {error}")))
}

/// Whether a distro is running at this moment. WSL is asked for names only, because the state
/// word of its verbose list can be translated. Anything unreadable is "no": the distro is not
/// searched and its result stays not checked (A2, A3).
fn is_running(host: &dyn Host, name: &str, timeout: Duration, cancel: &Cancel) -> bool {
    let args = ["--list", "--running", "--quiet"].map(String::from);
    match host.run_read_only_until_cancelled(&args, timeout, cancel) {
        Ok(output) if !output.timed_out && !output.truncated && !cancel.is_cancelled() => {
            decode_windows_text(&output.stdout).lines().any(|line| line.trim_end_matches('\r') == name)
        }
        _ => false,
    }
}

/// Searches the ACLs of every distro that is ALREADY running (A2, A3): one constant
/// read-only script per distro, as root, on its own disk only, with a time limit per distro
/// and for all together. A stopped distro is never started for this; its result, and that of
/// any distro the search could not answer within its limits, is "not checked". The search
/// never blocks or fails the preview (A4).
fn search_acls(host: &dyn Host, registered: &[Registered], limits: AclLimits, cancel: &Cancel) -> Vec<Acl> {
    let started = Instant::now();
    registered
        .iter()
        .map(|entry| {
            // A cancel stops the search: no further distro is asked, and none of the answers
            // still on the way is read (a cancelled one must never read as "none", A3).
            if cancel.is_cancelled() {
                return Acl::NotChecked;
            }
            // Asked again right before each search: `wsl.exe -d` would start a distro that
            // stopped while the previous ones were searched.
            let left = || limits.total.saturating_sub(started.elapsed());
            if left().is_zero() || !is_running(host, &entry.name, RUNNING_TIMEOUT.min(left()), cancel) {
                return Acl::NotChecked;
            }
            let left = left();
            if left.is_zero() {
                return Acl::NotChecked;
            }
            let argv: Vec<String> = ["-d", entry.name.as_str(), "-u", "root", "--exec", "/bin/sh", "-c", ACL_SCRIPT, "sh", "/"]
                .iter()
                .map(|part| part.to_string())
                .collect();
            match host.run_read_only_until_cancelled(&argv, limits.per_distro.min(left), cancel) {
                Ok(output) if !output.timed_out && !output.truncated && !cancel.is_cancelled() => parse_acls(&output.stdout),
                _ => Acl::NotChecked,
            }
        })
        .collect()
}

/// Reads the marker line. Anything else — missing, extra or unparseable output — is "not
/// checked", never "none" (A3).
fn parse_acls(stdout: &[u8]) -> Acl {
    let text = decode_windows_text(stdout);
    let parts: Vec<&str> = text.trim().split_whitespace().collect();
    if parts.len() != 3 || parts[0] != "WWM-ACL" {
        return Acl::NotChecked;
    }
    let (Ok(total), Ok(journal)) = (parts[1].parse::<u64>(), parts[2].parse::<u64>()) else {
        return Acl::NotChecked;
    };
    if journal > total {
        return Acl::NotChecked;
    }
    if total == 0 {
        Acl::None
    } else if journal == total {
        Acl::InLogs(journal)
    } else {
        Acl::Elsewhere(total - journal)
    }
}

/// Refuses relative paths and folders inside a distro, because removing the distro would delete
/// the copies. The text is checked first (`\\wsl.localhost\...`, `\\wsl$\...`), then the real
/// location of the nearest existing folder, since a link or a mapped drive hides it.
fn check_destination(destination: &Path) -> Result<()> {
    let inside_wsl = |path: &Path| {
        let text = path.to_string_lossy().replace('\\', "/").to_lowercase() + "/";
        text.contains("wsl.localhost/") || text.contains("wsl$/")
    };
    let refused = StoreError::new(
        "destination-inside-wsl",
        "the backup folder is inside a distro; removing the distro would delete the copies",
    );
    if inside_wsl(destination) {
        return Err(refused);
    }
    if !destination.is_absolute() {
        return Err(StoreError::new("invalid-path", "the backup folder must be an absolute path"));
    }
    let real = destination
        .ancestors()
        .find(|path| path.exists())
        .and_then(|path| fs::canonicalize(path).ok())
        .ok_or_else(|| StoreError::new("invalid-path", "cannot tell where the backup folder really is"))?;
    if inside_wsl(&real) {
        return Err(refused);
    }
    // A parent that does not exist cannot hold the folder; the error would only surface later,
    // half-way through the run.
    if let Some(parent) = destination.parent() {
        if !parent.exists() {
            return Err(StoreError::new("parent-missing", "the folder above the backup folder does not exist"));
        }
    }
    Ok(())
}

/// The `backupId`: distros (GUID and name), folder and commands, never the sizes (B3).
fn backup_id_of(distros: &[BackupDistro], destination: &Path, commands: &[Vec<String>]) -> String {
    let mut payload = String::from("backup-1");
    for distro in distros {
        payload.push_str(&format!("\u{1f}{}\u{1f}{}", distro.guid, distro.name));
    }
    payload.push('\u{1e}');
    payload.push_str(&destination.to_string_lossy());
    for command in commands {
        payload.push('\u{1e}');
        payload.push_str(&command.join("\u{1f}"));
    }
    format!("backup-{}", &sha256_hex(payload.as_bytes())[..16])
}

/// Distro names become file names: refuse anything Windows cannot use (reserved names, trailing
/// dots or spaces, separators, control characters) or that is too long.
fn file_name_of(name: &str) -> std::result::Result<String, &'static str> {
    const RESERVED: [&str; 24] = [
        "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
        "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if name.is_empty() || name.len() > 200 {
        return Err("bad-name");
    }
    if name == "." || name == ".." {
        return Err("bad-name");
    }
    if name.bytes().any(|byte| byte < 0x20 || byte == 0x7F) {
        return Err("bad-name");
    }
    if name
        .chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
    {
        return Err("bad-name");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("bad-name");
    }
    // The base name before the first dot must not be a reserved device name.
    let base = name.split('.').next().unwrap_or("");
    if RESERVED.iter().any(|reserved| reserved.eq_ignore_ascii_case(base)) {
        return Err("bad-name");
    }
    Ok(name.to_string())
}

/// A checked copy: the bytes read and their SHA-256, computed while streaming (B5).
#[derive(Debug, PartialEq, Eq)]
struct CheckedTar {
    bytes: u64,
    sha256: String,
}

/// Reads a tar from its first header to its two zero end blocks with valid header checksums,
/// accepting octal and base-256 size fields and pax and GNU long-name entries (B5). The file is
/// never held whole in memory, and cancelling stops the reading (B6). The check does not prove
/// the copy can be imported.
fn check_tar(path: &Path, cancel: &Cancel) -> std::result::Result<CheckedTar, &'static str> {
    let mut file = fs::File::open(path).map_err(|_| "tar-missing")?;
    let mut scan = TarScan::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err("tar-cancelled");
        }
        let read = file.read(&mut chunk).map_err(|_| "tar-unreadable")?;
        if read == 0 {
            break;
        }
        scan.push(&chunk[..read])?;
    }
    scan.finish()
}

struct TarScan {
    hasher: Sha256,
    total: u64,
    buf: Vec<u8>,
    last_zero: bool,
    ended: bool,
    data_left: u64,
    collect: Option<(u8, Vec<u8>)>,
    long_name: Option<String>,
    pax_path: Option<String>,
    pax_size: Option<u64>,
    has_etc: bool,
}

impl TarScan {
    fn new() -> Self {
        Self {
            hasher: Sha256::new(),
            total: 0,
            buf: Vec::new(),
            last_zero: false,
            ended: false,
            data_left: 0,
            collect: None,
            long_name: None,
            pax_path: None,
            pax_size: None,
            has_etc: false,
        }
    }

    fn push(&mut self, bytes: &[u8]) -> std::result::Result<(), &'static str> {
        self.hasher.update(bytes);
        self.total += bytes.len() as u64;
        if self.buf.is_empty() {
            // The common case: process the blocks in place, keep only the remainder.
            let full = bytes.len() - bytes.len() % 512;
            for block in bytes[..full].chunks_exact(512) {
                let mut array = [0u8; 512];
                array.copy_from_slice(block);
                self.block(&array)?;
            }
            self.buf = bytes[full..].to_vec();
        } else {
            self.buf.extend_from_slice(bytes);
            let full = self.buf.len() - self.buf.len() % 512;
            for index in 0..full / 512 {
                let mut array = [0u8; 512];
                array.copy_from_slice(&self.buf[index * 512..index * 512 + 512]);
                self.block(&array)?;
            }
            self.buf.drain(..full);
        }
        Ok(())
    }

    fn block(&mut self, block: &[u8; 512]) -> std::result::Result<(), &'static str> {
        if self.ended {
            // Only zero padding may follow the end marker.
            if block.iter().any(|&byte| byte != 0) {
                return Err("tar-corrupt");
            }
            return Ok(());
        }
        if self.data_left > 0 {
            if let Some((_, data)) = &mut self.collect {
                data.extend_from_slice(block);
            }
            // The last data block of an entry is padded with zeros inside the block.
            self.data_left = self.data_left.saturating_sub(512);
            if self.data_left == 0 {
                self.finish_meta()?;
            }
            return Ok(());
        }
        if block.iter().all(|&byte| byte == 0) {
            if self.last_zero {
                self.ended = true;
            } else {
                self.last_zero = true;
            }
            return Ok(());
        }
        self.last_zero = false;
        check_checksum(block)?;
        let typeflag = block[156];
        // A pax size belongs to the next real entry, never to another metadata header, and it
        // replaces the header's own field, which may then be unusable.
        let metadata = matches!(typeflag, b'L' | b'K' | b'x' | b'X' | b'g');
        let size = match self.pax_size {
            Some(size) if !metadata => size,
            _ => field_size(block)?,
        };
        match typeflag {
            b'L' | b'K' | b'x' | b'X' | b'g' => {
                if size > MAX_META_PAYLOAD {
                    return Err("tar-corrupt");
                }
                if size == 0 {
                    self.finish_meta()?;
                } else {
                    self.collect = Some((typeflag, Vec::new()));
                    self.data_left = size;
                }
            }
            _ => {
                let name = self.resolve_name(block);
                self.mark_etc(&name);
                self.long_name = None;
                self.pax_path = None;
                self.pax_size = None;
                self.data_left = size;
            }
        }
        Ok(())
    }

    /// A metadata payload just ended: a GNU long name or pax records for the next entry.
    fn finish_meta(&mut self) -> std::result::Result<(), &'static str> {
        if let Some((kind, data)) = self.collect.take() {
            match kind {
                b'L' => {
                    let end = data.iter().position(|&byte| byte == 0).unwrap_or(data.len());
                    self.long_name = Some(String::from_utf8_lossy(&data[..end]).into_owned());
                }
                b'x' | b'X' => {
                    let pax = parse_pax(&data)?;
                    self.pax_path = pax.path;
                    self.pax_size = pax.size;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn resolve_name(&self, block: &[u8; 512]) -> String {
        if let Some(name) = &self.long_name {
            return name.clone();
        }
        if let Some(name) = &self.pax_path {
            return name.clone();
        }
        let mut name = nul_terminated(&block[..100]);
        // The prefix field only belongs to the POSIX format, whose magic ends in a NUL; the old
        // GNU magic is `ustar` followed by spaces, and its extra field means something else.
        if block[257..262] == *b"ustar" && block[262] == 0 {
            let prefix = nul_terminated(&block[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        name
    }

    /// The copy must contain `etc/` entries (B5).
    fn mark_etc(&mut self, name: &str) {
        let mut name = name;
        while let Some(rest) = name.strip_prefix("./") {
            name = rest;
        }
        let name = name.strip_prefix('/').unwrap_or(name);
        let name = name.trim_end_matches('/');
        if name == "etc" || name.starts_with("etc/") {
            self.has_etc = true;
        }
    }

    fn finish(self) -> std::result::Result<CheckedTar, &'static str> {
        if self.total == 0 {
            return Err("tar-empty");
        }
        if !self.buf.is_empty() || self.data_left > 0 || !self.ended {
            return Err("tar-truncated");
        }
        if !self.has_etc {
            return Err("tar-missing-etc");
        }
        Ok(CheckedTar { bytes: self.total, sha256: self.hasher.finish_hex() })
    }
}

/// One pax header's overrides for the entry that follows it.
#[derive(Default, Debug, PartialEq, Eq)]
struct Pax {
    path: Option<String>,
    size: Option<u64>,
}

/// Parses pax records by their declared length, never by newline: each record is
/// `<len> key=value\n`, where the length covers itself. Padding NULs are skipped; a length
/// beyond the payload or a non-numeric one, and an unparseable `size`, are corrupt.
fn parse_pax(data: &[u8]) -> std::result::Result<Pax, &'static str> {
    let mut out = Pax::default();
    let mut position = 0usize;
    while position < data.len() {
        if data[position] == 0 {
            position += 1;
            continue;
        }
        let Some(space) = data[position..].iter().position(|&byte| byte == b' ').map(|at| position + at) else {
            return Err("tar-corrupt");
        };
        let Ok(length) = std::str::from_utf8(&data[position..space]).map_err(|_| "tar-corrupt")?.parse::<usize>() else {
            return Err("tar-corrupt");
        };
        if length == 0 || length > data.len() - position {
            return Err("tar-corrupt");
        }
        let text = String::from_utf8_lossy(&data[position..position + length]);
        position += length;
        let Some((_, body)) = text.split_once(' ') else {
            return Err("tar-corrupt");
        };
        let body = body.strip_suffix('\n').unwrap_or(body);
        if let Some(value) = body.strip_prefix("path=") {
            out.path = Some(value.to_string());
        } else if let Some(value) = body.strip_prefix("GNU.sparse.name=") {
            out.path = Some(value.to_string());
        } else if let Some(value) = body.strip_prefix("size=") {
            out.size = Some(value.parse::<u64>().map_err(|_| "tar-corrupt")?);
        }
    }
    Ok(out)
}

fn nul_terminated(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Flushes a finished copy to disk before it is renamed (B6). Windows needs a handle opened
/// for writing; opening in append mode changes nothing.
fn sync_copy(path: &Path) -> std::result::Result<(), &'static str> {
    let file = fs::OpenOptions::new().append(true).open(path).map_err(|_| "copy-unopenable")?;
    file.sync_all().map_err(|_| "copy-unsynced")
}

/// Removes the partial file this run created (B6); a failure is reported, not ignored.
fn remove_partial(partial: &Path, distro: &str, cleanup_failed: &mut Vec<String>) {
    if fs::symlink_metadata(partial).is_ok() && fs::remove_file(partial).is_err() {
        cleanup_failed.push(distro.to_string());
    }
}

fn check_checksum(block: &[u8; 512]) -> std::result::Result<(), &'static str> {
    let text = nul_terminated(&block[148..156]);
    let digits: String = text.chars().filter(|c| ('0'..='7').contains(c)).collect();
    let stored = u32::from_str_radix(&digits, 8).map_err(|_| "tar-corrupt")?;
    let computed: u32 = block
        .iter()
        .enumerate()
        .map(|(index, &byte)| if (148..156).contains(&index) { 0x20 } else { byte as u32 })
        .sum();
    if stored != computed {
        return Err("tar-corrupt");
    }
    Ok(())
}

/// A size field in octal or base 256 (B5).
fn field_size(block: &[u8; 512]) -> std::result::Result<u64, &'static str> {
    let field = &block[124..136];
    if field[0] & 0x80 != 0 {
        if field[0] == 0xFF {
            return Err("tar-corrupt");
        }
        let mut value: u128 = (field[0] & 0x7F) as u128;
        for &byte in &field[1..] {
            value = (value << 8) | byte as u128;
        }
        u64::try_from(value).map_err(|_| "tar-corrupt")
    } else {
        let text = nul_terminated(field);
        let trimmed = text.trim_matches(' ');
        if trimmed.is_empty() {
            return Err("tar-corrupt");
        }
        u64::from_str_radix(trimmed, 8).map_err(|_| "tar-corrupt")
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use std::io::Write;

    #[test]
    fn pax_records_are_parsed_by_their_declared_length() {
        // The value contains a newline: only the declared length can find where it ends.
        let payload = format!("{}{}", pax_of("path", "etc/a\nb"), pax_of("size", "6"));
        let pax = parse_pax(payload.as_bytes()).unwrap();
        assert_eq!(pax.path.as_deref(), Some("etc/a\nb"));
        assert_eq!(pax.size, Some(6));
        // Padding NULs after the last record are skipped.
        let padded = format!("{}{}", pax_of("path", "etc/c"), "\0\0\0");
        let pax = parse_pax(padded.as_bytes()).unwrap();
        assert_eq!(pax.path.as_deref(), Some("etc/c"));
        assert_eq!(pax.size, None);
        // A declared length beyond the payload, or a non-numeric one, is corrupt.
        assert_eq!(parse_pax(b"999 x"), Err("tar-corrupt"));
        assert_eq!(parse_pax(b"no-number x"), Err("tar-corrupt"));
    }

    #[test]
    fn check_tar_stops_reading_when_cancelled() {
        let base = std::env::temp_dir().join(format!("wwm-check-cancel-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let path = base.join("big.tar");
        let mut file = fs::File::create(&path).unwrap();
        let block = [0x41u8; 512];
        file.write_all(&ustar_of("etc/big", 32 * 1024 * 1024, b'0')).unwrap();
        for _ in 0..32 * 1024 * 1024 / 512 {
            file.write_all(&block).unwrap();
        }
        file.write_all(&[0u8; 1024]).unwrap();
        drop(file);
        let cancel = Cancel::default();
        cancel.cancel();
        assert_eq!(check_tar(&path, &cancel), Err("tar-cancelled"));
        assert!(check_tar(&path, &Cancel::default()).is_ok());
        let _ = fs::remove_dir_all(&base);
    }

    fn pax_of(key: &str, value: &str) -> String {
        let body = format!("{key}={value}");
        let mut len = body.len() + 3;
        loop {
            let candidate = format!("{len} {body}\n");
            if candidate.len() == len {
                break;
            }
            len = candidate.len();
        }
        format!("{len} {body}\n")
    }

    fn ustar_of(name: &str, size: u64, typeflag: u8) -> [u8; 512] {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        header[156] = typeflag;
        header[257..263].copy_from_slice(b"ustar\0");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|&byte| byte as u32).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        header
    }
}
