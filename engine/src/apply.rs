//! Recoverable changes to files under one authorized root.
//!
//! Flow: `preview` → `authorize` → `apply`, then `resume` or `rollback` if needed. Every write is
//! backed up and journaled first, and a file edited by someone else is never overwritten.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::store::{
    create_private, mode_of, now_ms, set_mode, sha256_hex, sync_dir, sync_opened, Journal, Result, Store, StoreError,
};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const JOURNAL_VERSION: &str = "3";

#[derive(Clone)]
pub enum Change {
    /// The whole file, with exactly these permissions. Replacing an existing one needs explicit authorization.
    File { content: Vec<u8>, mode: u32 },
    /// A marked block inside a text file that uses `#` comments; the rest, including the
    /// permissions, is preserved.
    Block { id: String, body: String },
}

#[derive(Clone)]
pub struct FileStep {
    pub id: String,
    /// Relative to the authorized root, without `.` or `..`.
    pub target: String,
    pub change: Change,
}

impl FileStep {
    pub fn file(id: &str, target: &str, content: &[u8], mode: u32) -> Self {
        Self { id: id.into(), target: target.into(), change: Change::File { content: content.to_vec(), mode } }
    }

    pub fn block(id: &str, target: &str, block: &str, body: &str) -> Self {
        Self { id: id.into(), target: target.into(), change: Change::Block { id: block.into(), body: body.into() } }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    /// Already as requested: nothing will be written.
    None,
    Create,
    UpdateBlock,
    /// Replaces a whole existing file.
    Replace,
}

/// What is on disk, or what a step will leave there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    hash: String,
    mode: u32,
}

fn encode(entry: &Option<Entry>) -> String {
    entry.as_ref().map_or("absent".into(), |e| format!("{}:{:o}", e.hash, e.mode))
}

fn decode(text: &str) -> Option<Option<Entry>> {
    if text == "absent" {
        return Some(None);
    }
    let (hash, mode) = text.split_once(':')?;
    Some(Some(Entry { hash: hash.to_string(), mode: u32::from_str_radix(mode, 8).ok()? }))
}

pub struct PreviewStep {
    pub id: String,
    pub target: String,
    pub action: FileAction,
    /// Current content (`None` when absent) and resulting content, for showing a diff.
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
    /// Unix permissions before and after (0 on other systems).
    pub before_mode: Option<u32>,
    pub after_mode: u32,
    prev: Option<Entry>,
    next: Entry,
}

impl fmt::Debug for PreviewStep {
    /// Omits contents: they may be private and must not end up in logs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreviewStep").field("id", &self.id).field("action", &self.action).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Preview {
    pub steps: Vec<PreviewStep>,
    root: String,
}

/// Consent for exactly one preview. It stops being valid if any file or change differs.
#[derive(Clone, Debug)]
pub struct Authorization {
    digest: String,
}

impl Preview {
    /// `replacing` must name every step that replaces a whole existing file.
    pub fn authorize(&self, replacing: &[&str]) -> Result<Authorization> {
        for step in &self.steps {
            if step.action == FileAction::Replace && !replacing.contains(&step.id.as_str()) {
                return Err(StoreError::new("replacement-not-authorized", "replaces an existing file").at(&step.id));
            }
        }
        Ok(Authorization { digest: self.digest() })
    }

    fn digest(&self) -> String {
        let mut text = self.root.clone();
        for step in &self.steps {
            let next = encode(&Some(step.next.clone()));
            for field in [&format!("{:?}", step.action), &step.id, &step.target, &encode(&step.prev), &next] {
                text.push_str(&format!("{}:{field}", field.len()));
            }
        }
        sha256_hex(text.as_bytes())
    }
}

/// Requests a stop; it takes effect between steps, never in the middle of a write.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Progress, in order. `Backup` is durable before `Started`, and `Started` before any write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Backup,
    Started(String),
    /// New content is ready beside the target, which is still unchanged.
    Staged(String),
    Written(String),
    Verified(String),
    Restored(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Done,
    Partial,
    Cancelled,
    /// The process died; `resume` or `rollback` is required before applying anything else.
    Interrupted,
    RolledBack,
    RollbackIncomplete,
}

impl RunState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Partial => "partial",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::RolledBack => "rolled-back",
            Self::RollbackIncomplete => "rollback-incomplete",
        }
    }

    fn parse(label: &str) -> Option<Self> {
        [Self::Done, Self::Partial, Self::Cancelled, Self::RolledBack, Self::RollbackIncomplete]
            .into_iter()
            .find(|state| state.label() == label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub step: String,
    pub code: &'static str,
    /// Private copy of the original file, when there was one, to merge or export by hand.
    pub backup: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub state: RunState,
    /// `None` when nothing had to change, so no execution was recorded.
    pub run: Option<String>,
    /// Files changed by this call.
    pub written: usize,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    pub id: String,
    pub state: RunState,
}

struct RunStep {
    id: String,
    target: String,
    /// Hash of the absolute target, to recognise it from overlapping roots.
    key: String,
    prev: Option<Entry>,
    next: Entry,
    /// The file may hold this execution's write: set when the step starts, cleared once it is
    /// known that nothing was written or that it was restored.
    touched: bool,
    verified: bool,
    staged: Option<(String, String)>,
    /// Directories this step created and has not removed yet, outermost first, with their identity.
    dirs: Vec<(String, String)>,
}

struct Run {
    /// Hash of the root path the execution belongs to.
    root: String,
    steps: Vec<RunStep>,
    state: RunState,
    rolling_back: bool,
    returned: Vec<String>,
}

/// A located path. Its existing parents stay open and the path goes through the last one, so
/// replacing a directory with a link in the meantime cannot redirect a write.
struct Place {
    path: PathBuf,
    dirs: Vec<fs::File>,
}

impl Place {
    /// Pins the directory at `path`, which must still be the one described by `seen`.
    #[cfg(target_os = "linux")]
    fn enter(&mut self, seen: &fs::Metadata) -> Result<()> {
        use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
        let dir = fs::File::open(&self.path)?;
        let held = dir.metadata()?;
        if !seen.is_dir() || (held.dev(), held.ino()) != (seen.dev(), seen.ino()) {
            return Err(StoreError::new("unsafe-path", "a directory was replaced"));
        }
        self.path = format!("/proc/self/fd/{}", dir.as_raw_fd()).into();
        self.dirs.push(dir);
        Ok(())
    }

    /// Never reached, because `Workspace::open` refuses these systems; fails closed anyway.
    #[cfg(not(target_os = "linux"))]
    fn enter(&mut self, _: &fs::Metadata) -> Result<()> {
        Err(StoreError::new("unsupported-platform", "directories cannot be pinned here"))
    }

    fn parent_identity(&self) -> Result<String> {
        self.dirs.last().map_or(Ok(String::new()), |dir| identity(&dir.metadata()?))
    }

    /// Makes entries created, replaced or removed along the path survive a crash.
    fn sync(&self) -> Result<()> {
        self.dirs.iter().try_for_each(|dir| Ok(sync_opened(dir)?))
    }
}

impl std::ops::Deref for Place {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

pub struct Workspace {
    root: PathBuf,
    dir: fs::File,
    store: Store,
}

impl Workspace {
    /// `root` bounds every write; `state` holds private backups and the journal.
    /// Only available on Linux, where parent directories can be pinned while writing.
    pub fn open(root: &Path, state: &Path) -> Result<Self> {
        Self::open_on(std::env::consts::OS, root, state)
    }

    fn open_on(os: &str, root: &Path, state: &Path) -> Result<Self> {
        if os != "linux" {
            return Err(StoreError::new("unsupported-platform", "files can only be changed from Linux (WSL)"));
        }
        if !root.is_absolute() {
            return Err(StoreError::new("invalid-path", "root must be absolute"));
        }
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(StoreError::new("invalid-path", "root must be a directory"));
        }
        let dir = fs::File::open(&root)?;
        identity(&dir.metadata()?)?;
        Ok(Self { root, dir, store: Store::open(state)? })
    }

    /// Computes the result of `steps` without writing anything under the root.
    pub fn preview(&self, steps: &[FileStep]) -> Result<Preview> {
        let mut out: Vec<PreviewStep> = Vec::new();
        for step in steps {
            self.check_step(step, &out)?;
            let (path, _) = self.locate(&step.target).map_err(|e| e.at(&step.id))?;
            let current = self.read_entry(&path).map_err(|e| e.at(&step.id))?;
            let (prev, before) = match current {
                Some((entry, data)) => (Some(entry), Some(data)),
                None => (None, None),
            };
            let (after, new_mode) = match &step.change {
                Change::File { content, mode } => (content.clone(), *mode),
                Change::Block { id, body } => {
                    let merged = merge_block(before.as_deref().unwrap_or_default(), id, body);
                    (merged.map_err(|e| e.at(&step.id))?, 0o644)
                }
            };
            if after.len() as u64 > MAX_FILE_BYTES {
                return Err(StoreError::new("too-large", "file is over 16 MiB").at(&step.id));
            }
            let mode = match (&prev, &step.change) {
                (Some(prev), Change::Block { .. }) => prev.mode,
                _ if cfg!(unix) => new_mode,
                _ => 0,
            };
            let next = Entry { hash: sha256_hex(&after), mode };
            let before_mode = prev.as_ref().map(|p| p.mode);
            let action = match (&prev, &step.change) {
                (None, _) => FileAction::Create,
                (Some(prev), _) if *prev == next => FileAction::None,
                (Some(_), Change::Block { .. }) => FileAction::UpdateBlock,
                (Some(_), Change::File { .. }) => FileAction::Replace,
            };
            out.push(PreviewStep {
                id: step.id.clone(),
                target: step.target.clone(),
                action,
                before,
                after,
                before_mode,
                after_mode: mode,
                prev,
                next,
            });
        }
        Ok(Preview { steps: out, root: self.root_hash() })
    }

    /// Applies an authorized preview. The first failure stops the execution as `Partial`.
    pub fn apply(
        &self,
        steps: &[FileStep],
        authorization: &Authorization,
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        self.check_unfinished(None)?;
        let preview = self.preview(steps)?;
        if preview.digest() != authorization.digest {
            return Err(StoreError::new("authorization-stale", "files or changes differ from the authorized preview"));
        }
        for step in preview.steps.iter().filter(|s| s.action == FileAction::None) {
            // Already in place, but the attempt that wrote it may have failed before syncing it.
            self.locate(&step.target).and_then(|(path, _)| path.sync()).map_err(|e| e.at(&step.id))?;
        }
        let pending: Vec<_> = preview.steps.iter().filter(|s| s.action != FileAction::None).collect();
        if pending.is_empty() {
            return Ok(Outcome { state: RunState::Done, run: None, written: 0, problems: Vec::new() });
        }

        let id = self.store.create_run()?;
        for (index, step) in pending.iter().enumerate() {
            if let Some(before) = &step.before {
                self.store.write_blob(&id, &old_name(index), before)?;
            }
            self.store.write_blob(&id, &new_name(index), &step.after)?;
        }
        let mut journal = Journal::create(&self.journal_path(&id))?;
        journal.append(&["begin", JOURNAL_VERSION, &now_ms().to_string(), &authorization.digest, &self.root_hash()])?;
        for step in &pending {
            let next = encode(&Some(step.next.clone()));
            let key = sha256_hex(self.root.join(&step.target).as_os_str().as_encoded_bytes());
            journal.append(&["plan", &step.id, &step.target, &key, &encode(&step.prev), &next])?;
        }
        journal.append(&["prepared", &now_ms().to_string()])?;
        observe(&Event::Backup);
        let run = self.load(&id)?.ok_or_else(corrupt)?;
        self.execute(&id, run, journal, cancel, observe)
    }

    /// Continues an interrupted, partial or cancelled execution from its stored content.
    pub fn resume(&self, id: &str, cancel: &Cancel, observe: &mut dyn FnMut(&Event)) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        let run = self.find(id)?;
        self.check_unfinished(Some(id))?;
        if run.rolling_back {
            return Err(StoreError::new("not-resumable", "a rollback has already started"));
        }
        if run.state == RunState::Done {
            return Err(StoreError::new("not-resumable", "the execution is already complete"));
        }
        let mut journal = Journal::reopen(&self.journal_path(id))?;
        journal.append(&["resume", &now_ms().to_string()])?;
        self.execute(id, run, journal, cancel, observe)
    }

    /// Restores what this execution changed, newest step first. Files edited since then are kept
    /// and reported. Calling it again retries whatever is left.
    pub fn rollback(&self, id: &str, observe: &mut dyn FnMut(&Event)) -> Result<Outcome> {
        let _lock = self.store.lock()?;
        let run = self.find(id)?;
        self.check_unfinished(Some(id))?;
        if run.state == RunState::RolledBack {
            return Err(StoreError::new("already-rolled-back", "the execution was already rolled back"));
        }
        let newer = self.newer_targets(id)?;
        let mut journal = Journal::reopen(&self.journal_path(id))?;
        journal.append(&["rollback", &now_ms().to_string()])?;
        let (mut written, mut problems) = (0, Vec::new());
        for (index, step) in run.steps.iter().enumerate().rev() {
            if !step.touched && step.dirs.is_empty() {
                continue;
            }
            // The file is recorded as restored before its directories, so a retry never redoes it.
            let result = (|| {
                if step.touched {
                    written += usize::from(self.restore(id, index, step, &newer, &mut journal)?);
                    journal.append(&["restored", &index.to_string(), &now_ms().to_string()])?;
                }
                self.remove_dirs(index, step, &mut journal)
            })();
            match result {
                Ok(()) => observe(&Event::Restored(step.id.clone())),
                Err(error) => {
                    journal.append(&["failed", &index.to_string(), error.code, &now_ms().to_string()])?;
                    problems.push(self.problem(id, index, step, &error));
                }
            }
        }
        let state = if problems.is_empty() { RunState::RolledBack } else { RunState::RollbackIncomplete };
        journal.append(&["end", state.label(), &now_ms().to_string()])?;
        Ok(Outcome { state, run: Some(id.to_string()), written, problems })
    }

    /// Recorded executions, oldest first.
    pub fn runs(&self) -> Result<Vec<RunInfo>> {
        let mut out = Vec::new();
        for id in self.store.run_ids()? {
            if let Some(run) = self.load(&id)? {
                out.push(RunInfo { id, state: run.state });
            }
        }
        Ok(out)
    }

    /// Ids of the steps a recorded execution planned, for callers that need to know what it did.
    pub fn run_steps(&self, id: &str) -> Result<Vec<String>> {
        Ok(self.find(id)?.steps.into_iter().map(|step| step.id).collect())
    }

    /// An interrupted execution must be settled before any other one changes files.
    fn check_unfinished(&self, except: Option<&str>) -> Result<()> {
        let unfinished = |run: &RunInfo| run.state == RunState::Interrupted && Some(run.id.as_str()) != except;
        match self.runs()?.into_iter().find(unfinished) {
            Some(run) => Err(StoreError::new("unfinished-run", format!("resume or roll back {} first", run.id))),
            None => Ok(()),
        }
    }

    /// Targets now holding the work of executions newer than `id`, which `id` must not change.
    fn newer_targets(&self, id: &str) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for other in self.store.run_ids()?.into_iter().filter(|other| other.as_str() > id) {
            if let Some(run) = self.load(&other)? {
                out.extend(run.steps.into_iter().filter(|step| step.touched).map(|step| step.key));
            }
        }
        Ok(out)
    }

    fn root_hash(&self) -> String {
        sha256_hex(self.root.as_os_str().as_encoded_bytes())
    }

    fn execute(
        &self,
        id: &str,
        run: Run,
        mut journal: Journal,
        cancel: &Cancel,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<Outcome> {
        let newer = self.newer_targets(id)?;
        let (mut state, mut written, mut problems) = (RunState::Done, 0, Vec::new());
        for (index, step) in run.steps.iter().enumerate() {
            if cancel.is_cancelled() {
                state = RunState::Cancelled;
                break;
            }
            match self.advance(id, index, step, &newer, &mut journal, observe) {
                Ok(changed) => {
                    written += usize::from(changed);
                    if !step.verified {
                        journal.append(&["verified", &index.to_string(), &now_ms().to_string()])?;
                    }
                    observe(&Event::Verified(step.id.clone()));
                }
                Err(error) => {
                    journal.append(&["failed", &index.to_string(), error.code, &now_ms().to_string()])?;
                    problems.push(self.problem(id, index, step, &error));
                    state = RunState::Partial;
                    break;
                }
            }
        }
        journal.append(&["end", state.label(), &now_ms().to_string()])?;
        Ok(Outcome { state, run: Some(id.to_string()), written, problems })
    }

    /// Brings one step to its final content. Returns whether it had to write.
    fn advance(
        &self,
        id: &str,
        index: usize,
        step: &RunStep,
        newer: &BTreeSet<String>,
        journal: &mut Journal,
        observe: &mut dyn FnMut(&Event),
    ) -> Result<bool> {
        let (path, missing) = self.locate(&step.target)?;
        self.clear_temp(id, index, &path)?;
        let current = self.entry(&path)?;
        if current.as_ref() == Some(&step.next) {
            // An earlier attempt may have failed after the write but before syncing it.
            path.sync()?;
            return Ok(false);
        }
        if newer.contains(&step.key) {
            return Err(superseded());
        }
        // Once verified, returning to the old content is also somebody else's edit.
        if current != step.prev || step.verified {
            return Err(external_change());
        }
        if step.touched && matches!(&step.staged, Some((_, dir)) if self.parent_identity(&step.target)? != *dir) {
            return Err(external_change());
        }
        let content = self.store.read_blob(id, &new_name(index), &step.next.hash)?;
        if let Some(prev) = &step.prev {
            self.store.read_blob(id, &old_name(index), &prev.hash)?;
        }
        let number = index.to_string();
        journal.append(&["started", &number, &now_ms().to_string()])?;
        observe(&Event::Started(step.id.clone()));
        let mut swapped = false;
        let result = self.create_dirs(&missing, &number, journal).and_then(|()| {
            // Located again: the parents may have been replaced since the first look.
            let (path, missing) = self.locate(&step.target)?;
            if !missing.is_empty() {
                return Err(external_change());
            }
            self.write(id, index, &path, &content, &step.next, &step.prev, &mut swapped, &mut |file| {
                let dir = path.parent_identity()?;
                journal.append(&["staged", &number, file, &dir])?;
                observe(&Event::Staged(step.id.clone()));
                (self.parent_identity(&step.target)? == dir).then_some(()).ok_or_else(external_change)
            })
        });
        if result.is_err() && !swapped {
            journal.append(&["untouched", &number])?;
        }
        result?;
        observe(&Event::Written(step.id.clone()));
        if self.entry(&self.locate(&step.target)?.0)?.as_ref() != Some(&step.next) {
            return Err(StoreError::new("verification-failed", "file does not match after writing"));
        }
        Ok(true)
    }

    fn create_dirs(&self, dirs: &[String], step: &str, journal: &mut Journal) -> Result<()> {
        for name in dirs {
            let (dir, _) = self.locate(name)?;
            fs::create_dir(&*dir)?;
            // Recorded only now: a directory that may be someone else's must never be removed.
            journal.append(&["dir", step, name, &identity(&fs::symlink_metadata(&*dir)?)?])?;
            sync_dir(parent(&dir)?)?;
        }
        Ok(())
    }

    /// Undoes one step's write. Returns whether it had to change the file.
    fn restore(
        &self,
        id: &str,
        index: usize,
        step: &RunStep,
        newer: &BTreeSet<String>,
        journal: &mut Journal,
    ) -> Result<bool> {
        if newer.contains(&step.key) {
            return Err(superseded());
        }
        let (path, missing) = self.locate(&step.target)?;
        if missing.is_empty() {
            self.clear_temp(id, index, &path)?;
        }
        let current = self.entry(&path)?;
        let changed = current != step.prev;
        if changed {
            if current.as_ref() != Some(&step.next) || !self.wrote(id, step, &path)? {
                return Err(external_change());
            }
            match &step.prev {
                Some(prev) => {
                    let content = self.store.read_blob(id, &old_name(index), &prev.hash)?;
                    let mut record = |file: &str| journal.append(&["returned", file]);
                    self.write(id, index, &path, &content, prev, &current, &mut false, &mut record)?;
                }
                None => {
                    fs::remove_file(&*path)?;
                    sync_dir(parent(&path)?)?;
                }
            }
        } else if let Some((_, dir)) = &step.staged {
            if self.parent_identity(&step.target)? != *dir {
                return Err(external_change());
            }
        }
        // Also when nothing changed: an earlier attempt may have failed before syncing.
        path.sync()?;
        Ok(changed)
    }

    fn wrote(&self, id: &str, step: &RunStep, path: &Path) -> Result<bool> {
        let file = identity(&fs::symlink_metadata(path)?)?;
        let mut ours = step.staged.as_ref().is_some_and(|(staged, _)| *staged == file);
        for other in self.store.run_ids()?.into_iter().filter(|other| other.as_str() > id) {
            ours |= self.load(&other)?.is_some_and(|run| run.returned.contains(&file));
        }
        Ok(ours)
    }

    /// Removes the directories a step created, unless something else is still inside.
    fn remove_dirs(&self, index: usize, step: &RunStep, journal: &mut Journal) -> Result<()> {
        self.locate(&step.target)?;
        for (name, created) in step.dirs.iter().rev() {
            let (dir, _) = self.locate(name)?;
            let ours = match fs::symlink_metadata(&*dir) {
                Err(e) if e.kind() == ErrorKind::NotFound => false,
                meta => identity(&meta?)? == *created,
            };
            match if ours { fs::remove_dir(&*dir) } else { Ok(()) } {
                Ok(()) => dir.sync()?,
                // Still in use, so it stays.
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => continue,
                Err(e) => return Err(e.into()),
            }
            journal.append(&["undir", &index.to_string(), name])?;
        }
        Ok(())
    }

    /// Writes beside the target, then swaps it in atomically if it still is `expected`.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        id: &str,
        index: usize,
        path: &Place,
        content: &[u8],
        entry: &Entry,
        expected: &Option<Entry>,
        swapped: &mut bool,
        staged: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let temp = temp_path(id, index, path)?;
        let result = (|| {
            let mut file = create_private(&temp)?;
            file.write_all(content)?;
            set_mode(&file, entry.mode)?;
            file.sync_all()?;
            staged(&identity(&file.metadata()?)?)?;
            drop(file);
            if self.entry(path)? != *expected {
                return Err(external_change());
            }
            if expected.is_some() {
                fs::rename(&temp, &**path)?;
                *swapped = true;
            } else {
                // Unlike a rename, a link fails if the target appeared in the meantime.
                fs::hard_link(&temp, &**path).map_err(|e| match e.kind() {
                    ErrorKind::AlreadyExists => external_change(),
                    _ => e.into(),
                })?;
                *swapped = true;
                fs::remove_file(&temp)?;
            }
            // The whole chain: an earlier attempt may have created a directory without syncing it.
            path.sync()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    /// Removes our own temporary file left by a crash.
    fn clear_temp(&self, id: &str, index: usize, path: &Path) -> Result<()> {
        match fs::remove_file(temp_path(id, index, path)?) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn check_step(&self, step: &FileStep, earlier: &[PreviewStep]) -> Result<()> {
        let fail = |code, detail: &str| Err(StoreError::new(code, detail).at(&step.id));
        if !valid_id(&step.id) || earlier.iter().any(|s| s.id == step.id) {
            return Err(StoreError::new("invalid-id", "step ids must be unique lowercase ASCII, digits or hyphens"));
        }
        let target = Path::new(&step.target);
        let plain = target.components().all(|c| matches!(c, Component::Normal(_)));
        // The second check rejects spellings such as `a//b` or `a/.` that compare as equal paths.
        let exact = target.components().collect::<PathBuf>().as_os_str() == target.as_os_str();
        if step.target.is_empty() || !plain || !exact || step.target.contains(char::is_control) {
            return fail("unsafe-path", "target must be a plain relative path");
        }
        if self.root.join(target).starts_with(self.store.dir()) {
            return fail("unsafe-path", "target is inside the state directory");
        }
        let overlaps = |s: &PreviewStep| target.starts_with(&s.target) || Path::new(&s.target).starts_with(target);
        if earlier.iter().any(overlaps) {
            return fail("duplicate-target", "two steps share a target");
        }
        match &step.change {
            Change::File { mode, .. } if *mode & !0o777 != 0 || *mode & 0o600 != 0o600 => {
                fail("invalid-mode", "mode must be owner-writable without special bits")
            }
            Change::Block { id, body } if !valid_id(id) || body.contains(MARKER) || body.contains('\r') => {
                fail("invalid-block", "block id or body is not allowed")
            }
            _ => Ok(()),
        }
    }

    fn parent_identity(&self, target: &str) -> Result<String> {
        let (place, missing) = self.locate(target)?;
        if missing.is_empty() { place.parent_identity() } else { Ok(String::new()) }
    }

    /// Absolute target plus its missing parent directories. Refuses to cross symbolic links.
    fn locate(&self, target: &str) -> Result<(Place, Vec<String>)> {
        let mut place = Place { path: self.root.clone(), dirs: Vec::new() };
        place.enter(&self.dir.metadata()?)?;
        let mut relative = PathBuf::new();
        let mut missing = Vec::new();
        if let Some(dir) = Path::new(target).parent() {
            for part in dir.components() {
                place.path.push(part);
                relative.push(part);
                match fs::symlink_metadata(&place.path) {
                    Ok(_) if !missing.is_empty() => return Err(external_change()),
                    Ok(meta) if meta.is_dir() => place.enter(&meta)?,
                    Ok(_) => return Err(StoreError::new("unsafe-path", "a parent is not a real directory")),
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        missing.push(relative.to_str().ok_or_else(corrupt)?.to_string());
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
        place.path.extend(Path::new(target).file_name());
        Ok((place, missing))
    }

    fn entry(&self, path: &Path) -> Result<Option<Entry>> {
        Ok(self.read_entry(path)?.map(|(entry, _)| entry))
    }

    /// Reads a target, refusing anything an atomic replacement would not preserve.
    fn read_entry(&self, path: &Path) -> Result<Option<(Entry, Vec<u8>)>> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if !meta.is_file() {
            return Err(StoreError::new("unsupported-entry", "target is not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() > 1 {
                return Err(StoreError::new("unsupported-entry", "target has several hard links"));
            }
            if meta.uid() != fs::metadata(self.store.dir())?.uid() {
                return Err(StoreError::new("unsupported-entry", "target belongs to another user"));
            }
        }
        if meta.permissions().readonly() {
            return Err(StoreError::new("unsupported-entry", "target is read-only"));
        }
        let mut data = Vec::new();
        fs::File::open(path)?.take(MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_FILE_BYTES {
            return Err(StoreError::new("too-large", "file is over 16 MiB"));
        }
        Ok(Some((Entry { hash: sha256_hex(&data), mode: mode_of(&meta) }, data)))
    }

    fn problem(&self, id: &str, index: usize, step: &RunStep, error: &StoreError) -> Problem {
        let backup = step.prev.is_some().then(|| self.store.run_dir(id).join(old_name(index)));
        Problem { step: step.id.clone(), code: error.code, backup }
    }

    fn journal_path(&self, id: &str) -> PathBuf {
        self.store.run_dir(id).join("journal")
    }

    /// Only identifiers that are actually listed are accepted, so `id` cannot be a path.
    fn find(&self, id: &str) -> Result<Run> {
        let known = self.store.run_ids()?.iter().any(|run| run == id);
        let run = if known { self.load(id)? } else { None };
        let run = run.ok_or_else(|| StoreError::new("unknown-run", "no such execution"))?;
        if run.root != self.root_hash() {
            return Err(StoreError::new("wrong-root", "the execution belongs to another root"));
        }
        Ok(run)
    }

    /// Replays a journal. `None` means it never finished preparing, so no target was touched.
    fn load(&self, id: &str) -> Result<Option<Run>> {
        let path = self.journal_path(id);
        let records = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(_) => Journal::read(&path)?,
        };
        let mut run = Run { root: String::new(), steps: Vec::new(), state: RunState::Interrupted, rolling_back: false, returned: Vec::new() };
        let mut prepared = false;
        for (at, record) in records.iter().enumerate() {
            let fields: Vec<&str> = record.iter().map(String::as_str).collect();
            let index = |text: &str| {
                text.parse::<usize>().ok().filter(|i| *i < run.steps.len()).ok_or_else(corrupt)
            };
            match fields.as_slice() {
                ["begin", version, _, _, root] if at == 0 => {
                    if *version != JOURNAL_VERSION {
                        return Err(StoreError::new("journal-version", "journal was written by another version"));
                    }
                    run.root = root.to_string();
                }
                ["plan", step, target, key, prev, next] if at > 0 && !prepared => run.steps.push(RunStep {
                    id: step.to_string(),
                    target: target.to_string(),
                    key: key.to_string(),
                    prev: decode(prev).ok_or_else(corrupt)?,
                    next: decode(next).flatten().ok_or_else(corrupt)?,
                    touched: false,
                    verified: false,
                    staged: None,
                    dirs: Vec::new(),
                }),
                ["prepared", _] => prepared = true,
                ["dir", step, dir, created] => {
                    let step = index(step)?;
                    let dirs = &mut run.steps[step].dirs;
                    dirs.retain(|(known, _)| known != dir);
                    dirs.push((dir.to_string(), created.to_string()));
                }
                ["staged", step, file, dir] => {
                    let step = index(step)?;
                    run.steps[step].staged = Some((file.to_string(), dir.to_string()));
                }
                ["undir", step, dir] => {
                    let step = index(step)?;
                    run.steps[step].dirs.retain(|(known, _)| known != dir);
                }
                ["started", step, _] => {
                    let step = index(step)?;
                    run.steps[step].touched = true;
                }
                ["untouched", step] | ["restored", step, _] => {
                    let step = index(step)?;
                    run.steps[step].touched = false;
                }
                ["verified", step, _] => {
                    let step = index(step)?;
                    run.steps[step].verified = true;
                }
                ["returned", file] => run.returned.push(file.to_string()),
                ["resume", _] => run.state = RunState::Interrupted,
                ["rollback", _] => {
                    run.state = RunState::Interrupted;
                    run.rolling_back = true;
                }
                ["failed", step, _, _] => {
                    index(step)?;
                }
                ["end", state, _] => run.state = RunState::parse(state).ok_or_else(corrupt)?,
                _ => return Err(corrupt()),
            }
        }
        Ok(prepared.then_some(run))
    }
}

/// Tells an entry from a later one at the same path, even if the inode number is reused. The
/// device is left out because WSL may renumber its disks on restart.
#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Result<String> {
    let created = meta.created().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
    let created = created.ok_or_else(|| StoreError::new("unsupported-filesystem", "no creation times here"))?;
    Ok(format!("{}-{}", std::os::unix::fs::MetadataExt::ino(meta), created.as_nanos()))
}

#[cfg(not(unix))]
fn identity(_: &fs::Metadata) -> Result<String> {
    Err(StoreError::new("unsupported-platform", "files cannot be told apart here"))
}

fn corrupt() -> StoreError {
    StoreError::new("journal-corrupt", "journal has an unexpected record")
}

fn external_change() -> StoreError {
    StoreError::new("external-change", "file changed outside this execution")
}

fn superseded() -> StoreError {
    StoreError::new("superseded", "a newer execution changed this file; roll that one back first")
}

fn old_name(index: usize) -> String {
    format!("{index}.old")
}

fn new_name(index: usize) -> String {
    format!("{index}.new")
}

fn parent(path: &Path) -> Result<&Path> {
    path.parent().ok_or_else(|| StoreError::new("invalid-path", "path has no parent"))
}

fn temp_path(id: &str, index: usize, path: &Path) -> Result<PathBuf> {
    Ok(parent(path)?.join(format!(".wwm-{id}-{index}.tmp")))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

const MARKER: &str = "win-wsl-manager:";

fn find_all(data: &[u8], needle: &[u8]) -> Vec<usize> {
    data.windows(needle.len()).enumerate().filter(|(_, w)| *w == needle).map(|(at, _)| at).collect()
}

/// Inserts the block at the end, or updates it in place. The start marker stores a hash of the
/// body, so a block edited by hand is reported instead of overwritten.
pub(crate) fn merge_block(data: &[u8], id: &str, body: &str) -> Result<Vec<u8>> {
    let mut body = body.to_string();
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    let open = format!("# >>> {MARKER}{id} sha256=");
    let close = format!("# <<< {MARKER}{id} <<<\n");
    let block = format!("{open}{} >>>\n{body}{close}", sha256_hex(body.as_bytes()));
    let malformed = || StoreError::new("block-malformed", "managed block markers are damaged");

    let mentions = |mark: &str| find_all(data, format!("{mark} {MARKER}{id} ").as_bytes()).len();
    if mentions(">>>") == 0 && mentions("<<<") == 0 {
        let mut out = data.to_vec();
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend_from_slice(block.as_bytes());
        return Ok(out);
    }
    let (starts, ends) = (find_all(data, open.as_bytes()), find_all(data, close.as_bytes()));
    let ([start], [end]) = (starts.as_slice(), ends.as_slice()) else { return Err(malformed()) };
    let (start, end) = (*start, *end);
    let line_start = |at: usize| at == 0 || data[at - 1] == b'\n';
    // Hash, ` >>>` and a line break follow the opening marker.
    let hash_at = start + open.len();
    let body_at = hash_at + 64 + 5;
    if mentions(">>>") != 1 || mentions("<<<") != 1 || !line_start(start) || !line_start(end) || body_at > end
        || &data[hash_at + 64..body_at] != b" >>>\n"
    {
        return Err(malformed());
    }
    if sha256_hex(&data[body_at..end]).as_bytes() != &data[hash_at..hash_at + 64] {
        return Err(StoreError::new("block-edited", "managed block was edited by hand"));
    }
    Ok([&data[..start], block.as_bytes(), &data[end + close.len()..]].concat())
}

/// Conditions that cannot be provoked through the public interface.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::store::{FAIL_DIR_SYNC, SYNCED_DIRS};
    use std::os::unix::fs::MetadataExt;

    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn workspace(name: &str) -> (Temp, Workspace) {
        let base = std::env::temp_dir().join(format!("wwm-sync-{}-{name}", std::process::id()));
        fs::create_dir_all(base.join("home")).unwrap();
        let ws = Workspace::open(&base.join("home"), &base.join("state")).unwrap();
        (Temp(base), ws)
    }

    /// Applies one new file; directory syncs start failing at `event`.
    fn apply_failing_at(ws: &Workspace, target: &str, event: Event) -> Outcome {
        let steps = [FileStep::file("a", target, b"a", 0o644)];
        let authorization = ws.preview(&steps).unwrap().authorize(&[]).unwrap();
        ws.apply(&steps, &authorization, &Cancel::default(), &mut |seen| {
            if *seen == event {
                FAIL_DIR_SYNC.set(true);
            }
        })
        .unwrap()
    }

    #[test]
    fn other_systems_are_refused_before_creating_anything() {
        let (base, _) = workspace("platform");
        for os in ["windows", "macos", "freebsd"] {
            let state = base.0.join(os);
            let error = Workspace::open_on(os, &base.0.join("home"), &state).err().unwrap();
            assert_eq!((error.code, state.exists()), ("unsupported-platform", false));
        }
    }

    #[test]
    fn a_write_is_done_only_after_its_directory_is_synced() {
        let (base, ws) = workspace("write");
        let failed = apply_failing_at(&ws, "a", Event::Staged("a".into()));
        let run = failed.run.unwrap();
        assert_eq!(failed.state, RunState::Partial);
        assert_eq!(fs::read(base.0.join("home/a")).unwrap(), b"a");
        assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap().state, RunState::Partial);
        FAIL_DIR_SYNC.set(false);
        assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap().state, RunState::Done);
    }

    #[test]
    fn a_rollback_is_done_only_after_its_directory_is_synced() {
        let (base, ws) = workspace("rollback");
        let run = apply_failing_at(&ws, "a", Event::Written("a".into())).run.unwrap();
        for _ in 0..2 {
            assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RollbackIncomplete);
            assert!(!base.0.join("home/a").exists());
        }
        FAIL_DIR_SYNC.set(false);
        assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
    }

    #[test]
    fn a_directory_is_removed_even_if_its_creation_was_not_synced() {
        let (base, ws) = workspace("directory");
        let failed = apply_failing_at(&ws, "new/a", Event::Started("a".into()));
        FAIL_DIR_SYNC.set(false);
        assert!(base.0.join("home/new").is_dir());
        assert_eq!(ws.rollback(&failed.run.unwrap(), &mut |_| {}).unwrap().state, RunState::RolledBack);
        assert!(!base.0.join("home/new").exists());
    }

    #[test]
    fn a_resumed_write_syncs_the_directories_left_unsynced() {
        let (base, ws) = workspace("chain");
        let run = apply_failing_at(&ws, "new/a", Event::Started("a".into())).run.unwrap();
        FAIL_DIR_SYNC.set(false);
        SYNCED_DIRS.take();
        assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap().state, RunState::Done);
        let synced = SYNCED_DIRS.take();
        for dir in ["home", "home/new"] {
            assert!(synced.contains(&fs::metadata(base.0.join(dir)).unwrap().ino()), "{dir} was not synced");
        }
    }

    #[test]
    fn a_directory_removal_is_done_only_after_it_is_synced() {
        let (base, ws) = workspace("removal");
        let run = apply_failing_at(&ws, "new/a", Event::Started("a".into())).run.unwrap();
        for _ in 0..2 {
            assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RollbackIncomplete);
            assert!(!base.0.join("home/new").exists());
        }
        FAIL_DIR_SYNC.set(false);
        assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
    }

    #[test]
    fn a_second_apply_syncs_before_reporting_done() {
        let (base, ws) = workspace("noop");
        apply_failing_at(&ws, "new/a", Event::Staged("a".into()));
        let steps = [FileStep::file("a", "new/a", b"a", 0o644)];
        let authorization = ws.preview(&steps).unwrap().authorize(&[]).unwrap();
        let again = || ws.apply(&steps, &authorization, &Cancel::default(), &mut |_| {});
        assert!(again().is_err());
        FAIL_DIR_SYNC.set(false);
        SYNCED_DIRS.take();
        let outcome = again().unwrap();
        assert_eq!((outcome.state, outcome.run, outcome.written), (RunState::Done, None, 0));
        assert!(SYNCED_DIRS.take().contains(&fs::metadata(base.0.join("home/new")).unwrap().ino()));
    }

    #[test]
    fn a_reopened_state_directory_syncs_what_a_failed_open_did_not() {
        let (base, _) = workspace("state");
        let open = || Workspace::open(&base.0.join("home"), &base.0.join("s1/s2"));
        FAIL_DIR_SYNC.set(true);
        assert!(open().is_err());
        FAIL_DIR_SYNC.set(false);
        SYNCED_DIRS.take();
        open().unwrap();
        assert!(SYNCED_DIRS.take().contains(&fs::metadata(&base.0).unwrap().ino()));
    }

    #[test]
    fn a_state_directory_below_an_unreadable_one_can_be_opened() {
        let (base, _) = workspace("unreadable");
        let locked = base.0.join("locked");
        fs::create_dir_all(locked.join("user")).unwrap();
        let mode = |bits| fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(bits)).unwrap();
        mode(0o111);
        let opened = Workspace::open(&base.0.join("home"), &locked.join("user/state"));
        mode(0o755);
        assert!(opened.is_ok());
    }

    #[test]
    fn a_denied_sync_of_a_new_state_directory_is_reported() {
        let (base, _) = workspace("denied");
        let locked = base.0.join("locked");
        fs::create_dir(&locked).unwrap();
        let mode = |bits| fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(bits)).unwrap();
        mode(0o333);
        let opened = Workspace::open(&base.0.join("home"), &locked.join("state"));
        mode(0o755);
        assert_eq!(opened.err().map(|e| e.code), Some("io"));
    }
}
