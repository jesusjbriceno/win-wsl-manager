//! The read-only install preview (T5b; rules J1-J3, J5, J7, J8, J12; review K1-K8).
//!
//! Two layers are tested:
//! - the flow (`install::preview`) against a simulated `Host` that records every call and
//!   can answer with forged, cut, timed-out or cancelled output;
//! - the REAL constant script, run through the real `/bin/sh` with stand-ins for apt-get,
//!   apt-cache, dpkg and id in a private PATH. Every stand-in answer is copied from a real
//!   read-only run on this machine (`apt-get -s install -- <package>` with its `Inst`
//!   lines, `apt-cache pkgnames`, `apt-get indextargets`), so the script is tested against
//!   the formats apt really prints here (apt 3.2).
//!
//! The preview run's PATH holds ONLY the private stand-in folder, so the real apt-get of
//! this machine is never visible or asked. Nothing is installed, updated or removed here;
//! no sudo; never DevTop. The one test that asks the REAL apt is `#[ignore]`d and read-only.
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
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::install::{self, OfferState, Package};
use win_wsl_manager_engine::store::StoreError;
use win_wsl_manager_engine::{CommandOutput, SystemProbe};

const GUID: &str = "44444444-4444-4444-4444-444444444444";
const NAME: &str = "InstallTest";

/// What the NEXT preview script run answers. The analysis run, which finds the missing
/// tools, always really runs against the real script.
#[derive(Clone)]
enum Behavior {
    Real,
    /// A whole answer with the given stdout; the test writes the WWM-END line itself.
    Says(&'static str),
    /// An answer cut half way: whatever text came before is marked truncated.
    Cut(&'static str),
    TimedOut,
    /// Cancels while the script runs.
    CancelDuring,
}

struct Inner {
    base: PathBuf,
    guid: String,
    name: String,
    registry: RefCell<Vec<Registered>>,
    quiet_list: RefCell<Option<String>>,
    running_list: RefCell<Vec<String>>,
    behaviors: RefCell<VecDeque<Behavior>>,
    runs: RefCell<Vec<Vec<String>>>,
    uid: Cell<u32>,
    probe_rc: Cell<i32>,
    sim_rc: Cell<i32>,
    pkgnames_rc: Cell<i32>,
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

static FAKE_SEQ: AtomicUsize = AtomicUsize::new(0);

/// A login shell that really answers the analysis script's question.
const SHELL_NORMAL: &str = "#!/bin/sh\nPATH=$WWM_LOGIN_PATH\neval \"$4\"\n";

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn run_preview(fake: &Fake, wanted: &[&str]) -> Result<install::Preview, StoreError> {
    install::preview(fake, fake.guid(), &ids(wanted), true, Limits::default(), &Cancel::default())
}

impl Fake {
    fn new() -> (FakeTemp, Fake) {
        let seq = FAKE_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("wwm-install-{}-{seq}", std::process::id()));
        fs::create_dir_all(base.join("bin")).unwrap();
        // The (patched) lists folder: the official Ubuntu list, downloaded, by default.
        let lists = base.join("lists");
        fs::create_dir_all(&lists).unwrap();
        Fake::official_list_file(&lists);
        let fake = Fake(Rc::new(Inner {
            base: base.clone(),
            guid: GUID.into(),
            name: NAME.into(),
            registry: RefCell::new(vec![Registered { guid: GUID.into(), name: NAME.into() }]),
            quiet_list: RefCell::new(Some(format!("{NAME}\n"))),
            running_list: RefCell::new(vec![NAME.to_string()]),
            behaviors: RefCell::new(VecDeque::from([Behavior::Real])),
            runs: RefCell::new(vec![]),
            uid: Cell::new(1000),
            probe_rc: Cell::new(0),
            sim_rc: Cell::new(0),
            pkgnames_rc: Cell::new(0),
        }));
        fake.stand_in("sh-normal", SHELL_NORMAL);
        fake.stand_in(
            "getent",
            &format!(
                "#!/bin/sh\nprintf 'x:x:1000:1000:Test:/nonexistent:{}\\n'\n",
                fake.bin().join("sh-normal").display()
            ),
        );
        fake.stand_in("id", "#!/bin/sh\nprintf '%s\\n' \"${WWM_TEST_UID:-1000}\"\n");
        fake.stand_in("sudo", "#!/bin/sh\nexit 0\n");
        // `dpkg -s <package>`: installed only when the test says so.
        fake.stand_in(
            "dpkg",
            "#!/bin/sh\nhere=${0%/*}\nif [ -f \"$here/installed-$2\" ]; then cat \"$here/installed-$2\"; exit 0; fi\nexit 1\n",
        );
        fake.stand_in("apt-cache", APT_CACHE_STANDIN);
        fake.stand_in("apt-get", APT_GET_STANDIN);
        // The preview run's PATH holds only this folder: the real apt of this machine is
        // never visible, and the script's few text tools are the real ones.
        for tool in ["cat", "grep", "sed", "sort", "tail"] {
            std::os::unix::fs::symlink(format!("/usr/bin/{tool}"), fake.bin().join(tool)).unwrap();
        }
        (FakeTemp(base), fake)
    }

    fn official_list_file(lists: &std::path::Path) {
        fs::write(
            lists.join("archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages"),
            "",
        )
        .unwrap();
        // The signed index names the lists that exist and their size, as the real one does:
        // `universe` has content, `restricted` is empty, and there is no `binary-all`.
        fs::write(
            lists.join("archive.ubuntu.com_ubuntu_dists_resolute_InRelease"),
            "Origin: Ubuntu\nSHA256:\n aa  1234 main/binary-amd64/Packages\n aa   100 main/binary-amd64/Packages.gz\n bb  5678 universe/binary-amd64/Packages\n cc     0 restricted/binary-amd64/Packages\n",
        )
        .unwrap();
    }

    /// The lists apt is configured to download, `component/architecture` of one suite. apt
    /// only names a list that is not on disk when asked with `--no-release-info`.
    fn set_configured(&self, lists: &[(&str, &str)]) {
        let text: String = lists
            .iter()
            .map(|(suite, list)| format!("{list}/Packages|/var/lib/apt/lists/archive.ubuntu.com_ubuntu_dists_{suite}_{}_Packages\n", list.replace('/', "_")))
            .collect();
        fs::write(self.bin().join("configured.txt"), text).unwrap();
    }

    fn guid(&self) -> &str {
        &self.0.guid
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

    fn stand_in(&self, name: &str, body: &str) {
        let path = self.bin().join(name);
        fs::write(&path, body).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
    }

    /// A tool stand-in in the fake bin dir, which is the whole login PATH: a tool found
    /// there reads as installed, so the preview never asks about it (J1).
    fn tool(&self, name: &str, version: &str) {
        self.stand_in(
            name,
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n  *--version*) printf '{version}\\n' ;;\nesac\nexit 0\n"
            ),
        );
    }

    /// Overrides the stand-in's single-package `apt-get -s install` answer (a test may
    /// also set its exit code, K7).
    fn set_probe(&self, package: &str, text: &str, rc: i32) {
        fs::write(self.bin().join(format!("probe-{package}.txt")), text).unwrap();
        self.0.probe_rc.set(rc);
    }

    /// The whole answer of `apt-cache policy` for one package with one version and source,
    /// as the real apt 3.2 prints it; `priority` may carry `(phased 50%)`.
    fn set_policy(&self, package: &str, version: &str, priority: &str, source: &str) {
        let text = format!("{package}:\n  Installed: (none)\n  Candidate: {version}\n  Version table:\n     {version} {priority}\n        500 {source}\n");
        fs::write(self.bin().join("policy.txt"), text).unwrap();
    }

    /// Overrides the stand-in's whole-simulation answer (the counts, K5) and its exit code.
    fn set_sim(&self, text: &str, rc: i32) {
        fs::write(self.bin().join("sim.txt"), text).unwrap();
        self.0.sim_rc.set(rc);
    }

    /// Overrides `apt-cache pkgnames dotnet-sdk-` and its exit code.
    fn set_pkgnames(&self, text: &str, rc: i32) {
        fs::write(self.bin().join("pkgnames.txt"), text).unwrap();
        self.0.pkgnames_rc.set(rc);
    }

    /// Whether the (patched) lists folder holds the downloaded official Ubuntu list.
    fn set_official_list(&self, present: bool) {
        let file = self
            .0
            .base
            .join("lists/archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages");
        if present {
            Fake::official_list_file(&self.0.base.join("lists"));
        } else {
            fs::remove_file(&file).unwrap();
        }
    }

    /// Only a vendor's list is present (K4): an official tool must stay unknown.
    fn set_docker_list_only(&self) {
        self.set_official_list(false);
        fs::write(
            self.0
                .base
                .join("lists/download.docker.com_linux_ubuntu_dists_resolute_stable_binary-amd64_Packages"),
            "",
        )
        .unwrap();
    }

    /// The official list is stored compressed (K4): it is proof all the same.
    fn set_lists_compressed(&self) {
        fs::rename(
            self.0
                .base
                .join("lists/archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages"),
            self.0
                .base
                .join("lists/archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages.lz4"),
        )
        .unwrap();
    }

    /// `dpkg -s <package>` says the package is installed.
    fn set_installed(&self, package: &str) {
        self.set_dpkg_status(package, "install ok installed");
    }

    /// What `dpkg -s` prints; it also exits 0 for a package that is not installed any more.
    fn set_dpkg_status(&self, package: &str, status: &str) {
        let text = format!("Package: {package}\nStatus: {status}\nPriority: optional\n");
        fs::write(self.bin().join(format!("installed-{package}")), text).unwrap();
    }

    fn set_running_list(&self, names: Vec<&str>) {
        *self.0.running_list.borrow_mut() = names.iter().map(|n| n.to_string()).collect();
    }

    fn set_behavior(&self, answers: Vec<Behavior>) {
        *self.0.behaviors.borrow_mut() = answers.into();
    }

    fn set_uid(&self, uid: u32) {
        self.0.uid.set(uid);
    }

    fn runs(&self) -> Vec<Vec<String>> {
        self.0.runs.borrow().clone()
    }

    /// Every run through `--exec`, that is, the analysis script and the preview script.
    fn script_runs(&self) -> Vec<Vec<String>> {
        self.runs()
            .into_iter()
            .filter(|run| run.contains(&"--exec".to_string()))
            .collect()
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
    fn run_until_cancelled(
        &self,
        args: &[String],
        cancel: &Cancel,
    ) -> Result<CommandOutput, String> {
        if args.first().map(|arg| arg == "--list").unwrap_or(false) {
            let may_fail = args.contains(&"--running".to_string());
            let text = if may_fail {
                self.0.running_list.borrow().join("\n")
            } else {
                match self.0.quiet_list.borrow().clone() {
                    Some(text) => text,
                    None => return Err("unreadable list".into()),
                }
            };
            return Ok(CommandOutput {
                exit_code: Some(0),
                stdout: text.into_bytes(),
                stderr: vec![],
                timed_out: false,
                truncated: false,
            });
        }
        let cpos = args.iter().position(|arg| arg == "-c").expect("-c");
        let is_analysis = args[cpos + 1] == analysis::ANALYSIS_SCRIPT;
        // The analysis run always really runs; the behaviors are for the preview run.
        let behavior = if is_analysis {
            Behavior::Real
        } else {
            self.0.behaviors.borrow_mut().pop_front().unwrap_or(Behavior::Real)
        };
        let plain = |exit_code: Option<i32>, stdout: &str| CommandOutput {
            exit_code,
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
            timed_out: false,
            truncated: false,
        };
        Ok(match behavior {
            Behavior::Real => {
                let script = args[cpos + 1].clone();
                let mut script = script;
                // Machine-wide folders are invented, so nothing installed on this computer
                // counts (H6 of the analysis tests); the lists folder is patched too.
                let root = self.0.base.join("root").display().to_string();
                if is_analysis {
                    for dir in
                        ["/opt/", "/usr/local/", "/snap/", "/home/linuxbrew/", "/usr/share/fonts"]
                    {
                        script = script.replace(dir, &format!("{root}{dir}"));
                    }
                    script = script.replace("/usr/bin /bin ", &format!("{root}/usr/bin "));
                } else {
                    script = script.replace(
                        "/var/lib/apt/lists",
                        &self.0.base.join("lists").display().to_string(),
                    );
                }
                let mut cmd = Command::new("/bin/sh");
                cmd.arg("-c").arg(&script).arg("sh");
                for arg in &args[cpos + 3..] {
                    cmd.arg(arg);
                }
                let uid = if is_analysis {
                    "1000".to_string()
                } else {
                    self.0.uid.get().to_string()
                };
                let path = if is_analysis {
                    format!("{}:/usr/bin:/bin", self.bin().display())
                } else {
                    // ONLY the stand-ins: the real apt of this machine is not visible.
                    self.bin().display().to_string()
                };
                let out = cmd
                    .env("HOME", self.home())
                    .env("WSL_DISTRO_NAME", &self.0.name)
                    .env("WWM_LOGIN_PATH", self.bin().display().to_string())
                    .env("WWM_TEST_UID", uid)
                    .env("WWMPROBE_RC", self.0.probe_rc.get().to_string())
                    .env("WWMSIM_RC", self.0.sim_rc.get().to_string())
                    .env("WWMPKGNAMES_RC", self.0.pkgnames_rc.get().to_string())
                    .env("PATH", path)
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
            Behavior::Says(text) => plain(Some(0), text),
            Behavior::Cut(text) => {
                let mut out = plain(Some(0), text);
                out.truncated = true;
                out
            }
            Behavior::TimedOut => CommandOutput {
                exit_code: None,
                stdout: vec![],
                stderr: vec![],
                timed_out: true,
                truncated: false,
            },
            Behavior::CancelDuring => {
                cancel.cancel();
                plain(Some(0), "")
            }
        })
    }
}

/// Stand-in for `apt-cache`: `pkgnames` (K3) and `policy`, copied from real read-only
/// runs. `policy` prints a section per package whose version table matches the simulation
/// answers (M1: the source line after the priority is exactly what `indextargets` calls
/// DESCRIPTION, so the script pairs the two). A test may override the answers with
/// `pkgnames.txt` / `policy.txt` and the exit code with `WWMPKGNAMES_RC`.
const APT_CACHE_STANDIN: &str = r#"#!/bin/sh
cmd=$1; shift
here=${0%/*}
if [ "$cmd" = pkgnames ] && [ -f "$here/pkgnames.txt" ]; then cat "$here/pkgnames.txt"; exit ${WWMPKGNAMES_RC:-0}; fi
case $cmd,$1 in
  pkgnames,dotnet-sdk-)
    printf 'dotnet-sdk-10.0-source-built-artifacts\n'
    printf 'dotnet-sdk-dbg-10.0\n'
    printf 'dotnet-sdk-aot-10.0\n'
    printf 'dotnet-sdk-10.0\n' ;;
esac
if [ "$cmd" = policy ]; then
  [ "$1" = -- ] && shift
  if [ -f "$here/policy.txt" ]; then cat "$here/policy.txt"; exit 0; fi
  for p in "$@"; do
    case $p in
      git) v='1:2.53.0-1ubuntu1.2' ;;
      fd-find) v='10.3.0-2ubuntu1' ;;
      dotnet-runtime-10.0) v='10.0.16-0ubuntu1~26.04.1' ;;
      dotnet-sdk-10.0) v='10.0.116-0ubuntu1~26.04.1' ;;
      *) continue ;;
    esac
    printf '%s:\n  Installed: (none)\n  Candidate: %s\n  Version table:\n     %s 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n     1:2.44.0-1 100\n        100 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n' "$p" "$v" "$v"
  done
fi
exit 0
"#;

/// Stand-in for `apt-get`: the `indextargets` blocks and the simulation answers are copied
/// from real read-only runs here — including the `Filename:` fields, whose base names the
/// script looks for in the (patched) lists folder, and the `Inst` lines with their origin
/// labels (`Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security`,
/// `Docker CE:resolute`) and the `Description:`/`Origin:` pairing the script uses for
/// officialness (M1). A test may append indextargets blocks with `targets.txt`, override
/// the single-package probe with `probe-<package>.txt` (code `WWMPROBE_RC`) or the whole
/// simulation with `sim.txt` (code `WWMSIM_RC`).
const APT_GET_STANDIN: &str = r#"#!/bin/sh
cmd=$1; shift
here=${0%/*}
case $cmd in
  indextargets)
    if [ "$1" = --no-release-info ]; then
      if [ -f "$here/configured.txt" ]; then cat "$here/configured.txt"; exit ${WWMCONFIGURED_RC:-0}; fi
      printf '%s\n' 'main/binary-amd64/Packages|/var/lib/apt/lists/archive.ubuntu.com_ubuntu_dists_resolute_main_binary-amd64_Packages'
      exit 0
    fi
    if [ -f "$here/targets.txt" ]; then cat "$here/targets.txt"; fi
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
    printf 'MetaKey: main/binary-amd64/Packages\nShortDesc: Packages\n'
    printf 'Description: https://ppa.launchpadcontent.net/starship/ppa/ubuntu resolute/main amd64 Packages\n'
    printf 'URI: https://ppa.launchpadcontent.net/starship/ppa/ubuntu/dists/resolute/main/binary-amd64/Packages\n'
    printf 'Filename: /var/lib/apt/lists/ppa.launchpadcontent.net_starship_ppa_ubuntu_dists_resolute_main_binary-amd64_Packages\n'
    printf 'Origin: LP-PPA-starship-ppa\nSuite: resolute\nTrusted: yes\nArchitecture: amd64\n' ;;
  -s)
    [ "$1" = install ] || exit 1
    shift
    [ "$1" = -- ] && shift
    if [ "$#" -eq 1 ] && [ -f "$here/probe-$1.txt" ]; then
      cat "$here/probe-$1.txt"; exit ${WWMPROBE_RC:-0}
    fi
    if [ -f "$here/sim.txt" ]; then cat "$here/sim.txt"; exit ${WWMSIM_RC:-0}; fi
    case $1 in
      git)
        printf 'NOTE: This is only a simulation!\nReading package lists...\nSolving dependencies...\n'
        printf 'Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf 'Inst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n'
        printf '0 upgraded, 2 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      fd-find)
        printf 'Inst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n'
        printf '0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      eza)
        printf 'Inst libgit2-1.9 (1.9.1+ds-1ubuntu1.3 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf 'Inst eza (0.23.4-1ubuntu1 Ubuntu:26.04/resolute [amd64])\n'
        printf '0 upgraded, 2 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      git-delta)
        printf 'Inst libgit2-1.9 (1.9.1+ds-1ubuntu1.3 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf 'Inst git-delta (0.18.2-8 Ubuntu:26.04/resolute [amd64])\n'
        printf '0 upgraded, 2 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      dotnet-sdk-10.0)
        printf 'Inst dotnet-runtime-10.0 (10.0.16-0ubuntu1~26.04.1 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf 'Inst dotnet-sdk-10.0 (10.0.116-0ubuntu1~26.04.1 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf '0 upgraded, 14 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      dotnet-sdk-9.0)
        printf 'Inst dotnet-sdk-9.0 (9.0.306-0ubuntu1~26.04.1 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n'
        printf '0 upgraded, 12 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      bash)
        printf 'bash is already the newest version (5.2.37-1ubuntu1).\n'
        printf '0 upgraded, 0 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      starship)
        printf 'Inst starship (1.23.0-1~ppa1 LP-PPA-starship-ppa:resolute [amd64])\n'
        printf '0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n' ;;
      *)
        printf 'E: Unable to locate package %s\n' "$1"
        exit 100 ;;
    esac ;;
esac
exit 0
"#;

/// The constant table (J2): one entry per tool id of `analysis::groups()`, with the agreed
/// package names; the script gets the dotnet candidates from apt itself (K3).
#[test]
fn the_table_covers_every_tool_id_of_the_groups() {
    let expected: [(&str, Package); 24] = [
        ("bash", Package::Name("bash")),
        ("git", Package::Name("git")),
        ("curl", Package::Name("curl")),
        ("wget", Package::Name("wget")),
        ("jq", Package::Name("jq")),
        ("ripgrep", Package::Name("ripgrep")),
        ("fd", Package::Name("fd-find")),
        ("fzf", Package::Name("fzf")),
        ("zoxide", Package::Name("zoxide")),
        ("eza", Package::Name("eza")),
        ("starship", Package::Name("starship")),
        ("lazygit", Package::Name("lazygit")),
        ("delta", Package::Name("git-delta")),
        ("fastfetch", Package::Name("fastfetch")),
        ("ghostty", Package::Name("ghostty")),
        ("nerd-font", Package::None),
        ("node", Package::Name("nodejs")),
        ("npm", Package::Name("npm")),
        ("python3", Package::Name("python3")),
        ("pip3", Package::Name("python3-pip")),
        ("go", Package::Name("golang-go")),
        ("dotnet", Package::Dotnet),
        ("opencode", Package::None),
        ("neovim", Package::Name("neovim")),
    ];
    let table = install::packages();
    let mut seen = 0;
    for group in analysis::groups() {
        for id in group.tools {
            let entry = table.iter().find(|(known, _)| known == id);
            let expected = expected.iter().find(|(known, _)| known == id).unwrap();
            assert_eq!(entry, Some(expected), "the table must map {id} exactly as agreed (J2)");
            seen += 1;
        }
    }
    assert_eq!(table.len(), seen, "the table must not hold ids outside the groups");
    assert_eq!(seen, 24);
    // The candidates come from apt itself, never a fixed table (K3).
    assert!(
        install::PREVIEW_SCRIPT.contains("apt-cache pkgnames dotnet-sdk-"),
        "the script must ask apt for the dotnet-sdk candidates"
    );
    assert!(
        !install::PREVIEW_SCRIPT.contains("dotnet-sdk-8.0")
            && !install::PREVIEW_SCRIPT.contains("dotnet-sdk-9.0"),
        "no fixed candidate list may hide in the script"
    );
}

/// A missing tool is asked about with ONE constant script, as the default user, started at
/// `/`, bounded by the host, and the version and origin come from apt's own `Inst` line
/// (J1, J3, K2).
#[test]
fn a_missing_tool_is_offered_with_its_official_version() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.state, analysis::AnalysisState::Analysed);
    assert!(!result.started);
    assert_eq!(result.tools.len(), 1);
    let tool = &result.tools[0];
    assert_eq!(tool.id, "git");
    assert_eq!(tool.group, "basic");
    assert_eq!(tool.package.as_deref(), Some("git"));
    assert_eq!(tool.state, OfferState::Offered);
    assert_eq!(tool.version.as_deref(), Some("1:2.53.0-1ubuntu1.2"));
    assert_eq!(tool.reason, None);
    assert_eq!(result.apt_get, Some(true));
    assert_eq!(result.root, Some(false));
    assert_eq!(result.sudo, Some(true));
    assert_eq!(result.lists, Some(true), "an official list was downloaded (K4)");
    let runs = fake.script_runs();
    assert_eq!(runs.len(), 2, "the analysis script and the preview script");
    let last = runs[1].clone();
    assert_eq!(
        last,
        [
            "-d",
            NAME,
            "--cd",
            "/",
            "--exec",
            "/bin/sh",
            "-c",
            install::PREVIEW_SCRIPT,
            "sh",
            "git"
        ]
        .map(String::from)
        .to_vec(),
    );
}

/// The page sends ids, never packages: `fd` is asked as the archive's `fd-find` (J2).
#[test]
fn the_page_ids_are_translated_to_archive_packages() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["fd"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.id, "fd");
    assert_eq!(tool.package.as_deref(), Some("fd-find"));
    assert_eq!(tool.state, OfferState::Offered);
    assert_eq!(tool.version.as_deref(), Some("10.3.0-2ubuntu1"));
    let last = fake.script_runs().pop().unwrap();
    assert_eq!(last.last().unwrap(), "fd-find", "the archive name travels, not the page id");
}

/// K2: the page must say what apt would install. If the candidate comes from a PPA, the
/// tool is not offered — even though an official version exists further down.
#[test]
fn a_third_party_candidate_is_not_offered_even_when_the_archive_also_has_it() {
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1:2.60.0-1~ppa1 LP-PPA-git-ppa:resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fake.set_policy("git", "1:2.60.0-1~ppa1", "500", "https://ppa.example/ubuntu resolute/main amd64 Packages");
    let result = run_preview(&fake, &["git"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::NotOffered);
    assert_eq!(tool.reason, Some("third-party"));
    assert_eq!(tool.version, None, "the third party's version is never shown");
}

/// A version with ANY eligible vendor source is not offered, even when an official
/// source also offers that exact version (verifier my8trxhc-2-qomc blocker A). Order of
/// the source lines must not matter.
#[test]
fn a_version_with_any_vendor_source_is_not_offered() {
    let vendor = "        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n";
    let official = "        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n";
    for (index, sources) in [format!("{vendor}{official}"), format!("{official}{vendor}")].iter().enumerate() {
        let (_temp, fake) = Fake::new();
        fs::write(
            fake.bin().join("policy.txt"),
            format!(
                "git:\n  Installed: (none)\n  Candidate: 1:2.53.0-1ubuntu1.2\n  Version table:\n     1:2.53.0-1ubuntu1.2 500\n{sources}"
            ),
        )
        .unwrap();
        let result = run_preview(&fake, &["git"]).unwrap();
        let tool = &result.tools[0];
        assert_eq!(tool.state, OfferState::NotOffered, "order {index}");
        assert_eq!(tool.reason, Some("third-party"), "order {index}");
        assert_eq!(tool.version, None, "a version with a vendor source is never shown");
        let runs = fake.script_runs();
        assert_eq!(runs.len(), 2, "the analysis script and one preview script");
        assert_eq!(
            runs[1],
            [
                "-d",
                NAME,
                "--cd",
                "/",
                "--exec",
                "/bin/sh",
                "-c",
                install::PREVIEW_SCRIPT,
                "sh",
                "git"
            ]
            .map(String::from)
            .to_vec()
        );
    }
}

/// `/var/lib/dpkg/status` is the local installed state, not a downloadable source: it
/// may accompany an official source, but it never makes a version official by itself.
#[test]
fn dpkg_status_is_not_a_downloadable_source() {
    let (_temp, fake) = Fake::new();
    fs::write(
        fake.bin().join("policy.txt"),
        "git:\n  Installed: 1:2.53.0-1ubuntu1.2\n  Candidate: 1:2.53.0-1ubuntu1.2\n  Version table:\n *** 1:2.53.0-1ubuntu1.2 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n        100 /var/lib/dpkg/status\n",
    )
    .unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Offered, "official plus local status");

    let (_temp2, fake2) = Fake::new();
    fs::write(
        fake2.bin().join("policy.txt"),
        "git:\n  Installed: (none)\n  Candidate: 1:2.53.0-1ubuntu1.2\n  Version table:\n     1:2.53.0-1ubuntu1.2 100\n        100 /var/lib/dpkg/status\n",
    )
    .unwrap();
    let result2 = run_preview(&fake2, &["git"]).unwrap();
    assert_eq!(result2.tools[0].state, OfferState::Unknown, "status alone proves no download source");
    assert_eq!(result2.tools[0].reason, Some("no-answer"));
}

/// Only the sources of THAT exact version count: a vendor source under another
/// version never rejects an official one, and an official source under another version
/// never makes a vendor version official.
#[test]
fn sources_of_another_version_do_not_count() {
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1.0 Ubuntu:26.04/resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fs::write(
        fake.bin().join("policy.txt"),
        "git:\n  Installed: (none)\n  Candidate: 1.0\n  Version table:\n     1.0 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n     0.9 500\n        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n",
    )
    .unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Offered, "the target version is official");

    let (_temp2, fake2) = Fake::new();
    fake2.set_probe(
        "fd-find",
        "Inst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fs::write(
        fake2.bin().join("policy.txt"),
        "fd-find:\n  Installed: (none)\n  Candidate: 10.3.0-2ubuntu1\n  Version table:\n     10.3.0-2ubuntu1 500\n        500 https://download.docker.com/linux/ubuntu resolute/stable amd64 Packages\n     10.2.0-1 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\n",
    )
    .unwrap();
    let result2 = run_preview(&fake2, &["fd"]).unwrap();
    assert_eq!(result2.tools[0].state, OfferState::NotOffered);
    assert_eq!(result2.tools[0].reason, Some("third-party"));
}

/// An unrecognized source line is not official and not a downloadable vendor proof:
/// fail closed as unknown, never offered (and never silently ignored).
#[test]
fn an_unmatched_source_is_unknown_not_offered() {
    let (_temp, fake) = Fake::new();
    fs::write(
        fake.bin().join("policy.txt"),
        "git:\n  Installed: (none)\n  Candidate: 1:2.53.0-1ubuntu1.2\n  Version table:\n     1:2.53.0-1ubuntu1.2 500\n        500 some-unrecognized-source\n",
    )
    .unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown);
    assert_eq!(result.tools[0].reason, Some("no-answer"));
}

/// M1: official means the ORIGIN of the version's source lines in `apt-cache policy`,
/// never the Label printed in `Inst`.
#[test]
fn official_means_the_origin_of_the_source_lines_not_the_label() {
    // The version's pair is not in an official source line of `apt-cache policy`:
    // third-party, whatever the Inst labels say.
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1.0 UbuntuExtra:resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fake.set_policy("git", "1.0", "500", "https://ppa.example/ubuntu resolute/main amd64 Packages");
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].reason, Some("third-party"));
    // M1: the Inst labels say Ubuntu, but the version's source line is a PPA's: not
    // offered. The label proves nothing either way.
    let (_temp2, fake2) = Fake::new();
    fake2.set_probe(
        "git",
        "Inst git (1.0 Ubuntu:26.04/resolute, UbuntuExtra:x [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fake2.set_policy("git", "1.0", "500", "https://ppa.example/ubuntu resolute/main amd64 Packages");
    let result2 = run_preview(&fake2, &["git"]).unwrap();
    assert_eq!(result2.tools[0].reason, Some("third-party"));
    // Same for a vendor's source line: third-party.
    let (_temp3, fake3) = Fake::new();
    fake3.set_probe(
        "git",
        "Inst git (1.0 Docker CE:resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    fake3.set_policy("git", "1.0", "500", "https://ppa.example/ubuntu resolute/main amd64 Packages");
    let result3 = run_preview(&fake3, &["git"]).unwrap();
    assert_eq!(result3.tools[0].reason, Some("third-party"));

    // M1: the label says Debian-Security, the ORIGIN of the source line says Debian:
    // offered. The label proves nothing either way.
    let (_temp4, fake4) = Fake::new();
    fs::write(fake4.bin().join("targets.txt"), "MetaKey: bookworm-security/binary-amd64/Packages\nShortDesc: Packages\nDescription: http://deb.debian.org/debian-security bookworm-security/main amd64 Packages\nFilename: /var/lib/apt/lists/deb.debian.org_debian-security_dists_bookworm-security_main_binary-amd64_Packages\nOrigin: Debian\nLabel: Debian-Security:bookworm-security\n\n").unwrap();
    fs::write(fake4.0.base.join("lists/deb.debian.org_debian-security_dists_bookworm-security_main_binary-amd64_Packages"), "").unwrap();
    fake4.set_probe("git", "Inst git (1.0 Debian-Security:bookworm-security [amd64])\n", 0);
    // REG-001: a phased update prints more than a bare priority after the version.
    fake4.set_policy("git", "1.0", "500 (phased 50%)", "http://deb.debian.org/debian-security bookworm-security/main amd64 Packages");
    let result4 = run_preview(&fake4, &["git"]).unwrap();
    assert_eq!(result4.tools[0].state, OfferState::Offered);
    assert_eq!(result4.tools[0].version.as_deref(), Some("1.0"));
}

/// REG-002: when `apt-cache policy` fails or does not name the version, the source is not
/// known: `unknown`, never `third-party` nor `absent`.
#[test]
fn a_policy_that_does_not_answer_is_unknown() {
    for body in ["#!/bin/sh\nexit 100\n", "#!/bin/sh\nexit 0\n"] {
        let (_temp, fake) = Fake::new();
        fs::write(fake.bin().join("apt-cache"), body).unwrap();
        let result = run_preview(&fake, &["git"]).unwrap();
        assert_eq!((result.tools[0].state, result.tools[0].reason), (OfferState::Unknown, Some("no-answer")));
        assert_eq!(result.extra_packages, None);
    }
    let (_temp, fake) = Fake::new();
    fs::write(fake.bin().join("apt-cache"), "#!/bin/sh\nexit 100\n").unwrap();
    let result = run_preview(&fake, &["jq"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown, "a failure is not absence");
}

/// R4-001: an `Inst` line of a simulation that then fails proves nothing.
#[test]
fn an_inst_line_of_a_failed_simulation_is_unknown() {
    let (_temp, fake) = Fake::new();
    fake.set_probe("git", "Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates [amd64])\nE: broken\n", 100);
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown);
}

/// R4-003: one joint simulation answers for every tool that apt can choose, so a long list
/// does not need one per tool: joint, then the counts.
#[test]
fn one_joint_simulation_answers_for_the_whole_list() {
    let (_temp, fake) = Fake::new();
    let path = fake.bin().join("apt-get");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(&path, body.replacen("cmd=$1; shift\n", "echo \"$*\" >> \"${0%/*}/calls\"\ncmd=$1; shift\n", 1)).unwrap();
    let result = run_preview(&fake, &["git", "fd"]).unwrap();
    assert!(result.tools.iter().all(|tool| tool.state == OfferState::Offered));
    let calls = fs::read_to_string(fake.bin().join("calls")).unwrap();
    assert_eq!(calls, "indextargets\nindextargets --no-release-info --format $(METAKEY)|$(FILENAME) Created-By: Packages\n-s install -- git fd-find\n-s install -- git fd-find\n");
}

/// M2: a package apt cannot choose (`Candidate: (none)`, e.g. negatively pinned) is
/// `unknown`, never `absent`.
#[test]
fn an_unselectable_package_is_unknown_not_absent() {
    let (_temp, fake) = Fake::new();
    fake.set_probe("git", "E: Package 'git' has no installation candidate\n", 100);
    fs::write(fake.bin().join("policy.txt"), "git:\n  Candidate: (none)\n  Version table:\n     1.0 -1\n        -1 https://ppa.example/ubuntu resolute/main amd64 Packages\n").unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown);
    assert_eq!(result.tools[0].reason, Some("no-answer"));
}

/// K3: the candidates come from `apt-cache pkgnames dotnet-sdk-`, filtered to exactly
/// `dotnet-sdk-<number>.0`, ordered by their number, newest first.
#[test]
fn dotnet_maps_to_the_newest_sdk_number() {
    // The live archive shape: variants like -dbg and -aot must not count.
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["dotnet"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.id, "dotnet");
    assert_eq!(tool.package.as_deref(), Some("dotnet-sdk-10.0"));
    assert_eq!(tool.state, OfferState::Offered);
    assert_eq!(tool.version.as_deref(), Some("10.0.116-0ubuntu1~26.04.1"));
    let last = fake.script_runs().pop().unwrap();
    assert_eq!(last.last().unwrap(), "dotnet", "the script resolves the candidate itself");

    // Compared as numbers: 10 beats 9 although `10` sorts before `9` as text.
    let (_temp2, fake2) = Fake::new();
    fake2.set_pkgnames("dotnet-sdk-9.0\ndotnet-sdk-10.0\n", 0);
    let result2 = run_preview(&fake2, &["dotnet"]).unwrap();
    assert_eq!(result2.tools[0].package.as_deref(), Some("dotnet-sdk-10.0"));
    assert_eq!(result2.tools[0].version.as_deref(), Some("10.0.116-0ubuntu1~26.04.1"));
}

/// The archive was read (an official list exists) and lacks the package: not-offered with
/// that proof (J3, K4).
#[test]
fn a_package_absent_from_a_read_official_archive_is_not_offered() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["fastfetch"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::NotOffered);
    assert_eq!(tool.reason, Some("not-in-archive"));
    assert_eq!(tool.package.as_deref(), Some("fastfetch"));
}

/// R4-001: a configured list with content that is not on disk, a suite that was never
/// downloaded, or no answer about it: not finding a package proves nothing.
#[test]
fn an_incomplete_archive_never_proves_absence() {
    let main = ("resolute", "main/binary-amd64");
    for configured in [
        vec![main, ("resolute", "universe/binary-amd64")],
        vec![("nuevo", "main/binary-amd64"), main],
        vec![],
    ] {
        let (_temp, fake) = Fake::new();
        fake.set_configured(&configured);
        fake.set_pkgnames("", 0);
        let result = run_preview(&fake, &["fastfetch", "dotnet", "git"]).unwrap();
        let state = |id: &str| result.tools.iter().find(|tool| tool.id == id).unwrap().state;
        assert_eq!(state("fastfetch"), OfferState::Unknown, "{configured:?}");
        assert_eq!(state("dotnet"), OfferState::Unknown, "{configured:?}");
        assert_eq!(state("git"), OfferState::Offered, "what was read still counts");
    }
}

/// The index itself must answer: only a compressed size, no index, or an unreadable answer
/// from apt leave the archive incomplete. A `Release` file serves as well as `InRelease`.
#[test]
fn the_signed_index_must_prove_that_a_missing_list_is_empty() {
    let with_index = |name: Option<&str>, text: &str| {
        let (_temp, fake) = Fake::new();
        let lists = fake.0.base.join("lists");
        fs::remove_file(lists.join("archive.ubuntu.com_ubuntu_dists_resolute_InRelease")).unwrap();
        if let Some(name) = name {
            fs::write(lists.join(format!("archive.ubuntu.com_ubuntu_dists_resolute_{name}")), text).unwrap();
        }
        fake.set_configured(&[("resolute", "main/binary-amd64"), ("resolute", "extra/binary-amd64")]);
        run_preview(&fake, &["fastfetch"]).unwrap().tools[0].state
    };
    assert_eq!(with_index(None, ""), OfferState::Unknown);
    assert_eq!(with_index(Some("InRelease"), " aa  20 extra/binary-amd64/Packages.gz\n"), OfferState::Unknown);
    assert_eq!(with_index(Some("Release"), " aa  7 extra/binary-amd64/Packages\n"), OfferState::Unknown);
    assert_eq!(with_index(Some("Release"), " aa  0 extra/binary-amd64/Packages\n aa  20 extra/binary-amd64/Packages.gz\n"), OfferState::NotOffered);

    let (_temp, fake) = Fake::new();
    let path = fake.bin().join("apt-get");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(&path, body.replacen("if [ \"$1\" = --no-release-info ]; then\n", "if [ \"$1\" = --no-release-info ]; then exit 100; fi\nif false; then\n", 1)).unwrap();
    assert_eq!(run_preview(&fake, &["fastfetch"]).unwrap().tools[0].state, OfferState::Unknown);
}

/// Debian 12 and 13 publish `binary-all` with content but declare that apt must not use it
/// (text copied from their real `InRelease`), so it is never on disk in a complete system.
#[test]
fn a_debian_archive_is_complete_without_its_binary_all_list() {
    for (declared, state) in [("No-Support-for-Architecture-all: Packages\n", OfferState::NotOffered), ("", OfferState::Unknown)] {
        let (_temp, fake) = Fake::new();
        fs::write(
            fake.0.base.join("lists/archive.ubuntu.com_ubuntu_dists_resolute_InRelease"),
            format!("Origin: Debian\n{declared}SHA256:\n aa 24089534 main/binary-all/Packages\n aa  6104453 main/binary-all/Packages.gz\n aa 56634892 main/binary-amd64/Packages\n"),
        )
        .unwrap();
        fake.set_configured(&[("resolute", "main/binary-amd64"), ("resolute", "main/binary-all")]);
        assert_eq!(run_preview(&fake, &["fastfetch"]).unwrap().tools[0].state, state);
    }
}

/// A normal system also lacks some files: empty lists, and architectures the archive does
/// not publish. The archive is complete all the same.
#[test]
fn empty_and_unpublished_lists_do_not_make_the_archive_incomplete() {
    let (_temp, fake) = Fake::new();
    fake.set_configured(&[
        ("resolute", "main/binary-amd64"),
        ("resolute", "main/binary-all"),
        ("resolute", "restricted/binary-amd64"),
    ]);
    fake.set_pkgnames("", 0);
    let result = run_preview(&fake, &["fastfetch", "dotnet"]).unwrap();
    assert!(result.tools.iter().all(|tool| tool.reason == Some("not-in-archive")), "{:?}", result.tools);
}

/// R3-002: a removed package that left its configuration, or a half-installed one, is not
/// installed, although `dpkg -s` exits 0.
#[test]
fn a_removed_package_that_left_its_configuration_is_offered() {
    for status in ["deinstall ok config-files", "install reinstreq half-installed"] {
        let (_temp, fake) = Fake::new();
        fake.set_dpkg_status("git", status);
        let result = run_preview(&fake, &["git"]).unwrap();
        assert_eq!(result.tools[0].state, OfferState::Offered, "{status}");
    }
    let (_temp, fake) = Fake::new();
    fake.set_dpkg_status("git", "hold ok installed");
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].reason, Some("already-installed"));
}

/// R3-001, R4-002: a third-party SDK proves nothing while another one got no answer.
#[test]
fn dotnet_is_unknown_when_any_candidate_got_no_answer() {
    let (_temp, fake) = Fake::new();
    fake.set_pkgnames("dotnet-sdk-11.0\ndotnet-sdk-12.0\n", 0);
    fake.set_policy("dotnet-sdk-12.0", "12.0.1", "500", "https://ppa.example/ubuntu resolute/main amd64 Packages");
    fake.set_probe("dotnet-sdk-12.0", "Inst dotnet-sdk-12.0 (12.0.1 Vendor:x [amd64])\n", 0);
    fake.set_probe("dotnet-sdk-11.0", "Something apt did not say.\n", 0);
    let result = run_preview(&fake, &["dotnet"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown);
    // Alone, the third-party one is still said.
    fake.set_pkgnames("dotnet-sdk-12.0\n", 0);
    fake.set_behavior(vec![Behavior::Real, Behavior::Real]);
    let result = run_preview(&fake, &["dotnet"]).unwrap();
    assert_eq!(result.tools[0].reason, Some("third-party"));
}

/// An installed package stays unknown and is said as such, never offered again (J1, K7).
#[test]
fn an_already_installed_package_is_said() {
    let (_temp, fake) = Fake::new();
    fake.set_installed("bash");
    let result = run_preview(&fake, &["bash"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::Unknown);
    assert_eq!(tool.reason, Some("already-installed"));
    assert_eq!(tool.version, None);
}

/// `nerd-font` and `opencode` have no apt package at all: not offered, and never asked
/// about (J2) — no preview script runs beyond the analysis.
#[test]
fn nerd_fonts_and_opencode_have_no_package_and_are_never_asked() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["nerd-font", "opencode"]).unwrap();
    for tool in &result.tools {
        assert_eq!(tool.state, OfferState::NotOffered);
        assert_eq!(tool.reason, Some("no-package"));
        assert_eq!(tool.package.as_deref(), None);
        assert_eq!(tool.version, None);
    }
    let seen: Vec<&str> = result.tools.iter().map(|t| t.id).collect();
    assert_eq!(seen, ["nerd-font", "opencode"]);
    assert_eq!(fake.script_runs().len(), 1, "only the analysis script ran");
    let last = fake.script_runs().pop().unwrap();
    assert_eq!(last[1], NAME, "the analysis script, not the preview script");
    assert!(!last.contains(&"--cd".to_string()), "no preview run happened");
}

/// A tool that is ready, not found by the terminal or not checked is never asked about
/// (J1); `old` cannot happen while no minimum is documented (F2), and the filter is the
/// same enum check.
#[test]
fn tools_that_are_not_missing_are_never_asked_about() {
    // ready
    let (_temp, fake) = Fake::new();
    fake.tool("git", "git version 2.53.0");
    let result = run_preview(&fake, &["git"]).unwrap();
    assert!(result.tools.is_empty(), "a ready tool is never asked about");
    assert_eq!(fake.script_runs().len(), 1, "only the analysis script ran");
    assert_eq!(result.extra_packages, Some(0), "nothing would be installed");
    assert_eq!(result.updated_packages, Some(0));
    assert_eq!(result.remove_packages, Some(0));

    // not-found-by-terminal: installed in a known place only, not in the login PATH
    let (_temp2, fake2) = Fake::new();
    let bin = fake2.home_dir(".local/bin");
    let path = bin.join("git");
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    let result2 = run_preview(&fake2, &["git"]).unwrap();
    assert!(result2.tools.is_empty());

    // not-checked: the version cannot be read
    let (_temp3, fake3) = Fake::new();
    fake3.stand_in(
        "git",
        "#!/bin/sh\ncase \"$*\" in\n  *--version*) exit 7 ;;\nesac\nexit 0\n",
    );
    let result3 = run_preview(&fake3, &["git"]).unwrap();
    assert!(result3.tools.is_empty());
}

/// A stopped distro is not entered without consent: needs-start, nothing asked (N8).
#[test]
fn a_stopped_distro_is_not_entered_without_consent() {
    let (_temp, fake) = Fake::new();
    fake.set_running_list(vec![]);
    let result = install::preview(
        &fake,
        fake.guid(),
        &ids(&["git"]),
        false,
        Limits::default(),
        &Cancel::default(),
    )
    .unwrap();
    assert_eq!(result.state, analysis::AnalysisState::NeedsStart);
    assert!(!result.started);
    assert!(result.tools.is_empty());
    assert_eq!(result.apt_get, None, "nothing was asked");
    assert_eq!(result.extra_packages, None);
    assert_eq!(fake.script_runs().len(), 0);
}

/// Distros of other programs are never entered, not even for the analysis (N2).
#[test]
fn another_programs_distro_is_refused_before_anything_runs() {
    let (_temp, fake) = Fake::new();
    fake.0.registry.borrow_mut()[0].name = "docker-desktop".into();
    let error = run_preview(&fake, &["git"]).unwrap_err();
    assert_eq!(error.code, "other-program-distro");
    assert!(fake.runs().is_empty(), "nothing ran at all");
}

/// K4a: no list file at all — apt cannot answer honestly, so every candidate is `unknown`,
/// never `not-offered`.
#[test]
fn lists_never_downloaded_is_unknown_not_not_offered() {
    let (_temp, fake) = Fake::new();
    fake.set_official_list(false);
    let result = run_preview(&fake, &["git"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::Unknown);
    assert_eq!(tool.reason, Some("lists-never-downloaded"));
    assert_eq!(tool.version, None);
    assert_eq!(result.lists, Some(false));
    assert_eq!(result.extra_packages, None, "no honest simulation is possible");
    assert_eq!(result.updated_packages, None);
    assert_eq!(result.remove_packages, None);
}

/// K4b: only a vendor's list is present — the official archive is still unread, so an
/// official tool stays unknown, never `not-in-archive`.
#[test]
fn a_third_party_list_alone_proves_nothing() {
    let (_temp, fake) = Fake::new();
    fake.set_docker_list_only();
    let result = run_preview(&fake, &["fastfetch"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::Unknown);
    assert_eq!(tool.reason, Some("lists-never-downloaded"));
    assert_eq!(result.lists, Some(false));
}

/// K4c: the official list is stored compressed — it is proof all the same.
#[test]
fn a_compressed_official_list_is_proof_too() {
    let (_temp, fake) = Fake::new();
    fake.set_lists_compressed();
    let result = run_preview(&fake, &["git", "fastfetch"]).unwrap();
    assert_eq!(result.lists, Some(true));
    assert_eq!(result.tools[0].state, OfferState::Offered);
    assert_eq!(result.tools[1].reason, Some("not-in-archive"));
}

/// K7: a command that fails must be `unknown`; apt's own messages are told apart by the
/// script, and a broken `pkgnames` or probe leaves the tool unknown, never not-offered.
#[test]
fn a_failing_command_is_unknown() {
    let (_temp, fake) = Fake::new();
    fake.set_pkgnames("", 100);
    let result = run_preview(&fake, &["dotnet"]).unwrap();
    assert_eq!(result.tools[0].state, OfferState::Unknown);
    assert_eq!(result.tools[0].reason, Some("no-answer"));

    let (_temp2, fake2) = Fake::new();
    fake2.set_probe("git", "E: Internal Error, cannot continue.\n", 100);
    let result2 = run_preview(&fake2, &["git"]).unwrap();
    assert_eq!(result2.tools[0].state, OfferState::Unknown);
    assert_eq!(result2.tools[0].reason, Some("no-answer"));
}

/// Without apt-get the environment is not completed at all: unknown, said (J1).
#[test]
fn without_apt_get_everything_is_unknown() {
    let (_temp, fake) = Fake::new();
    fs::remove_file(fake.bin().join("apt-get")).unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.apt_get, Some(false));
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::Unknown);
    assert_eq!(tool.reason, Some("no-apt-get"));
    assert_eq!(result.extra_packages, None);
    // One script run, which must still report the user and sudo (J5).
    assert_eq!(fake.script_runs().len(), 2);
}

/// The default user is root, and sudo can be missing: both are reported, never guessed (J5).
#[test]
fn a_root_user_and_a_missing_sudo_are_reported() {
    let (_temp, fake) = Fake::new();
    fake.set_uid(0);
    fs::remove_file(fake.bin().join("sudo")).unwrap();
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.root, Some(true));
    assert_eq!(result.sudo, Some(false));
}

/// An answer cut half way is unusable: unknown, never `not-offered` (N5, J3).
#[test]
fn a_cut_answer_is_unknown() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![Behavior::Cut(
        "aptget\t1\noffer\tgit\tgit\t1:2.53.0\nWWM-END\t3\n",
    )]);
    let result = run_preview(&fake, &["git"]).unwrap();
    let tool = &result.tools[0];
    assert_eq!(tool.state, OfferState::Unknown);
    assert_eq!(tool.reason, Some("no-answer"));
    assert_eq!(result.apt_get, None, "no half answer is trusted");
    assert_eq!(result.extra_packages, None);
}

/// A time limit that fired is unknown (J3).
#[test]
fn a_timed_out_answer_is_unknown() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![Behavior::TimedOut]);
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.tools[0].reason, Some("timed-out"));
}

/// A whole-looking answer whose end mark does not match its facts, or that carries an
/// unknown fact key, is unusable (E7 pattern): unknown, never offered.
#[test]
fn a_forged_or_miscounted_answer_is_unknown() {
    for answer in [
        "aptget\t1\noffer\tgit\tgit\t1:2.53.0\nWWM-END\t9\n",
        "aptget\t1\nstray\tvalue\nWWM-END\t2\n",
        "aptget\t1\noffer\tgit\tgit\t\t\nWWM-END\t2\n",
        "",
    ] {
        let (_temp, fake) = Fake::new();
        fake.set_behavior(vec![Behavior::Says(answer)]);
        let result = run_preview(&fake, &["git"]).unwrap();
        assert_eq!(result.tools[0].state, OfferState::Unknown, "{answer:?}");
        assert_eq!(result.tools[0].reason, Some("no-answer"), "{answer:?}");
    }
}

/// K8: a tool with no apt package stays `no-package` even when the script's answer is bad.
#[test]
fn a_bad_answer_keeps_no_package_tools_not_offered() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![Behavior::Says("aptget\t1\nWWM-END\t7\n")]);
    let result = run_preview(&fake, &["nerd-font", "git"]).unwrap();
    let nerd = result.tools.iter().find(|t| t.id == "nerd-font").unwrap();
    assert_eq!(nerd.state, OfferState::NotOffered);
    assert_eq!(nerd.reason, Some("no-package"));
    let git = result.tools.iter().find(|t| t.id == "git").unwrap();
    assert_eq!(git.state, OfferState::Unknown);
    assert_eq!(git.reason, Some("no-answer"));
}

/// A cancelled script is an error, never a result (N10).
#[test]
fn a_cancel_during_the_script_is_an_error() {
    let (_temp, fake) = Fake::new();
    fake.set_behavior(vec![Behavior::CancelDuring]);
    let error = run_preview(&fake, &["git"]).unwrap_err();
    assert_eq!(error.code, "cancelled");
}

/// The counts come from apt's own simulation of ALL offered packages together (J3, K5:
/// without `--no-remove`).
#[test]
fn the_counts_come_from_apt_simulation() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["git", "fd"]).unwrap();
    assert_eq!(result.extra_packages, Some(2), "newly installed");
    assert_eq!(result.updated_packages, Some(0), "upgraded");
    assert_eq!(result.downgraded_packages, Some(0), "downgraded");
    assert_eq!(result.remove_packages, Some(0), "to remove");
    assert!(result.notes.is_empty());
}

/// K5: apt is simulated WITHOUT `--no-remove`, so a removal it would need is visible and
/// said, never hidden (J3, J11).
#[test]
fn a_simulation_that_wants_to_remove_something_is_said() {
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n",
        0,
    );
    fake.set_probe(
        "fd-find",
        "Inst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n",
        0,
    );
    fake.set_sim(
        "The following packages will be REMOVED:\n  libold\nRemv libold [1.0-1]\nInst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n0 upgraded, 3 newly installed, 2 to remove and 5 not upgraded.\n",
        0,
    );
    let result = run_preview(&fake, &["git", "fd"]).unwrap();
    assert_eq!(result.extra_packages, Some(3));
    assert_eq!(result.updated_packages, Some(0));
    assert_eq!(result.remove_packages, Some(2), "never hidden");
    assert!(result.notes.contains(&"would-remove"));
}

/// A simulation that fails is said as such; the counts stay unknown (J3, K7).
#[test]
fn a_failed_simulation_is_said_not_hidden() {
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n",
        0,
    );
    fake.set_sim(
        "E: Unable to correct problems, you have held broken packages.\n",
        100,
    );
    let result = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.extra_packages, None);
    assert_eq!(result.updated_packages, None);
    assert_eq!(result.remove_packages, None);
    assert!(result.notes.contains(&"simulation-failed"));
    // The tool itself was offered; only the simulation failed.
    assert_eq!(result.tools[0].state, OfferState::Offered);
}

/// Extra packages that would come from a source that is not official are said (J2, K2).
#[test]
fn an_extra_package_from_another_source_is_said() {
    let (_temp, fake) = Fake::new();
    fake.set_probe(
        "git",
        "Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\n",
        0,
    );
    fake.set_probe(
        "fd-find",
        "Inst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n",
        0,
    );
    fake.set_sim(
        "Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [amd64])\nInst somepkg (1.0 LP-PPA-other-ppa:resolute [amd64])\n0 upgraded, 2 newly installed, 0 to remove and 5 not upgraded.\n",
        0,
    );
    fs::write(
        fake.bin().join("policy.txt"),
        "git:\n  Candidate: 1:2.53.0-1ubuntu1.2\n     1:2.53.0-1ubuntu1.2 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\nfd-find:\n  Candidate: 10.3.0-2ubuntu1\n     10.3.0-2ubuntu1 500\n        500 http://archive.ubuntu.com/ubuntu resolute/main amd64 Packages\nsomepkg:\n  Candidate: 1.0\n     1.0 500\n        500 https://ppa.example/ubuntu resolute/main amd64 Packages\n",
    )
    .unwrap();
    let result = run_preview(&fake, &["git", "fd"]).unwrap();
    assert_eq!(result.extra_packages, Some(2));
    assert!(result.notes.contains(&"extra-third-party"));
    assert!(!result.notes.contains(&"simulation-failed"));
}

/// M3/M4: the preview id covers the counts and the notes, and a downgrade is counted and
/// said (`would-downgrade`) — answers that differ only there get different ids.
#[test]
fn the_id_covers_the_counts_and_a_downgrade_is_counted_and_said() {
    let (_temp, fake) = Fake::new();
    fake.set_sim("Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates [amd64])\nInst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n0 upgraded, 3 newly installed, 2 to remove and 5 not upgraded.\n", 0);
    let removals = run_preview(&fake, &["git", "fd"]).unwrap();
    assert_eq!(removals.extra_packages, Some(3));
    assert_eq!(removals.remove_packages, Some(2));
    assert!(removals.notes.contains(&"would-remove"));
    let (_temp2, fake2) = Fake::new();
    fake2.set_sim("Inst git (1:2.53.0-1ubuntu1.2 Ubuntu:26.04/resolute-updates [amd64])\nInst fd-find (10.3.0-2ubuntu1 Ubuntu:26.04/resolute [amd64])\n0 upgraded, 3 newly installed, 1 downgraded, 0 to remove and 5 not upgraded.\n", 0);
    let downgrade = run_preview(&fake2, &["git", "fd"]).unwrap();
    assert_eq!(downgrade.downgraded_packages, Some(1));
    assert!(downgrade.notes.contains(&"would-downgrade"));
    assert_ne!(removals.id, downgrade.id, "different counts or notes change the id");
}

/// M6: the counts are null, not 0, when any asked tool is unknown for lack of an answer —
/// the simulation only covers the offered packages.
#[test]
fn counts_are_null_when_a_tool_is_unknown() {
    let (_temp, fake) = Fake::new();
    fake.set_probe("jq", "Something apt did not say.\n", 0);
    let result = run_preview(&fake, &["git", "jq"]).unwrap();
    let jq = result.tools.iter().find(|tool| tool.id == "jq").unwrap();
    assert_eq!(jq.state, OfferState::Unknown);
    assert_eq!(jq.reason, Some("no-answer"));
    assert_eq!(result.extra_packages, None, "null, not 0 (M6)");
    assert_eq!(result.updated_packages, None);
    assert_eq!(result.remove_packages, None);
    assert_eq!(result.downgraded_packages, None);
}

/// The preview id covers GUID, name, ids, packages and versions (J3): it changes when a
/// version changes and stays the same otherwise.
#[test]
fn the_preview_id_changes_when_a_version_changes() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["git"]).unwrap();
    let again = run_preview(&fake, &["git"]).unwrap();
    assert_eq!(result.id, again.id, "the same answer gives the same id");
    assert!(result.id.starts_with("install-preview-"));
    let (_temp2, fake2) = Fake::new();
    fake2.set_probe(
        "git",
        "Inst git (1:2.44.0-1 Ubuntu:26.04/resolute [amd64])\n0 upgraded, 1 newly installed, 0 to remove and 23 not upgraded.\n",
        0,
    );
    let changed = run_preview(&fake2, &["git"]).unwrap();
    assert_ne!(result.id, changed.id, "a changed version must change the id");
}

/// The JSON carries states, versions and the id — no paths, no raw apt text (E2, J3).
#[test]
fn the_json_has_no_paths_or_raw_apt_text() {
    let (_temp, fake) = Fake::new();
    let result = run_preview(&fake, &["git", "fd", "nerd-font"]).unwrap();
    let json = result.to_json();
    assert!(json.contains("\"previewId\":\"install-preview-"));
    assert!(json.contains("\"state\":\"offered\""));
    assert!(json.contains("\"package\":\"fd-find\""));
    assert!(json.contains("\"state\":\"not-offered\""));
    assert!(json.contains("\"extraPackages\":2"));
    assert!(!json.contains("http"), "no raw apt text");
    assert!(!json.contains("archive.ubuntu.com"));
    assert!(!json.contains("/var/lib"), "no paths");
    assert!(!json.contains('/'), "no path separator anywhere");
}

/// The REAL constant script against this system's real read-only apt: eza, git-delta and
/// dotnet-sdk-10.0 offered by the official archive, an invented package absent, bash
/// already installed (K1-K4, K7). The script only simulates; it writes nothing. Run it
/// explicitly: `cargo test --offline --manifest-path engine/Cargo.toml --test install -- --ignored`
#[test]
#[ignore = "needs this system's real apt; run explicitly with --ignored"]
fn real_probe_the_constant_script_with_the_real_apt_of_this_system() {
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(install::PREVIEW_SCRIPT)
        .arg("sh")
        .args(["eza", "git-delta", "dotnet", "no-such-package-xyz", "bash"])
        .env("LC_ALL", "C")
        .output()
        .expect("the real script must run under /bin/sh");
    assert_eq!(out.status.code(), Some(0), "the real script must succeed");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut state_of = std::collections::HashMap::new();
    let mut offer_of = std::collections::HashMap::new();
    let mut sim = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[0] {
            "offer" => {
                state_of.insert(fields[1].to_string(), "offer");
                offer_of.insert(fields[1].to_string(), (fields[2].to_string(), fields[3].to_string()));
            }
            "third" | "absent" | "present" | "unknown" => {
                state_of.insert(fields[1].to_string(), fields[0]);
            }
            "sim" => sim = Some((fields[1].to_string(), fields[2].to_string(), fields[3].to_string(), fields[4].to_string())),
            "simfail" => panic!("the real simulation must not fail"),
            "offlist" => assert_eq!(fields[1], "1", "this system has official lists"),
            _ => {}
        }
    }
    assert_eq!(state_of.get("eza").copied(), Some("offer"));
    assert_eq!(offer_of.get("eza").unwrap().0.as_str(), "eza");
    assert!(!offer_of.get("eza").unwrap().1.is_empty());
    assert_eq!(state_of.get("git-delta").copied(), Some("offer"));
    assert_eq!(offer_of.get("git-delta").unwrap().0.as_str(), "git-delta");
    assert_eq!(state_of.get("dotnet").copied(), Some("offer"));
    assert_eq!(offer_of.get("dotnet").unwrap().0.as_str(), "dotnet-sdk-10.0");
    assert_eq!(state_of.get("no-such-package-xyz").copied(), Some("absent"));
    assert_eq!(state_of.get("bash").copied(), Some("present"));
    assert!(sim.is_some(), "the real simulation answered the counts");
}
