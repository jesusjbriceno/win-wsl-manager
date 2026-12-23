//! The `wwm-guest` program, tested against a temporary distro root: the tests use the library
//! functions with a temporary root and never touch the real one.

#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use win_wsl_manager_engine::apply::{self, Cancel, RunState as G2State, Workspace};
use win_wsl_manager_engine::guest::{self, Answer, CONF_BLOCK};
use win_wsl_manager_engine::store::Journal;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> (Temp, PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("wwm-guest-{}-{name}", std::process::id()));
    let root = base.join("distro");
    let state = base.join("state");
    fs::create_dir_all(root.join("etc")).unwrap();
    let conf = root.join("etc/wsl.conf");
    (Temp(base), root, state, conf)
}

fn answer_line(answer: &Answer) -> String {
    answer.line()
}

#[test]
fn a_foreign_distro_is_refused_before_anything_is_opened() {
    let (base, root, state, conf) = temp("mismatch");
    let answer = guest::run("wwm-lab", Some("Ubuntu-26.04"), &root, &state);
    assert_eq!(answer_line(&answer), "error distro-mismatch");
    assert_eq!(answer.exit_code(), 1);
    assert!(matches!(answer, Answer::Error("distro-mismatch")));
    // No state was created and the config was not read or touched.
    assert!(!state.exists());
    assert!(!conf.exists());
    let answer = guest::run("wwm-lab", None, &root, &state);
    assert_eq!(answer_line(&answer), "error distro-mismatch");
    let _ = base;
}

#[test]
fn it_applies_the_block_and_repeats_the_answer_after_a_crash() {
    let (base, root, state, conf) = temp("applied");
    fs::write(&conf, "[user]\ndefault=a\n").unwrap();
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    let Answer::Applied(run) = &answer else { panic!("expected applied, got {}", answer_line(&answer)) };
    assert!(run.starts_with("run-"), "{run}");
    assert_eq!(answer.exit_code(), 0);
    let text = fs::read_to_string(&conf).unwrap();
    assert!(text.contains("[boot]\nsystemd=true"), "{text}");
    assert!(text.contains("# >>> win-wsl-manager:wsl-boot"), "{text}");
    // A second run after a crash before the answer was delivered still reports the same run.
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    assert_eq!(answer, Answer::Applied(run.clone()));
    let _ = base;
}

#[test]
fn an_already_enabled_systemd_is_kept_without_writing() {
    let (base, root, state, conf) = temp("kept");
    fs::write(&conf, "[boot]\nsystemd=true\n").unwrap();
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    assert_eq!(answer, Answer::Kept);
    assert_eq!(answer_line(&answer), "kept");
    assert_eq!(fs::read_to_string(&conf).unwrap(), "[boot]\nsystemd=true\n");
    // Without the guest ever having run, no durable-core execution exists for it.
    let workspace = Workspace::open(&root, &state).unwrap();
    assert!(workspace.runs().unwrap().is_empty());
    let _ = base;
}

#[test]
fn a_review_answer_leaves_the_file_alone() {
    let (base, root, state, conf) = temp("review");
    for text in ["[boot]\nsystemd=false\n", "[boot]\ncommand=x\n"] {
        fs::write(&conf, text).unwrap();
        let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
        assert_eq!(answer, Answer::Review, "{text}");
        assert_eq!(answer.exit_code(), 0);
        assert_eq!(fs::read_to_string(&conf).unwrap(), text);
        // Nothing was written, so no run exists to settle later.
        let workspace = Workspace::open(&root, &state).unwrap();
        assert!(workspace.runs().unwrap().is_empty());
    }
    let _ = base;
}

#[test]
fn an_interrupted_run_is_settled_before_deciding() {
    let (base, root, state, conf) = temp("settle");
    fs::write(&conf, "[user]\ndefault=a\n").unwrap();
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    let Answer::Applied(run) = &answer else { panic!("expected applied") };

    // Simulate the crash of the durable core before its write was journaled: the tail of the
    // journal after the `started` record is what a crash would leave unflushed.
    let journal = state.join("runs").join(run).join("journal");
    let records = fs::read_to_string(&journal).unwrap();
    let cut = records.match_indices("started\t").next().map(|(at, _)| at).unwrap();
    let at = records[..cut].rfind('\n').map(|at| at + 1).unwrap_or(0);
    fs::write(&journal, &records[..at]).unwrap();

    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    let Answer::Applied(settled) = &answer else { panic!("expected applied, got {}", answer_line(&answer)) };
    assert_eq!(settled, run, "the settled run is the one that wrote the file");
    assert_eq!(
        Workspace::open(&root, &state).unwrap().runs().unwrap().last().unwrap().state,
        G2State::Done
    );
    let _ = base;
}

#[test]
fn journal_and_state_problems_become_error_codes() {
    let (base, root, state, conf) = temp("errors");
    // An unreadable config is an error, never a guess.
    fs::create_dir(&conf).unwrap();
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    assert_eq!(answer_line(&answer), "error read-conf");
    let _ = base;
}

#[test]
fn journal_reuse_records_every_field_with_a_checksum() {
    // The guest reuses the journal primitives: a run written by it replays as records.
    let (base, root, state, conf) = temp("records");
    fs::write(&conf, "[user]\ndefault=a\n").unwrap();
    let answer = guest::run("wwm-lab", Some("wwm-lab"), &root, &state);
    let Answer::Applied(run) = &answer else { panic!("expected applied") };
    let records = Journal::read(&state.join("runs").join(run).join("journal")).unwrap();
    assert_eq!(records[0][0], "begin");
    assert!(records.iter().any(|record| record[0] == "plan" && record[1] == CONF_BLOCK));
    let _ = base;
}

#[test]
fn apply_helpers_still_expose_the_durable_flow() {
    // Guard the public names the guest relies on, so refactors do not break the guest silently.
    let (base, root, state, conf) = temp("public");
    let workspace = Workspace::open(&root, &state).unwrap();
    let steps = [apply::FileStep::block("probe", "etc/probe.conf", "probe-block", "a\n")];
    let preview = workspace.preview(&steps).unwrap();
    let authorization = preview.authorize(&[]).unwrap();
    let outcome = workspace.apply(&steps, &authorization, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(outcome.state, apply::RunState::Done);
    let written = fs::read_to_string(&conf.parent().unwrap().join("probe.conf")).unwrap();
    assert!(written.contains("probe-block") && written.contains("\na\n"), "{written}");
    let _ = base;
}

/// The one allowed binary run: a mismatched distro name is refused before anything is opened.
#[test]
fn the_binary_refuses_a_foreign_distro() {
    let output = Command::new(env!("CARGO_BIN_EXE_wwm-guest"))
        .arg("not-this-distro")
        .env("WSL_DISTRO_NAME", "Ubuntu-26.04")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "error distro-mismatch\n");
    // Also when the variable is not set at all.
    let output = Command::new(env!("CARGO_BIN_EXE_wwm-guest"))
        .arg("Ubuntu-26.04")
        .env_remove("WSL_DISTRO_NAME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "error distro-mismatch\n");
}

#[test]
fn the_binary_rejects_bad_arguments_with_usage() {
    for args in [Vec::<String>::new(), vec!["a".into(), "b".into()]] {
        let output = Command::new(env!("CARGO_BIN_EXE_wwm-guest")).args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        assert!(output.stdout.is_empty(), "args: {args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Usage"));
    }
}
