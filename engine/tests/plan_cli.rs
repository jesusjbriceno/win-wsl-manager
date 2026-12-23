use std::process::Command;

fn plan_bin() -> &'static str {
    env!("CARGO_BIN_EXE_wwm-plan")
}

fn engine_bin() -> &'static str {
    env!("CARGO_BIN_EXE_win-wsl-manager-engine")
}

#[test]
fn plan_help_is_bilingual_and_lists_profiles() {
    let output = Command::new(plan_bin()).arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "wwm-plan",
        "--profile",
        "wsl-base",
        "cli",
        "devtop",
        "English",
        "Español",
        "Read-only",
        "Solo lectura",
        "--new-distro",
    ] {
        assert!(stdout.contains(needle), "missing help text: {needle}");
    }
    let short = Command::new(plan_bin()).arg("-h").output().unwrap();
    assert!(short.status.success());
    assert_eq!(short.stdout, output.stdout);
}

#[test]
fn plan_rejects_invalid_arguments_before_output() {
    let cases = [
        vec![],
        vec!["--profile"],
        vec!["--profile", "../etc/passwd"],
        vec!["--profile", "cli;rm -rf /"],
        vec!["--profile", "cli", "extra"],
        vec!["--profile=cli"],
        vec!["--bogus"],
        vec!["cli"],
        vec!["--profile", "wsl-base", "--new-distro"],
        vec!["--profile", "wsl-base", "--new-distro", "x;rm -rf /"],
        vec!["--profile", "wsl-base", "--new-distro", "--unregister"],
        vec!["--profile", "nope", "--new-distro", "wwm-lab"],
        vec!["--new-distro", "wwm-lab"],
    ];
    for args in cases {
        let output = Command::new(plan_bin()).args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        assert!(output.stdout.is_empty(), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Usage"), "args: {args:?}");
        assert!(stderr.contains("--profile"), "args: {args:?}");
        assert!(!stderr.contains("../etc/passwd"));
        assert!(!stderr.contains("rm -rf"));
    }
}

#[cfg(unix)]
#[test]
fn plan_rejects_non_unicode_arguments_with_usage() {
    use std::os::unix::ffi::OsStrExt;
    let bad = std::ffi::OsStr::from_bytes(b"cli\xff");
    let output = Command::new(plan_bin()).arg("--profile").arg(bad).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let help = Command::new(plan_bin()).arg("--help").output().unwrap();
    assert_eq!(output.stderr, help.stdout);
}

#[test]
fn plan_prints_read_only_json_for_builtin_profile() {
    let output = Command::new(plan_bin())
        .args(["--profile", "wsl-base"])
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "\"schemaVersion\":1",
        "\"mode\":\"dry-run\"",
        "\"readOnly\":true",
        "\"profile\":\"wsl-base\"",
        "\"components\":[",
    ] {
        assert!(stdout.contains(needle), "missing JSON field: {needle}\n{stdout}");
    }
    assert!(!stdout.contains("command"));
    assert!(!stdout.contains("argv"));
}

#[test]
fn existing_detect_binary_help_still_works() {
    let output = Command::new(engine_bin()).arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("detect"));
    assert!(stdout.contains("English"));
    assert!(stdout.contains("Español"));
}

#[test]
fn new_distro_preview_prints_steps_without_running_them() {
    let output = Command::new(plan_bin())
        .args(["--profile", "wsl-base", "--new-distro", "wwm-cli-test"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in ["\"mode\":\"dry-run\"", "\"executable\":false", "\"distro\":\"wwm-cli-test\"", "\"steps\":["] {
        assert!(stdout.contains(needle), "missing {needle}\n{stdout}");
    }
}
