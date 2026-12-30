//! The visible-console install run (T5b; rules J4-J11, L115-L116).
//!
//! Two layers are tested:
//! - the flow (`install_run::run`) against a simulated `Host` that answers the analysis and
//!   preview scripts with canned facts (their real runs are covered in `install.rs`), and
//!   records the arguments that reach the console;
//! - the REAL constant `INSTALL_SCRIPT`, run through the real `/bin/sh` with stand-ins for
//!   `sudo`, `apt-get` and `id` in a private PATH. Every stand-in answer is copied from real
//!   tools or real behaviour on this machine (apt 3.2: the man page promises exit 0 or 100;
//!   a held or unopenable lock was observed here as exit 100, `E: Could not get lock ...`).
//!   The one thing this machine cannot show is apt being told "no" at its prompt (the user
//!   here is not root, so the prompt is never reached): apt prints `Abort.` and, per the man
//!   page, exits 100. The script never relies on the exact value: any non-zero install exit
//!   lands in its `install failed or answered no` code, and the fresh analysis decides (J9).
//!
//! Nothing here installs, updates or removes anything: the stand-in PATH holds ONLY the
//! stand-in folder (asserted in every script test), so the real apt of this machine
//! (Ubuntu-26.04/DevTop) is never visible, never asked. No sudo, no `apt update`.
#![cfg(unix)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use win_wsl_manager_engine::analysis::{self, Limits};
use win_wsl_manager_engine::apply::Cancel;
use win_wsl_manager_engine::host::{Host, Registered, RealHost};
use win_wsl_manager_engine::install_run::{self, InstallResult, Reason, ToolOutcome};
use win_wsl_manager_engine::{install, store::StoreError};
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID: &str = "55555555-5555-5555-5555-555555555555";
const NAME: &str = "RunTest";
const LANG: &str = "en";

/// What the NEXT script run answers. The fake never runs real scripts: it answers with
/// canned facts in the exact formats `analysis::parse_facts` and
/// `install::parse_answer` accept.
enum Stage {
    /// The preview script run cancels: the console must never open (J10).
    CancelDuringPreview,
    RealPreview,
}

/// Which analysis answer the fake gives (there is one before and one after the install).
#[derive(Clone)]
enum AnalysisMode {
    /// Every asked tool is missing (shell ok, `none` fact): the preview then offers them.
    MissingAll,
    /// Every asked tool was installed meanwhile (in PATH, with a version): the fresh
    /// analysis after the install calls it ready (J9).
    ReadyAll,
    /// Only the named tool is missing; every other asked tool was ready beforehand.
    Only(String),
    /// The analysis cannot answer at all (after the install, R2).
    Error,
    /// Cancels the analysis that is running (after the install, R2).
    CancelDuringAnalysis,
}

struct Inner {
    guid: String,
    name: String,
    registry: RefCell<Vec<Registered>>,
    /// One answer per analysis run (the preview asks once, the fresh analysis after the
    /// install asks again); an empty queue answers `MissingAll`.
    analysis: RefCell<VecDeque<AnalysisMode>>,
    preview_flags: RefCell<(bool, bool, bool, bool, bool, bool)>,
    // (aptget, aptcache, offlist, offers, extrathird, simfail)
    preview_root: Cell<bool>,
    preview_sudo: Cell<bool>,
    sim_line: RefCell<Option<String>>,
    sim_absent: Cell<bool>,
    /// Packages the preview answers `third` for (proof not to come from the archive).
    third_for: RefCell<Vec<String>>,
    console: RefCell<Vec<Vec<String>>>,
    console_exit: Cell<Option<Option<i32>>>,
    stage: RefCell<VecDeque<Stage>>,
}

#[derive(Clone)]
struct Fake(Rc<Inner>);

/// Removes the fake tree when the test ends.
struct FakeTemp(PathBuf);
impl Drop for FakeTemp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The one tool every flow test installs: a plain archive package.
const TOOL: &str = "jq";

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
        Ok(self.0.registry.borrow().clone())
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
    /// Records the arguments that reached the console, then answers as the test chose.
    fn run_console(&self, args: &[String]) -> Result<CommandOutput, String> {
        self.0.console.borrow_mut().push(args.to_vec());
        let code = self.0.console_exit.get();
        Ok(CommandOutput {
            exit_code: code.flatten(),
            stdout: vec![],
            stderr: vec![],
            timed_out: false,
            truncated: false,
        })
    }
}

impl Fake {
    fn run_until_cancelled(&self, args: &[String], cancel: &Cancel) -> Result<CommandOutput, String> {
        if args.first().map(|arg| arg == "--list").unwrap_or(false) {
            let may_fail = args.contains(&"--running".to_string());
            let text = if may_fail {
                self.0.name.clone()
            } else {
                format!("{}\n", self.0.name)
            };
            return Ok(plain(Some(0), &text));
        }
        let cpos = args.iter().position(|arg| arg == "-c").expect("-c");
        let script = &args[cpos + 1];
        // After the script: "sh", then the budget and ids (analysis) or the packages (preview).
        let rest = &args[cpos + 2..];
        if script == &analysis::ANALYSIS_SCRIPT {
            // rest = ["sh", budget, ids...]
            let asked: Vec<String> = rest.iter().skip(2).cloned().collect();
            let mode = self.0.analysis.borrow_mut().pop_front().unwrap_or(AnalysisMode::MissingAll);
            match &mode {
                AnalysisMode::Error => return Err("the analysis cannot answer".into()),
                AnalysisMode::CancelDuringAnalysis => {
                    cancel.cancel();
                    return Ok(plain(Some(0), ""));
                }
                _ => {}
            }
            let mut lines = vec!["user\t-\t1000".to_string(), "shell\t-\tok".to_string()];
            for id in &asked {
                let missing = match &mode {
                    AnalysisMode::MissingAll => true,
                    AnalysisMode::Only(only) => id == only,
                    _ => false,
                };
                if missing {
                    lines.push(format!("none\t{id}\t-"));
                } else {
                    lines.push(format!("where\t{id}\t-"));
                    lines.push(format!("apt\t{id}\ty"));
                    lines.push(format!("ver\t{id}\t1.2.3"));
                }
            }
            lines.push(format!("WWM-END\t{}", lines.len()));
            return Ok(plain(Some(0), &lines.join("\n")));
        }
        if script == &install::PREVIEW_SCRIPT {
            // rest = ["sh", packages...]
            let asked: Vec<String> = rest.iter().skip(1).cloned().collect();
            if matches!(self.0.stage.borrow().front(), Some(Stage::CancelDuringPreview)) {
                cancel.cancel();
                return Ok(plain(Some(0), ""));
            }
            let (aptget, aptcache, offlist, offers, extrathird, simfail) = *self.0.preview_flags.borrow();
            let mut lines = vec![
                format!("aptget\t{}", aptget as u8),
                format!("aptcache\t{}", aptcache as u8),
                format!("root\t{}", self.0.preview_root.get() as u8),
                format!("sudo\t{}", self.0.preview_sudo.get() as u8),
                format!("offlist\t{}", offlist as u8),
            ];
            if offers {
                for package in &asked {
                    if self.0.third_for.borrow().contains(package) {
                        lines.push(format!("third\t{package}"));
                    } else {
                        lines.push(format!("offer\t{package}\t{package}\t1.0-1"));
                    }
                }
            }
            if !self.0.sim_absent.get() {
                if let Some(line) = self.0.sim_line.borrow().clone() {
                    lines.push(line);
                } else {
                    lines.push(format!("sim\t{}\t0\t0\t0", asked.len()));
                }
            }
            if extrathird {
                lines.push("extrathird".to_string());
            }
            if simfail {
                lines.push("simfail".to_string());
            }
            lines.push(format!("WWM-END\t{}", lines.len()));
            let text = lines.join("\n");
            return Ok(plain(Some(0), &text));
        }
        Err(format!("unexpected script run: {}", script))
    }
}

fn plain(exit_code: Option<i32>, stdout: &str) -> CommandOutput {
    CommandOutput {
        exit_code,
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
        timed_out: false,
        truncated: false,
    }
}

/// The private stand-in folder for the real-script tests: ONLY `sudo`, `apt-get`,
/// `apt-cache` and `id` exist in it, and every test asserts the PATH given to the script is
/// exactly this folder, so the real apt of this machine is never visible or asked. The apt
/// lists folder and dpkg status are isolated in the same private tree.
struct ScriptBox {
    bin: PathBuf,
    lists: PathBuf,
    dpkg_status: PathBuf,
}

/// One run of the real INSTALL_SCRIPT: exit code and captured texts.
struct ScriptOut {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// `sudo` stand-in: logs its command line, denies when the test says so (real wrong-password
/// exit: 1, `sudo: N incorrect password attempts`), otherwise runs the command, which the
/// stand-in PATH resolves to the apt-get stand-in.
const SUDO_STANDIN: &str = r##"#!/bin/sh
if [ "$1" = "-v" ]; then
  printf '%s\n' "-v" >> "$WWM_SUDO_LOG"
else
  if [ "$1" = "/bin/sh" ] && [ "$2" = "-c" ]; then
    (
      shift 3
      printf '%s\n' "/bin/sh -c BODY $*" >> "$WWM_SUDO_LOG"
    )
  else
    printf '%s\n' "$*" >> "$WWM_SUDO_LOG"
  fi
fi
case "${WWM_SUDO_MODE:-ok}" in
  deny)
    printf 'sudo: 3 incorrect password attempts\n' >&2
    exit 1 ;;
  refused)
    printf 'sudo: user is not in the sudoers file.  This incident will be reported.\n' >&2
    exit 1 ;;
  no-shell)
    if [ "$1" = "/bin/sh" ]; then
      printf 'sudo: a password is required\n' >&2
      exit 1
    fi ;;
  shell-broken)
    if [ "$1" = "/bin/sh" ]; then
      exit 2
    fi ;;
esac
if [ "$1" = "-v" ]; then
  exit 0
fi
export WWM_PRIVILEGED=1
exec "$@"
"##;

/// `apt-get` stand-in: logs its command line; a mode fails only the named step with apt's
/// real exit code (100, man apt-get) and messages copied from this machine's apt 3.2. The
/// `indextargets` blocks and `Inst` lines are faithful to real apt 3.2 output.
const APT_GET_STANDIN: &str = r##"#!/bin/sh
cmd=$1
printf '%s\n' "apt-get $*" >> "$WWM_APT_LOG"
ctx=unprivileged
if [ -n "${WWM_PRIVILEGED:-}" ] || [ "${WWM_TEST_UID:-1000}" = 0 ]; then ctx=privileged; fi
printf '%s\n' "apt-get $* $ctx" >> "$WWM_CONTEXT_LOG"
here=${0%/*}
case "${WWM_APT_MODE:-ok}" in
  update-fail) if [ "$cmd" = update ]; then
    printf 'E: Failed to fetch http://archive.ubuntu.com/ubuntu/dists/resolute/InRelease Temporary failure resolving\n' >&2
    exit 100
  fi ;;
  install-no) if [ "$cmd" = install ]; then
    printf 'Abort.\n'
    exit 100
  fi ;;
esac
if [ "$cmd" = indextargets ]; then
  [ -f "$here/index-fail" ] && exit 100
  printf 'MetaKey: main/binary-amd64/Packages\nShortDesc: Packages\n'
  printf 'Description: http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n'
  printf 'URI: http://archive.ubuntu.com/ubuntu/dists/resolute/main/binary-amd64/Packages\n'
  printf 'Filename: /var/lib/apt/lists/archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages\n'
  printf 'Origin: Ubuntu\nSuite: resolute\nTrusted: yes\nArchitecture: amd64\n\n'
  printf 'MetaKey: stable/binary-amd64/Packages\nShortDesc: Packages\n'
  printf 'Description: https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n'
  printf 'URI: https://download.docker.com/linux/ubuntu/dists/resolute/stable/binary-amd64/Packages\n'
  printf 'Filename: /var/lib/apt/lists/download.docker.com_linux_ubuntu_dists_resolute_stable_binary-amd64_Packages\n'
  printf 'Origin: Docker\nLabel: Docker CE\nSuite: resolute\nTrusted: yes\nArchitecture: amd64\n\n'
  exit 0
fi
if [ "$cmd" = "-s" ]; then
  shift
  [ "$1" = install ] || exit 100
  shift
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --no-remove|--) shift ;;
      *) break ;;
    esac
  done
  printf 'NOTE: This is only a simulation!\n'
  ## Without LC_ALL=C the real apt answers in the user's language.
  [ "$LC_ALL" = C ] || exit 100
  mode=${WWM_APT_MODE:-ok}
  ## Copied from the real apt 3.2.1 under --no-remove: exit 100 and no `Remv` line.
  if [ "$mode" = sim-remove ]; then
    printf 'The following packages will be REMOVED:\n  otherpkg\n'
    printf 'E: Packages need to be removed but remove is disabled.\n' >&2
    exit 100
  fi
  if [ "$mode" = sim-downgrade ]; then
    printf 'The following packages will be DOWNGRADED:\n  libdep\n'
    printf 'Inst libdep [2.0-1] (1.0-1 Ubuntu:26.04/resolute [amd64])\n'
    printf '0 upgraded, 0 newly installed, 0 to remove and 1 downgraded.\n'
    exit 0
  fi
  if [ "$mode" = missing-version ]; then
    printf "E: Version '1.0-1' for 'jq' was not found\n" >&2
    exit 100
  fi
  count=0
  if [ "$mode" = split-context ]; then
    if [ -n "${WWM_PRIVILEGED:-}" ] || [ "${WWM_TEST_UID:-1000}" = 0 ]; then
      printf 'Inst libdep (2.0-1 Docker CE:resolute [amd64])\n'
      printf 'Conf libdep (2.0-1)\n'
    else
      printf 'Inst libdep (2.0-1 Ubuntu:26.04/resolute [amd64])\n'
      printf 'Conf libdep (2.0-1)\n'
    fi
    count=1
  fi
  if [ "$mode" = vendor-dep ]; then
    printf 'Inst libvendordep (2.0-1 Docker CE:resolute [amd64])\n'
    printf 'Conf libvendordep (2.0-1)\n'
    count=1
  fi
  for spec in "$@"; do
    pkg=${spec%%=*}
    ver=${spec#*=}
    [ "$ver" = "$spec" ] && ver=1.0-1
    printf 'Inst %s (%s Ubuntu:26.04/resolute [amd64])\n' "$pkg" "$ver"
    printf 'Conf %s (%s)\n' "$pkg" "$ver"
    count=$((count + 1))
  done
  printf '0 upgraded, %s newly installed, 0 to remove and 23 not upgraded.\n' "$count"
  exit 0
fi
exit 0
"##;

/// `apt-cache` stand-in: logs its argv and prints faithful policy output. A per-package
/// `policy-<name>.txt` lets a test shape the sources for that exact version; `cache-fail`
/// makes the read fail closed. No external tool is used, so the private PATH stays closed.
const APT_CACHE_STANDIN: &str = r##"#!/bin/sh
printf '%s\n' "apt-cache $*" >> "$WWM_APT_LOG"
ctx=unprivileged
if [ -n "${WWM_PRIVILEGED:-}" ] || [ "${WWM_TEST_UID:-1000}" = 0 ]; then ctx=privileged; fi
printf '%s\n' "apt-cache $* $ctx" >> "$WWM_CONTEXT_LOG"
cmd=$1; shift
here=${0%/*}
if [ -f "$here/cache-fail" ]; then
  printf 'E: Unable to read package cache\n' >&2
  exit 100
fi
if [ "$cmd" = policy ]; then
  [ "$1" = -- ] && shift
  for pkg in "$@"; do
    if [ -f "$here/policy-$pkg.txt" ]; then
      while IFS= read -r line; do printf '%s\n' "$line"; done < "$here/policy-$pkg.txt"
    elif [ "$pkg" = libdep ] && [ "${WWM_APT_MODE:-}" = split-context ]; then
      if [ -n "${WWM_PRIVILEGED:-}" ] || [ "${WWM_TEST_UID:-1000}" = 0 ]; then
        printf 'libdep:\n  Installed: (none)\n  Candidate: 2.0-1\n  Version table:\n     2.0-1 500\n        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n'
      else
        printf 'libdep:\n  Installed: (none)\n  Candidate: 2.0-1\n  Version table:\n     2.0-1 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n'
      fi
    else
      printf '%s:\n  Installed: (none)\n  Candidate: 1.0-1\n  Version table:\n     1.0-1 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n' "$pkg"
    fi
  done
fi
exit 0
"##;

/// Removes the stand-in tree when the test ends.
impl Drop for ScriptBox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.bin);
    }
}

impl ScriptBox {
    fn new() -> Self {
        let seq = FAKE_SEQ.fetch_add(1, Ordering::SeqCst);
        let bin = std::env::temp_dir().join(format!("wwm-install-run-sh-{}-{seq}", std::process::id()));
        fs::create_dir_all(&bin).unwrap();
        let lists = bin.join("lists");
        fs::create_dir_all(&lists).unwrap();
        fs::write(
            lists.join("archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages"),
            "",
        )
        .unwrap();
        let dpkg_status = bin.join("isolated-dpkg-status");
        fs::write(&dpkg_status, "Package: jq\nStatus: deinstall ok config-files\n").unwrap();
        let box_ = ScriptBox { bin, lists, dpkg_status };
        // `id -u`: copied from the real coreutils answer on this machine (`1000`).
        box_.stand_in("id", "#!/bin/sh\nprintf '%s\\n' \"${WWM_TEST_UID:-1000}\"\n");
        // `sudo`: a wrong password is the real sudo exit (1, `sudo: N incorrect password
        // attempts` on stderr); otherwise sudo runs the command it was given.
        box_.stand_in("sudo", SUDO_STANDIN);
        // `apt-get`: exit codes and texts copied from real behaviour (man apt-get: exit 0
        // or 100; a lock problem was observed here as 100; a declined prompt prints
        // `Abort.`). A mode fails only the named step, like reality would.
        box_.stand_in("apt-get", APT_GET_STANDIN);
        // `apt-cache`: policy answers copied from real apt 3.2, no external command.
        box_.stand_in("apt-cache", APT_CACHE_STANDIN);
        box_
    }

    /// Replaces the policy answer for one package with faithful apt-cache output.
    fn write_policy(&self, package: &str, text: &str) {
        fs::write(self.bin.join(format!("policy-{package}.txt")), text).unwrap();
    }

    fn fail_cache(&self) {
        fs::write(self.bin.join("cache-fail"), "").unwrap();
    }

    fn fail_index(&self) {
        fs::write(self.bin.join("index-fail"), "").unwrap();
    }

    fn dpkg_status(&self) -> String {
        fs::read_to_string(&self.dpkg_status).unwrap()
    }

    fn stand_in(&self, name: &str, body: &str) {
        let path = self.bin.join(name);
        fs::write(&path, body).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
    }

    /// Runs the real script with the real /bin/sh and ONLY the stand-ins on its PATH
    /// (asserted here: the hard rule of this task). `sudo_mode`/`apt_mode` choose the
    /// stand-in answers; `no_sudo` removes the sudo stand-in and puts it back afterwards.
    fn run(&self, lang: &str, packages: &[&str], uid: &str, sudo_mode: &str, apt_mode: &str, no_sudo: bool) -> ScriptOut {
        let path = self.bin.display().to_string();
        assert!(!path.contains("/usr/bin") && !path.contains(":/bin:"), "PATH must hold only the stand-ins: {path}");
        if no_sudo {
            fs::remove_file(self.bin.join("sudo")).unwrap();
        }
        let sudo_log = self.bin.join("sudo.log");
        let apt_log = self.bin.join("apt.log");
        let context_log = self.bin.join("context.log");
        let _ = fs::remove_file(&sudo_log);
        let _ = fs::remove_file(&apt_log);
        let _ = fs::remove_file(&context_log);
        let script = install_run::INSTALL_SCRIPT.replace(
            "/var/lib/apt/lists",
            &self.lists.display().to_string(),
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(&script).arg("sh").arg(lang);
        for package in packages {
            cmd.arg(package);
        }
        let out = cmd
            .env("PATH", &path)
            .env("WWM_TEST_UID", uid)
            .env("WWM_SUDO_LOG", &sudo_log)
            .env("WWM_APT_LOG", &apt_log)
            .env("WWM_CONTEXT_LOG", &context_log)
            .env("WWM_SUDO_MODE", sudo_mode)
            .env("WWM_APT_MODE", apt_mode)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("the real script must run under /bin/sh");
        if no_sudo {
            self.stand_in("sudo", SUDO_STANDIN);
        }
        ScriptOut {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn logged(&self, name: &str) -> Vec<Vec<String>> {
        match fs::read_to_string(self.bin.join(name)) {
            Ok(text) => text
                .lines()
                .map(|line| line.split_whitespace().map(|word| word.to_string()).collect())
                .collect(),
            Err(_) => vec![],
        }
    }

    fn sudo_calls(&self) -> Vec<Vec<String>> {
        self.logged("sudo.log")
    }

    fn apt_calls(&self) -> Vec<Vec<String>> {
        self.logged("apt.log")
    }

    fn apt_contexts(&self) -> Vec<Vec<String>> {
        self.logged("context.log")
    }
}

impl Fake {
    fn new() -> (FakeTemp, Fake) {
        let seq = FAKE_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("wwm-install-run-{}-{seq}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let fake = Fake(Rc::new(Inner {
            guid: GUID.into(),
            name: NAME.into(),
            registry: RefCell::new(vec![Registered { guid: GUID.into(), name: NAME.into() }]),
            analysis: RefCell::new(VecDeque::from([AnalysisMode::MissingAll, AnalysisMode::MissingAll])),
            preview_flags: RefCell::new((true, true, true, true, false, false)),
            preview_root: Cell::new(false),
            preview_sudo: Cell::new(true),
            sim_line: RefCell::new(None),
            sim_absent: Cell::new(false),
            third_for: RefCell::new(vec![]),
            console: RefCell::new(vec![]),
            console_exit: Cell::new(Some(Some(0))),
            stage: RefCell::new(VecDeque::from([Stage::RealPreview])),
        }));
        (FakeTemp(base), fake)
    }

    fn set_registry(&self, entries: &[(&str, &str)]) {
        *self.0.registry.borrow_mut() = entries
            .iter()
            .map(|(guid, name)| Registered { guid: (*guid).into(), name: (*name).into() })
            .collect();
    }

    /// One mode per analysis run: the preview's and the fresh one after the install (J9).
    fn set_analyses(&self, modes: Vec<AnalysisMode>) {
        *self.0.analysis.borrow_mut() = modes.into();
    }

    fn set_preview(&self, aptget: bool, aptcache: bool, offlist: bool, offers: bool, extrathird: bool, simfail: bool) {
        *self.0.preview_flags.borrow_mut() = (aptget, aptcache, offlist, offers, extrathird, simfail);
    }

    fn set_sim(&self, line: &str) {
        *self.0.sim_line.borrow_mut() = Some(line.into());
        self.0.sim_absent.set(false);
    }

    /// No simulation fact at all (with simfail: the preview says simulation-failed, K7).
    fn set_sim_absent(&self) {
        self.0.sim_absent.set(true);
    }

    /// The preview answers `third` (not offered) for these packages.
    fn set_third_for(&self, packages: &[&str]) {
        *self.0.third_for.borrow_mut() = packages.iter().map(|p| (*p).to_string()).collect();
    }

    fn set_user(&self, root: bool, sudo: bool) {
        self.0.preview_root.set(root);
        self.0.preview_sudo.set(sudo);
    }

    fn set_console_exit(&self, code: Option<Option<i32>>) {
        self.0.console_exit.set(code);
    }

    fn cancel_during_preview(&self) {
        *self.0.stage.borrow_mut() = VecDeque::from([Stage::CancelDuringPreview]);
    }

    fn console_runs(&self) -> Vec<Vec<String>> {
        self.0.console.borrow().clone()
    }

    fn guid(&self) -> &str {
        &self.0.guid
    }
}

static FAKE_SEQ: AtomicUsize = AtomicUsize::new(0);

/// The flow under test with the page's language and the default limits.
fn run_ok(fake: &Fake, wanted: &[&str]) -> Result<InstallResult, StoreError> {
    run_lang(fake, LANG, wanted)
}

fn run_lang(fake: &Fake, lang: &str, wanted: &[&str]) -> Result<InstallResult, StoreError> {
    install_run::run(
        fake,
        &preview_id(fake, wanted),
        fake.guid(),
        &ids(wanted),
        lang,
        true,
        Limits::default(),
        &Cancel::default(),
    )
}

/// A fresh preview, only to learn its id for `run` (J8: the id comes from the page). The
/// fake's analysis queue is left exactly as it was, so the test's `set_analyses` call
/// controls the run's own two analyses. The same ids as the run's, or the id mismatches.
fn preview_id(fake: &Fake, wanted: &[&str]) -> String {
    let before: Vec<AnalysisMode> = fake.0.analysis.borrow().iter().cloned().collect();
    let id = install::preview(fake, fake.guid(), &ids(wanted), true, Limits::default(), &Cancel::default())
        .expect("the preview of a healthy distro answers")
        .id;
    *fake.0.analysis.borrow_mut() = before.into();
    id
}

// ---- The flow against the fake host: refusals before the console opens (J5, J8, J10). ----

/// The run refuses everything the fresh preview does not repeat exactly (J8).
#[test]
fn stale_id_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    let error = install_run::run(&fake, "other-id", fake.guid(), &ids(&[TOOL]), LANG, true, Limits::default(), &Cancel::default())
        .expect_err("a stale id must refuse");
    assert_eq!(error.code, "preview-stale");
    assert!(fake.console_runs().is_empty());
}

#[test]
fn changed_guid_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    let pid = preview_id(&fake, &[TOOL]);
    fake.set_registry(&[("99999999-9999-9999-9999-999999999999", NAME)]);
    let error = install_run::run(&fake, &pid, fake.guid(), &ids(&[TOOL]), LANG, true, Limits::default(), &Cancel::default())
        .expect_err("a GUID that is no longer registered must refuse");
    assert_eq!(error.code, "unknown-distro");
    assert!(fake.console_runs().is_empty());
}

#[test]
fn renamed_distro_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    let pid = preview_id(&fake, &[TOOL]);
    fake.set_registry(&[(GUID, "Renamed")]);
    let error = install_run::run(&fake, &pid, fake.guid(), &ids(&[TOOL]), LANG, true, Limits::default(), &Cancel::default())
        .expect_err("a renamed distro must refuse");
    assert_eq!(error.code, "distro-changed");
    assert!(fake.console_runs().is_empty());
}

/// J5: no sudo and not root is refused with words BEFORE the window opens.
#[test]
fn no_sudo_and_not_root_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_user(false, false);
    let error = run_ok(&fake, &[TOOL]).expect_err("without root and sudo the run must refuse");
    assert_eq!(error.code, "no-privileges");
    assert!(fake.console_runs().is_empty());
}

/// J5: the default user root needs no sudo, so the run goes on.
#[test]
fn root_without_sudo_is_allowed_and_opens_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_user(true, false);
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    let result = run_ok(&fake, &[TOOL]).expect("root installs without sudo");
    assert_eq!(fake.console_runs().len(), 1);
    assert_eq!(result.reason, Reason::Done);
}

/// A real downgrade in the preview refuses too, through the whole path.
#[test]
fn downgrade_reported_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_sim("sim\t1\t0\t1\t0");
    let error = run_ok(&fake, &[TOOL]).expect_err("a downgrade must refuse");
    assert_eq!(error.code, "would-downgrade");
    assert!(fake.console_runs().is_empty());
}

/// The preview's own proofs refuse the run before the console opens (J8, K5/K7).
#[test]
fn removal_reported_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_sim("sim\t1\t0\t0\t1");
    let error = run_ok(&fake, &[TOOL]).expect_err("a removal must refuse");
    assert_eq!(error.code, "removal-reported");
    assert!(fake.console_runs().is_empty());
}

#[test]
fn failed_simulation_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_preview(true, true, true, true, false, true);
    fake.set_sim_absent();
    let error = run_ok(&fake, &[TOOL]).expect_err("a failed simulation must refuse");
    assert_eq!(error.code, "simulation-failed");
    assert!(fake.console_runs().is_empty());
}

#[test]
fn third_party_extras_refuse_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_preview(true, true, true, true, true, false);
    let error = run_ok(&fake, &[TOOL]).expect_err("third-party extras must refuse");
    assert_eq!(error.code, "extra-third-party");
    assert!(fake.console_runs().is_empty());
}

#[test]
fn nothing_offered_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::ReadyAll, AnalysisMode::ReadyAll]);
    let error = run_ok(&fake, &[TOOL]).expect_err("with nothing offered the run must refuse");
    assert_eq!(error.code, "nothing-offered");
    assert!(fake.console_runs().is_empty());
}

/// J10: cancel is honoured only before the console opens — here during the preview.
#[test]
fn cancel_before_the_console_refuses_without_opening_it() {
    let (_temp, fake) = Fake::new();
    let pid = preview_id(&fake, &[TOOL]);
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    fake.cancel_during_preview();
    let error = install_run::run(&fake, &pid, fake.guid(), &ids(&[TOOL]), LANG, true, Limits::default(), &Cancel::default())
        .expect_err("a cancelled run must refuse");
    assert_eq!(error.code, "cancelled");
    assert!(fake.console_runs().is_empty());
}

/// The language travels to the script, so it is checked before anything runs.
#[test]
fn bad_language_refuses_without_opening_the_console() {
    let (_temp, fake) = Fake::new();
    let error = run_lang(&fake, "fr", &[TOOL]).expect_err("only es or en are languages");
    assert_eq!(error.code, "bad-language");
    assert!(fake.console_runs().is_empty());
}

// ---- The flow: the console opens, and the fresh analysis decides (J9). ----

/// The exact arguments that reach the console, and a done run whose fresh analysis finds
/// the tool installed.
#[test]
fn done_run_opens_the_console_and_reports_installed() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    let result = run_ok(&fake, &[TOOL]).expect("a healthy run finishes");
    let expected: Vec<String> = vec![
        "-d".into(),
        NAME.into(),
        "--cd".into(),
        "/".into(),
        "--exec".into(),
        "/bin/sh".into(),
        "-c".into(),
        install_run::INSTALL_SCRIPT.into(),
        "sh".into(),
        "en".into(),
        // The exact previewed version: no other source, version or similar name can come in.
        format!("{TOOL}=1.0-1"),
    ];
    assert_eq!(fake.console_runs(), vec![expected]);
    assert_eq!(result.guid, GUID);
    assert_eq!(result.name, NAME);
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.reason, Reason::Done);
    assert_eq!(result.tools.len(), 1);
    assert_eq!(result.tools[0].id, TOOL);
    assert_eq!(result.tools[0].outcome, ToolOutcome::Installed);
}

/// J9: an exit 0 never means installed by itself — the tool can still be missing.
#[test]
fn exit_zero_but_still_missing_reports_still_missing() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    let result = run_ok(&fake, &[TOOL]).expect("the run still finishes");
    assert_eq!(result.reason, Reason::Done);
    assert_eq!(result.tools[0].outcome, ToolOutcome::StillMissing);
}

/// The user installed the tool meanwhile: the fresh analysis says installed (J9).
#[test]
fn tool_installed_in_the_meantime_reports_installed() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    let result = run_ok(&fake, &[TOOL]).expect("the run finishes");
    assert_eq!(result.tools[0].outcome, ToolOutcome::Installed);
}

/// A non-zero exit only explains why; the fresh analysis still decides (J9).
#[test]
fn non_zero_but_installed_reports_installed_with_its_reason() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    fake.set_console_exit(Some(Some(12)));
    let result = run_ok(&fake, &[TOOL]).expect("the run finishes");
    assert_eq!(result.exit_code, Some(12));
    assert_eq!(result.reason, Reason::NotFinished);
    assert_eq!(result.tools[0].outcome, ToolOutcome::Installed);
}

/// The window was closed: no exit code, and the analysis still runs (J9, J11).
#[test]
fn closed_window_reports_closed_window() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    fake.set_console_exit(None);
    let result = run_ok(&fake, &[TOOL]).expect("a closed window is still a result");
    assert_eq!(result.exit_code, None);
    assert_eq!(result.reason, Reason::ClosedWindow);
    assert_eq!(result.tools[0].outcome, ToolOutcome::StillMissing);
}

/// The interrupted run gets its own reason (L123 R4-002): the script's exit 14 means the
/// privileged shell was cut, so how far it got is not known — never `unknown`.
#[test]
fn interrupted_exit_has_its_own_reason() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    fake.set_console_exit(Some(Some(14)));
    let result = run_ok(&fake, &[TOOL]).expect("an interrupted run is still a result");
    assert_eq!(result.reason, Reason::Interrupted);
    assert_eq!(result.reason.as_str(), "interrupted");
    assert!(result.to_json().contains("\"reason\":\"interrupted\""));
}

/// The script's own codes map to the small fixed set of reasons.
#[test]
fn exit_codes_map_to_the_fixed_reasons() {
    for (code, reason) in [(10, Reason::NoPrivileges), (11, Reason::UpdateFailed), (99, Reason::Unknown)] {
        let (_temp, fake) = Fake::new();
        fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
        fake.set_console_exit(Some(Some(code)));
        let result = run_ok(&fake, &[TOOL]).expect("every code is still a result");
        assert_eq!(result.reason, reason, "code {code} must map to {reason:?}");
    }
}

/// The page reads JSON without paths or raw text (E2).
#[test]
fn result_json_carries_no_paths() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    let result = run_ok(&fake, &[TOOL]).expect("a healthy run finishes");
    let json = result.to_json();
    assert!(json.contains("\"reason\":\"done\""), "{json}");
    assert!(json.contains("\"outcome\":\"installed\""), "{json}");
    assert!(json.contains("\"id\":\"jq\""), "{json}");
    assert!(!json.contains('/'), "no paths in {json}");
    assert!(!json.contains('\\'), "no windows paths in {json}");
}

/// The real host refuses to open a console outside Windows (J4): nothing can run by accident.
#[test]
fn real_host_refuses_outside_windows() {
    let host = RealHost::default();
    let error = host.run_console(&["--version".to_string()]).expect_err("no console outside Windows");
    assert!(!error.is_empty());
}

// ---- The REAL constant script, through the real /bin/sh with stand-ins only (J6). ----

/// With sudo: update, then install of ALL packages with exactly `apt-get install
/// --no-remove -- <packages>` — no -y, nothing else — and a plain heading.
#[test]
fn script_with_sudo_runs_update_then_exact_install() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL, "fd-find"], "1000", "ok", "ok", false);
    assert_eq!(out.code, Some(0), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq", "fd-find"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "jq", "fd-find"],
            vec!["apt-get", "install", "--no-remove", "--", "jq", "fd-find"]
        ]
    );
    // sudo only wraps what it must: the password check and the two apt calls.
    assert_eq!(
        box_.sudo_calls(),
        vec![
            vec!["-v"],
            vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq", "fd-find"]
        ]
    );
    assert!(out.stdout.contains("Win WSL Manager"), "heading in {}", out.stdout);
    // R5: before sudo asks, the window says what happens with the password.
    assert!(out.stdout.contains("never sees it"), "password said: {}", out.stdout);
    assert!(out.stdout.contains("may ask"), "apt may ask: {}", out.stdout);
    assert!(out.stdout.contains("Press Enter"), "the window must stay readable: {}", out.stdout);
}

/// The Spanish heading for `es` (the user's language travels as an argument).
#[test]
fn script_speaks_the_asked_language() {
    let box_ = ScriptBox::new();
    let out = box_.run("es", &[TOOL], "1000", "ok", "ok", false);
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("Win WSL Manager"), "{}", out.stdout);
    assert!(!out.stdout.contains("Press Enter"), "no English text in es: {}", out.stdout);
    assert!(out.stdout.contains("la aplicación nunca la ve"), "password said: {}", out.stdout);
}

/// J5: the default user root needs no sudo at all — the script never asks.
#[test]
fn script_as_root_uses_no_sudo() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "0", "ok", "ok", false);
    assert_eq!(out.code, Some(0), "stdout:\n{}", out.stdout);
    assert!(box_.sudo_calls().is_empty(), "root never runs sudo");
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "jq"],
            vec!["apt-get", "install", "--no-remove", "--", "jq"]
        ]
    );
}

/// Root bypass stays intact and the whole body runs as root with one effective context:
/// the privileged APT configuration's vendor dependency is seen before installing.
#[test]
fn script_as_root_uses_the_privileged_context_without_sudo() {
    let box_ = ScriptBox::new();
    let status_before = box_.dpkg_status();
    let out = box_.run(LANG, &["jq=1.0-1"], "0", "refused", "split-context", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, "");
    assert!(out.stdout.contains("The default user is root: no sudo and no password needed"), "{}", out.stdout);
    assert!(out.stdout.contains("Nothing was installed"), "{}", out.stdout);
    assert_eq!(box_.dpkg_status(), status_before);
    assert!(box_.sudo_calls().is_empty(), "root never runs sudo");
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "libdep", "jq"]
        ]
    );
    assert_eq!(
        box_.apt_contexts(),
        vec![
            vec!["apt-get", "update", "privileged"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1", "privileged"],
            vec!["apt-get", "indextargets", "privileged"],
            vec!["apt-cache", "policy", "--", "libdep", "jq", "privileged"]
        ]
    );
}

/// Failures after sudo validation are distinguished from sudo validation failures and
/// fail closed: no apt call and no fallback install as the default user.
#[test]
fn script_privileged_shell_failures_are_distinct_and_fail_closed() {
    for (mode, expected_code, message, code) in [
        ("no-shell", 10, "No privileges: sudo could not start the privileged shell", "1"),
        ("shell-broken", 14, "The installation was interrupted", "2"),
    ] {
        let box_ = ScriptBox::new();
        let out = box_.run(LANG, &["jq=1.0-1"], "1000", mode, "ok", false);
        assert_eq!(out.code, Some(expected_code), "mode {mode} stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
        assert!(out.stdout.contains(message), "mode {mode}: {}", out.stdout);
        assert!(out.stdout.contains(&format!("code {code}")), "mode {mode} keeps the launch code: {}", out.stdout);
        // Once the shell started nobody knows how far it got: never promise "nothing".
        assert_eq!(out.stdout.contains("nothing was installed"), expected_code == 10, "mode {mode}: {}", out.stdout);
        assert_eq!(out.stdout.contains("not known whether anything was installed"), expected_code == 14, "mode {mode}: {}", out.stdout);
        assert!(out.stdout.contains("Press Enter to close this window"), "mode {mode}: {}", out.stdout);
        assert!(box_.apt_calls().is_empty(), "mode {mode}: no fallback apt as default user");
        assert!(box_.apt_contexts().is_empty(), "mode {mode}");
        assert_eq!(
            box_.sudo_calls(),
            vec![
                vec!["-v"],
                vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
            ],
            "mode {mode}"
        );
    }
    // A wrong sudo password stays a distinct no-privileges failure (exit 10).
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &["jq=1.0-1"], "1000", "deny", "ok", false);
    assert_eq!(out.code, Some(10), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert!(out.stdout.contains("No privileges (wrong password or sudo refused)"), "{}", out.stdout);
    assert!(box_.apt_calls().is_empty());
}

/// J5: without sudo and not root the script refuses before any apt call.
#[test]
fn script_without_sudo_refuses_with_its_own_code() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "ok", true);
    assert_eq!(out.code, Some(10));
    assert!(box_.apt_calls().is_empty());
    assert!(out.stdout.contains("sudo"), "{}", out.stdout);
}

/// A wrong password (the real sudo exit) is told apart from apt's own failures (J9).
#[test]
fn script_with_wrong_password_refuses_before_any_apt_call() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "deny", "ok", false);
    assert_eq!(out.code, Some(10));
    assert!(out.stderr.contains("incorrect password"), "{}", out.stderr);
    assert!(box_.apt_calls().is_empty());
}

/// A failed update stops the script with its own code, before any install (J6).
#[test]
fn script_update_failure_stops_before_the_install() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "update-fail", false);
    assert_eq!(out.code, Some(11));
    assert_eq!(box_.apt_calls(), vec![vec!["apt-get", "update"]]);
    assert_eq!(
        box_.sudo_calls(),
        vec![
            vec!["-v"],
            vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq"]
        ],
        "one privileged shell, no separate sudo apt call"
    );
    assert!(out.stdout.contains("update"), "{}", out.stdout);
}

/// Answering no at apt's prompt (the real `Abort.` answer) is its own code (J9).
#[test]
fn script_install_answered_no_reports_it() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "install-no", false);
    assert_eq!(out.code, Some(12));
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "jq"],
            vec!["apt-get", "install", "--no-remove", "--", "jq"]
        ]
    );
    assert!(out.stdout.contains("Abort."), "{}", out.stdout);
}

/// Nothing asked is nothing installed: the script refuses instead of pretending success.
#[test]
fn script_without_packages_refuses() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[], "1000", "ok", "ok", false);
    assert_eq!(out.code, Some(12));
    assert!(box_.apt_calls().is_empty());
}

// ---- Parent review R1-R7: closed window code, result survival, honest tool list, notes. ----

/// R1: Windows ends a closed console or Ctrl+C with STATUS_CONTROL_C_EXIT
/// (0xC000013A = -1073741510 as i32), never None; both read as closed-window.
#[test]
fn status_control_c_exit_reads_as_closed_window() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    fake.set_console_exit(Some(Some(-1073741510)));
    let result = run_ok(&fake, &[TOOL]).expect("a closed window is still a result");
    assert_eq!(result.reason, Reason::ClosedWindow);
}

/// R2: a late cancel of the CALLER's cancel must not lose the result: the final analysis
/// runs with a fresh cancel, and even a cancelled or broken analysis returns the result
/// with every attempted tool not-checked (J10, J9).
#[test]
fn cancelled_or_broken_final_analysis_still_returns_the_result() {
    for mode in [AnalysisMode::CancelDuringAnalysis, AnalysisMode::Error] {
        let (_temp, fake) = Fake::new();
        fake.set_analyses(vec![AnalysisMode::MissingAll, mode]);
        let result = run_ok(&fake, &[TOOL]).expect("an install that happened is never lost");
        assert_eq!(result.reason, Reason::Done);
        assert_eq!(result.tools[0].outcome, ToolOutcome::NotChecked);
    }
}

/// R3: a tool that was already ready reads as `notAttempted`, never as `installed`.
#[test]
fn ready_beforehand_is_not_attempted() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::Only(TOOL.into()), AnalysisMode::ReadyAll]);
    let result = run_ok(&fake, &[TOOL, "fd"]).expect("the run finishes");
    assert_eq!(result.tools.len(), 1);
    assert_eq!(result.tools[0].id, TOOL);
    assert_eq!(result.tools[0].outcome, ToolOutcome::Installed);
    assert!(result.not_attempted.contains(&"fd".to_string()), "{:?}", result.not_attempted);
    assert!(!result.not_attempted.contains(&TOOL.to_string()));
}

/// R3: a chosen tool that the archive does not offer is named separately, and only the
/// offered packages are reported (their packages went to apt).
#[test]
fn not_offered_is_not_attempted_and_only_offered_are_reported() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    fake.set_third_for(&["fd-find"]);
    let result = run_ok(&fake, &[TOOL, "fd"]).expect("the offered tool is still installed");
    assert_eq!(result.tools.len(), 1);
    assert_eq!(result.tools[0].id, TOOL);
    assert_eq!(result.not_attempted, vec!["fd".to_string()]);
}

/// R4: the preview's notes refuse safely; `would-downgrade` gets its own code.
#[test]
fn unknown_notes_refuse_and_would_downgrade_has_its_own_code() {
    let error = install_run::refuse_notes(&["would-downgrade"]).expect_err("a downgrade must refuse");
    assert_eq!(error.code, "would-downgrade");
    let error = install_run::refuse_notes(&["something-new"]).expect_err("an unknown note must refuse");
    assert_eq!(error.code, "unknown-note");
    for (note, code) in [
        ("would-remove", "removal-reported"),
        ("simulation-failed", "simulation-failed"),
        ("extra-third-party", "extra-third-party"),
    ] {
        let error = install_run::refuse_notes(&[note]).expect_err("known notes keep refusing");
        assert_eq!(error.code, code);
    }
    assert!(install_run::refuse_notes(&[]).is_ok());
}

/// Verifier my8trxhc-2-qomc blocker A: the SAME exact version is eligible from both an
/// official and a vendor source (in either order); after the update the post-update check
/// must refuse with 13 and never reach the non-simulation install.
#[test]
fn script_stops_when_after_update_same_version_has_a_vendor_source() {
    let vendor = "        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n";
    let official = "        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n";
    for (index, sources) in [format!("{vendor}{official}"), format!("{official}{vendor}")].iter().enumerate() {
        let box_ = ScriptBox::new();
        box_.write_policy(
            "jq",
            &format!(
                "jq:\n  Installed: (none)\n  Candidate: 1.0-1\n  Version table:\n     1.0-1 500\n{sources}"
            ),
        );
        let status_before = box_.dpkg_status();
        let out = box_.run(LANG, &["jq=1.0-1"], "1000", "ok", "ok", false);
        assert_eq!(out.code, Some(13), "order {index} stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
        assert_eq!(out.stderr, "", "order {index}");
        assert!(out.stdout.contains("After updating the lists, the planned installation has changed"), "order {index}: {}", out.stdout);
        assert!(out.stdout.contains("Nothing was installed"), "order {index}: {}", out.stdout);
        assert_eq!(box_.dpkg_status(), status_before, "isolated dpkg status stays unmodified");
        assert_eq!(
            box_.apt_calls(),
            vec![
                vec!["apt-get", "update"],
                vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"],
                vec!["apt-get", "indextargets"],
                vec!["apt-cache", "policy", "--", "jq"]
            ],
            "order {index}"
        );
        assert_eq!(
            box_.sudo_calls(),
            vec![
                vec!["-v"],
                vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
            ],
            "no install under sudo, order {index}"
        );
    }
    // The user-facing message is bilingual: the Spanish form names the non-official source.
    let box_ = ScriptBox::new();
    box_.write_policy(
        "jq",
        &format!(
            "jq:\n  Installed: (none)\n  Candidate: 1.0-1\n  Version table:\n     1.0-1 500\n{vendor}{official}"
        ),
    );
    let out = box_.run("es", &["jq=1.0-1"], "1000", "ok", "ok", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, "");
    assert!(out.stdout.contains("Al actualizar las listas, la instalación prevista ha cambiado"), "{}", out.stdout);
    assert!(out.stdout.contains("origen que no es oficial"), "{}", out.stdout);
    assert!(out.stdout.contains("No se instaló nada"), "{}", out.stdout);
    assert!(!out.stdout.contains("Press Enter"), "no English text in es: {}", out.stdout);
}

/// Verifier my8trxhc-2-qomc blocker B: the official selected tool is unchanged, but the
/// simulation pulls a dependency that only a vendor source offers; exit 13 and no
/// non-simulation install.
#[test]
fn script_stops_when_after_update_pulls_a_vendor_only_dependency() {
    let box_ = ScriptBox::new();
    box_.write_policy(
        "libvendordep",
        "libvendordep:\n  Installed: (none)\n  Candidate: 2.0-1\n  Version table:\n     2.0-1 500\n        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n",
    );
    let status_before = box_.dpkg_status();
    let out = box_.run(LANG, &["jq=1.0-1"], "1000", "ok", "vendor-dep", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, "");
    assert!(out.stdout.contains("After updating the lists, the planned installation has changed"), "{}", out.stdout);
    assert!(out.stdout.contains("Nothing was installed"), "{}", out.stdout);
    assert_eq!(box_.dpkg_status(), status_before);
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "libvendordep", "jq"]
        ]
    );
    assert_eq!(
        box_.sudo_calls(),
        vec![
            vec!["-v"],
            vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
        ]
    );
}

/// Separate from blockers A and B: when the exact previewed version is gone after the
/// update, apt's own simulation fails and the script refuses with 13 without installing.
#[test]
fn script_stops_when_the_exact_version_is_missing_after_update() {
    let box_ = ScriptBox::new();
    let status_before = box_.dpkg_status();
    let out = box_.run(LANG, &["jq=1.0-1"], "1000", "ok", "missing-version", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, "");
    assert!(out.stdout.contains("After updating the lists, the planned installation has changed"), "{}", out.stdout);
    assert!(out.stdout.contains("Nothing was installed"), "{}", out.stdout);
    assert_eq!(box_.dpkg_status(), status_before);
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"]
        ],
        "no index or source classification needed when apt's simulation already failed"
    );
    assert_eq!(
        box_.sudo_calls(),
        vec![
            vec!["-v"],
            vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
        ]
    );
}

/// The source classifier is fail-closed: an unmatched source, a failed policy read, a
/// status-only version and a failed index read all refuse with 13, never install.
#[test]
fn script_stops_when_post_update_source_check_fails_closed() {
    struct Case {
        name: &'static str,
        prepare: fn(&ScriptBox),
        policy_called: bool,
    }
    let cases = [
        Case {
            name: "status-only",
            prepare: |box_| {
                box_.write_policy(
                    "jq",
                    "jq:\n  Installed: (none)\n  Candidate: 1.0-1\n  Version table:\n     1.0-1 100\n        100 /var/lib/dpkg/status\n",
                );
            },
            policy_called: true,
        },
        Case {
            name: "unmatched-source",
            prepare: |box_| {
                box_.write_policy(
                    "jq",
                    "jq:\n  Installed: (none)\n  Candidate: 1.0-1\n  Version table:\n     1.0-1 500\n        500 some-unrecognized-source\n",
                );
            },
            policy_called: true,
        },
        Case { name: "policy-failed", prepare: |box_| box_.fail_cache(), policy_called: true },
        Case { name: "index-failed", prepare: |box_| box_.fail_index(), policy_called: false },
    ];
    for case in cases {
        let box_ = ScriptBox::new();
        (case.prepare)(&box_);
        let status_before = box_.dpkg_status();
        let out = box_.run(LANG, &["jq=1.0-1"], "1000", "ok", "ok", false);
        assert_eq!(out.code, Some(13), "{} stdout:\n{}\nstderr:\n{}", case.name, out.stdout, out.stderr);
        assert_eq!(out.stderr, "", "{}", case.name);
        assert!(out.stdout.contains("Nothing was installed"), "{}: {}", case.name, out.stdout);
        assert_eq!(box_.dpkg_status(), status_before, "{}", case.name);
        let mut expected = vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"],
            vec!["apt-get", "indextargets"],
        ];
        if case.policy_called {
            expected.push(vec!["apt-cache", "policy", "--", "jq"]);
        }
        assert_eq!(box_.apt_calls(), expected, "{}", case.name);
        assert_eq!(
            box_.sudo_calls(),
            vec![
                vec!["-v"],
                vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
            ],
            "{}",
            case.name
        );
    }
}

/// Verifier my8uh6hj-4-dv3j: the default user's normal APT configuration offers the
/// dependency from an official source, but the privileged APT configuration (used by
/// the installer) offers it only from a vendor. Update, simulation, source checks and
/// installation must happen in the SAME privileged context, so the vendor dependency is
/// seen and the script exits 13 without any non-simulation install.
#[test]
fn script_uses_one_privileged_context_for_simulation_checks_and_install() {
    let box_ = ScriptBox::new();
    let list_path = box_.lists.join(
        "archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages",
    );
    let list_before = fs::read(&list_path).unwrap();
    let status_before = box_.dpkg_status();
    let out = box_.run(LANG, &["jq=1.0-1"], "1000", "ok", "split-context", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, "");
    assert!(out.stdout.contains("After updating the lists, the planned installation has changed"), "{}", out.stdout);
    assert!(!out.stdout.contains("origen"), "English run: {}", out.stdout);
    assert!(out.stdout.contains("Nothing was installed"), "{}", out.stdout);
    assert!(!out.stdout.contains("Installing:"), "no install heading: {}", out.stdout);
    assert_eq!(box_.dpkg_status(), status_before, "isolated dpkg status unchanged");
    assert_eq!(fs::read(&list_path).unwrap(), list_before, "synthetic APT state unchanged");
    assert_eq!(
        box_.apt_calls(),
        vec![
            vec!["apt-get", "update"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1"],
            vec!["apt-get", "indextargets"],
            vec!["apt-cache", "policy", "--", "libdep", "jq"]
        ],
        "no non-simulation install call"
    );
    assert_eq!(
        box_.apt_contexts(),
        vec![
            vec!["apt-get", "update", "privileged"],
            vec!["apt-get", "-s", "install", "--no-remove", "--", "jq=1.0-1", "privileged"],
            vec!["apt-get", "indextargets", "privileged"],
            vec!["apt-cache", "policy", "--", "libdep", "jq", "privileged"]
        ],
        "every apt command runs in the one privileged context"
    );
    assert_eq!(
        box_.sudo_calls(),
        vec![
            vec!["-v"],
            vec!["/bin/sh", "-c", "BODY", "sh", LANG, "jq=1.0-1"]
        ],
        "one sudo privilege escalation for the fixed body plus validated argv"
    );
}

/// R6: after the update, the script simulates again; if apt would remove anything, it
/// stops with 13 before asking or installing.
#[test]
fn script_stops_when_the_simulation_would_remove() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "sim-remove", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    // update, then only the read-only simulation: nothing was installed.
    assert_eq!(box_.apt_calls(), vec![vec!["apt-get", "update"], vec!["apt-get", "-s", "install", "--no-remove", "--", TOOL]]);
    assert!(out.stdout.contains("Nothing was installed"), "{}", out.stdout);
}

/// R6: apt would install an older version of ANY package, a dependency included: 13.
#[test]
fn script_stops_on_a_downgrade() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "sim-downgrade", false);
    assert_eq!(out.code, Some(13), "stdout:\n{}\nstderr:\n{}", out.stdout, out.stderr);
    assert_eq!(box_.apt_calls(), vec![vec!["apt-get", "update"], vec!["apt-get", "-s", "install", "--no-remove", "--", TOOL]]);
}

/// The console's exit 13 maps to changed-after-update.
#[test]
fn exit_13_maps_to_changed_after_update() {
    let (_temp, fake) = Fake::new();
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::MissingAll]);
    fake.set_console_exit(Some(Some(13)));
    let result = run_ok(&fake, &[TOOL]).expect("every code is still a result");
    assert_eq!(result.reason, Reason::ChangedAfterUpdate);
}

/// R7: sudo's other real failure — the user has no permission (its real exit is 1 too).
#[test]
fn script_sudoers_refusal_refuses_before_any_apt_call() {
    let box_ = ScriptBox::new();
    let out = box_.run(LANG, &[TOOL], "1000", "refused", "ok", false);
    assert_eq!(out.code, Some(10));
    assert!(out.stderr.contains("sudoers"), "{}", out.stderr);
    assert!(box_.apt_calls().is_empty());
}

/// Without apt-get nothing is asked or installed.
#[test]
fn script_without_apt_get_refuses() {
    let box_ = ScriptBox::new();
    fs::remove_file(box_.bin.join("apt-get")).unwrap();
    let out = box_.run(LANG, &[TOOL], "1000", "ok", "ok", false);
    assert_eq!(out.code, Some(11), "{}", out.stdout);
    assert!(out.stdout.contains("apt-get was not found"), "{}", out.stdout);
}

/// J10/R2: the caller's cancel set while the window is open loses nothing.
#[test]
fn caller_cancel_during_the_window_keeps_the_result() {
    struct CancelInConsole(Fake, Cancel);
    impl SystemProbe for CancelInConsole {
        fn os(&self) -> String { self.0.os() }
        fn env_var(&self, k: &str) -> Option<String> { self.0.env_var(k) }
        fn file_exists(&self, p: &str) -> Result<bool, String> { self.0.file_exists(p) }
        fn read_text_bounded(&self, p: &str, m: usize) -> Result<String, String> { self.0.read_text_bounded(p, m) }
        fn run_bounded(&self, p: &str, a: &[&str], t: Duration, m: usize) -> Result<CommandOutput, String> { self.0.run_bounded(p, a, t, m) }
    }
    impl Host for CancelInConsole {
        fn registered(&self) -> Result<Vec<Registered>, String> { self.0.registered() }
        fn run_attached(&self, a: &[String]) -> Result<CommandOutput, String> { self.0.run_attached(a) }
        fn run_read_only(&self, a: &[String], t: Duration) -> Result<CommandOutput, String> { self.0.run_read_only(a, t) }
        fn run_read_only_until_cancelled(&self, a: &[String], t: Duration, c: &Cancel) -> Result<CommandOutput, String> { self.0.run_read_only_until_cancelled(a, t, c) }
        fn run_stdin(&self, a: &[String], s: &[u8], t: Duration) -> Result<CommandOutput, String> { self.0.run_stdin(a, s, t) }
        fn run_console(&self, a: &[String]) -> Result<CommandOutput, String> { self.1.cancel(); self.0.run_console(a) }
    }
    let (_temp, fake) = Fake::new();
    let pid = preview_id(&fake, &[TOOL]);
    fake.set_analyses(vec![AnalysisMode::MissingAll, AnalysisMode::ReadyAll]);
    let cancel = Cancel::default();
    let host = CancelInConsole(fake.clone(), cancel.clone());
    let result = install_run::run(&host, &pid, fake.guid(), &ids(&[TOOL]), LANG, true, Limits::default(), &cancel).expect("result kept");
    assert_eq!(result.tools[0].outcome, ToolOutcome::Installed);
}
