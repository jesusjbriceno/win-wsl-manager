use std::cell::RefCell;
use std::time::Duration;

use win_wsl_manager_engine::host::Registered;
use win_wsl_manager_engine::plan::Catalog;
use win_wsl_manager_engine::provision::*;
use win_wsl_manager_engine::*;

const HELP: &str = "    --install [Distro] [Options...]\n        Opciones:\n            --name <Name>\n            --no-launch, -n\n            --version <Version>\n\n    --manage <Distro> <Options...>\n";
const ONLINE: &str = "Lista de distribuciones.\nInstalar con \"wsl.exe --install <Distro>\".\n\nNAME            FRIENDLY NAME\nUbuntu          Ubuntu\nUbuntu-26.04    Ubuntu 26.04 LTS\n";

fn distro(name: &str, is_default: bool) -> WslDistro {
    WslDistro { name: name.into(), state: "Running".into(), is_default, version: WslVersion::V2 }
}

fn inventory(distros: Probe<Vec<WslDistro>>) -> Inventory {
    Inventory {
        platform: PlatformInfo { os: "linux".into(), in_wsl: Probe::Present(true) },
        windows_host: host("26100.1"),
        wsl: Probe::Present(WslInfo { version: Probe::Present("3.0.5.0".into()), distros }),
        running_distro: Probe::Present(RunningDistro {
            name: "Ubuntu-26.04".into(),
            wsl_version: Probe::Present(WslVersion::V2),
        }),
        tools: Probe::Present(Vec::new()),
    }
}

fn host(build: &str) -> Probe<WindowsHost> {
    Probe::Present(WindowsHost {
        product_name: "Windows".into(),
        edition: None,
        display_version: None,
        build: build.into(),
        architecture: None,
    })
}

fn devtop() -> Inventory {
    inventory(Probe::Present(vec![distro("Ubuntu-26.04", true)]))
}

fn facts() -> HostFacts {
    HostFacts { named_install: Probe::Present(true), release_offered: Probe::Present(true) }
}

fn prepared(inventory: &Inventory, facts: &HostFacts, name: &str) -> Preparation {
    prepare(&Catalog::builtin(), "wsl-base", inventory, facts, name).unwrap()
}

fn codes(p: &Preparation) -> Vec<&str> {
    p.problems.iter().map(|p| p.code).collect()
}

fn command<'a>(p: &'a Preparation, id: &str) -> &'a [String] {
    &p.steps.iter().find(|s| s.id == id).unwrap().command
}

#[test]
fn a_ready_host_gets_the_exact_ordered_steps() {
    let p = prepared(&devtop(), &facts(), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    let ids: Vec<_> = p.steps.iter().map(|s| s.id).collect();
    assert_eq!(ids, ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"]);
    assert!(command(&p, "wsl2").is_empty(), "WSL is already installed");
    let wsl = r"C:\Windows\System32\wsl.exe";
    assert_eq!(
        command(&p, "distro"),
        [wsl, "--install", "Ubuntu-26.04", "--name", "wwm-lab", "--no-launch", "--version", "2"]
    );
    let undo = &p.steps[1].undo;
    assert!(undo.starts_with(&format!("{wsl} --unregister wwm-lab: ")), "{undo}");
    assert_eq!(command(&p, "linux-user"), [wsl, "--distribution", "wwm-lab"]);
    assert_eq!(command(&p, "distro-restart"), [wsl, "--terminate", "wwm-lab"]);
    // The guest program is delivered over stdin and then run as root; both commands are shown.
    assert_eq!(
        command(&p, "wsl-conf"),
        [wsl, "--distribution", "wwm-lab", "--user", "root", "--exec", "/usr/bin/install",
         "-D", "-m", "0755", "/dev/stdin", "/usr/local/lib/win-wsl-manager/wwm-guest"]
    );
    let expected_run: Vec<String> = [
        wsl,
        "--distribution",
        "wwm-lab",
        "--user",
        "root",
        "--exec",
        "/usr/local/lib/win-wsl-manager/wwm-guest",
        "wwm-lab",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(p.steps[3].run.as_deref(), Some(expected_run.as_slice()));
    assert!(p.steps[3].stdin);
    for other in [0, 1, 2, 4] {
        assert!(!p.steps[other].stdin);
    }
    // Read-only checks never run as root.
    assert_eq!(
        p.steps[2].verify[0].command,
        [wsl, "--distribution", "wwm-lab", "--exec", "/usr/bin/id", "-u"]
    );
    assert_eq!(
        p.steps[2].verify[1].command,
        [wsl, "--distribution", "wwm-lab", "--exec", "/usr/bin/cat", "/etc/os-release"]
    );
    assert_eq!(
        p.steps[3].verify[0].command,
        [wsl, "--distribution", "wwm-lab", "--exec", "/usr/bin/cat", "/etc/wsl.conf"]
    );
    assert_eq!(
        p.steps[4].verify[0].command,
        [wsl, "--distribution", "wwm-lab", "--exec", "/usr/bin/ps", "-p", "1", "-o", "comm="]
    );
    assert!(p.steps.iter().all(|s| !s.needs_admin && !s.may_restart_windows));
    assert_eq!(p.later, ["bash", "git", "curl", "wget"]);
}

#[test]
fn every_command_names_only_the_new_distro_and_none_is_global_or_destructive() {
    let p = prepared(&devtop(), &facts(), "wwm-lab");
    for step in &p.steps {
        let mut shown: Vec<&Vec<String>> = step.verify.iter().map(|c| &c.command).collect();
        if let Some(run) = &step.run {
            shown.push(run);
        }
        for argv in shown.into_iter().chain([&step.command]).filter(|c| !c.is_empty()) {
            for banned in ["--shutdown", "--unregister", "--update", "--set-default", "--set-default-version", "--import"] {
                assert!(!argv.iter().any(|a| a == banned), "{} uses {banned}", step.id);
            }
            if argv[1] != "--install" {
                assert!(!argv.iter().any(|a| a == "Ubuntu-26.04"), "{} touches DevTop", step.id);
            }
        }
    }
}

#[test]
fn an_existing_name_is_refused_in_any_letter_case() {
    for name in ["Ubuntu-26.04", "ubuntu-26.04"] {
        let p = prepared(&devtop(), &facts(), name);
        assert_eq!(codes(&p), ["distro-exists"]);
        assert!(p.steps.is_empty());
    }
}

#[test]
fn an_untrustworthy_distro_list_blocks_everything() {
    let lists = [
        Probe::Unknown("timed out".into()),
        Probe::Absent,
        Probe::Present(Vec::new()),
        Probe::Present(vec![distro("Other", true)]),
    ];
    for list in lists {
        let p = prepared(&inventory(list), &facts(), "wwm-lab");
        assert_eq!(codes(&p), ["distro-list-unknown"]);
        assert!(p.steps.is_empty());
    }
}

#[test]
fn missing_or_unknown_host_facts_block() {
    let cases = [
        (Probe::Present(false), Probe::Present(true), "wsl-too-old"),
        (Probe::Unknown("x".into()), Probe::Present(true), "wsl-options-unknown"),
        (Probe::Present(true), Probe::Present(false), "release-not-offered"),
        (Probe::Present(true), Probe::Unknown("offline".into()), "release-unknown"),
    ];
    for (named_install, release_offered, code) in cases {
        let p = prepared(&devtop(), &HostFacts { named_install, release_offered }, "wwm-lab");
        assert_eq!(codes(&p), [code]);
        assert!(p.steps.is_empty());
    }
}

/// Installing would ask for administrator rights if the WSL2 platform were not enabled.
#[test]
fn wsl2_must_be_proven_by_the_running_distro() {
    let mut inv = devtop();
    for version in [Probe::Present(WslVersion::V1), Probe::Unknown("x".into())] {
        inv.running_distro = Probe::Present(RunningDistro { name: "Ubuntu-26.04".into(), wsl_version: version });
        assert_eq!(codes(&prepared(&inv, &facts(), "wwm-lab")), ["wsl2-unproven"]);
    }
    inv.running_distro = Probe::Unknown("WSL_DISTRO_NAME is not set".into());
    assert_eq!(codes(&prepared(&inv, &facts(), "wwm-lab")), ["wsl2-unproven"]);
}

#[test]
fn absent_wsl_plans_only_the_platform_and_then_a_new_plan() {
    let mut inv = devtop();
    inv.wsl = Probe::Absent;
    inv.running_distro = Probe::Absent;
    let p = prepared(&inv, &facts(), "wwm-lab");
    assert_eq!(p.steps.len(), 1);
    assert_eq!(command(&p, "wsl2")[1..], ["--install", "--no-distribution"]);
    assert!(p.steps[0].needs_admin && p.steps[0].may_restart_windows);
    assert!(p.replan);

    inv.windows_host = host("19040.1");
    assert_eq!(codes(&prepared(&inv, &facts(), "wwm-lab")), ["windows-too-old"]);
    inv.windows_host = Probe::Unknown("no interop".into());
    assert_eq!(codes(&prepared(&inv, &facts(), "wwm-lab")), ["windows-unknown"]);
    inv.wsl = Probe::Unknown("timed out".into());
    assert_eq!(codes(&prepared(&inv, &facts(), "wwm-lab")), ["wsl-unknown"]);
}

#[test]
fn names_and_profiles_are_validated() {
    let long = "a".repeat(65);
    for name in ["", "-d", ".", "a b", "a;b", "a/b", "ñ", "a\n", long.as_str()] {
        let error = prepare(&Catalog::builtin(), "wsl-base", &devtop(), &facts(), name).unwrap_err();
        assert_eq!(error.code, "invalid-distro-name", "{name:?}");
    }
    let error = prepare(&Catalog::builtin(), "nope", &devtop(), &facts(), "wwm-lab").unwrap_err();
    assert_eq!(error.code, "unknown-profile");
}

#[test]
fn wsl_conf_is_kept_changed_or_left_for_review() {
    let same = |text: &str| assert!(matches!(wsl_conf(Some(text)), WslConf::Keep), "{text}");
    same("[boot]\nsystemd=true\n");
    same("# x\n[Boot] # c\r\n SystemD = True # why\r\n[user]\ndefault=a\n");
    for text in ["[boot]\nsystemd=false\n", "[boot]\ncommand=x\n", "[boot]\nsystemd=true\n[boot]\nsystemd=false\n", "[boot\nsystemd=true\n", "\u{feff}[boot]\nsystemd=false\n"] {
        assert!(matches!(wsl_conf(Some(text)), WslConf::Review), "{text}");
    }
    for text in [None, Some(""), Some("[user]\ndefault=a\n"), Some("# [boot]\n[user]\nsystemd=true\n")] {
        assert!(matches!(wsl_conf(text), WslConf::Change(_)), "{text:?}");
    }
}

#[test]
fn json_is_a_preview_with_the_record_of_each_step() {
    let p = prepared(&devtop(), &facts(), "wwm-lab");
    let json = p.to_json();
    for needle in [
        "\"mode\":\"dry-run\"", "\"readOnly\":true", "\"executable\":true", "\"status\":\"ready\"",
        "\"distro\":\"wwm-lab\"", "\"recordedBy\":\"host-journal\"", "\"recordedBy\":\"durable-core\"",
        "/etc/wsl.conf", "systemd=true", "\"id\":\"wsl-resources\"", "\"id\":\"distro-backup\"",
        "\"stdin\":true", "\"replanAfter\":true",
    ] {
        assert!(json.contains(needle), "missing {needle}\n{json}");
    }
    assert_eq!(p.plan_id(), prepared(&devtop(), &facts(), "wwm-lab").plan_id());
    assert_ne!(p.plan_id(), prepared(&devtop(), &facts(), "wwm-lab2").plan_id());
    let blocked = prepared(&devtop(), &facts(), "Ubuntu-26.04").to_json();
    assert!(blocked.contains("\"status\":\"blocked\"") && blocked.contains("\"steps\":[]"));
}

/// The plan identifier covers everything shown except itself, so consent depends on all of it.
#[test]
fn plan_id_covers_everything_shown_except_itself() {
    let base = prepared(&devtop(), &facts(), "wwm-lab");
    let json = base.to_json();
    assert!(json.contains(&format!("\"planId\":\"{}\"", base.plan_id())));
    // A different profile changes the later components, so the consented id changes too.
    let cli = prepare(&Catalog::builtin(), "cli", &devtop(), &facts(), "wwm-lab").unwrap();
    assert_ne!(base.plan_id(), cli.plan_id());
    // A blocked plan shows problems instead of steps and consents to something else.
    let blocked = prepared(&devtop(), &facts(), "Ubuntu-26.04");
    assert_ne!(base.plan_id(), blocked.plan_id());
    assert_eq!(blocked.replan, false, "a plan without steps does not replan");
}

/// Checks are evaluated by the executor from machine data; the shown text is derived from it.
#[test]
fn checks_are_machine_readable_and_their_text_is_derived() {
    let out = |code, text: &str| CommandOutput {
        exit_code: Some(code),
        stdout: text.as_bytes().to_vec(),
        stderr: Vec::new(),
        timed_out: false,
        truncated: false,
    };
    assert!(Expect::UidNonZero.holds(&out(0, "1000\n")));
    assert!(!Expect::UidNonZero.holds(&out(0, "0\n")));
    assert!(!Expect::UidNonZero.holds(&out(1, "1000\n")));
    assert!(Expect::Release.holds(&out(0, "NAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\n")));
    assert!(!Expect::Release.holds(&out(0, "VERSION_ID=\"24.04\"\n")));
    assert!(Expect::WslVersion.holds(&out(0, "WSL version: 3.0.5.0\n")));
    assert!(!Expect::WslVersion.holds(&out(0, "")));
    assert!(Expect::SystemdEnabled.holds(&out(0, "[boot]\nsystemd=true\n")));
    assert!(!Expect::SystemdEnabled.holds(&out(0, "[boot]\nsystemd=false\n")));
    assert!(Expect::Exactly("systemd".into()).holds(&out(0, "systemd\n")));
    assert!(!Expect::Exactly("systemd".into()).holds(&out(0, "init\n")));
    let listed = Expect::Listed { distro: "wwm-lab".into(), default: Some("Ubuntu-26.04".into()) };
    let list = "  NAME             STATE           VERSION\n* Ubuntu-26.04    Running         2\n  wwm-lab          Running         2\n";
    assert!(listed.holds(&out(0, list)));
    let no_default = Expect::Listed { distro: "wwm-lab".into(), default: Some("Other".into()) };
    assert!(!no_default.holds(&out(0, list)), "the default distro must still be the recorded one");
    assert_eq!(Expect::UidNonZero.text(), "a number other than 0 (not root)");
    assert_eq!(Expect::Release.text(), "VERSION_ID=\"26.04\"");
    assert_eq!(Expect::SystemdEnabled.text(), "[boot] with systemd=true");
    assert_eq!(Expect::Exactly("systemd".into()).text(), "systemd");
    assert_eq!(listed.text(), "wwm-lab exists with version 2, and the default distro is still Ubuntu-26.04");
    assert_eq!(
        Expect::Listed { distro: "wwm-lab".into(), default: None }.text(),
        "wwm-lab exists with version 2"
    );
    // The journal round trip keeps the same expectation.
    for expect in [
        Expect::WslVersion,
        Expect::UidNonZero,
        Expect::Release,
        Expect::SystemdEnabled,
        Expect::Exactly("systemd".into()),
        listed.clone(),
        Expect::Listed { distro: "wwm-lab".into(), default: None },
    ] {
        let arg = expect.arg();
        assert_eq!(Expect::parse(expect.kind(), arg.as_deref()), Some(expect));
    }
}

struct Fake {
    help: Result<CommandOutput, String>,
    online: Result<CommandOutput, String>,
    commands: RefCell<Vec<String>>,
}

impl SystemProbe for Fake {
    fn os(&self) -> String { "linux".into() }
    fn env_var(&self, _: &str) -> Option<String> { None }
    fn file_exists(&self, _: &str) -> Result<bool, String> { Ok(true) }
    fn read_text_bounded(&self, _: &str, _: usize) -> Result<String, String> { Err("unexpected read".into()) }
    fn run_bounded(&self, program: &str, args: &[&str], _: Duration, _: usize) -> Result<CommandOutput, String> {
        self.commands.borrow_mut().push(format!("{program} {}", args.join(" ")));
        if args == ["--help"] { self.help.clone() } else { self.online.clone() }
    }
}

fn output(text: &str, exit_code: i32) -> Result<CommandOutput, String> {
    let stdout = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Ok(CommandOutput { exit_code: Some(exit_code), stdout, stderr: Vec::new(), timed_out: false, truncated: false })
}

fn probe(help: Result<CommandOutput, String>, online: Result<CommandOutput, String>) -> (HostFacts, Vec<String>) {
    let fake = Fake { help, online, commands: RefCell::default() };
    let facts = probe_host(&fake);
    (facts, fake.commands.into_inner())
}

#[test]
fn host_probes_are_read_only_and_accept_the_help_exit_code() {
    let (found, commands) = probe(output(HELP, 255), output(ONLINE, 0));
    assert_eq!(found, facts());
    assert_eq!(commands, [format!("{WSL_EXE} --help"), format!("{WSL_EXE} --list --online")]);
}

#[test]
fn host_probes_do_not_guess() {
    // `--name` also belongs to `--mount`, and the release must be a whole name.
    let mount = "--install [Distro]\n --no-launch\n --version <Version>\n--manage <Distro>\n--mount <Disk>\n --name <Name>\n";
    let (found, _) = probe(output(mount, 0), output("NAME  FRIENDLY\nUbuntu-26.04-beta  Beta\n", 0));
    assert_eq!(found.named_install, Probe::Present(false));
    assert_eq!(found.release_offered, Probe::Present(false));
    for bad in [output("", 1), output("no install section", 0), Err("spawn".into())] {
        assert!(matches!(probe(bad.clone(), output(ONLINE, 0)).0.named_install, Probe::Unknown(_)));
        let online = if matches!(&bad, Ok(o) if o.exit_code == Some(0)) { output("", 0) } else { bad };
        assert!(matches!(probe(output(HELP, 0), online).0.release_offered, Probe::Unknown(_)));
    }
}

/// The planned file step goes through the real durable core, on a temporary root.
#[cfg(target_os = "linux")]
#[test]
fn the_planned_file_step_is_applied_and_undone_by_the_durable_core() {
    use win_wsl_manager_engine::apply::{Cancel, FileAction, RunState, Workspace};
    let base = std::env::temp_dir().join(format!("wwm-provision-{}", std::process::id()));
    let root = base.join("root");
    std::fs::create_dir_all(root.join("etc")).unwrap();
    let conf = root.join("etc/wsl.conf");
    let original = "[user]\ndefault=a\n";
    std::fs::write(&conf, original).unwrap();

    let WslConf::Change(step) = wsl_conf(Some(original)) else { panic!("a change is expected") };
    let steps = [step];
    let workspace = Workspace::open(&root, &base.join("state")).unwrap();
    let preview = workspace.preview(&steps).unwrap();
    assert_eq!(preview.steps[0].action, FileAction::UpdateBlock);
    let shown = prepared(&devtop(), &facts(), "wwm-lab");
    let shown = shown.steps.iter().find_map(|s| s.file.as_ref()).unwrap();
    assert_eq!(preview.steps[0].after, format!("{original}{}", shown.text).into_bytes());

    let consent = preview.authorize(&[]).unwrap();
    let done = workspace.apply(&steps, &consent, &Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!((done.state, done.written), (RunState::Done, 1));
    assert!(matches!(wsl_conf(Some(&std::fs::read_to_string(&conf).unwrap())), WslConf::Keep));
    let undone = workspace.rollback(&done.run.unwrap(), &mut |_| {}).unwrap();
    assert_eq!(undone.state, RunState::RolledBack);
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), original);
    std::fs::remove_dir_all(&base).unwrap();
}

fn registered(names: &[&str]) -> Probe<Vec<Registered>> {
    Probe::Present(
        names
            .iter()
            .enumerate()
            .map(|(i, name)| Registered {
                guid: format!("00000000-0000-0000-0000-{:012}", i + 1),
                name: (*name).into(),
            })
            .collect(),
    )
}

fn windows_inventory(list: Probe<Vec<WslDistro>>) -> Inventory {
    Inventory {
        platform: PlatformInfo { os: "windows".into(), in_wsl: Probe::Present(false) },
        windows_host: host("26100.1"),
        wsl: Probe::Present(WslInfo { version: Probe::Present("3.0.5.0".into()), distros: list }),
        running_distro: Probe::Absent,
        tools: Probe::Unknown("tools are inside each distro".into()),
    }
}

fn prepared_windows(inv: &Inventory, facts: &HostFacts, reg: &Probe<Vec<Registered>>, name: &str) -> Preparation {
    prepare_windows(&Catalog::builtin(), "wsl-base", inv, facts, reg, name).unwrap()
}

#[test]
fn windows_preview_plans_listed_wsl2_without_a_running_distro() {
    let inv = windows_inventory(Probe::Present(vec![distro("Ubuntu-24.04", true)]));
    let p = prepared_windows(&inv, &facts(), &registered(&["Ubuntu-24.04"]), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert!(p.warnings.is_empty() && p.replan);
    let ids: Vec<_> = p.steps.iter().map(|s| s.id).collect();
    assert_eq!(ids, ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"]);
    let default = Expect::Listed { distro: "wwm-lab".into(), default: Some("Ubuntu-24.04".into()) };
    assert_eq!(p.steps[1].verify[0].expect, default);
    // A listed WSL2 distro proves WSL2 even when the WSL version text is unreadable.
    let mut no_version = windows_inventory(Probe::Present(vec![distro("Ubuntu-24.04", false)]));
    if let Probe::Present(info) = &mut no_version.wsl { info.version = Probe::Unknown("version unreadable".into()); }
    let p = prepared_windows(&no_version, &facts(), &registered(&["Ubuntu-24.04"]), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert_eq!(p.steps[1].verify[0].expect, Expect::Listed { distro: "wwm-lab".into(), default: None });
}

#[test]
fn windows_preview_allows_a_reliably_empty_first_distro_with_an_unproven_warning() {
    let inv = windows_inventory(Probe::Present(Vec::new()));
    let p = prepared_windows(&inv, &facts(), &registered(&[]), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert_eq!(p.steps.len(), 5);
    assert_eq!(p.steps[1].verify[0].expect, Expect::Listed { distro: "wwm-lab".into(), default: None });
    assert_eq!(p.warnings.len(), 1);
    assert_eq!(p.warnings[0].code, "wsl2-unproven");
    assert!(p.warnings[0].detail.contains("version"), "{}", p.warnings[0].detail);
    let json = p.to_json();
    assert!(json.contains("\"warnings\":[{\"code\":\"wsl2-unproven\""), "{json}");
    assert!(json.contains(&format!("\"planId\":\"{}\"", p.plan_id())));
}

#[test]
fn windows_preview_never_confuses_unknown_or_failed_evidence_with_empty() {
    let cases = [
        (Probe::Unknown("list timed out".into()), Probe::Unknown("registry failed".into()), "registry-unreadable"),
        (Probe::Present(Vec::new()), Probe::Unknown("registry failed".into()), "registry-unreadable"),
        (Probe::Present(Vec::new()), Probe::Absent, "registry-unreadable"),
        (Probe::Unknown("list failed".into()), registered(&["Other"]), "distro-list-unknown"),
        (Probe::Present(Vec::new()), registered(&["Other"]), "distro-list-unknown"),
        (Probe::Present(vec![distro("Other", true)]), registered(&[]), "distro-list-unknown"),
        (Probe::Present(vec![distro("Other", true)]), registered(&["Different"]), "distro-list-unknown"),
    ];
    for (list, reg, code) in cases {
        let p = prepared_windows(&windows_inventory(list), &facts(), &reg, "wwm-lab");
        assert_eq!(codes(&p), [code]);
        assert!(p.steps.is_empty());
    }
}

#[test]
fn windows_preview_requires_a_listed_wsl2_distro_not_the_version_text_alone() {
    let listed = |name: &str, is_default: bool, version| WslDistro {
        name: name.into(), state: "Stopped".into(), is_default, version,
    };
    for version in [WslVersion::V1, WslVersion::Unknown(3)] {
        let inv = windows_inventory(Probe::Present(vec![listed("Existing", true, version)]));
        let p = prepared_windows(&inv, &facts(), &registered(&["Existing"]), "wwm-lab");
        assert_eq!(codes(&p), ["wsl2-unproven"]);
        assert!(p.steps.is_empty());
    }
    let inv = windows_inventory(Probe::Present(vec![
        listed("Old", false, WslVersion::V1),
        listed("Runner", true, WslVersion::V2),
    ]));
    let p = prepared_windows(&inv, &facts(), &registered(&["Old", "Runner"]), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert!(p.warnings.is_empty());
}

#[test]
fn windows_preview_preserves_collisions_defaults_and_unknown_blockers() {
    for name in ["wwm-lab", "WWM-LAB"] {
        let inv = windows_inventory(Probe::Present(vec![distro("Ubuntu-24.04", true), distro("wwm-lab", false)]));
        let p = prepared_windows(&inv, &facts(), &registered(&["Ubuntu-24.04", "wwm-lab"]), name);
        assert_eq!(codes(&p), ["distro-exists"]);
        assert!(p.steps.is_empty());
    }
    let base = windows_inventory(Probe::Present(vec![distro("Ubuntu-24.04", true)]));
    let reg = registered(&["Ubuntu-24.04"]);
    for (named_install, release_offered, code) in [
        (Probe::Present(false), Probe::Present(true), "wsl-too-old"),
        (Probe::Unknown("x".into()), Probe::Present(true), "wsl-options-unknown"),
        (Probe::Present(true), Probe::Present(false), "release-not-offered"),
        (Probe::Present(true), Probe::Unknown("offline".into()), "release-unknown"),
    ] {
        let p = prepared_windows(&base, &HostFacts { named_install, release_offered }, &reg, "wwm-lab");
        assert_eq!(codes(&p), [code]);
        assert!(p.steps.is_empty());
    }
    let mut unknown_wsl = base.clone();
    unknown_wsl.wsl = Probe::Unknown("timed out".into());
    assert_eq!(codes(&prepared_windows(&unknown_wsl, &facts(), &reg, "wwm-lab")), ["wsl-unknown"]);
}

#[test]
fn windows_preview_keeps_absent_wsl_as_a_platform_only_manual_replan() {
    let mut inv = windows_inventory(Probe::Absent);
    inv.wsl = Probe::Absent;
    let p = prepared_windows(&inv, &facts(), &registered(&[]), "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert_eq!(p.steps.len(), 1);
    assert_eq!(command(&p, "wsl2")[1..], ["--install", "--no-distribution"]);
    assert!(p.steps[0].needs_admin && p.steps[0].may_restart_windows && p.replan);
    assert!(p.warnings.is_empty());
    inv.windows_host = host("19040.1");
    assert_eq!(codes(&prepared_windows(&inv, &facts(), &registered(&[]), "wwm-lab")), ["windows-too-old"]);
    inv.windows_host = Probe::Unknown("no interop".into());
    assert_eq!(codes(&prepared_windows(&inv, &facts(), &registered(&[]), "wwm-lab")), ["windows-unknown"]);
}

#[test]
fn windows_preview_is_only_for_native_windows_and_leaves_existing_plans_unchanged() {
    let error = prepare_windows(
        &Catalog::builtin(), "wsl-base", &devtop(), &facts(), &registered(&["Ubuntu-26.04"]), "wwm-lab",
    )
    .unwrap_err();
    assert_eq!(error.code, "not-native-windows");
    let mut with_running = windows_inventory(Probe::Present(vec![distro("Ubuntu-24.04", true)]));
    with_running.running_distro = Probe::Present(RunningDistro {
        name: "Ubuntu-24.04".into(), wsl_version: Probe::Present(WslVersion::V2),
    });
    let error = prepare_windows(
        &Catalog::builtin(), "wsl-base", &with_running, &facts(), &registered(&["Ubuntu-24.04"]), "wwm-lab",
    )
    .unwrap_err();
    assert_eq!(error.code, "not-native-windows");
    // Existing Linux plans keep their exact JSON shape (no warnings field).
    assert!(!prepared(&devtop(), &facts(), "wwm-lab").to_json().contains("\"warnings\""));
    let reg = registered(&[]);
    let inv = windows_inventory(Probe::Present(Vec::new()));
    assert_eq!(prepare_windows(&Catalog::builtin(), "wsl-base", &inv, &facts(), &reg, "a b").unwrap_err().code, "invalid-distro-name");
    assert_eq!(prepare_windows(&Catalog::builtin(), "nope", &inv, &facts(), &reg, "wwm-lab").unwrap_err().code, "unknown-profile");
}

#[test]
fn windows_preview_rejects_duplicate_or_ambiguous_registration_evidence() {
    let listed = |name: &str, is_default: bool| WslDistro {
        name: name.into(), state: "Stopped".into(), is_default, version: WslVersion::V2,
    };
    let dup_list = windows_inventory(Probe::Present(vec![listed("A", false), listed("A", false)]));
    let p = prepared_windows(&dup_list, &facts(), &registered(&["A", "B"]), "wwm-lab");
    assert_eq!(codes(&p), ["distro-list-unknown"]);
    assert!(p.steps.is_empty());

    let case_dup_list = windows_inventory(Probe::Present(vec![listed("A", false), listed("a", false)]));
    let p = prepared_windows(&case_dup_list, &facts(), &registered(&["A", "B"]), "wwm-lab");
    assert_eq!(codes(&p), ["distro-list-unknown"]);
    assert!(p.steps.is_empty());

    let dup_guid = Probe::Present(vec![
        Registered { guid: "00000000-0000-0000-0000-00000000000a".into(), name: "A".into() },
        Registered { guid: "{00000000-0000-0000-0000-00000000000A}".into(), name: "B".into() },
    ]);
    let inv = windows_inventory(Probe::Present(vec![listed("A", false), listed("B", false)]));
    let p = prepared_windows(&inv, &facts(), &dup_guid, "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());

    let dup_reg_names = Probe::Present(vec![
        Registered { guid: "00000000-0000-0000-0000-000000000001".into(), name: "A".into() },
        Registered { guid: "00000000-0000-0000-0000-000000000002".into(), name: "a".into() },
    ]);
    let p = prepared_windows(&inv, &facts(), &dup_reg_names, "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());

    let two_defaults = windows_inventory(Probe::Present(vec![listed("A", true), listed("B", true)]));
    let p = prepared_windows(&two_defaults, &facts(), &registered(&["A", "B"]), "wwm-lab");
    assert_eq!(codes(&p), ["distro-list-unknown"]);
    assert!(p.steps.is_empty());

    let mismatched_default = windows_inventory(Probe::Present(vec![listed("A", true), listed("B", false)]));
    let p = prepared_windows(&mismatched_default, &facts(), &registered(&["C", "B"]), "wwm-lab");
    assert_eq!(codes(&p), ["distro-list-unknown"]);
    assert!(p.steps.is_empty());
}

#[test]
fn windows_preview_fails_closed_on_unknown_list_and_absent_wsl_contradictions() {
    for list in [Probe::Unknown("list failed".into()), Probe::Absent] {
        let p = prepared_windows(&windows_inventory(list), &facts(), &registered(&[]), "wwm-lab");
        assert_eq!(codes(&p), ["distro-list-unknown"]);
        assert!(p.steps.is_empty());
    }
    let mut absent = windows_inventory(Probe::Absent);
    absent.wsl = Probe::Absent;
    let p = prepared_windows(&absent, &facts(), &registered(&["Existing"]), "wwm-lab");
    assert_eq!(codes(&p), ["wsl-unknown"]);
    assert!(p.steps.is_empty());
    let p = prepared_windows(&absent, &facts(), &Probe::Unknown("registry failed".into()), "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());
    let p = prepared_windows(&absent, &facts(), &Probe::Absent, "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());
}

#[test]
fn windows_preview_reports_registry_and_collision_blockers_alongside_wsl_unknown() {
    let mut base = windows_inventory(Probe::Present(Vec::new()));
    base.wsl = Probe::Unknown("timed out".into());
    let p = prepared_windows(&base, &facts(), &registered(&["wwm-lab"]), "wwm-lab");
    assert_eq!(codes(&p), ["wsl-unknown", "distro-exists"]);
    assert!(p.steps.is_empty());

    let p = prepared_windows(&base, &facts(), &Probe::Unknown("registry failed".into()), "wwm-lab");
    assert_eq!(codes(&p), ["wsl-unknown", "registry-unreadable"]);
    assert!(p.steps.is_empty());

    let dup_guid = Probe::Present(vec![
        Registered { guid: "00000000-0000-0000-0000-000000000001".into(), name: "A".into() },
        Registered { guid: "00000000-0000-0000-0000-000000000001".into(), name: "B".into() },
    ]);
    let p = prepared_windows(&base, &facts(), &dup_guid, "wwm-lab");
    assert_eq!(codes(&p), ["wsl-unknown", "registry-unreadable"]);
    assert!(p.steps.is_empty());

    let bad_facts = HostFacts { named_install: Probe::Present(false), release_offered: Probe::Present(true) };
    let p = prepared_windows(&base, &bad_facts, &registered(&["Other"]), "wwm-lab");
    assert_eq!(codes(&p), ["wsl-unknown", "wsl-too-old"]);
    assert!(p.steps.is_empty());
}

#[test]
fn windows_preview_groups_non_ascii_case_variants_but_fails_closed() {
    let listed = |name: &str, is_default: bool| WslDistro {
        name: name.into(), state: "Stopped".into(), is_default, version: WslVersion::V2,
    };
    let guide = |guid: &str, name: &str| Registered { guid: guid.into(), name: name.into() };

    let inv = windows_inventory(Probe::Present(vec![listed("Ä", false), listed("ä", false)]));
    let reg = Probe::Present(vec![
        guide("00000000-0000-0000-0000-000000000001", "Ä"),
        guide("00000000-0000-0000-0000-000000000002", "ä"),
    ]);
    let p = prepared_windows(&inv, &facts(), &reg, "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());

    let inv = windows_inventory(Probe::Present(vec![listed("SS", false), listed("ß", false)]));
    let reg = Probe::Present(vec![
        guide("00000000-0000-0000-0000-000000000001", "SS"),
        guide("00000000-0000-0000-0000-000000000002", "ß"),
    ]);
    let p = prepared_windows(&inv, &facts(), &reg, "wwm-lab");
    assert_eq!(codes(&p), ["registry-unreadable"]);
    assert!(p.steps.is_empty());

    let inv = windows_inventory(Probe::Present(vec![listed("Ä", true)]));
    let reg = Probe::Present(vec![guide("00000000-0000-0000-0000-000000000001", "ä")]);
    let p = prepared_windows(&inv, &facts(), &reg, "wwm-lab");
    assert_eq!(codes(&p), ["distro-list-unknown"]);
    assert!(p.steps.is_empty());

    let inv = windows_inventory(Probe::Present(vec![listed("Ä", true)]));
    let reg = Probe::Present(vec![guide("00000000-0000-0000-0000-000000000001", "Ä")]);
    let p = prepared_windows(&inv, &facts(), &reg, "wwm-lab");
    assert_eq!(codes(&p), Vec::<&str>::new());
    assert_eq!(p.steps[1].verify[0].expect, Expect::Listed { distro: "wwm-lab".into(), default: Some("Ä".into()) });

    let inv = windows_inventory(Probe::Present(vec![listed("K", false)]));
    let reg = Probe::Present(vec![guide("00000000-0000-0000-0000-000000000001", "K")]);
    let p = prepared_windows(&inv, &facts(), &reg, "k");
    assert_eq!(codes(&p), ["distro-exists"]);
    assert!(p.steps.is_empty());
}

// ---------------------------------------------------------------- P1-P2 platform verdict

fn platform_output(
    install_status: &str,
    hns: &str,
    vmcompute: &str,
    vfpext: &str,
    build: &str,
    hypervisor: &str,
    feature: &str,
) -> String {
    format!(
        "install_status={install_status}\nservice_hns={hns}\nservice_vmcompute={vmcompute}\nservice_vfpext={vfpext}\nbuild={build}\nhypervisor={hypervisor}\nfeature={feature}\n"
    )
}

#[test]
fn platform_verdict_parser_covers_every_branch() {
    assert_eq!(
        parse_platform_verdict("install_status=present\n"),
        PlatformVerdict::RestartRequired
    );
    let verdict = |hns, vmcompute, vfpext, build, hypervisor, feature| {
        parse_platform_verdict(&platform_output(
            "absent", hns, vmcompute, vfpext, build, hypervisor, feature,
        ))
    };
    // Ready, including a stopped service (its service key still exists) and no vfpext before 22621.
    assert_eq!(verdict("present", "present", "present", "26100", "True", "1"), PlatformVerdict::Ready);
    assert_eq!(verdict("present", "present", "absent", "22620", "True", "1"), PlatformVerdict::Ready);
    // vfpext is required from build 22621.
    assert_eq!(verdict("present", "present", "absent", "22621", "True", "1"), PlatformVerdict::NotEnabled);
    assert_eq!(verdict("present", "present", "absent", "26100", "True", "1"), PlatformVerdict::NotEnabled);
    // Hypervisor matrix: false with services and feature fine is virtualization-off; errors/missing unknown.
    assert_eq!(verdict("present", "present", "present", "26100", "False", "1"), PlatformVerdict::VirtualizationOff);
    assert_eq!(verdict("present", "present", "present", "26100", "true", "1"), PlatformVerdict::Ready);
    assert_eq!(verdict("present", "present", "present", "26100", "false", "1"), PlatformVerdict::VirtualizationOff);
    for bad in ["error", "not-queried", "", "maybe"] {
        assert!(
            matches!(verdict("present", "present", "present", "26100", bad, "1"), PlatformVerdict::Unknown(_)),
            "hypervisor={bad}"
        );
    }
    let missing = platform_output("absent", "present", "present", "present", "26100", "True", "1")
        .replace("hypervisor=True\n", "");
    assert!(matches!(parse_platform_verdict(&missing), PlatformVerdict::Unknown(_)));
    // A proven absent service or known disabled/absent/unknown feature is not-enabled.
    for (hns, vmcompute, feature) in [
        ("absent", "present", "1"),
        ("present", "absent", "1"),
        ("present", "present", "2"),
        ("present", "present", "3"),
        ("present", "present", "4"),
        ("present", "present", "unknown"),
        ("present", "present", "absent"),
        ("present", "present", "0x800f0831"),
    ] {
        assert_eq!(
            verdict(hns, vmcompute, "present", "26100", "True", feature),
            PlatformVerdict::NotEnabled,
            "{hns}/{vmcompute}/{feature}"
        );
    }
    // Q1: feature=not-queried is only accepted as not-enabled when a required service is absent.
    assert_eq!(verdict("absent", "present", "present", "26100", "not-queried", "not-queried"), PlatformVerdict::NotEnabled);
    assert_eq!(verdict("present", "absent", "present", "26100", "not-queried", "not-queried"), PlatformVerdict::NotEnabled);
    assert_eq!(verdict("present", "present", "absent", "26100", "not-queried", "not-queried"), PlatformVerdict::NotEnabled);
    assert!(matches!(
        verdict("present", "present", "present", "26100", "True", "not-queried"),
        PlatformVerdict::Unknown(_)
    ));
    // The same line when all services are present is unknown, including below 22621 where vfpext is not required.
    for (vfpext, build) in [("present", "26100"), ("absent", "19045")] {
        let got = verdict("present", "present", vfpext, build, "True", "not-queried");
        assert!(matches!(got, PlatformVerdict::Unknown(_)), "{got:?}");
    }
    // feature=error is unknown.
    assert!(matches!(verdict("present", "present", "present", "26100", "True", "error"), PlatformVerdict::Unknown(_)));
    // Any malformed, incomplete, duplicated or unknown line is unknown, never ready.
    let good = platform_output("absent", "present", "present", "present", "26100", "True", "1");
    for bad in [
        String::new(),
        "garbage\n".to_string(),
        good.lines().take(5).collect::<Vec<_>>().join("\n") + "\n",
        good.replace("build=26100", "build=abc"),
        good.replace("build=26100", "build=26100\nbuild=26100"),
        good.replace("feature=1", "feature=9"),
        good.replace("service_hns=present", "service_hns=maybe"),
        good.replace("install_status=absent", "install_status=weird"),
        format!("{good}bogus=1\n"),
        "install_status=present\ngarbage\n".to_string(),
    ] {
        assert!(
            matches!(parse_platform_verdict(&bad), PlatformVerdict::Unknown(_)),
            "should be unknown: {bad:?}"
        );
    }
    assert!(matches!(
        parse_platform_verdict(&good.replacen("build=26100\n", "", 1)),
        PlatformVerdict::Unknown(_)
    ));
}

fn windows_prepared_with(
    inventory: &Inventory,
    reg: &Probe<Vec<Registered>>,
    platform: &PlatformVerdict,
    name: &str,
) -> Preparation {
    prepare_windows_with_platform(
        &Catalog::builtin(),
        "wsl-base",
        inventory,
        &facts(),
        reg,
        platform,
        name,
    )
    .unwrap()
}

#[test]
fn windows_preview_uses_each_platform_verdict() {
    let empty = windows_inventory(Probe::Present(Vec::new()));
    let reg = registered(&[]);
    let ready = windows_prepared_with(&empty, &reg, &PlatformVerdict::Ready, "wwm-lab");
    assert_eq!(codes(&ready), Vec::<&str>::new());
    assert!(ready.warnings.is_empty(), "ready has no wsl2-unproven warning: {:?}", ready.warnings);
    assert_eq!(ready.steps.len(), 5);

    // Ready also removes the old listed-WSL2 proxy blocker.
    let listed_v1 = windows_inventory(Probe::Present(vec![WslDistro {
        name: "Old".into(),
        state: "Stopped".into(),
        is_default: true,
        version: WslVersion::V1,
    }]));
    let ready_v1 = windows_prepared_with(
        &listed_v1,
        &registered(&["Old"]),
        &PlatformVerdict::Ready,
        "wwm-lab",
    );
    assert_eq!(codes(&ready_v1), Vec::<&str>::new(), "{:?}", ready_v1.problems);
    assert!(ready_v1.warnings.is_empty(), "{:?}", ready_v1.warnings);

    let unknown = windows_prepared_with(
        &empty,
        &reg,
        &PlatformVerdict::Unknown("timed out".into()),
        "wwm-lab",
    );
    assert_eq!(codes(&unknown), Vec::<&str>::new());
    assert_eq!(unknown.warnings.iter().map(|p| p.code).collect::<Vec<_>>(), ["wsl2-unproven"]);
    assert_eq!(unknown.steps.len(), 5);

    let not_enabled = windows_prepared_with(
        &empty,
        &reg,
        &PlatformVerdict::NotEnabled,
        "wwm-lab",
    );
    assert_eq!(codes(&not_enabled), Vec::<&str>::new(), "{:?}", not_enabled.problems);
    assert!(not_enabled.warnings.is_empty());
    assert_eq!(not_enabled.steps.len(), 1);
    assert_eq!(not_enabled.steps[0].id, "wsl2");
    assert_eq!(not_enabled.steps[0].command[1..], ["--install", "--no-distribution"]);
    assert!(not_enabled.steps[0].needs_admin && not_enabled.steps[0].may_restart_windows);
    assert!(not_enabled.replan);

    let restart = windows_prepared_with(
        &empty,
        &reg,
        &PlatformVerdict::RestartRequired,
        "wwm-lab",
    );
    assert_eq!(codes(&restart), ["pending-restart"]);
    assert!(restart.steps.is_empty());

    let virtual_off = windows_prepared_with(
        &empty,
        &reg,
        &PlatformVerdict::VirtualizationOff,
        "wwm-lab",
    );
    assert_eq!(codes(&virtual_off), ["virtualization-off"]);
    assert!(virtual_off.steps.is_empty());
}
