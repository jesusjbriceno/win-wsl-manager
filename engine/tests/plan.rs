use win_wsl_manager_engine::plan::*;
use win_wsl_manager_engine::*;

fn inventory_with(tools: Vec<ToolStatus>) -> Inventory {
    Inventory {
        platform: PlatformInfo {
            os: "linux".to_string(),
            in_wsl: Probe::Present(true),
        },
        windows_host: Probe::Unknown("not used".to_string()),
        wsl: Probe::Present(WslInfo {
            version: Probe::Present("2.4.13.0".to_string()),
            distros: Probe::Present(Vec::new()),
        }),
        running_distro: Probe::Present(RunningDistro {
            name: "Ubuntu-24.04".to_string(),
            wsl_version: Probe::Present(WslVersion::V2),
        }),
        tools: Probe::Present(tools),
    }
}

fn status(id: &str, status: Probe<ToolInfo>) -> ToolStatus {
    ToolStatus {
        id: id.to_string(),
        status,
    }
}

fn builtin_inventory(overrides: Vec<ToolStatus>) -> Inventory {
    let mut tools: Vec<ToolStatus> = [
        "bash", "git", "curl", "wget", "jq", "ripgrep", "fd", "fzf", "zoxide", "eza",
        "starship", "lazygit", "delta", "fastfetch", "node", "npm", "python3", "pip3", "go",
        "dotnet", "neovim",
    ]
    .iter()
    .map(|id| status(id, Probe::Absent))
    .collect();
    for item in overrides {
        if let Some(existing) = tools.iter_mut().find(|tool| tool.id == item.id) {
            *existing = item;
        } else {
            tools.push(item);
        }
    }
    inventory_with(tools)
}

fn custom_catalog(roots: &[&str], components: Vec<ComponentDef>) -> Catalog {
    let mut catalog = Catalog::default();
    for component in components {
        catalog.components.insert(component.id.clone(), component);
    }
    catalog
        .profiles
        .insert("test".to_string(), ProfileDef::new(&[], roots));
    catalog
}

fn step<'a>(plan: &'a Plan, id: &str) -> &'a PlanStep {
    plan.components
        .iter()
        .find(|component| component.id == id)
        .unwrap_or_else(|| panic!("missing component {id}"))
}

#[test]
fn builtin_profiles_resolve_deterministically_with_dedup_and_order() {
    let catalog = Catalog::builtin();
    catalog.validate().expect("builtin catalog must be valid");

    let wsl_base = catalog.resolve_order("wsl-base").unwrap();
    assert_eq!(wsl_base, vec!["wsl2", "bash", "git", "curl", "wget"]);

    let cli = catalog.resolve_order("cli").unwrap();
    assert_eq!(cli, catalog.resolve_order("cli").unwrap());
    assert!(cli.contains(&"git".to_string()));
    assert!(cli.contains(&"lazygit".to_string()));
    assert!(cli.iter().filter(|id| *id == "git").count() == 1);
    let pos = |id: &str| cli.iter().position(|item| item == id).unwrap();
    assert!(pos("git") < pos("lazygit"));
    assert!(pos("git") < pos("delta"));

    let devtop = catalog.resolve_order("devtop").unwrap();
    assert_eq!(devtop, catalog.resolve_order("devtop").unwrap());
    for id in &cli {
        assert_eq!(
            devtop.iter().filter(|item| *item == id).count(),
            1,
            "cli component {id} must appear exactly once in devtop"
        );
    }
    let pos = |id: &str| devtop.iter().position(|item| item == id).unwrap();
    assert!(pos("node") < pos("npm"));
    assert!(pos("python3") < pos("pip3"));
    assert!(devtop.contains(&"ghostty".to_string()));
    assert!(devtop.contains(&"nvim-portable".to_string()));
}

#[test]
fn rejects_cycles_and_missing_dependencies_before_using_inventory() {
    let cyclic = custom_catalog(
        &["a"],
        vec![
            ComponentDef::tool("a", &["b"]),
            ComponentDef::tool("b", &["a"]),
        ],
    );
    assert_eq!(
        cyclic.resolve_order("test").unwrap_err().code,
        "cycle".to_string()
    );
    assert_eq!(cyclic.validate().unwrap_err().code, "cycle".to_string());

    let missing = custom_catalog(&["a"], vec![ComponentDef::tool("a", &["ghost"])]);
    assert_eq!(
        missing.resolve_order("test").unwrap_err().code,
        "missing-dependency".to_string()
    );

    let self_cycle = custom_catalog(&["loop"], vec![ComponentDef::tool("loop", &["loop"])]);
    assert_eq!(
        self_cycle.resolve_order("test").unwrap_err().code,
        "cycle".to_string()
    );
}

#[test]
fn rejects_unrecognized_and_hostile_profile_inputs() {
    let catalog = Catalog::builtin();
    for hostile in ["../etc/passwd", "cli;rm -rf /", "CLI", "cli\n", "a/b", "a\\b", ""] {
        let error = catalog.resolve_order(hostile).unwrap_err();
        assert_eq!(error.code, "invalid-id", "input: {hostile:?}");
    }
    let unknown = catalog.resolve_order("does-not-exist").unwrap_err();
    assert_eq!(unknown.code, "unknown-profile");
    assert!(!unknown.message.contains("does-not-exist") || unknown.code == "unknown-profile");
}

#[test]
fn distinguishes_present_absent_unknown_and_unresolved_recipe() {
    let catalog = Catalog::builtin();
    let inv = builtin_inventory(vec![
        status(
            "git",
            Probe::Present(ToolInfo {
                version: Some("2.53.0".to_string()),
                source: "dpkg:git".to_string(),
            }),
        ),
        status(
            "wget",
            Probe::Present(ToolInfo {
                version: None,
                source: "binary:/usr/bin/wget".to_string(),
            }),
        ),
        status("jq", Probe::Unknown("package metadata unavailable".to_string())),
        status("curl", Probe::Absent),
    ]);

    let plan = catalog.plan("cli", &inv).unwrap();
    assert_eq!(plan.profile, "cli");
    assert_eq!(plan.status, PlanStatus::Pending);
    assert!(!plan.ready());

    let git = step(&plan, "git");
    assert_eq!(git.presence, PresenceState::Present);
    assert_eq!(git.status, StepStatus::PresentCompatible);
    assert_eq!(git.action, Action::None);
    assert!(git.ready);
    assert_eq!(git.version.as_deref(), Some("2.53.0"));

    let wget = step(&plan, "wget");
    assert_eq!(wget.presence, PresenceState::Present);
    assert_eq!(wget.status, StepStatus::PresentCompatible);

    let jq = step(&plan, "jq");
    assert_eq!(jq.presence, PresenceState::Unknown);
    assert_eq!(jq.status, StepStatus::Pending);
    assert!(!jq.ready);
    assert!(jq.reasons.iter().any(|reason| reason.contains("unknown")));

    let curl = step(&plan, "curl");
    assert_eq!(curl.presence, PresenceState::Absent);
    assert_eq!(curl.status, StepStatus::Pending);
    assert!(!curl.ready);
    assert_eq!(curl.action, Action::ResolvePreflight);
    assert!(curl.reasons.iter().any(|reason| reason.contains("unresolved pin")));

    let lazygit = step(&plan, "lazygit");
    assert_eq!(lazygit.presence, PresenceState::Absent);
    assert_eq!(lazygit.status, StepStatus::Pending);
    assert!(lazygit.blocked_by.is_empty());
}

#[test]
fn blocked_descendants_follow_unready_dependencies() {
    let catalog = custom_catalog(
        &["npm"],
        vec![
            ComponentDef::tool("node", &[]),
            ComponentDef::tool("npm", &["node"]).with_pin("10.0.0").with_acceptance("WEB-01"),
        ],
    );
    let inv = inventory_with(vec![
        status("node", Probe::Unknown("metadata failed".to_string())),
        status("npm", Probe::Absent),
    ]);
    let plan = catalog.plan("test", &inv).unwrap();
    let node = step(&plan, "node");
    assert_eq!(node.status, StepStatus::Pending);
    let npm = step(&plan, "npm");
    assert_eq!(npm.presence, PresenceState::Absent);
    assert_eq!(npm.status, StepStatus::Blocked);
    assert_eq!(npm.action, Action::Blocked);
    assert_eq!(npm.blocked_by, vec!["node".to_string()]);
    assert!(!npm.ready);
    assert_eq!(plan.status, PlanStatus::Blocked);
}

#[test]
fn version_constraints_are_enforced_and_missing_versions_stay_pending() {
    let catalog = custom_catalog(
        &["node"],
        vec![ComponentDef::tool("node", &[]).with_min_version(">= 20.0.0")],
    );
    let cases = [
        ("20.11.1", StepStatus::PresentCompatible),
        ("1:20.11.1-1ubuntu1", StepStatus::PresentCompatible),
        ("18.19.0", StepStatus::Conflict),
    ];
    for (version, expected) in cases {
        let inv = inventory_with(vec![status(
            "node",
            Probe::Present(ToolInfo {
                version: Some(version.to_string()),
                source: "dpkg:nodejs".to_string(),
            }),
        )]);
        let plan = catalog.plan("test", &inv).unwrap();
        let node = step(&plan, "node");
        assert_eq!(node.status, expected, "version {version}");
        if expected == StepStatus::Conflict {
            assert!(node.reasons.iter().any(|reason| reason.contains("does not satisfy")));
        }
    }

    let no_version = inventory_with(vec![status(
        "node",
        Probe::Present(ToolInfo {
            version: None,
            source: "binary:/usr/bin/node".to_string(),
        }),
    )]);
    let plan = catalog.plan("test", &no_version).unwrap();
    let node = step(&plan, "node");
    assert_eq!(node.presence, PresenceState::Present);
    assert_eq!(node.status, StepStatus::Pending);
    assert!(!node.ready);
}

#[test]
fn debian_epoch_revision_prerelease_comparisons_and_fail_closed() {
    let cases = [
        (">= 20.0.0", "20.0.0~rc1", StepStatus::Conflict),
        (">= 20.0", "20.0~rc1", StepStatus::Conflict),
        (">= 20.0~rc2", "20.0~rc1", StepStatus::Conflict),
        (">= 20.0~rc1", "20.0~rc1", StepStatus::PresentCompatible),
        (">= 1:2.0.0", "1:2.0.0", StepStatus::PresentCompatible),
        (">= 1:2.0.0", "2.0.0", StepStatus::Conflict),
        (">= 1:2.0.0", "2:1.0.0", StepStatus::PresentCompatible),
        (">= 1:2.0", "1:3:0", StepStatus::PresentCompatible),
        (">= 2.0.0-2", "2.0.0-10", StepStatus::PresentCompatible),
        (">= 2.0.0-2", "2.0.0-1", StepStatus::Conflict),
        ("= 2.0.0-1", "2.0.0-1~bpo1", StepStatus::Conflict),
        (">= 2.0.0~rc1-9", "2.0.0~rc1-10", StepStatus::PresentCompatible),
    ];
    for (constraint, version, expected) in cases {
        let catalog = custom_catalog(
            &["node"],
            vec![ComponentDef::tool("node", &[]).with_min_version(constraint)],
        );
        let inv = inventory_with(vec![status(
            "node",
            Probe::Present(ToolInfo {
                version: Some(version.to_string()),
                source: "dpkg:node".to_string(),
            }),
        )]);
        let plan = catalog.plan("test", &inv).unwrap();
        let node = step(&plan, "node");
        assert_eq!(node.status, expected, "{version} vs {constraint}");
    }

    let catalog = custom_catalog(
        &["node"],
        vec![ComponentDef::tool("node", &[]).with_min_version(">= 20.0.0")],
    );
    let unsupported = inventory_with(vec![status(
        "node",
        Probe::Present(ToolInfo {
            version: Some("20.0 beta".to_string()),
            source: "dpkg:node".to_string(),
        }),
    )]);
    let plan = catalog.plan("test", &unsupported).unwrap();
    let node = step(&plan, "node");
    assert_eq!(node.status, StepStatus::Pending);
    assert!(!node.ready);
    assert!(node.reasons.iter().any(|reason| reason.contains("unsupported")));
    assert_eq!(plan.status, PlanStatus::Pending);

    let bad_constraint = custom_catalog(
        &["node"],
        vec![ComponentDef::tool("node", &[]).with_min_version(">= 20.0 beta")],
    );
    let error = bad_constraint.plan("test", &unsupported).unwrap_err();
    assert_eq!(error.code, "invalid-constraint");
}

#[test]
fn versions_without_a_leading_digit_never_satisfy_a_constraint() {
    for version in ["unknown", "v20.1.0", "1:unknown", "~20.0", ".20"] {
        for constraint in [">= 20.0", "= 20.0"] {
            let catalog = custom_catalog(
                &["node"],
                vec![ComponentDef::tool("node", &[]).with_min_version(constraint)],
            );
            let inv = inventory_with(vec![status(
                "node",
                Probe::Present(ToolInfo {
                    version: Some(version.to_string()),
                    source: "dpkg:node".to_string(),
                }),
            )]);
            let plan = catalog.plan("test", &inv).unwrap();
            let node = step(&plan, "node");
            assert_eq!(node.status, StepStatus::Pending, "{version} vs {constraint}");
            assert!(!node.ready);
            assert_eq!(plan.status, PlanStatus::Pending);
        }
    }

    for constraint in ["unknown", ">= unknown", "= v20", ">= 1:unknown"] {
        let catalog = custom_catalog(
            &["node"],
            vec![ComponentDef::tool("node", &[]).with_min_version(constraint)],
        );
        let error = catalog.plan("test", &inventory_with(vec![])).unwrap_err();
        assert_eq!(error.code, "invalid-constraint", "{constraint}");
    }
}

#[test]
fn resolved_pins_and_acceptance_plan_in_dependency_order() {
    let catalog = custom_catalog(
        &["npm"],
        vec![
            ComponentDef::tool("node", &[]).with_pin("20.11.1").with_acceptance("WEB-01"),
            ComponentDef::tool("npm", &["node"])
                .with_pin("10.9.0")
                .with_acceptance("WEB-01"),
        ],
    );
    let inv = inventory_with(vec![
        status("node", Probe::Absent),
        status("npm", Probe::Absent),
    ]);
    let plan = catalog.plan("test", &inv).unwrap();
    assert_eq!(plan.status, PlanStatus::Ready);
    assert!(plan.ready());
    let ids: Vec<&str> = plan.components.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["node", "npm"]);
    for component in &plan.components {
        assert_eq!(component.status, StepStatus::Planned);
        assert_eq!(component.action, Action::Install);
        assert!(component.ready);
    }
    let json = plan.to_json();
    assert!(json.contains("\"schemaVersion\":1"));
    assert!(json.contains("\"mode\":\"dry-run\""));
    assert!(json.contains("\"readOnly\":true"));
    assert!(json.contains("\"ready\":true"));
    assert!(!json.contains("command"));
    assert_eq!(json, catalog.plan("test", &inv).unwrap().to_json());
}

#[test]
fn unsupported_modules_are_reported_and_block_descendants() {
    let catalog = custom_catalog(
        &["child"],
        vec![
            ComponentDef::unsupported("base", "no verified recipe in this slice", &[]),
            ComponentDef::tool("child", &["base"])
                .with_pin("1.0.0")
                .with_acceptance("MGR-02"),
        ],
    );
    let inv = inventory_with(vec![status("child", Probe::Absent)]);
    let plan = catalog.plan("test", &inv).unwrap();
    let base = step(&plan, "base");
    assert_eq!(base.status, StepStatus::Unsupported);
    assert_eq!(base.presence, PresenceState::NotProbed);
    assert_eq!(base.action, Action::Unsupported);
    assert!(!base.ready);
    let child = step(&plan, "child");
    assert_eq!(child.status, StepStatus::Blocked);
    assert_eq!(child.blocked_by, vec!["base".to_string()]);

    let devtop_catalog = Catalog::builtin();
    let devtop_inventory = builtin_inventory(vec![
        status(
            "node",
            Probe::Present(ToolInfo {
                version: Some("20.11.1".to_string()),
                source: "dpkg:nodejs".to_string(),
            }),
        ),
        status(
            "python3",
            Probe::Present(ToolInfo {
                version: Some("3.12.3".to_string()),
                source: "dpkg:python3".to_string(),
            }),
        ),
        status(
            "git",
            Probe::Present(ToolInfo {
                version: Some("2.53.0".to_string()),
                source: "dpkg:git".to_string(),
            }),
        ),
    ]);
    let devtop = devtop_catalog.plan("devtop", &devtop_inventory).unwrap();
    assert_eq!(step(&devtop, "ghostty").status, StepStatus::Unsupported);
    assert_eq!(step(&devtop, "nvim-portable").status, StepStatus::Unsupported);
    assert_eq!(step(&devtop, "npm").status, StepStatus::Pending);
    assert_eq!(devtop.status, PlanStatus::Pending);
    assert!(!devtop.ready());
}

#[test]
fn wsl_version_differential_blocks_wsl1_and_pends_unknown() {
    let catalog = Catalog::builtin();
    let mut inv = builtin_inventory(vec![status(
        "bash",
        Probe::Present(ToolInfo {
            version: Some("5.2".to_string()),
            source: "dpkg:bash".to_string(),
        }),
    )]);
    inv.running_distro = Probe::Present(RunningDistro {
        name: "Debian".to_string(),
        wsl_version: Probe::Present(WslVersion::V1),
    });
    let plan = catalog.plan("wsl-base", &inv).unwrap();
    let wsl2 = step(&plan, "wsl2");
    assert_eq!(wsl2.presence, PresenceState::Present);
    assert_eq!(wsl2.status, StepStatus::Conflict);
    assert_eq!(wsl2.action, Action::ManualReview);
    assert!(wsl2.reasons.iter().any(|reason| reason.contains("WSL2")));

    inv.running_distro = Probe::Present(RunningDistro {
        name: "Ubuntu".to_string(),
        wsl_version: Probe::Unknown("list unavailable".to_string()),
    });
    let plan = catalog.plan("wsl-base", &inv).unwrap();
    let wsl2 = step(&plan, "wsl2");
    assert_eq!(wsl2.presence, PresenceState::Unknown);
    assert_eq!(wsl2.status, StepStatus::Pending);
}

#[test]
fn json_output_escapes_untrusted_metadata_without_commands() {
    let catalog = custom_catalog(&["node"], vec![ComponentDef::tool("node", &[])]);
    let inv = inventory_with(vec![status(
        "node",
        Probe::Present(ToolInfo {
            version: Some("2.0\"x\nnext".to_string()),
            source: "dpkg:node\n\"quoted\"".to_string(),
        }),
    )]);
    let plan = catalog.plan("test", &inv).unwrap();
    let json = plan.to_json();
    assert!(!json.contains('\n'));
    assert!(json.contains("2.0\\\"x\\nnext"));
    assert!(json.contains("dpkg:node\\n\\\"quoted\\\""));
    for forbidden in ["command", "argv", "exec", "shell"] {
        assert!(!json.contains(forbidden), "unexpected field {forbidden}");
    }
}
