#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use win_wsl_manager_engine::apply::{Cancel, Event, FileAction, FileStep, Outcome, RunState, Workspace};
use win_wsl_manager_engine::store::{Result, Store};

const CRASH_BASE: &str = "WWM_TEST_CRASH_BASE";
const CRASH_AT: &str = "WWM_TEST_CRASH_AT";
const BASHRC: &str = "alias ll='ls -l'\n";

struct Fixture {
    base: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("wwm-apply-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let base = std::env::temp_dir().join(name);
        fs::create_dir(&base).unwrap();
        let fixture = Self { base };
        fs::create_dir(fixture.home()).unwrap();
        fixture.put(".bashrc", BASHRC, 0o640);
        fixture.put("tool.conf", "mine\n", 0o600);
        fixture
    }

    fn home(&self) -> PathBuf {
        self.base.join("home")
    }

    fn open(&self) -> Workspace {
        Workspace::open(&self.home(), &self.base.join("state")).unwrap()
    }

    fn put(&self, name: &str, text: &str, mode: u32) {
        let path = self.home().join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.home().join(name)).unwrap()
    }

    /// Every entry under the root: type, permissions and content.
    fn tree(&self) -> BTreeMap<PathBuf, (u32, Option<Vec<u8>>)> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (u32, Option<Vec<u8>>)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                out.insert(path.clone(), (meta.mode(), meta.is_file().then(|| fs::read(&path).unwrap())));
                if meta.is_dir() {
                    walk(&path, out);
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.home(), &mut out);
        out
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn steps() -> Vec<FileStep> {
    vec![
        FileStep::block("bashrc", ".bashrc", "devtop", "source ~/.config/bash/devtop.bash"),
        FileStep::file("env", ".config/bash/devtop.bash", b"export EDITOR=nvim\n", 0o644),
        FileStep::file("tool", "tool.conf", b"managed\n", 0o644),
    ]
}

fn apply(ws: &Workspace, steps: &[FileStep], observe: &mut dyn FnMut(&Event)) -> Result<Outcome> {
    apply_with(ws, steps, &Cancel::default(), observe)
}

fn apply_with(ws: &Workspace, steps: &[FileStep], cancel: &Cancel, observe: &mut dyn FnMut(&Event)) -> Result<Outcome> {
    let authorization = ws.preview(steps)?.authorize(&["tool"])?;
    ws.apply(steps, &authorization, cancel, observe)
}

fn assert_applied(fixture: &Fixture) {
    let bashrc = fixture.text(".bashrc");
    assert!(bashrc.starts_with(BASHRC));
    assert_eq!(bashrc.matches("source ~/.config/bash/devtop.bash\n").count(), 1);
    assert_eq!(fixture.text(".config/bash/devtop.bash"), "export EDITOR=nvim\n");
    assert_eq!(fixture.text("tool.conf"), "managed\n");
    // Blocks keep the file's permissions, whole files get the requested ones, and no temporary
    // file is left.
    let tree = fixture.tree();
    assert_eq!(tree[&fixture.home().join(".bashrc")].0 & 0o7777, 0o640);
    assert_eq!(tree[&fixture.home().join("tool.conf")].0 & 0o7777, 0o644);
    assert_eq!(tree[&fixture.home().join(".config/bash/devtop.bash")].0 & 0o7777, 0o644);
    assert_eq!(tree.len(), 5);
}

#[test]
fn preview_writes_nothing_and_shows_the_exact_result() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let preview = ws.preview(&steps()).unwrap();
    let actions: Vec<_> = preview.steps.iter().map(|s| s.action).collect();
    assert_eq!(actions, [FileAction::UpdateBlock, FileAction::Create, FileAction::Replace]);
    assert_eq!(preview.steps[2].before.as_deref(), Some(&b"mine\n"[..]));
    assert_eq!(preview.steps[2].after, b"managed\n");
    assert!(!format!("{preview:?}").contains("mine"));
    assert_eq!(fixture.tree(), before);
    assert_eq!(ws.runs().unwrap(), []);
}

#[test]
fn replacing_a_whole_file_needs_its_own_authorization() {
    let fixture = Fixture::new();
    let error = fixture.open().preview(&steps()).unwrap().authorize(&[]).unwrap_err();
    assert_eq!((error.code, error.step.as_deref()), ("replacement-not-authorized", Some("tool")));
}

#[test]
fn authorization_expires_when_files_or_changes_differ() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let authorization = ws.preview(&steps()).unwrap().authorize(&["tool"]).unwrap();
    let mut other = steps();
    other[1] = FileStep::file("env", ".config/bash/devtop.bash", b"something else\n", 0o644);
    let mut ignore = |_: &Event| {};
    let error = ws.apply(&other, &authorization, &Cancel::default(), &mut ignore).unwrap_err();
    assert_eq!(error.code, "authorization-stale");

    fixture.put("tool.conf", "edited after the preview\n", 0o600);
    let before = fixture.tree();
    let error = ws.apply(&steps(), &authorization, &Cancel::default(), &mut ignore).unwrap_err();
    assert_eq!(error.code, "authorization-stale");
    assert_eq!(fixture.tree(), before);
    assert_eq!(ws.runs().unwrap(), []);
}

#[test]
fn second_run_writes_nothing() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let first = apply(&ws, &steps(), &mut |_| {}).unwrap();
    assert_eq!((first.state, first.written), (RunState::Done, 3));
    assert_applied(&fixture);

    let stamps = |f: &Fixture| -> Vec<_> {
        f.tree().keys().map(|p| fs::metadata(p).unwrap()).map(|m| (m.ino(), m.mtime_nsec(), m.ctime_nsec())).collect()
    };
    let before = stamps(&fixture);
    let second = apply(&ws, &steps(), &mut |event| panic!("unexpected {event:?}")).unwrap();
    assert_eq!(second, Outcome { state: RunState::Done, run: None, written: 0, problems: vec![] });
    assert_eq!(stamps(&fixture), before);
    assert_eq!(ws.runs().unwrap().len(), 1);
}

#[test]
fn rollback_restores_content_permissions_and_absence() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RolledBack, 3));
    assert_eq!(fixture.tree(), before);
    assert_eq!(ws.runs().unwrap()[0].state, RunState::RolledBack);
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap_err().code, "already-rolled-back");
    assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap_err().code, "not-resumable");
}

#[test]
fn backups_are_private_and_exist_before_the_first_write() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let mut seen = false;
    apply(&ws, &steps(), &mut |event| {
        if *event == Event::Backup {
            seen = true;
            assert_eq!(fixture.tree(), before);
            let run = fs::read_dir(fixture.base.join("state/runs")).unwrap().next().unwrap().unwrap().path();
            assert_eq!(fs::metadata(&run).unwrap().mode() & 0o777, 0o700);
            assert_eq!(fs::read(run.join("2.old")).unwrap(), b"mine\n");
            for file in fs::read_dir(&run).unwrap() {
                assert_eq!(file.unwrap().metadata().unwrap().mode() & 0o777, 0o600);
            }
        }
    })
    .unwrap();
    assert!(seen);
}

#[test]
fn cancelling_between_steps_can_be_resumed_or_rolled_back() {
    for resume in [true, false] {
        let fixture = Fixture::new();
        let before = fixture.tree();
        let ws = fixture.open();
        let cancel = Cancel::default();
        let outcome = apply_with(&ws, &steps(), &cancel, &mut |event| {
            if *event == Event::Started("bashrc".into()) {
                cancel.cancel();
            }
        })
        .unwrap();
        assert_eq!((outcome.state, outcome.written), (RunState::Cancelled, 1));
        assert_eq!(fixture.text("tool.conf"), "mine\n");
        let run = outcome.run.unwrap();
        if resume {
            let outcome = ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap();
            assert_eq!((outcome.state, outcome.written), (RunState::Done, 2));
            assert_applied(&fixture);
        } else {
            assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
            assert_eq!(fixture.tree(), before);
        }
    }
}

#[test]
fn a_failed_step_stops_the_rest_and_can_be_resumed() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let home = fixture.home();
    let lock_down = |mode| fs::set_permissions(&home, fs::Permissions::from_mode(mode)).unwrap();
    let outcome = apply(&ws, &steps(), &mut |event| {
        if *event == Event::Verified("bashrc".into()) {
            lock_down(0o500);
        }
    })
    .unwrap();
    lock_down(0o755);
    assert_eq!((outcome.state, outcome.written), (RunState::Partial, 1));
    assert_eq!((outcome.problems[0].step.as_str(), outcome.problems[0].code), ("env", "io"));
    assert_eq!(fixture.text("tool.conf"), "mine\n");
    let outcome = ws.resume(&outcome.run.unwrap(), &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, RunState::Done);
    assert_applied(&fixture);
}

/// Helper process for the crash test: aborts at the Nth event, like a power cut.
#[test]
fn crash_child() {
    let (Ok(base), Ok(at)) = (std::env::var(CRASH_BASE), std::env::var(CRASH_AT)) else { return };
    let (action, at) = at.split_once(':').unwrap();
    let mut left: u32 = at.parse().unwrap();
    let ws = Workspace::open(&Path::new(&base).join("home"), &Path::new(&base).join("state")).unwrap();
    let mut observe = |_: &Event| {
        if left == 0 {
            std::process::abort();
        }
        left -= 1;
    };
    match action {
        "apply" => apply(&ws, &steps(), &mut observe).unwrap(),
        _ => ws.rollback(&ws.runs().unwrap()[0].id, &mut observe).unwrap(),
    };
}

/// Returns whether the child crashed (false once it runs to completion).
fn crash(fixture: &Fixture, action: &str, at: u32) -> bool {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child"])
        .env(CRASH_BASE, &fixture.base)
        .env(CRASH_AT, format!("{action}:{at}"))
        .output()
        .unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert!(output.status.success() || output.status.signal() == Some(6), "{output:?}");
    !output.status.success()
}

#[test]
fn a_crash_at_any_point_can_be_resumed_or_rolled_back() {
    let mut points = 0;
    for resume in [true, false] {
        for at in 0.. {
            let fixture = Fixture::new();
            let before = fixture.tree();
            if !crash(&fixture, "apply", at) {
                break;
            }
            points += 1;
            let ws = fixture.open();
            let runs = ws.runs().unwrap();
            assert_eq!((runs.len(), runs[0].state), (1, RunState::Interrupted), "point {at}");
            assert_eq!(apply(&ws, &steps(), &mut |_| {}).unwrap_err().code, "unfinished-run");
            if resume {
                let outcome = ws.resume(&runs[0].id, &Cancel::default(), &mut |_| {}).unwrap();
                assert_eq!(outcome.state, RunState::Done, "point {at}: {:?}", outcome.problems);
                assert_applied(&fixture);
            }
            let outcome = ws.rollback(&runs[0].id, &mut |_| {}).unwrap();
            assert_eq!(outcome.state, RunState::RolledBack, "point {at}: {:?}", outcome.problems);
            assert_eq!(fixture.tree(), before, "point {at}");
        }
    }
    // Backup plus four events for each of the three steps, twice.
    assert_eq!(points, 26);
}

#[test]
fn a_crash_during_rollback_can_be_finished() {
    for at in 0..3 {
        let fixture = Fixture::new();
        let before = fixture.tree();
        let ws = fixture.open();
        let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
        assert!(crash(&fixture, "rollback", at));
        assert_eq!(ws.runs().unwrap()[0].state, RunState::Interrupted);
        assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap_err().code, "not-resumable");
        assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
        assert_eq!(fixture.tree(), before);
    }
}

#[test]
fn edits_made_during_a_step_are_never_overwritten() {
    for (step, target) in [("tool", "tool.conf"), ("env", ".config/bash/devtop.bash")] {
        let fixture = Fixture::new();
        let ws = fixture.open();
        let outcome = apply(&ws, &steps(), &mut |event| {
            if *event == Event::Staged(step.into()) {
                fixture.put(target, "user edit\n", 0o600);
            }
        })
        .unwrap();
        assert_eq!(outcome.state, RunState::Partial);
        assert_eq!((outcome.problems[0].step.as_str(), outcome.problems[0].code), (step, "external-change"));
        assert_eq!(fixture.text(target), "user edit\n");
        // Nothing of ours is left beside the user's file.
        assert!(!fixture.tree().keys().any(|p| p.to_string_lossy().contains(".wwm-")));
    }
}

#[test]
fn rollback_keeps_later_edits_and_reports_them() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    fixture.put("tool.conf", "edited later\n", 0o600);
    fixture.put(".config/bash/devtop.bash", "edited later\n", 0o644);
    fixture.put(".config/mine", "unrelated\n", 0o644);

    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RollbackIncomplete, 1));
    let found: Vec<_> = outcome.problems.iter().map(|p| (p.step.as_str(), p.code)).collect();
    assert_eq!(found, [("tool", "external-change"), ("env", "external-change")]);
    assert_eq!(fs::read(outcome.problems[0].backup.as_ref().unwrap()).unwrap(), b"mine\n");
    assert_eq!(outcome.problems[1].backup, None);
    assert_eq!(fixture.text("tool.conf"), "edited later\n");
    assert_eq!(fixture.text(".config/bash/devtop.bash"), "edited later\n");
    assert_eq!(fixture.text(".bashrc"), BASHRC);

    // Once the user settles the conflicts, a retry finishes and keeps the unrelated file.
    fixture.put("tool.conf", "mine\n", 0o600);
    fs::remove_file(fixture.home().join(".config/bash/devtop.bash")).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert_eq!(fixture.text(".config/mine"), "unrelated\n");
    assert!(!fixture.home().join(".config/bash").exists());
}

#[test]
fn resuming_does_not_undo_a_later_edit() {
    let fixture = Fixture::new();
    assert!(crash(&fixture, "apply", 5));
    fixture.put(".bashrc", BASHRC, 0o640);
    let ws = fixture.open();
    let run = ws.runs().unwrap()[0].id.clone();
    let outcome = ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::Partial, 0));
    assert_eq!((outcome.problems[0].step.as_str(), outcome.problems[0].code), ("bashrc", "external-change"));
    assert_eq!(fixture.text(".bashrc"), BASHRC);
}

#[test]
fn managed_blocks_update_in_place_and_keep_the_rest() {
    let fixture = Fixture::new();
    fixture.put(".bashrc", "first\nno newline at end", 0o644);
    let ws = fixture.open();
    let block = |id: &str, body: &str| vec![FileStep::block("bashrc", ".bashrc", id, body)];
    apply(&ws, &block("one", "echo 1"), &mut |_| {}).unwrap();
    apply(&ws, &block("two", "echo 2"), &mut |_| {}).unwrap();
    let with_tail = fixture.text(".bashrc") + "user tail\n";
    fixture.put(".bashrc", &with_tail, 0o644);
    apply(&ws, &block("one", "echo changed\n"), &mut |_| {}).unwrap();

    let lines: Vec<_> = fixture.text(".bashrc").lines().map(|l| l.split(" sha256=").next().unwrap().to_string()).collect();
    assert_eq!(
        lines,
        [
            "first", "no newline at end",
            "# >>> win-wsl-manager:one", "echo changed", "# <<< win-wsl-manager:one <<<",
            "# >>> win-wsl-manager:two", "echo 2", "# <<< win-wsl-manager:two <<<",
            "user tail",
        ]
    );

    let good = fixture.text(".bashrc");
    let cases = [
        (good.replace("echo changed", "echo by hand"), "block-edited"),
        (good.replace("# <<< win-wsl-manager:one <<<\n", ""), "block-malformed"),
        (format!("{good}# <<< win-wsl-manager:one <<<\n"), "block-malformed"),
        (good.replace("# <<< win-wsl-manager:one <<<\n", "# <<< win-wsl-manager:one <<<"), "block-malformed"),
        ("# >>> win-wsl-manager:one >>>\n".to_string(), "block-malformed"),
        (good.replace('\n', "\r\n"), "block-malformed"),
    ];
    for (text, code) in cases {
        fixture.put(".bashrc", &text, 0o644);
        assert_eq!(ws.preview(&block("one", "echo 3")).unwrap_err().code, code);
        assert_eq!(fixture.text(".bashrc"), text);
    }
}

#[test]
fn unsafe_steps_are_rejected_before_any_write() {
    let fixture = Fixture::new();
    let outside = fixture.base.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("file"), "outside\n").unwrap();
    symlink(&outside, fixture.home().join("link")).unwrap();
    symlink(outside.join("file"), fixture.home().join("file-link")).unwrap();
    fs::create_dir(fixture.home().join("folder")).unwrap();
    fixture.put("linked-a", "x", 0o644);
    fs::hard_link(fixture.home().join("linked-a"), fixture.home().join("linked-b")).unwrap();
    fixture.put("read-only", "x", 0o444);
    let ws = fixture.open();
    let before = fixture.tree();

    for (target, code) in [
        ("../escape", "unsafe-path"), ("/etc/passwd", "unsafe-path"), ("a/../../b", "unsafe-path"),
        ("./a", "unsafe-path"), ("a//b", "unsafe-path"), ("a/", "unsafe-path"), ("", "unsafe-path"),
        ("a\nb", "unsafe-path"), ("link/file", "unsafe-path"), ("tool.conf/x", "unsafe-path"),
        ("file-link", "unsupported-entry"), ("folder", "unsupported-entry"),
        ("linked-a", "unsupported-entry"), ("read-only", "unsupported-entry"),
    ] {
        let error = ws.preview(&[FileStep::file("step", target, b"new", 0o644)]).unwrap_err();
        assert_eq!(error.code, code, "{target:?}");
    }
    let file = |id: &str, target: &str| FileStep::file(id, target, b"new", 0o644);
    for (steps, code) in [
        (vec![file("a", "x"), file("b", "x")], "duplicate-target"),
        (vec![file("a", "x"), file("b", "x/y")], "duplicate-target"),
        (vec![file("a", "x"), file("a", "y")], "invalid-id"),
        (vec![file("../a", "x")], "invalid-id"),
        (vec![FileStep::file("a", "x", b"", 0o4755)], "invalid-mode"),
        (vec![FileStep::block("a", "x", "b", "# <<< win-wsl-manager:b <<<")], "invalid-block"),
        (vec![FileStep::block("a", "x", "B x", "")], "invalid-block"),
    ] {
        assert_eq!(ws.preview(&steps).unwrap_err().code, code);
    }
    assert_eq!(fixture.tree(), before);
    assert_eq!(fs::read_to_string(outside.join("file")).unwrap(), "outside\n");

    let inside = Workspace::open(&fixture.home(), &fixture.home().join("state")).unwrap();
    assert_eq!(inside.preview(&[file("a", "state/runs/x")]).unwrap_err().code, "unsafe-path");
}

#[test]
fn a_parent_swapped_for_a_link_is_not_followed_on_rollback() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    let moved = fixture.base.join("moved");
    fs::rename(fixture.home().join(".config"), &moved).unwrap();
    symlink(&moved, fixture.home().join(".config")).unwrap();
    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, RunState::RollbackIncomplete);
    assert_eq!((outcome.problems[0].step.as_str(), outcome.problems[0].code), ("env", "unsafe-path"));
    assert!(moved.join("bash/devtop.bash").exists());
}

#[test]
fn damaged_state_fails_closed() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    let dir = fixture.base.join("state/runs").join(&run);
    let applied = fixture.tree();

    let backup = fs::read(dir.join("2.old")).unwrap();
    fs::write(dir.join("2.old"), "tampered").unwrap();
    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.problems[0].code), (RunState::RollbackIncomplete, "backup-corrupt"));
    assert_eq!(fixture.text("tool.conf"), "managed\n");
    fs::write(dir.join("2.old"), backup).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);

    let journal = fs::read_to_string(dir.join("journal")).unwrap();
    fs::write(dir.join("journal"), journal.replacen("bashrc", "bashrd", 1)).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap_err().code, "journal-corrupt");
    assert_eq!(apply(&ws, &steps(), &mut |_| {}).unwrap_err().code, "journal-corrupt");
    assert_ne!(fixture.tree(), applied);

    for id in ["", "..", "../runs", "missing"] {
        assert_eq!(ws.rollback(id, &mut |_| {}).unwrap_err().code, "unknown-run");
    }
}

#[test]
fn only_one_operation_runs_at_a_time() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let held = Store::open(&fixture.base.join("state")).unwrap().lock().unwrap();
    let before = fixture.tree();
    assert_eq!(apply(&ws, &steps(), &mut |_| {}).unwrap_err().code, "locked");
    assert_eq!(ws.rollback("any", &mut |_| {}).unwrap_err().code, "locked");
    assert_eq!(ws.resume("any", &Cancel::default(), &mut |_| {}).unwrap_err().code, "locked");
    assert_eq!(fixture.tree(), before);
    drop(held);
    assert_eq!(apply(&ws, &steps(), &mut |_| {}).unwrap().state, RunState::Done);
}

#[test]
fn whole_files_get_the_requested_permissions() {
    let fixture = Fixture::new();
    fixture.put("tool.conf", "token\n", 0o644);
    let before = fixture.tree();
    let ws = fixture.open();
    let steps = [FileStep::file("tool", "tool.conf", b"token\n", 0o600)];
    assert_eq!(ws.preview(&steps).unwrap().steps[0].action, FileAction::Replace);
    let run = apply(&ws, &steps, &mut |_| {}).unwrap().run.unwrap();
    assert_eq!(fs::metadata(fixture.home().join("tool.conf")).unwrap().mode() & 0o7777, 0o600);
    ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!(fixture.tree(), before);
}

#[test]
fn rolling_back_a_failed_run_keeps_what_a_newer_one_wrote() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let home = fixture.home();
    let lock_down = |mode| fs::set_permissions(&home, fs::Permissions::from_mode(mode)).unwrap();
    let failed = apply(&ws, &steps(), &mut |event| {
        if *event == Event::Backup {
            lock_down(0o500);
        }
    })
    .unwrap();
    lock_down(0o755);
    assert_eq!((failed.state, failed.written), (RunState::Partial, 0));
    apply(&ws, &steps(), &mut |_| {}).unwrap();
    let outcome = ws.rollback(&failed.run.unwrap(), &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RolledBack, 0));
    assert_applied(&fixture);
}

#[test]
fn an_older_run_cannot_undo_or_redo_over_a_newer_one() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let tool = [FileStep::file("tool", "tool.conf", b"managed\n", 0o644)];
    let first = apply(&ws, &tool, &mut |_| {}).unwrap().run.unwrap();
    fixture.put("tool.conf", "mine\n", 0o600);
    let second = apply(&ws, &tool, &mut |_| {}).unwrap().run.unwrap();

    let outcome = ws.rollback(&first, &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RollbackIncomplete, 0));
    assert_eq!(outcome.problems[0].code, "superseded");
    assert_eq!(fixture.text("tool.conf"), "managed\n");
    // Newest first works.
    assert_eq!(ws.rollback(&second, &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert_eq!(ws.rollback(&first, &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert_eq!(fixture.tree(), before);

    let cancel = Cancel::default();
    cancel.cancel();
    let cancelled = apply_with(&ws, &tool, &cancel, &mut |_| {}).unwrap().run.unwrap();
    apply(&ws, &tool, &mut |_| {}).unwrap();
    fixture.put("tool.conf", "mine\n", 0o600);
    let outcome = ws.resume(&cancelled, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.problems[0].code), (RunState::Partial, "superseded"));
    assert_eq!(fixture.text("tool.conf"), "mine\n");
}

#[test]
fn retrying_a_rollback_skips_restored_steps() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    fixture.put("tool.conf", "edited\n", 0o600);
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RollbackIncomplete);
    fs::create_dir_all(fixture.home().join(".config/bash")).unwrap();
    fixture.put(".config/bash/devtop.bash", "export EDITOR=nvim\n", 0o644);
    fixture.put("tool.conf", "mine\n", 0o600);
    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RolledBack, 0));
    assert_eq!(fixture.text(".config/bash/devtop.bash"), "export EDITOR=nvim\n");
}

#[test]
fn retrying_a_rollback_removes_directories_that_were_still_in_use() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let steps = [FileStep::file("a", "new/a", b"a", 0o644), FileStep::file("b", "new/b", b"b", 0o644)];
    let run = apply(&ws, &steps, &mut |_| {}).unwrap().run.unwrap();
    fixture.put("new/b", "edited", 0o644);
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RollbackIncomplete);
    fs::remove_file(fixture.home().join("new/b")).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert_eq!(fixture.tree(), before);
}

#[test]
fn a_directory_created_by_someone_else_is_kept() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let outcome = apply(&ws, &steps(), &mut |event| {
        if *event == Event::Started("env".into()) {
            fs::create_dir_all(fixture.home().join(".config/bash")).unwrap();
        }
    })
    .unwrap();
    assert_eq!(outcome.state, RunState::Partial);
    assert_eq!(ws.rollback(&outcome.run.unwrap(), &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert!(fixture.home().join(".config/bash").is_dir());

    // The same when the process dies before creating them.
    let fixture = Fixture::new();
    assert!(crash(&fixture, "apply", 5));
    fs::create_dir_all(fixture.home().join(".config/bash")).unwrap();
    let ws = fixture.open();
    ws.rollback(&ws.runs().unwrap()[0].id, &mut |_| {}).unwrap();
    assert!(fixture.home().join(".config/bash").is_dir());
}

#[test]
fn a_run_belongs_to_its_root() {
    let fixture = Fixture::new();
    let run = apply(&fixture.open(), &steps(), &mut |_| {}).unwrap().run.unwrap();
    let other = fixture.base.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("tool.conf"), "managed\n").unwrap();
    fs::set_permissions(other.join("tool.conf"), fs::Permissions::from_mode(0o644)).unwrap();
    let ws = Workspace::open(&other, &fixture.base.join("state")).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).map(|o| o.state).unwrap_err().code, "wrong-root");
    assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap_err().code, "wrong-root");
    assert_eq!(fs::read(other.join("tool.conf")).unwrap(), b"managed\n");
}

#[test]
fn an_interrupted_run_blocks_every_other_operation() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let cancel = Cancel::default();
    cancel.cancel();
    let older = apply_with(&ws, &steps(), &cancel, &mut |_| {}).unwrap().run.unwrap();
    assert!(crash(&fixture, "apply", 5));
    let before = fixture.tree();
    assert_eq!(ws.resume(&older, &Cancel::default(), &mut |_| {}).map(|o| o.state).unwrap_err().code, "unfinished-run");
    assert_eq!(ws.rollback(&older, &mut |_| {}).map(|o| o.state).unwrap_err().code, "unfinished-run");
    assert_eq!(fixture.tree(), before);
}

/// "Newer" must not depend on the clock, which can go backwards.
#[test]
fn execution_order_survives_a_clock_going_back() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    fs::create_dir(fixture.base.join("state/runs/run-9000000000000-1-0")).unwrap();
    let run = apply(&ws, &steps(), &mut |_| {}).unwrap().run.unwrap();
    assert!(run.as_str() > "run-9000000000000-1-0", "{run}");
}

#[test]
fn a_newer_run_counts_even_if_it_brought_the_original_content_back() {
    let fixture = Fixture::new();
    let before = fixture.tree();
    let ws = fixture.open();
    let tool = |content: &[u8]| [FileStep::file("tool", "tool.conf", content, 0o600)];
    let first = apply(&ws, &tool(b"managed\n"), &mut |_| {}).unwrap().run.unwrap();
    let second = apply(&ws, &tool(b"mine\n"), &mut |_| {}).unwrap().run.unwrap();
    let outcome = ws.rollback(&first, &mut |_| {}).unwrap();
    assert_eq!(outcome.state, RunState::RollbackIncomplete);
    assert_eq!(outcome.problems[0].code, "superseded");
    ws.rollback(&second, &mut |_| {}).unwrap();
    assert_eq!(ws.rollback(&first, &mut |_| {}).unwrap().state, RunState::RolledBack);
    assert_eq!(fixture.tree(), before);
}

#[test]
fn a_restored_file_is_not_touched_again_when_its_directory_could_not_be_removed() {
    let fixture = Fixture::new();
    let ws = fixture.open();
    let steps = [FileStep::file("a", "new/a", b"a", 0o644)];
    let run = apply(&ws, &steps, &mut |_| {}).unwrap().run.unwrap();
    let home = fixture.home();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((outcome.state, outcome.written), (RunState::RollbackIncomplete, 1));
    fixture.put("new/a", "a", 0o644);
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().written, 0);
    assert_eq!(fixture.text("new/a"), "a");
}

#[test]
fn an_authorization_cannot_be_relabelled_or_moved_to_another_root() {
    let tool = [FileStep::file("tool", "tool.conf", b"managed\n", 0o644)];
    let (fixture, other) = (Fixture::new(), Fixture::new());
    let before = fixture.tree();
    let mut relabelled = fixture.open().preview(&tool).unwrap();
    relabelled.steps[0].action = FileAction::UpdateBlock;
    let foreign = other.open().preview(&tool).unwrap().authorize(&["tool"]).unwrap();
    for authorization in [relabelled.authorize(&[]).unwrap(), foreign] {
        let error = fixture.open().apply(&tool, &authorization, &Cancel::default(), &mut |_| {}).unwrap_err();
        assert_eq!((error.code, fixture.tree()), ("authorization-stale", before.clone()));
    }
}

#[test]
fn a_parent_swapped_for_a_link_is_not_followed_while_applying() {
    let fixture = Fixture::new();
    let (sub, outside) = (fixture.home().join("sub"), fixture.base.join("outside"));
    fs::create_dir(&sub).unwrap();
    fs::create_dir(&outside).unwrap();
    let outcome = apply(&fixture.open(), &[FileStep::file("a", "sub/a", b"a", 0o644)], &mut |event| {
        if *event == Event::Started("a".into()) {
            fs::rename(&sub, fixture.base.join("moved")).unwrap();
            symlink(&outside, &sub).unwrap();
        }
    });
    assert_eq!(outcome.unwrap().problems[0].code, "unsafe-path");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_newer_run_under_an_overlapping_root_is_not_undone() {
    let fixture = Fixture::new();
    let outer = Workspace::open(&fixture.base, &fixture.base.join("state")).unwrap();
    let tool = |target| [FileStep::file("tool", target, b"managed\n", 0o644)];
    let older = apply(&outer, &tool("home/tool.conf"), &mut |_| {}).unwrap().run.unwrap();
    fixture.put("tool.conf", "mine\n", 0o600);
    apply(&fixture.open(), &tool("tool.conf"), &mut |_| {}).unwrap();
    assert_eq!(outer.rollback(&older, &mut |_| {}).unwrap().problems[0].code, "superseded");
    assert_eq!(fixture.text("tool.conf"), "managed\n");
}

#[test]
fn a_parent_swapped_after_staging_gets_no_write() {
    let fixture = Fixture::new();
    let (sub, moved, outside) = (fixture.home().join("sub"), fixture.base.join("moved"), fixture.base.join("outside"));
    fs::create_dir(&sub).unwrap();
    fs::create_dir(&outside).unwrap();
    let outcome = apply(&fixture.open(), &[FileStep::file("a", "sub/a", b"a", 0o644)], &mut |event| {
        if *event == Event::Staged("a".into()) {
            fs::rename(&sub, &moved).unwrap();
            symlink(&outside, &sub).unwrap();
        }
    });
    assert_eq!(outcome.unwrap().problems[0].code, "unsafe-path");
    assert_eq!(fs::read_dir(&moved).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_root_whose_ancestor_was_swapped_is_not_used() {
    let fixture = Fixture::new();
    let (parent, outside) = (fixture.home().join("in"), fixture.base.join("outside"));
    fs::create_dir_all(parent.join("root")).unwrap();
    fs::create_dir_all(outside.join("root")).unwrap();
    let ws = Workspace::open(&parent.join("root"), &fixture.base.join("state")).unwrap();
    let step = |name| [FileStep::file("a", name, b"a", 0o644)];
    let run = apply(&ws, &step("a"), &mut |_| {}).unwrap().run.unwrap();
    let authorization = ws.preview(&step("b")).unwrap().authorize(&[]).unwrap();
    fs::rename(&parent, fixture.base.join("moved")).unwrap();
    symlink(&outside, &parent).unwrap();
    let error = ws.apply(&step("b"), &authorization, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!((error.code, outside.join("root/b").exists()), ("unsafe-path", false));
    fs::copy(fixture.base.join("moved/root/a"), outside.join("root/a")).unwrap();
    assert_eq!(ws.rollback(&run, &mut |_| {}).unwrap().problems[0].code, "unsafe-path");
    assert!(outside.join("root/a").exists());
}

#[test]
fn a_file_in_a_moved_directory_is_never_reported_as_rolled_back() {
    let (staged, written) = (Event::Staged("a".into()), Event::Written("a".into()));
    for (when, expected) in [(staged, RunState::RolledBack), (written, RunState::RollbackIncomplete)] {
        let fixture = Fixture::new();
        let (sub, moved) = (fixture.home().join("sub"), fixture.base.join("moved"));
        fs::create_dir(&sub).unwrap();
        let ws = fixture.open();
        let outcome = apply(&ws, &[FileStep::file("a", "sub/a", b"a", 0o644)], &mut |event| {
            if *event == when {
                fs::rename(&sub, &moved).unwrap();
            }
        });
        let run = outcome.unwrap().run.unwrap();
        if expected == RunState::RollbackIncomplete {
            fs::create_dir(&sub).unwrap();
            ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap();
        }
        let state = ws.rollback(&run, &mut |_| {}).unwrap().state;
        assert_eq!((state, moved.join("a").exists()), (expected, expected == RunState::RollbackIncomplete));
    }
}

#[test]
fn a_directory_that_replaced_ours_is_kept() {
    for (retry, expected) in [(false, RunState::RollbackIncomplete), (true, RunState::RolledBack)] {
        let fixture = Fixture::new();
        let (home, new) = (fixture.home(), fixture.home().join("new"));
        let ws = fixture.open();
        let run = apply(&ws, &[FileStep::file("a", "new/a", b"a", 0o644)], &mut |_| {}).unwrap().run.unwrap();
        if retry {
            // The file is restored, but its directory cannot be removed yet.
            fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
            ws.rollback(&run, &mut |_| {}).unwrap();
            fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::remove_dir_all(&new).unwrap();
        fs::create_dir(&new).unwrap();
        assert_eq!((ws.rollback(&run, &mut |_| {}).unwrap().state, new.is_dir()), (expected, true));
    }
}

#[test]
fn an_identical_file_created_by_someone_else_is_kept() {
    for resume in [false, true] {
        let fixture = Fixture::new();
        assert!(crash(&fixture, "apply", 5));
        fs::create_dir_all(fixture.home().join(".config/bash")).unwrap();
        fixture.put(".config/bash/devtop.bash", "export EDITOR=nvim\n", 0o644);
        let ws = fixture.open();
        let run = ws.runs().unwrap()[0].id.clone();
        if resume {
            assert_eq!(ws.resume(&run, &Cancel::default(), &mut |_| {}).unwrap().state, RunState::Done);
        }
        let outcome = ws.rollback(&run, &mut |_| {}).unwrap();
        assert_eq!((outcome.state, outcome.problems[0].code), (RunState::RollbackIncomplete, "external-change"));
        assert_eq!(fixture.text(".config/bash/devtop.bash"), "export EDITOR=nvim\n");
    }
}
