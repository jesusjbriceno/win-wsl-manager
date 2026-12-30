use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use win_wsl_manager_engine::*;

#[derive(Default)]
struct Fixture {
    os: String,
    env: HashMap<String, String>,
    texts: HashMap<String, String>,
    text_errors: HashMap<String, String>,
    existing: HashSet<String>,
    existence_errors: HashMap<String, String>,
    runs: HashMap<String, Result<CommandOutput, String>>,
    reads: RefCell<Vec<String>>,
    commands: RefCell<Vec<(String, Vec<String>)>>,
    timeouts: RefCell<Vec<(String, Vec<String>, Duration)>>,
    checks: RefCell<Vec<String>>,
}

impl Fixture {
    fn linux_wsl() -> Self {
        let mut f = Fixture {
            os: "linux".to_string(),
            ..Default::default()
        };
        f.texts.insert(
            PROC_VERSION_PATH.to_string(),
            "Linux version 6.18.58.1-microsoft-standard-WSL2".to_string(),
        );
        f.existing.insert(WSL_EXE.to_string());
        f.existing.insert(POWERSHELL_EXE.to_string());
        f
    }

    fn linux_plain() -> Self {
        let mut f = Fixture {
            os: "linux".to_string(),
            ..Default::default()
        };
        f.texts.insert(
            PROC_VERSION_PATH.to_string(),
            "Linux version 6.8.0-45-generic (buildd@lcy02)".to_string(),
        );
        f
    }

    fn set_run(&mut self, program: &str, args: &[&str], result: Result<CommandOutput, String>) {
        self.runs.insert(run_key(program, args), result);
    }

    fn set_run_by_program(&mut self, program: &str, result: Result<CommandOutput, String>) {
        self.runs.insert(program.to_string(), result);
    }
}

fn run_key(program: &str, args: &[&str]) -> String {
    if args.is_empty() {
        program.to_string()
    } else {
        format!("{} {}", program, args.join(" "))
    }
}

impl SystemProbe for Fixture {
    fn os(&self) -> String {
        self.os.clone()
    }

    fn env_var(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }

    fn file_exists(&self, absolute_path: &str) -> Result<bool, String> {
        self.checks.borrow_mut().push(absolute_path.to_string());
        if let Some(err) = self.existence_errors.get(absolute_path) {
            return Err(err.clone());
        }
        Ok(self.existing.contains(absolute_path))
    }

    fn read_text_bounded(&self, absolute_path: &str, _max_bytes: usize) -> Result<String, String> {
        self.reads.borrow_mut().push(absolute_path.to_string());
        if let Some(err) = self.text_errors.get(absolute_path) {
            return Err(err.clone());
        }
        self.texts
            .get(absolute_path)
            .cloned()
            .ok_or_else(|| format!("unexpected read: {absolute_path}"))
    }

    fn run_bounded(
        &self,
        absolute_program: &str,
        args: &[&str],
        timeout: Duration,
        _max_bytes: usize,
    ) -> Result<CommandOutput, String> {
        let exact = run_key(absolute_program, args);
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.commands.borrow_mut().push((absolute_program.to_string(), args.clone()));
        self.timeouts.borrow_mut().push((absolute_program.to_string(), args, timeout));
        if let Some(result) = self.runs.get(&exact) {
            return result.clone();
        }
        if let Some(result) = self.runs.get(absolute_program) {
            return result.clone();
        }
        Err(format!("unexpected command: {exact}"))
    }
}

fn out(stdout: &[u8]) -> CommandOutput {
    CommandOutput {
        exit_code: Some(0),
        stdout: stdout.to_vec(),
        stderr: Vec::new(),
        timed_out: false,
        truncated: false,
    }
}

fn utf16le_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn utf16le_no_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn dpkg_fixture() -> String {
    [
        "Package: git\nStatus: install ok installed\nVersion: 2.53.0\n",
        "Package: ripgrep\nStatus: install ok installed\nVersion: 15.1.0\n",
        "Package: fd-find\nStatus: install ok installed\nVersion: 10.2.0\n",
        "Package: fzf\nStatus: install ok installed\nVersion: 0.60.0\n",
        "Package: jq\nStatus: deinstall ok config-files\nVersion: 1.7.1\n",
    ]
    .join("\n")
}

fn powershell_output() -> CommandOutput {
    out(b"product_name=Windows 11 Pro\nedition=Professional\ndisplay_version=24H2\nbuild=26100.7171\narchitecture=AMD64\n")
}

#[test]
fn wsl_inventory_uses_fixed_read_only_probes_and_utf16_localized_list() {
    let mut f = Fixture::linux_wsl();
    f.env
        .insert("WSL_DISTRO_NAME".to_string(), "Ubuntu-24.04".to_string());
    f.existing.insert("/usr/bin/jq".to_string());
    f.texts.insert(DPKG_STATUS_PATH.to_string(), dpkg_fixture());
    f.set_run(
        WSL_EXE,
        &["--version"],
        Ok(out(&utf16le_bom(
            "Versión de WSL: 2.4.13.0\r\nVersión de kernel: 6.6.87.2-1\r\nVersión de WSLg: 1.0.66\r\nVersión de Windows: 10.0.26100.7171\r\n",
        ))),
    );
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(out(&utf16le_bom(
            "  NOMBRE          ESTADO          VERSIÓN\r\n* Ubuntu-24.04    En ejecución    2\r\n  Debian          Detenida        1\r\n",
        ))),
    );
    f.set_run_by_program(POWERSHELL_EXE, Ok(powershell_output()));

    let inv = detect_with(&f);

    assert_eq!(inv.platform.os, "linux");
    assert_eq!(inv.platform.in_wsl, Probe::Present(true));

    assert_eq!(
        inv.windows_host,
        Probe::Present(WindowsHost {
            product_name: "Windows 11 Pro".to_string(),
            edition: Some("Professional".to_string()),
            display_version: Some("24H2".to_string()),
            build: "26100.7171".to_string(),
            architecture: Some("AMD64".to_string()),
        })
    );

    match &inv.wsl {
        Probe::Present(info) => {
            assert_eq!(info.version, Probe::Present("2.4.13.0".to_string()));
            match &info.distros {
                Probe::Present(distros) => {
                    assert_eq!(distros.len(), 2);
                    assert_eq!(
                        distros[0],
                        WslDistro {
                            name: "Ubuntu-24.04".to_string(),
                            state: "En ejecución".to_string(),
                            is_default: true,
                            version: WslVersion::V2,
                        }
                    );
                    assert_eq!(distros[1].name, "Debian");
                    assert_eq!(distros[1].state, "Detenida");
                    assert!(!distros[1].is_default);
                    assert_eq!(distros[1].version, WslVersion::V1);
                }
                other => panic!("expected distros present, got {other:?}"),
            }
        }
        other => panic!("expected WSL present, got {other:?}"),
    }

    assert_eq!(
        inv.running_distro,
        Probe::Present(RunningDistro {
            name: "Ubuntu-24.04".to_string(),
            wsl_version: Probe::Present(WslVersion::V2),
        })
    );

    let tools = match &inv.tools {
        Probe::Present(tools) => tools,
        other => panic!("expected tools present, got {other:?}"),
    };
    let by_id: BTreeMap<&str, &Probe<ToolInfo>> =
        tools.iter().map(|t| (t.id.as_str(), &t.status)).collect();
    assert_eq!(
        by_id["git"],
        &Probe::Present(ToolInfo {
            version: Some("2.53.0".to_string()),
            source: "dpkg:git".to_string(),
        })
    );
    assert_eq!(
        by_id["ripgrep"],
        &Probe::Present(ToolInfo {
            version: Some("15.1.0".to_string()),
            source: "dpkg:ripgrep".to_string(),
        })
    );
    assert_eq!(
        by_id["fd"],
        &Probe::Present(ToolInfo {
            version: Some("10.2.0".to_string()),
            source: "dpkg:fd-find".to_string(),
        })
    );
    assert_eq!(
        by_id["jq"],
        &Probe::Present(ToolInfo {
            version: None,
            source: "binary:/usr/bin/jq".to_string(),
        })
    );
    assert_eq!(by_id["starship"], &Probe::Absent);

    let reads = f.reads.borrow();
    let mut sorted_reads = reads.clone();
    sorted_reads.sort();
    assert_eq!(
        sorted_reads,
        vec![
            PROC_VERSION_PATH.to_string(),
            DPKG_STATUS_PATH.to_string()
        ]
    );

    let checks = f.checks.borrow();
    for path in checks.iter() {
        let allowed = path == WSL_EXE
            || path == POWERSHELL_EXE
            || FIXED_BIN_DIRS
                .iter()
                .any(|dir| path.starts_with(&format!("{dir}/")));
        assert!(allowed, "non-fixed path probed: {path}");
    }

    let commands = f.commands.borrow();
    assert_eq!(commands.len(), 3);
    let wsl_commands: Vec<_> = commands
        .iter()
        .filter(|(program, _)| program == WSL_EXE)
        .collect();
    assert_eq!(wsl_commands.len(), 2);
    assert!(wsl_commands
        .iter()
        .any(|(_, args)| args == &vec!["--version".to_string()]));
    assert!(wsl_commands
        .iter()
        .any(|(_, args)| args == &vec!["--list".to_string(), "--verbose".to_string()]));
    let ps: Vec<_> = commands
        .iter()
        .filter(|(program, _)| program == POWERSHELL_EXE)
        .collect();
    assert_eq!(ps.len(), 1);
    assert_eq!(
        &ps[0].1[..4],
        &[
            "-NoLogo".to_string(),
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string()
        ]
    );
    for (program, _) in commands.iter() {
        assert!(program == WSL_EXE || program == POWERSHELL_EXE);
    }
}

#[test]
fn english_utf16_without_bom_is_decoded_and_parsed() {
    let bytes = utf16le_no_bom(
        "  NAME            STATE           VERSION\r\n* Ubuntu-24.04    Running         2\r\n  Debian          Stopped         1\r\n",
    );
    let decoded = decode_windows_text(&bytes);
    assert!(decoded.contains("Ubuntu-24.04"));
    assert!(decoded.contains("Running"));
    assert!(!decoded.contains('\0'));

    let distros = parse_wsl_list(&decoded).expect("list should parse");
    assert_eq!(distros.len(), 2);
    assert_eq!(distros[0].name, "Ubuntu-24.04");
    assert_eq!(distros[0].state, "Running");
    assert!(distros[0].is_default);
    assert_eq!(distros[0].version, WslVersion::V2);
    assert_eq!(distros[1].name, "Debian");
    assert_eq!(distros[1].state, "Stopped");
    assert!(!distros[1].is_default);
    assert_eq!(distros[1].version, WslVersion::V1);
}

#[test]
fn wsl_version_parser_is_label_localization_aware() {
    let es = "Versión de WSL: 2.4.13.0\r\nVersión de WSLg: 1.0.66\r\n";
    let en = "WSL version: 2.4.13.0\r\nWSLg version: 1.0.66\r\nKernel version: 6.6.87.2\r\n";
    assert_eq!(parse_wsl_version(es), Some("2.4.13.0".to_string()));
    assert_eq!(parse_wsl_version(en), Some("2.4.13.0".to_string()));
    assert_eq!(parse_wsl_version("No version here"), None);
}

#[test]
fn running_distro_reports_wsl1_when_list_says_one() {
    let mut f = Fixture::linux_wsl();
    f.env.insert("WSL_DISTRO_NAME".to_string(), "Debian".to_string());
    f.texts.insert(DPKG_STATUS_PATH.to_string(), String::new());
    f.set_run(
        WSL_EXE,
        &["--version"],
        Ok(out(&utf16le_bom("WSL version: 2.4.13.0\r\n"))),
    );
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(out(&utf16le_bom(
            "  NAME            STATE           VERSION\r\n  Ubuntu-24.04    Running         2\r\n* Debian          Stopped         1\r\n",
        ))),
    );
    f.set_run_by_program(POWERSHELL_EXE, Ok(powershell_output()));

    let inv = detect_with(&f);
    assert_eq!(
        inv.running_distro,
        Probe::Present(RunningDistro {
            name: "Debian".to_string(),
            wsl_version: Probe::Present(WslVersion::V1),
        })
    );
}

#[test]
fn unsupported_host_reports_unknown_not_absent() {
    let f = Fixture {
        os: "macos".to_string(),
        ..Default::default()
    };
    let inv = detect_with(&f);
    assert_eq!(inv.platform.os, "macos");
    assert!(matches!(inv.platform.in_wsl, Probe::Unknown(_)));
    assert!(matches!(inv.windows_host, Probe::Unknown(_)));
    assert!(matches!(inv.wsl, Probe::Unknown(_)));
    assert!(matches!(inv.running_distro, Probe::Unknown(_)));
    assert!(matches!(inv.tools, Probe::Unknown(_)));
    assert!(f.reads.borrow().is_empty());
    assert!(f.commands.borrow().is_empty());
}

#[test]
fn windows_is_inspected_without_a_distro() {
    let mut f = Fixture { os: "windows".to_string(), ..Default::default() };
    f.existing.extend([WSL_EXE, WSL_PACKAGE_EXE, POWERSHELL_EXE].map(String::from));
    f.set_run_by_program(POWERSHELL_EXE, Ok(out(b"product_name=Windows 11 Pro\nbuild=26200.1\n")));
    f.set_run(WSL_EXE, &["--version"], Ok(out(b"WSL version: 3.0.5.0\n")));
    f.set_run(WSL_EXE, &["--list", "--verbose"], Ok(out(b"  NAME  STATE  VERSION\n* Ubuntu  Stopped  2\n")));
    let inv = detect_with(&f);
    assert_eq!(inv.platform.in_wsl, Probe::Present(false));
    assert!(matches!(&inv.windows_host, Probe::Present(host) if host.build == "26200.1"));
    let Probe::Present(wsl) = &inv.wsl else { panic!("{:?}", inv.wsl) };
    assert_eq!(wsl.version, Probe::Present("3.0.5.0".to_string()));
    assert!(matches!(&wsl.distros, Probe::Present(list) if list.len() == 1 && list[0].is_default));
    assert_eq!(inv.running_distro, Probe::Absent);
    assert!(matches!(inv.tools, Probe::Unknown(_)), "tools are inside each distro");
    assert!(f.reads.borrow().is_empty(), "no Linux file is read");
}

/// The Windows-native PowerShell probe has 30 s (L134): the mandatory Windows version query
/// can take longer than 10 s on a cold or sandboxed machine.
#[test]
fn windows_native_powershell_version_probe_allows_thirty_seconds() {
    let mut f = Fixture { os: "windows".to_string(), ..Default::default() };
    f.existing.extend([WSL_EXE, WSL_PACKAGE_EXE, POWERSHELL_EXE].map(String::from));
    f.set_run_by_program(POWERSHELL_EXE, Ok(out(b"product_name=Windows 11 Pro\nbuild=26200.1\n")));
    f.set_run(WSL_EXE, &["--version"], Ok(out(b"WSL version: 3.0.5.0\n")));
    f.set_run(WSL_EXE, &["--list", "--verbose"], Ok(out(b"  NAME  STATE  VERSION\n* Ubuntu  Stopped  2\n")));
    let inv = detect_with(&f);
    assert!(matches!(inv.windows_host, Probe::Present(_)));
    let timeouts = f.timeouts.borrow();
    let ps = timeouts
        .iter()
        .find(|(program, _, _)| program == POWERSHELL_EXE)
        .expect("the Windows version probe ran");
    assert_eq!(ps.2, Duration::from_secs(30));
    let wsl: Vec<Duration> = timeouts.iter().filter(|(program, _, _)| program == WSL_EXE).map(|call| call.2).collect();
    assert_eq!(wsl, [Duration::from_secs(5); 2], "both WSL probes ran and keep their bound");
    drop(timeouts);

    let mut failed = Fixture { os: "windows".to_string(), ..Default::default() };
    failed.existing.extend([WSL_EXE, WSL_PACKAGE_EXE, POWERSHELL_EXE].map(String::from));
    failed.set_run_by_program(
        POWERSHELL_EXE,
        Ok(CommandOutput { exit_code: None, stdout: Vec::new(), stderr: Vec::new(), timed_out: true, truncated: false }),
    );
    failed.set_run(WSL_EXE, &["--version"], Ok(out(b"WSL version: 3.0.5.0\n")));
    failed.set_run(WSL_EXE, &["--list", "--verbose"], Ok(out(b"  NAME  STATE  VERSION\n* Ubuntu  Stopped  2\n")));
    let inv = detect_with(&failed);
    assert!(
        matches!(inv.windows_host, Probe::Unknown(ref reason) if reason.contains("timed out")),
        "a timed-out probe stays unknown, not present: {:?}",
        inv.windows_host
    );
}

/// The PowerShell probe reached through Linux/WSL interop keeps its 10 s bound (shared function,
/// only the Windows-native probe is widened).
#[test]
fn linux_wsl_interop_powershell_version_probe_keeps_ten_seconds() {
    let mut f = Fixture::linux_wsl();
    f.texts.insert(DPKG_STATUS_PATH.to_string(), String::new());
    f.set_run(WSL_EXE, &["--version"], Ok(out(&utf16le_bom("WSL version: 2.4.13.0\r\n"))));
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(out(&utf16le_bom("  NAME  STATE  VERSION\r\n* Ubuntu  Running  2\r\n"))),
    );
    f.set_run_by_program(POWERSHELL_EXE, Ok(powershell_output()));
    assert!(matches!(detect_with(&f).windows_host, Probe::Present(_)));
    let timeouts = f.timeouts.borrow();
    let ps = timeouts
        .iter()
        .find(|(program, _, _)| program == POWERSHELL_EXE)
        .expect("the interop version probe ran");
    assert_eq!(ps.2, Duration::from_secs(10));
}

/// Windows ships a placeholder `wsl.exe` that offers to install WSL: it must not be started.
#[test]
fn windows_without_wsl_never_starts_the_placeholder() {
    let mut f = Fixture { os: "windows".to_string(), ..Default::default() };
    f.existing.extend([WSL_EXE, POWERSHELL_EXE].map(String::from));
    f.set_run_by_program(POWERSHELL_EXE, Ok(out(b"product_name=Windows 11 Pro\nbuild=26200.1\n")));
    assert_eq!(detect_with(&f).wsl, Probe::Absent);
    assert!(f.commands.borrow().iter().all(|(program, _)| program != WSL_EXE));

    f.existence_errors.insert(WSL_PACKAGE_EXE.to_string(), "denied".to_string());
    assert!(matches!(detect_with(&f).wsl, Probe::Unknown(_)), "unreadable is not absent");
}

#[test]
fn probe_failures_report_unknown_and_keep_partial_tools() {
    let mut f = Fixture::linux_wsl();
    f.env
        .insert("WSL_DISTRO_NAME".to_string(), "Ubuntu-24.04".to_string());
    f.existing.insert("/usr/bin/jq".to_string());
    f.text_errors
        .insert(DPKG_STATUS_PATH.to_string(), "permission denied".to_string());
    f.set_run(
        WSL_EXE,
        &["--version"],
        Ok(CommandOutput {
            exit_code: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: true,
            truncated: false,
        }),
    );
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(CommandOutput {
            exit_code: Some(1),
            stdout: Vec::new(),
            stderr: b"failure".to_vec(),
            timed_out: false,
            truncated: false,
        }),
    );
    f.set_run_by_program(POWERSHELL_EXE, Err("spawn failed".to_string()));

    let inv = detect_with(&f);
    assert!(matches!(inv.windows_host, Probe::Unknown(ref r) if !r.is_empty()));
    assert!(matches!(inv.wsl, Probe::Unknown(ref r) if !r.is_empty()));

    match &inv.running_distro {
        Probe::Present(distro) => {
            assert_eq!(distro.name, "Ubuntu-24.04");
            assert!(matches!(distro.wsl_version, Probe::Unknown(ref r) if !r.is_empty()));
        }
        other => panic!("expected running distro present with unknown version, got {other:?}"),
    }

    let tools = match &inv.tools {
        Probe::Present(tools) => tools,
        other => panic!("expected tools present, got {other:?}"),
    };
    let by_id: BTreeMap<&str, &Probe<ToolInfo>> =
        tools.iter().map(|t| (t.id.as_str(), &t.status)).collect();
    assert_eq!(
        by_id["jq"],
        &Probe::Present(ToolInfo {
            version: None,
            source: "binary:/usr/bin/jq".to_string(),
        })
    );
    assert!(
        matches!(by_id["git"], Probe::Unknown(ref r) if !r.is_empty()),
        "git must be unknown, not absent, when package metadata fails"
    );
}

#[test]
fn partial_wsl_failure_marks_only_failed_field_unknown() {
    let mut f = Fixture::linux_wsl();
    f.texts.insert(DPKG_STATUS_PATH.to_string(), String::new());
    f.set_run(
        WSL_EXE,
        &["--version"],
        Ok(out(&utf16le_bom("Versión de WSL: 2.4.13.0\r\n"))),
    );
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(CommandOutput {
            exit_code: Some(1),
            stdout: Vec::new(),
            stderr: b"denied".to_vec(),
            timed_out: false,
            truncated: false,
        }),
    );
    f.set_run_by_program(POWERSHELL_EXE, Ok(powershell_output()));

    let inv = detect_with(&f);
    match inv.wsl {
        Probe::Present(info) => {
            assert_eq!(info.version, Probe::Present("2.4.13.0".to_string()));
            assert!(matches!(info.distros, Probe::Unknown(ref r) if !r.is_empty()));
        }
        other => panic!("expected WSL present with unknown list, got {other:?}"),
    }
}

#[test]
fn plain_linux_marks_wsl_absent_and_unknowns_interop() {
    let mut f = Fixture::linux_plain();
    f.texts.insert(
        DPKG_STATUS_PATH.to_string(),
        "Package: git\nStatus: install ok installed\nVersion: 2.53.0\n".to_string(),
    );
    f.existing.insert("/usr/bin/jq".to_string());

    let inv = detect_with(&f);
    assert_eq!(inv.platform.in_wsl, Probe::Present(false));
    assert!(matches!(inv.windows_host, Probe::Unknown(_)));
    assert_eq!(inv.wsl, Probe::Absent);
    assert_eq!(inv.running_distro, Probe::Absent);
    assert!(f.commands.borrow().is_empty());

    let tools = match &inv.tools {
        Probe::Present(tools) => tools,
        other => panic!("expected tools present, got {other:?}"),
    };
    let by_id: BTreeMap<&str, &Probe<ToolInfo>> =
        tools.iter().map(|t| (t.id.as_str(), &t.status)).collect();
    assert!(matches!(by_id["git"], Probe::Present(_)));
    assert!(matches!(by_id["jq"], Probe::Present(_)));
    assert_eq!(by_id["starship"], &Probe::Absent);
}

#[test]
fn dpkg_parser_includes_only_installed_packages() {
    let parsed = parse_dpkg_status(
        "Package: git\nStatus: install ok installed\nVersion: 2.53.0\n\nPackage: jq\nStatus: deinstall ok config-files\nVersion: 1.7.1\n\nPackage: fd-find\nStatus: install ok installed\nVersion: 10.2.0\n",
    );
    assert_eq!(parsed.get("git"), Some(&"2.53.0".to_string()));
    assert_eq!(parsed.get("fd-find"), Some(&"10.2.0".to_string()));
    assert_eq!(parsed.get("jq"), None);
}

#[test]
fn windows_host_parser_requires_core_fields() {
    let host = parse_windows_host("product_name=Windows 11 Pro\nbuild=26100.1\nedition=\n").unwrap();
    assert_eq!(host.product_name, "Windows 11 Pro");
    assert_eq!(host.build, "26100.1");
    assert_eq!(host.edition, None);
    assert!(parse_windows_host("product_name=Windows 11 Pro\n").is_err());
    assert!(parse_windows_host("build=26100.1\n").is_err());
}

#[test]
fn missing_windows_host_fields_report_unknown() {
    let mut f = Fixture::linux_wsl();
    f.texts.insert(DPKG_STATUS_PATH.to_string(), String::new());
    f.set_run(
        WSL_EXE,
        &["--version"],
        Ok(out(&utf16le_bom("WSL version: 2.4.13.0\r\n"))),
    );
    f.set_run(
        WSL_EXE,
        &["--list", "--verbose"],
        Ok(out(&utf16le_bom(
            "  NAME            STATE           VERSION\r\n  Ubuntu-24.04    Running         2\r\n",
        ))),
    );
    f.set_run_by_program(POWERSHELL_EXE, Ok(out(b"product_name=Windows 11 Pro\n")));

    let inv = detect_with(&f);
    assert!(matches!(inv.windows_host, Probe::Unknown(ref r) if !r.is_empty()));
}

#[test]
fn json_output_contains_explicit_statuses() {
    let f = Fixture {
        os: "macos".to_string(),
        ..Default::default()
    };
    let json = detect_with(&f).to_json();
    assert!(json.contains("\"status\":\"unknown\""));
    assert!(json.contains("\"status\":\"absent\"") == false);
    assert!(json.contains("\"os\":\"macos\""));
}
