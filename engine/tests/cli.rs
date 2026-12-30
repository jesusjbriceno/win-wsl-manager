use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_win-wsl-manager-engine")
}

#[test]
fn help_is_bilingual_and_lists_detect() {
    let output = Command::new(bin()).arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("detect"));
    assert!(stdout.contains("--help"));
    assert!(stdout.contains("English"));
    assert!(stdout.contains("Español"));
    assert!(stdout.contains("Read-only"));
    assert!(stdout.contains("Solo lectura"));
}

#[test]
fn short_help_flag_matches_long_help() {
    let long = Command::new(bin()).arg("--help").output().unwrap();
    let short = Command::new(bin()).arg("-h").output().unwrap();
    assert!(short.status.success());
    assert_eq!(long.stdout, short.stdout);
}

#[test]
fn invalid_arguments_return_usage_error() {
    for args in [vec!["bogus"], vec!["detect", "--extra"]] {
        let output = Command::new(bin()).args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Usage"));
        assert!(stderr.contains("detect"));
    }
}

#[test]
fn no_arguments_returns_usage_error() {
    let output = Command::new(bin()).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage"));
}
