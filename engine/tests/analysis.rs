//! The read-only analysis of one existing distro (T5a; rules N4-N10, E1-E7).
//!
//! Two layers are tested:
//! - the flow (`analyse`) against a simulated `Host` that records every call and can
//!   answer with forged, late, cut or cancelled output;
//! - the REAL constant script, run through `/bin/sh` with an invented HOME and an
//!   isolated PATH of stand-in tools and stand-in shells, so nothing here depends on
//!   the real machine's installs, the real HOME, or personal distros.
//!
//! Never touched by these tests: `wsl.exe`, the real user HOME, personal distros.
#![cfg(unix)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use win_wsl_manager_engine::analysis::{self, other_program, Limits, LoginShell, ToolState};
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::store::StoreError;
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID: &str = "33333333-3333-3333-3333-333333333333";
const NAME: &str = "AnalysisTest";

/// Groups, order and the one default group are fixed by the spec (E1).
#[test]
fn groups_are_the_four_fixed_groups_and_only_basic_is_ticked_by_default() {
    let groups = analysis::groups();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].id, "basic");
    assert_eq!(
        groups[0].tools,
        ["bash", "git", "curl", "wget", "jq"].map(String::from)
    );
    assert_eq!(groups[1].id, "terminal");
    assert_eq!(
        groups[1].tools,
        [
            "ripgrep", "fd", "fzf", "zoxide", "eza", "starship", "lazygit", "delta", "fastfetch",
            "ghostty", "nerd-font"
        ]
        .map(String::from)
    );
    assert_eq!(groups[2].id, "development");
    assert_eq!(
        groups[2].tools,
        ["node", "npm", "python3", "pip3", "go", "dotnet", "opencode"].map(String::from)
    );
    assert_eq!(groups[3].id, "editor");
    assert_eq!(groups[3].tools, ["neovim"].map(String::from));
    assert!(groups[0].default, "only the basic group is ticked by default");
    assert!(
        groups[1..].iter().all(|group| !group.default),
        "no other group is ticked by default"
    );
}

#[test]
fn unknown_ids_are_refused_before_anything_runs() {
    let (_temp, fake) = Fake::new();
    let error = analyse(&fake, &["bash", "nope"], true).unwrap_err();
    assert_eq!(error.code, "unknown-id");
    assert!(fake.runs().is_empty(), "nothing may run for unknown ids");
}

#[test]
fn an_unknown_guid_is_refused_before_anything_runs() {
    let (temp, fake) = Fake::new();
    let error = analysis::analyse(&fake, "not-a-guid", &ids(&["git"]), true, Limits::default(), &Cancel::default())
        .unwrap_err();
    assert_eq!(error.code, "unknown-distro");
    assert!(fake.runs().is_empty());
    drop(temp);
}

#[test]
fn a_renamed_distro_is_refused_before_anything_runs() {
    let (_temp, fake) = Fake::new();
    fake.set_quiet_list("SomeoneElse\n");
    let error = analyse(&fake, &["git"], true).unwrap_err();
    assert_eq!(error.code, "distro-changed");
    assert!(
        fake.runs().iter().all(|run| !run.contains(&"--exec".to_string())),
        "the script may never run for a renamed distro"
    );
}

#[test]
fn a_stopped_distro_is_not_entered_without_consent() {
    let (_temp, fake) = Fake::new();
    fake.set_running_list(vec![]);
    let result = analyse(&fake, &["git"], false).unwrap();
    assert_eq!(fake.exec_runs(), 0, "no script run without consent");
    assert!(result.needs_start(), "the result must say a start is needed");
    assert!(!result.started);
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::NotChecked, "never 'missing'");
    }
}

#[test]
fn a_stopped_distro_is_started_only_when_allowed() {
    let (_temp, fake) = Fake::new();
    fake.set_running_list(vec![]);
    fake.tool("git", "git version 2.43.0");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.state, analysis::AnalysisState::Analysed);
    assert!(result.started, "the result must say the distro was started");
    assert_eq!(result.tools[0].state, ToolState::Ready);
    // The rename check comes first; the running state is asked right before entering, and
    // the distro is entered by name.
    let runs = fake.runs();
    assert_eq!(runs[0], ["--list", "--quiet"].map(String::from).to_vec());
    assert_eq!(runs[1], ["--list", "--running", "--quiet"].map(String::from).to_vec());
    assert_eq!(runs[2][0], "-d");
    assert_eq!(runs[2][1], NAME);
    assert!(runs[2].contains(&"--exec".to_string()));
}

#[test]
fn only_ticked_ids_are_analysed() {
    let (_temp, fake) = Fake::new();
    fake.tool("bash", "GNU bash, version 5.2.21");
    fake.tool("node", "v22.4.0");
    fake.tool("nvim", "NVIM v0.9.5");
    let result = analyse(&fake, &["bash", "node", "neovim"], true).unwrap();
    let seen: Vec<&str> = result.tools.iter().map(|t| t.id).collect();
    assert_eq!(seen, ["bash", "node", "neovim"]);
    assert_eq!(result.tools[0].group, "basic");
    assert_eq!(result.tools[1].group, "development");
    assert_eq!(result.tools[2].group, "editor");
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::Ready);
    }
}

#[test]
fn tools_in_the_login_path_are_ready_with_version_and_origin() {
    let (_temp, fake) = Fake::new();
    fake.tool("bash", "GNU bash, version 5.2.21");
    // A git that answers `config --get` with a name and an email: no notes.
    fake.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\n' ;;\n  'config --get user.name') printf 'Test User\n' ;;\n  'config --get user.email') printf 'test@example.com\n' ;;\nesac\nexit 0\n",
    );
    fake.tool("curl", "curl 8.5.0");
    fake.tool("wget", "GNU Wget 1.21.4");
    fake.tool("jq", "jq-1.7.1");
    let result = analyse(&fake, &["bash", "git", "curl", "wget", "jq"], true).unwrap();
    let versions: Vec<&str> = result.tools.iter().filter_map(|t| t.version.as_deref()).collect();
    assert_eq!(
        versions,
        ["5.2.21", "2.43.0", "8.5.0", "1.21.4", "1.7.1"],
        "F8: the version is the number only, from the first lines"
    );
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::Ready);
        assert_eq!(tool.origin.as_deref(), Some("system"), "a plain PATH hit outside known places");
        assert!(tool.notes.is_empty());
    }
}

#[test]
fn an_apt_confirmed_binary_reports_apt() {
    let (_temp, fake) = Fake::new();
    fake.tool("git", "git version 2.43.0");
    // A stand-in `dpkg` that claims every path, like `dpkg -S /usr/bin/git` does for real.
    fake.stand_in("dpkg", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].origin.as_deref(), Some("apt"));
}

#[test]
fn ubuntu_names_count() {
    let (_temp, fake) = Fake::new();
    fake.tool("fdfind", "fdfind 9.0.0");
    let result = analyse(&fake, &["fd"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("9.0.0"));
}

#[test]
fn a_tool_only_in_a_known_place_is_not_found_by_terminal() {
    let (_temp, fake) = Fake::new();
    let bin = fake.home_dir(".local/bin");
    fake.stand_in_at(&bin, "starship", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["starship"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotFoundByTerminal);
    assert_eq!(result.tools[0].origin.as_deref(), Some("user folder"));
}

#[test]
fn windows_drive_path_entries_never_count() {
    let (_temp, fake) = Fake::new();
    // The stand-in login shell answers with a PATH whose second entry is a Windows drive.
    fake.set_shell(&format!(
        "#!/bin/sh\nprintf '\\037%s\\036\\n' \"{}:/mnt/c/tools\"\nprintf '\\034\\n\\035\\n'\n",
        fake.bin().display()
    ));
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Missing);
    assert_eq!(result.tools[0].origin, None);
}

#[test]
fn two_node_copies_report_other_copies() {
    let (_temp, fake) = Fake::new();
    fake.tool("node", "v22.4.0");
    let nvm = fake.home_dir(".nvm/versions/node/v26.4.0/bin");
    fake.stand_in_at(&nvm, "node", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["node"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("22.4.0"), "the used copy is the one in PATH");
    // F6: every different copy, by origin word, in the JSON copies list.
    assert!(result.tools[0].copies.contains(&"NVM"), "the nvm copy is reported");
    assert!(result.to_json().contains("\"copies\":"));
}

#[test]
fn node_only_in_nvm_is_not_found_by_terminal() {
    let (_temp, fake) = Fake::new();
    let nvm = fake.home_dir(".nvm/versions/node/v26.4.0/bin");
    fake.stand_in_at(&nvm, "node", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["node"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotFoundByTerminal);
    assert_eq!(result.tools[0].origin.as_deref(), Some("NVM"));
}

#[test]
fn a_failing_version_is_not_checked_but_origin_stays() {
    let (_temp, fake) = Fake::new();
    fake.stand_in(
        "curl",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) exit 7 ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["curl"], true).unwrap();
    // F3: a version that cannot be read is "not checked", never "ready" (E5).
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert_eq!(result.tools[0].version, None, "an unreadable version is not a version");
    assert_eq!(result.tools[0].origin.as_deref(), Some("system"), "the origin stays");
}

#[test]
fn a_version_without_a_documented_minimum_is_never_old() {
    let (_temp, fake) = Fake::new();
    fake.tool("fzf", "0.1");
    let result = analyse(&fake, &["fzf"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("0.1"));
}

#[test]
fn git_without_name_or_email_is_noted() {
    let (_temp, fake) = Fake::new();
    fake.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\\n' ;;\n  'config --get user.name') exit 1 ;;\n  'config --get user.email') exit 1 ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert!(result.tools[0].notes.contains(&"git-no-name"));
    assert!(result.tools[0].notes.contains(&"git-no-email"));
}

#[test]
fn git_with_name_and_email_is_not_noted() {
    let (_temp, fake) = Fake::new();
    fake.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\\n' ;;\n  'config --get user.name') printf 'Test User\\n' ;;\n  'config --get user.email') printf 'test@example.com\\n' ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["git"], true).unwrap();
    assert!(result.tools[0].notes.is_empty());
}

#[test]
fn dotnet_runtime_without_sdk_is_noted() {
    let (_temp, fake) = Fake::new();
    fake.tool("dotnet", "8.0.100");
    let result = analyse(&fake, &["dotnet"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert!(result.tools[0].notes.contains(&"dotnet-no-sdk"));

    // With an SDK next to the binary the note disappears.
    let (_temp2, fake2) = Fake::new();
    fake2.tool("dotnet", "8.0.100");
    fs::create_dir_all(fake2.bin().join("sdk")).unwrap();
    let result2 = analyse(&fake2, &["dotnet"], true).unwrap();
    assert!(result2.tools[0].notes.is_empty());
}

#[test]
fn neovim_configs_are_listed_generically() {
    let (_temp, fake) = Fake::new();
    fake.tool("nvim", "NVIM v0.9.5");
    let config = fake.home_dir(".config");
    fs::create_dir_all(config.join("nvim")).unwrap();
    fs::write(config.join("nvim/init.lua"), "").unwrap();
    fs::create_dir_all(config.join("kickstart")).unwrap();
    fs::write(config.join("kickstart/init.vim"), "").unwrap();
    fs::create_dir_all(config.join("plain")).unwrap(); // no init file: not a config
    let result = analyse(&fake, &["neovim"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].configs, ["kickstart", "nvim"]);
    let json = result.to_json();
    assert!(
        !json.contains("devtop"),
        "no personal configuration name may be assumed (N6)"
    );
}

#[test]
fn nerd_fonts_are_found_by_font_files() {
    let (_temp, fake) = Fake::new();
    // F10: subfolders are searched too.
    let fonts = fake.home_dir(".local/share/fonts/JetBrains");
    fs::write(fonts.join("FiraCodeNerdFont-Regular.ttf"), "font").unwrap();
    let result = analyse(&fake, &["nerd-font"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);

    let (_temp2, fake2) = Fake::new();
    let result2 = analyse(&fake2, &["nerd-font"], true).unwrap();
    assert_eq!(result2.tools[0].state, ToolState::Missing);
}

#[test]
fn f4_a_background_program_cannot_hold_the_answer() {
    let (_temp, fake) = Fake::new();
    // The login shell answers and leaves a background program holding the output pipe,
    // like a daemon started by start-up files. The answer must not wait for it.
    fake.set_shell("#!/bin/sh\nprintf '\\037%s\\036\\n' \"$WWM_LOGIN_PATH\"\nprintf '\\034\\n'\nprintf '\\035\\n'\nsleep 120 &\n");
    fake.tool("git", "git version 2.43.0");
    let limits = Limits { script: Duration::from_secs(45) };
    let result = analysis::analyse(&fake, fake.guid(), &ids(&["git"]), true, limits, &Cancel::default()).unwrap();
    assert_eq!(result.login_shell, LoginShell::Ok);
    assert_eq!(result.tools[0].state, ToolState::Ready, "the answer came without waiting for the holder");
}

#[test]
fn f5_a_command_known_only_by_the_shell_without_a_program_is_not_checked() {
    let (_temp, fake) = Fake::new();
    // The lazy NVM case: the shell knows `node` as a function; there is no file in PATH
    // or in the known places. The shell is asked, by name, which commands it knows.
    fake.set_shell("#!/bin/sh\nprintf '\\037%s\\036\\n' \"$WWM_LOGIN_PATH\"\nprintf '\\034\\n'\nprintf 'node\\tnode\n'\nprintf '\\035\\n'\n");
    let result = analyse(&fake, &["node"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert!(result.tools[0].notes.contains(&"loaded-by-shell"));
    assert_eq!(result.tools[0].origin, None);
    assert_eq!(result.tools[0].version, None);
}

/// A login shell that really runs the script's question, with the given start-up lines.
fn asking_shell(startup: &str) -> String {
    format!("#!/bin/sh\n{startup}\nPATH=$WWM_LOGIN_PATH\neval \"$4\"\n")
}

#[test]
fn g1_a_missing_tool_is_missing_with_a_shell_that_answers_the_real_question() {
    let (_temp, fake) = Fake::new();
    fake.set_shell(&asking_shell(""));
    fake.tool("git", "git version 2.43.0");
    fake.tool("jq", "jq-1.7");
    // Without the ones a real machine may keep in a system-wide known place.
    let result = analyse(&fake, &["bash", "git", "curl", "wget", "jq", "fd", "npm", "pip3"], true).unwrap();
    for tool in &result.tools {
        let expected = if ["git", "jq"].contains(&tool.id) { ToolState::Ready } else { ToolState::Missing };
        assert_eq!(tool.state, expected, "{}", tool.id);
    }
    assert!(result.tools.iter().all(|tool| !tool.notes.contains(&"loaded-by-shell")));
}

#[test]
fn g2_a_file_the_shell_names_is_never_a_function() {
    let (_temp, fake) = Fake::new();
    // The npm of Windows: the shell answers its path, which is not a Linux tool.
    fake.set_shell("#!/bin/sh\nprintf '\\037%s\\036\\n' \"$WWM_LOGIN_PATH\"\nprintf '\\034\\nnpm\\t/mnt/c/nodejs/npm\\n\\035\\n'\n");
    let result = analyse(&fake, &["npm"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Missing);
}

#[test]
fn g3_a_lazy_nvm_node_is_ready_with_its_version_and_origin() {
    let (_temp, fake) = Fake::new();
    fake.set_shell(&asking_shell("node() { :; }"));
    let bin = fake.home_dir(".nvm/versions/node/v22.4.0/bin");
    fake.stand_in_at(&bin, "node", "#!/bin/sh\nprintf 'v22.4.0\\n'\n");
    let result = analyse(&fake, &["node"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].notes, ["loaded-by-shell"]);
    assert_eq!(result.tools[0].origin, Some("NVM"));
    assert_eq!(result.tools[0].version.as_deref(), Some("22.4.0"));
}

#[test]
fn a_function_in_front_of_a_program_is_said() {
    let (_temp, fake) = Fake::new();
    fake.set_shell(&asking_shell("node() { :; }"));
    fake.tool("node", "v18.1.0");
    let result = analyse(&fake, &["node"], true).unwrap();
    // The version is the program's; the terminal may be using another one.
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].notes, ["loaded-by-shell"]);
}

#[test]
fn g4_a_tool_runs_with_its_own_folder_in_the_path() {
    let (_temp, fake) = Fake::new();
    let bin = fake.home_dir(".nvm/versions/node/v22.4.0/bin");
    fake.stand_in_at(&bin, "wwm-helper", "#!/bin/sh\nprintf '10.8.1\\n'\n");
    fake.stand_in_at(&bin, "npm", "#!/bin/sh\nexec wwm-helper\n");
    let result = analyse(&fake, &["npm"], true).unwrap();
    assert_eq!(result.tools[0].version.as_deref(), Some("10.8.1"));
}

#[test]
fn g6_a_folder_named_like_a_tool_is_not_the_tool() {
    let (_temp, fake) = Fake::new();
    fs::create_dir_all(fake.home_dir(".local/bin/npm")).unwrap();
    let result = analyse(&fake, &["npm"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Missing);
}

#[test]
fn i1_the_program_the_shell_names_counts_even_if_its_path_entry_is_odd() {
    let (_temp, fake) = Fake::new();
    // bash accepts `~` inside PATH: the entry cannot be searched, but the shell names the file.
    let bin = fake.home_dir("tools/bin");
    fake.stand_in_at(&bin, "opencode", "#!/bin/sh\nprintf '1.2.3\\n'\n");
    fake.set_shell("#!/bin/sh\nprintf '\\037~/tools/bin\\036\\n\\034\\nopencode\\t%s\\n\\035\\n' \"$HOME/tools/bin/opencode\"\n");
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("1.2.3"));
    // Nor does another copy, which can be searched for, take its place.
    fake.tool("opencode", "1.0.0");
    let shown = format!("~/tools/bin:{}", fake.bin().display());
    fake.set_shell(&format!("#!/bin/sh\nprintf '\\037{shown}\\036\\n\\034\\nopencode\\t%s\\n\\035\\n' \"$HOME/tools/bin/opencode\"\n"));
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].version.as_deref(), Some("1.2.3"));
}

#[test]
fn i2_an_alias_to_nothing_is_never_ready() {
    let (_temp, fake) = Fake::new();
    fake.set_shell(&asking_shell("alias opencode='opencode --port 1'"));
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    // Installed where the terminal does not look: the alias does not make it work.
    let bin = fake.home_dir(".opencode/bin");
    fake.stand_in_at(&bin, "opencode", "#!/bin/sh\nprintf '1.2.3\\n'\n");
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    // An alias with the whole path does.
    fake.set_shell(&asking_shell("alias opencode='~/.opencode/bin/opencode --port 1'"));
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
}

#[test]
fn i3_nothing_left_behind_can_hold_the_answer() {
    for startup in ["sleep 60 &\nexit 0", "trap '' TERM\nsleep 60\nsleep 60"] {
        let (_temp, fake) = Fake::new();
        fake.set_shell(&asking_shell(startup));
        fake.tool("git", "git version 2.43.0");
        let started = std::time::Instant::now();
        let result = analyse(&fake, &["git", "wget"], true).unwrap();
        assert!(started.elapsed() < Duration::from_secs(30), "{startup}: {:?}", started.elapsed());
        assert_eq!(result.login_shell, LoginShell::Failed, "{startup}");
        // The standard folders of this machine are searched too, so only `git` is known.
        assert_eq!(result.tools[0].state, ToolState::Ready, "{startup}");
        assert_ne!(result.tools[1].state, ToolState::Missing, "{startup}");
    }
    // The same for a tool asked for its version.
    let (_temp, fake) = Fake::new();
    fake.stand_in("jq", "#!/bin/sh\nprintf 'jq-1.7\\n'\nsleep 60 &\n");
    let started = std::time::Instant::now();
    let result = analyse(&fake, &["jq"], true).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(result.tools[0].version.as_deref(), Some("1.7"));
}

#[test]
fn a_careful_or_noisy_start_up_still_gives_the_answer() {
    for startup in ["set -e", "set -u", "printf 'hello\\037there\\036\\n'"] {
        let (_temp, fake) = Fake::new();
        fake.set_shell(&asking_shell(startup));
        fake.tool("git", "git version 2.43.0");
        let result = analyse(&fake, &["git", "wget"], true).unwrap();
        assert_eq!(result.login_shell, LoginShell::Ok, "{startup}");
        assert_eq!(result.tools[0].state, ToolState::Ready, "{startup}");
        assert_eq!(result.tools[1].state, ToolState::Missing, "{startup}");
    }
}

#[test]
fn a_windows_copy_earlier_in_the_path_does_not_hide_the_linux_one() {
    let (_temp, fake) = Fake::new();
    let first = fake.home_dir("first");
    std::os::unix::fs::symlink("/mnt/c/nodejs/npm", first.join("npm")).unwrap();
    fake.tool("npm", "10.8.1");
    fake.set_shell("#!/bin/sh\nPATH=$HOME/first:$WWM_LOGIN_PATH\neval \"$4\"\n");
    let result = analyse(&fake, &["npm"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
}

#[test]
fn h2_a_path_with_only_windows_folders_is_empty_not_the_standard_one() {
    let (_temp, fake) = Fake::new();
    fake.tool("git", "git version 2.43.0");
    fake.set_shell("#!/bin/sh\nprintf '\\037/mnt/c/Windows\\036\\n\\034\\n\\035\\n'\n");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.login_shell, LoginShell::Ok);
    assert_eq!(result.tools[0].state, ToolState::Missing);
}

#[test]
fn h1_a_custom_windows_mount_root_is_left_out() {
    let (_temp, fake) = Fake::new();
    fake.tool("git", "git version 2.43.0");
    // The rule itself, from the real script, with an invented mount list and a colon as IFS.
    let script = analysis::ANALYSIS_SCRIPT;
    let from = script.find("is_win_entry() ").unwrap();
    let rule = &script[from..from + script[from..].find("\n)\n").expect("the rule ends alone") + 3];
    let run = |path: &str| {
        let text = format!("nl='\n'\nwinmounts='/a\n/win/c\n'\n{rule}IFS=:\nis_win_entry '{path}'");
        Command::new("/bin/sh").arg("-c").arg(text).status().unwrap().success()
    };
    assert!(run("/win/c") && run("/win/c/nodejs/npm") && run("/a/x") && run("/mnt/d/x"));
    assert!(!run("/win/cx") && !run("/usr/bin/npm") && !run("/mnt/data/x"));
}

#[test]
fn h5_a_distro_that_could_not_be_entered_is_not_said_to_be_started() {
    let (_temp, fake) = Fake::new();
    fake.set_running_list(vec![]);
    fake.set_behavior(vec![ScriptAnswer::Fails(1)]);
    let result = analyse(&fake, &["git"], true).unwrap();
    assert!(!result.started);
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
}

#[test]
fn a_cancel_or_no_answer_after_a_failed_start_is_not_hidden() {
    for after in ["cancel", "unreadable"] {
        let (_temp, fake) = Fake::new();
        fake.set_running_list(vec![]);
        fake.set_behavior(vec![ScriptAnswer::Fails(1)]);
        fake.0.after.set(after);
        match analyse(&fake, &["git"], true) {
            Err(error) => assert_eq!((after, error.code), ("cancel", "cancelled")),
            // Unknown: it may have been started, so it is not denied.
            Ok(result) => assert!(after == "unreadable" && result.started, "{after}"),
        }
    }
}

#[test]
fn an_alias_to_a_launcher_is_not_the_tool() {
    let (_temp, fake) = Fake::new();
    let bin = fake.home_dir("launchers");
    fake.stand_in_at(&bin, "flatpak", "#!/bin/sh\nprintf '1.16.0\\n'\n");
    fake.set_shell(&asking_shell("alias opencode='~/launchers/flatpak run opencode'"));
    let result = analyse(&fake, &["opencode"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert_eq!(result.tools[0].version, None);
    // An AppImage of the tool is.
    fake.stand_in_at(&bin, "nvim.appimage", "#!/bin/sh\nprintf 'NVIM v0.10.1\\n'\n");
    fake.set_shell(&asking_shell("alias nvim=~/launchers/nvim.appimage"));
    let result = analyse(&fake, &["neovim"], true).unwrap();
    assert_eq!(result.tools[0].version.as_deref(), Some("0.10.1"));
}

#[test]
fn a_git_that_does_not_answer_has_no_notes() {
    let (_temp, fake) = Fake::new();
    fake.stand_in("git", "#!/bin/sh\nexit 1\n");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert!(result.tools[0].notes.is_empty());
}

#[test]
fn a_system_program_outside_the_path_is_not_missing() {
    let (_temp, fake) = Fake::new();
    let system = fake.0.base.join("root/usr/bin");
    fs::create_dir_all(&system).unwrap();
    fake.stand_in_at(&system, "wget", "#!/bin/sh\nprintf 'GNU Wget 1.25.0\\n'\n");
    let result = analyse(&fake, &["wget"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotFoundByTerminal);
}

#[test]
fn a_program_of_the_user_called_timeout_is_not_used() {
    let (_temp, fake) = Fake::new();
    let bin = fake.home_dir("mine");
    fake.stand_in_at(&bin, "timeout", "#!/bin/sh\nprintf '6.6.6\\n'\n");
    fake.stand_in_at(&bin, "jq", "#!/bin/sh\nprintf 'jq-1.7\\n'\n");
    fake.set_shell("#!/bin/sh\nPATH=$HOME/mine\neval \"$4\"\n");
    let result = analyse(&fake, &["jq"], true).unwrap();
    assert_eq!(result.tools[0].version.as_deref(), Some("1.7"));
}

#[test]
fn a_failed_distro_list_is_unreadable_not_a_renamed_distro() {
    let (_temp, fake) = Fake::new();
    fake.set_quiet_list("failed");
    assert_eq!(analyse(&fake, &["git"], true).unwrap_err().code, "state-unreadable");
    assert_eq!(fake.exec_runs(), 0);
}

#[test]
fn nothing_ticked_enters_nothing() {
    let (_temp, fake) = Fake::new();
    let error = analyse(&fake, &[], true).unwrap_err();
    assert_eq!(error.code, "nothing-chosen");
    assert!(fake.runs().is_empty());
}

#[test]
fn f11_past_the_safe_point_the_rest_is_not_checked() {
    let (_temp, fake) = Fake::new();
    // The shell question eats almost the whole budget: the remaining components are not
    // checked instead of the whole answer being lost.
    fake.set_shell("#!/bin/sh\nprintf '\\037%s\\036\\n' \"$WWM_LOGIN_PATH\"\nprintf '\\034\\n'\nprintf '\\035\\n'\nsleep 12\n");
    fake.tool("git", "git version 2.43.0");
    let limits = Limits { script: Duration::from_secs(40) };
    let result = analysis::analyse(&fake, fake.guid(), &ids(&["git"]), true, limits, &Cancel::default()).unwrap();
    assert_eq!(result.state, analysis::AnalysisState::Analysed, "the answer is not lost");
    assert_eq!(result.login_shell, LoginShell::Ok);
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
}

#[test]
fn the_script_starts_at_the_root_so_git_never_reads_a_repository() {
    let (_temp, fake) = Fake::new();
    // A git whose user name leaks from the working directory's repository settings: only
    // when the script starts at `/` is the answer honest.
    fake.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\\n' ;;\n  'config --get user.name') [ \"$(pwd)\" = \"/\" ] && exit 1 || printf 'RepoUser\\n' ;;\n  'config --get user.email') printf 'test@example.com\\n' ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["git"], true).unwrap();
    assert!(result.tools[0].notes.contains(&"git-no-name"), "the repository's settings were not read");
}

#[test]
fn a_version_is_never_old_without_an_agreed_minimum() {
    let (_temp, fake) = Fake::new();
    fake.tool("node", "v16.14.0");
    let result = analyse(&fake, &["node"], true).unwrap();
    // F2: no minimum version is agreed, so nothing can be old; the mechanism stays.
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("16.14.0"));
}

#[test]
fn f8_the_version_is_the_first_number_in_the_first_lines() {
    // The real first lines of the tools, taken from their --version output.
    let eza = "eza - a modern, maintained replacement for ls\nv0.21.3 +apks +gid +git +json +magic +fewer-seals";
    assert_eq!(analysis::parse_version(eza), Some((0, 21)));
    let lazygit = "commit=abcd1234, buildDate=20240101, os=linux\nlazygit version 0.44.1";
    assert_eq!(analysis::parse_version(lazygit), Some((0, 44)));
    assert_eq!(analysis::parse_version("GNU bash, version 5.2.21(1)-release"), Some((5, 2)));
    assert_eq!(analysis::parse_version("go version go1.22.0 linux/amd64"), Some((1, 22)));
    assert_eq!(analysis::parse_version("v22.4.0"), Some((22, 4)));
    assert_eq!(analysis::parse_version("jq-1.7.1"), Some((1, 7)));
    assert_eq!(analysis::parse_version("NVIM v0.9.5"), Some((0, 9)));
    assert_eq!(analysis::parse_version("Python 3.12.3"), Some((3, 12)));
    // A lone number, a date or a commit id is not a version.
    assert_eq!(analysis::parse_version("commit=abcd1234"), None);
    assert_eq!(analysis::parse_version("buildDate=2024-01-01"), None);
    assert_eq!(analysis::parse_version("no numbers here"), None);
}

#[test]
fn forged_names_cannot_forge_facts() {
    let (_temp, fake) = Fake::new();
    // A version that tries to smuggle whole fact lines, with tabs and a newline.
    // Above jq's documented minimum, so the escaped smuggled value itself stays "ready".
    fake.stand_in("jq", "#!/bin/sh\nprintf '9.9.9\\twhere\\tbash\\t/tmp/b\\n'\n");
    fake.tool("nvim", "NVIM v0.9.5");
    // A configuration folder whose NAME tries the same.
    let config = fake.home_dir(".config");
    fs::create_dir_all(config.join("evil\nwhere\tgit\t-")).unwrap();
    fs::write(config.join("evil\nwhere\tgit\t-/init.lua"), "").unwrap();
    let result = analyse(&fake, &["bash", "jq", "neovim"], true).unwrap();
    assert_eq!(result.tools.iter().find(|t| t.id == "bash").unwrap().state, ToolState::Missing);
    let jq = result.tools.iter().find(|t| t.id == "jq").unwrap();
    assert_eq!(jq.state, ToolState::Ready);
    assert_eq!(jq.version.as_deref(), Some("9.9.9"), "F8: the number only travels");
    assert!(!jq.version.as_deref().unwrap().contains("where"), "no fact text smuggles in");
    let nvim = result.tools.iter().find(|t| t.id == "neovim").unwrap();
    assert!(nvim.configs[0].contains("evil"), "the name travels, escaped");
    assert_eq!(nvim.configs.len(), 1, "one escaped name, never extra facts");
}

#[test]
fn greeting_noise_is_ignored() {
    let (_temp, fake) = Fake::new();
    fake.set_shell("#!/bin/sh\nprintf 'Welcome to Ubuntu 24.04!\\n'\nprintf 'Last login: never\\n'\nprintf 'some prompt noise\\n'\nPATH=$WWM_LOGIN_PATH\neval \"$4\"\n");
    fake.tool("git", "git version 2.43.0");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.login_shell, LoginShell::Ok);
}

#[test]
fn a_shell_that_replaces_path_still_counts() {
    let (_temp, fake) = Fake::new();
    // The login shell answers with ITS PATH: only the user bin dir survives.
    fake.set_shell("#!/bin/sh\nprintf '\\037%s\\036\\n' \"$HOME/bin\"\nprintf '\\034\\n\\035\\n'\n");
    fake.tool("git", "git version 2.43.0");
    let home_bin = fake.home_dir("bin");
    fake.stand_in_at(&home_bin, "git", "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\\n' ;;\nesac\nexit 0\n");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::Ready, "the shell's PATH is the one that counts");
    assert_eq!(result.tools[0].origin.as_deref(), Some("user folder"));
}

#[test]
fn a_hanging_login_shell_is_cut_and_says_so() {
    let (_temp, fake) = Fake::new();
    fake.set_shell("#!/bin/sh\nsleep 120\n");
    // What a hanging shell cannot hide: tools in known places are still reported.
    let bin = fake.home_dir(".local/bin");
    fake.stand_in_at(&bin, "starship", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["starship"], true).unwrap();
    assert_eq!(result.login_shell, LoginShell::Failed, "the result must say the shell failed");
    // F1: without the shell's PATH a tool known only from a known place is not checked,
    // never "not found by the terminal": the login PATH is unknown.
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert_eq!(result.tools[0].origin.as_deref(), Some("user folder"), "origin still shown");
}

#[test]
fn f1_with_a_failed_shell_tools_in_the_standard_folders_are_ready() {
    let (_temp, fake) = Fake::new();
    fake.set_shell("#!/bin/sh\nsleep 120\n");
    fake.tool("git", "git version 2.43.0");
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.login_shell, LoginShell::Failed);
    // F1: the standard PATH is searched too, so a tool in the system folders is ready,
    // not missing.
    assert_eq!(result.tools[0].state, ToolState::Ready);
    assert_eq!(result.tools[0].version.as_deref(), Some("2.43.0"));
}

#[test]
fn a_failing_login_shell_says_so() {
    let (_temp, fake) = Fake::new();
    fake.set_shell("#!/bin/sh\nexit 3\n");
    let bin = fake.home_dir(".local/bin");
    fake.stand_in_at(&bin, "starship", "#!/bin/sh\nexit 0\n");
    let result = analyse(&fake, &["starship"], true).unwrap();
    assert_eq!(result.login_shell, LoginShell::Failed);
    // F1: without the login PATH a known-place-only tool is not checked, origin still shown.
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
    assert_eq!(result.tools[0].origin.as_deref(), Some("user folder"));
}

#[test]
fn cancel_before_the_run_runs_nothing() {
    let (_temp, fake) = Fake::new();
    let cancel = Cancel::default();
    cancel.cancel();
    let error =
        analysis::analyse(&fake, fake.guid(), &ids(&["git"]), true, Limits::default(), &cancel).unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(fake.runs().is_empty(), "a cancelled analysis runs nothing");
}

#[test]
fn cancel_during_the_script_is_never_missing() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![ScriptAnswer::UntilCancel]);
    let cancel = Cancel::default();
    let handle_cancel = cancel.clone();
    let watcher = std::thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        handle_cancel.cancel();
    });
    let error =
        analysis::analyse(&fake, fake.guid(), &ids(&["git"]), true, Limits::default(), &cancel).unwrap_err();
    assert_eq!(error.code, "cancelled");
    watcher.join().unwrap();
}

#[test]
fn a_late_answer_is_never_missing() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![ScriptAnswer::TimedOut]);
    let result = analyse(&fake, &["git"], true).unwrap();
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::NotChecked, "a late answer is never 'missing'");
    }
}

#[test]
fn a_cut_answer_is_never_missing() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![ScriptAnswer::Truncated]);
    let result = analyse(&fake, &["git"], true).unwrap();
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::NotChecked, "a cut answer is never 'missing'");
    }
}

#[test]
fn a_failing_script_is_never_missing() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![ScriptAnswer::Fails(1)]);
    let result = analyse(&fake, &["git"], true).unwrap();
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::NotChecked, "a failing script is never 'missing'");
    }
}

#[test]
fn a_wrong_end_count_is_never_missing() {
    let (_temp, fake) = Fake::new();
    // Two fact lines but the end line claims one: a damaged answer must be rejected whole.
    fake.set_behavior(vec![ScriptAnswer::Says(
        "where\tgit\t/usr/bin/git\napt\tgit\ty\nWWM-END\t1\n",
    )]);
    let result = analyse(&fake, &["git"], true).unwrap();
    assert_eq!(result.tools[0].state, ToolState::NotChecked);
}

#[test]
fn a_forged_fact_line_is_rejected_whole() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![ScriptAnswer::Says(
        "where\tgit\t/usr/bin/git\textra\nWWM-END\t1\n",
    )]);
    let result = analyse(&fake, &["git"], true).unwrap();
    for tool in &result.tools {
        assert_eq!(tool.state, ToolState::NotChecked, "a malformed line rejects the whole answer");
    }
}

#[test]
fn the_root_default_user_is_reported() {
    let (_temp, fake) = Fake::new();
    fake.stand_in(
        "id",
        "#!/bin/sh\ncase \"$*\" in\n  *-un*) printf 'root\\n' ;;\n  *) printf '0\\n' ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["git"], true).unwrap();
    assert!(result.default_user_root, "the result must say the default user is root");
    assert!(result.to_json().contains("defaultUserRoot\":true"));

    let (_temp2, fake2) = Fake::new();
    let result2 = analyse(&fake2, &["git"], true).unwrap();
    assert!(!result2.default_user_root);
}

#[test]
fn other_program_marks_only_the_docker_distros() {
    assert!(other_program("docker-desktop"));
    assert!(other_program("docker-desktop-data"));
    assert!(!other_program("docker-desktop-DATA-nothing"));
    assert!(!other_program("Ubuntu-26.04"));
    assert!(!other_program("ubuntu"));
    assert!(!other_program(""));
}

#[test]
fn the_json_form_has_what_the_page_needs() {
    let (_temp, fake) = Fake::new();
    // A git that answers `config --get` with a name and an email: no notes.
    fake.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf 'git version 2.43.0\n' ;;\n  'config --get user.name') printf 'Test User\n' ;;\n  'config --get user.email') printf 'test@example.com\n' ;;\nesac\nexit 0\n",
    );
    let result = analyse(&fake, &["git"], true).unwrap();
    let json = result.to_json();
    assert!(json.contains("\"guid\""));
    assert!(json.contains(&format!("\"name\":\"{NAME}\"")));
    assert!(json.contains("\"state\":\"analysed\""));
    assert!(json.contains("\"started\":false"));
    assert!(json.contains("\"loginShell\":\"ok\""));
    assert!(json.contains("\"id\":\"git\""));
    assert!(json.contains("\"group\":\"basic\""));
    assert!(json.contains("\"state\":\"ready\""));
    assert!(json.contains("\"version\":\"2.43.0\""));
    assert!(json.contains("\"origin\":\"system\""));
    assert!(json.contains("\"notes\":[]"));
    assert!(json.contains("\"copies\":"), "the copies list is always present");
    // No file contents and no paths travel to the page.
    assert!(!json.contains("/tmp/"), "no paths may travel to the page");
    assert!(!json.contains(&fake.bin().display().to_string()));

    let (_temp2, fake2) = Fake::new();
    fake2.set_running_list(vec![]);
    let result2 = analyse(&fake2, &["git"], false).unwrap();
    assert!(result2.to_json().contains("\"state\":\"needs-start\""));
}

// ---------------------------------------------------------------- fake host

#[derive(Clone)]
enum ScriptAnswer {
    Real,
    Says(&'static str),
    TimedOut,
    Truncated,
    Fails(i32),
    UntilCancel,
}

struct Inner {
    base: PathBuf,
    name: &'static str,
    guid: &'static str,
    registry: Vec<Registered>,
    quiet_list: RefCell<Option<String>>,
    running_list: RefCell<Vec<String>>,
    behaviors: RefCell<VecDeque<ScriptAnswer>>,
    runs: RefCell<Vec<Vec<String>>>,
    /// Asked which distros are running after having entered one: the user cancels, or no answer.
    after: std::cell::Cell<&'static str>,
}

#[derive(Clone)]
struct Fake(Rc<Inner>);

static FAKE_SEQ: AtomicUsize = AtomicUsize::new(0);

/// A login shell that really answers the script's question.
const SHELL_NORMAL: &str = "#!/bin/sh\nPATH=$WWM_LOGIN_PATH\neval \"$4\"\n";

impl Fake {
    fn new() -> (FakeTemp, Fake) {
        let seq = FAKE_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("wwm-analysis-{}-{seq}", std::process::id()));
        fs::create_dir_all(base.join("bin")).unwrap();
        let fake = Fake(Rc::new(Inner {
            base: base.clone(),
            name: NAME,
            guid: GUID,
            registry: vec![Registered { guid: GUID.into(), name: NAME.into() }],
            quiet_list: RefCell::new(Some(format!("{NAME}\n"))),
            running_list: RefCell::new(vec![NAME.to_string()]),
            behaviors: RefCell::new(VecDeque::from([ScriptAnswer::Real])),
            runs: RefCell::new(vec![]),
            after: std::cell::Cell::new(""),
        }));
        fake.stand_in("sh-normal", SHELL_NORMAL);
        fake.stand_in(
            "getent",
            &format!(
                "#!/bin/sh\nprintf 'x:x:1000:1000:Test:/nonexistent:{}\\n'\n",
                fake.bin().join("sh-normal").display()
            ),
        );
        (FakeTemp(base), fake)
    }

    fn guid(&self) -> &str {
        self.0.guid
    }

    fn bin(&self) -> PathBuf {
        self.0.base.join("bin")
    }

    fn home(&self) -> PathBuf {
        self.0.base.join("my home")
    }

    fn home_dir(&self, rel: &str) -> PathBuf {
        let path = self.home().join(rel);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn stand_in(&self, name: &str, body: &str) -> PathBuf {
        self.stand_in_at(&self.bin(), name, body)
    }

    fn stand_in_at(&self, dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    /// A stand-in tool in the fake bin dir (first entry of the login PATH).
    fn tool(&self, name: &str, version: &str) {
        self.stand_in(
            name,
            &format!("#!/bin/sh\ncase \"$*\" in\n  *--version*) printf '{version}\\n' ;;\nesac\nexit 0\n"),
        );
    }

    fn set_shell(&self, body: &str) {
        self.stand_in("sh-normal", body);
    }

    fn set_quiet_list(&self, text: &str) {
        *self.0.quiet_list.borrow_mut() = Some(text.to_string());
    }

    fn set_running_list(&self, names: Vec<&str>) {
        *self.0.running_list.borrow_mut() = names.iter().map(|n| n.to_string()).collect();
    }

    fn set_behavior(&self, answers: Vec<ScriptAnswer>) {
        *self.0.behaviors.borrow_mut() = answers.into();
    }

    fn runs(&self) -> Vec<Vec<String>> {
        self.0.runs.borrow().clone()
    }

    fn exec_runs(&self) -> usize {
        self.runs().iter().filter(|run| run.contains(&"--exec".to_string())).count()
    }
}

/// Removes the fake tree when the test ends.
struct FakeTemp(PathBuf);
impl Drop for FakeTemp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl SystemProbe for Fake {
    fn os(&self) -> String {
        "windows".into()
    }
    fn env_var(&self, _key: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _absolute_path: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn read_text_bounded(&self, _absolute_path: &str, _max_bytes: usize) -> Result<String, String> {
        Err("unused".into())
    }
    fn run_bounded(
        &self,
        _absolute_program: &str,
        _args: &[&str],
        _timeout: Duration,
        _max_bytes: usize,
    ) -> Result<CommandOutput, String> {
        Err("unused".into())
    }
}

impl Host for Fake {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        Ok(self.0.registry.clone())
    }
    fn run_attached(&self, _args: &[String]) -> Result<CommandOutput, String> {
        Err("never attached".into())
    }
    fn run_read_only(&self, args: &[String], _timeout: Duration) -> Result<CommandOutput, String> {
        self.run_until_cancelled(args, &Cancel::default())
    }
    fn run_read_only_until_cancelled(
        &self,
        args: &[String],
        _timeout: Duration,
        cancel: &Cancel,
    ) -> Result<CommandOutput, String> {
        self.0.runs.borrow_mut().push(args.to_vec());
        self.run_until_cancelled(args, cancel)
    }
    fn run_stdin(
        &self,
        _args: &[String],
        _stdin: &[u8],
        _timeout: Duration,
    ) -> Result<CommandOutput, String> {
        Err("never stdin".into())
    }
}

impl Fake {
    fn run_until_cancelled(&self, args: &[String], cancel: &Cancel) -> Result<CommandOutput, String> {
        if args.first().map(|arg| arg == "--list").unwrap_or(false) {
            let text = if args.contains(&"--running".to_string()) {
                if self.exec_runs() > 0 && self.0.after.get() == "cancel" {
                    cancel.cancel();
                } else if self.exec_runs() > 0 && self.0.after.get() == "unreadable" {
                    return Err("unreadable list".into());
                }
                self.0.running_list.borrow().join("\n")
            } else {
                match self.0.quiet_list.borrow().clone() {
                    Some(text) => text,
                    None => return Err("unreadable list".into()),
                }
            };
            return Ok(CommandOutput {
                exit_code: Some(i32::from(text == "failed")),
                stdout: text.into_bytes(),
                stderr: vec![],
                timed_out: false,
                truncated: false,
            });
        }
        let answer = self
            .0
            .behaviors
            .borrow_mut()
            .pop_front()
            .unwrap_or(ScriptAnswer::Real);
        let plain = |exit_code: Option<i32>, stdout: &str| CommandOutput {
            exit_code,
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
            timed_out: false,
            truncated: false,
        };
        Ok(match answer {
            ScriptAnswer::Real => {
                let exec = args.iter().position(|arg| arg == "--exec").expect("--exec");
                // args: -d NAME --exec /bin/sh -c SCRIPT sh BUDGET ID...
                // The machine-wide folders are invented too: nothing installed here counts.
                let root = self.0.base.join("root").display().to_string();
                let mut script = args[exec + 3].clone();
                for dir in ["/opt/", "/usr/local/", "/snap/", "/home/linuxbrew/", "/usr/share/fonts"] {
                    script = script.replace(dir, &format!("{root}{dir}"));
                }
                let script = script.replace("/usr/bin /bin ", &format!("{root}/usr/bin "));
                let ids = args[exec + 6..].to_vec();
                let out = Command::new("/bin/sh")
                    .arg("-c")
                    .arg(script)
                    .arg("sh")
                    .arg(&args[exec + 5]) // the budget seconds
                    .args(ids)
                    .env("HOME", self.home())
                    .env("PATH", format!("{}:/usr/bin:/bin", self.bin().display()))
                    .env("WSL_DISTRO_NAME", self.0.name)
                    .env("WWM_LOGIN_PATH", self.bin().display().to_string())
                    .output()
                    .expect("the real script must run under /bin/sh");
                CommandOutput {
                    exit_code: out.status.code(),
                    stdout: out.stdout,
                    stderr: out.stderr,
                    timed_out: false,
                    truncated: false,
                }
            }
            ScriptAnswer::Says(text) => plain(Some(0), text),
            ScriptAnswer::TimedOut => CommandOutput {
                exit_code: None,
                stdout: vec![],
                stderr: vec![],
                timed_out: true,
                truncated: false,
            },
            ScriptAnswer::Truncated => {
                let mut out = plain(Some(0), "where\tgit\t/usr/bin/git\nWWM-END\t");
                out.truncated = true;
                out
            }
            ScriptAnswer::Fails(code) => plain(Some(code), ""),
            ScriptAnswer::UntilCancel => {
                while !cancel.is_cancelled() {
                    thread::sleep(Duration::from_millis(2));
                }
                plain(None, "partial")
            }
        })
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| id.to_string()).collect()
}

fn analyse(fake: &Fake, wanted: &[&str], allow_start: bool) -> Result<analysis::Analysis, StoreError> {
    analyse_with(fake, wanted, allow_start, Limits::default())
}

fn analyse_with(
    fake: &Fake,
    wanted: &[&str],
    allow_start: bool,
    limits: Limits,
) -> Result<analysis::Analysis, StoreError> {
    analysis::analyse(fake, fake.guid(), &ids(wanted), allow_start, limits, &Cancel::default())
}
