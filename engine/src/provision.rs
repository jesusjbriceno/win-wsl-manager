//! Preview of what preparing WSL2 and a new distro (G3) would do. Nothing here runs a step.
//!
//! Changes inside the distro are `FileStep`s for the durable core. Windows steps cannot be undone
//! by restoring bytes, so they belong to a separate host journal, kept on the Windows side.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::apply::{merge_block, Change, FileStep};
use crate::guest::GUEST_INSTALL_PATH;
use crate::host::Registered;
use crate::plan::{quote, quote_list, Catalog, PlanError};
use crate::store::sha256_hex;
use crate::{
    decode_windows_text, parse_wsl_list, parse_wsl_version, CommandOutput, Inventory, Probe,
    SystemProbe, WslVersion, MAX_COMMAND_BYTES, WSL_EXE, WSL_TIMEOUT,
};

/// The only release with reference recipes.
pub const RELEASE: &str = "Ubuntu-26.04";
/// The Windows program every planned argv names; the executor refuses any other one.
pub const WSL_PROGRAM: &str = r"C:\Windows\System32\wsl.exe";
const WSL: &str = WSL_PROGRAM;
/// First Windows build where `wsl --install` exists.
const MIN_WINDOWS_BUILD: u32 = 19041;
/// The online list is downloaded.
const ONLINE_TIMEOUT: Duration = Duration::from_secs(20);

/// Parts of G3 left out of this plan, with the reason.
const EXCLUDED: [(&str, &str); 2] = [
    ("wsl-resources", ".wslconfig is shared by every distro and applying it stops them all; it needs its own consent"),
    ("distro-backup", "a new distro has nothing to back up; the existing ones are not touched"),
];

/// Typed native-Windows verdict on whether WSL2 can start here (P1, P2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformVerdict {
    /// Services, feature and (from build 22621) vfpext are present.
    Ready,
    /// WSL's installer left its volatile `InstallStatus`, so Windows needs a restart.
    RestartRequired,
    /// A required service is proven absent, the feature is not enabled, or Windows does not know it.
    NotEnabled,
    /// Services and feature are fine but firmware virtualization is off (Q2).
    VirtualizationOff,
    /// A read error, timeout or malformed answer; never treated as ready.
    Unknown(String),
}

/// Parses the fixed platform probe output. Pure, and fail-closed on any doubt.
///
/// The script emits `key=value` lines: `install_status=present` alone means a restart is owed;
/// otherwise `install_status=absent`, the three service lines, `build`, `hypervisor` and
/// `feature` are required. `feature=not-queried` is accepted only when a required service is
/// absent (Q1). Anything malformed, missing or errored is unknown.
pub fn parse_platform_verdict(text: &str) -> PlatformVerdict {
    let unknown = |why: &str| PlatformVerdict::Unknown(why.to_string());
    let text = text.trim_start_matches('\u{feff}');
    let mut values: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return unknown("malformed platform probe line");
        };
        if !matches!(
            key,
            "install_status"
                | "service_hns"
                | "service_vmcompute"
                | "service_vfpext"
                | "build"
                | "hypervisor"
                | "feature"
        ) || values.insert(key, value).is_some()
        {
            return unknown("unexpected or repeated platform probe field");
        }
    }
    match values.get("install_status").copied() {
        Some("present") => return PlatformVerdict::RestartRequired,
        Some("absent") => {}
        _ => return unknown("missing install status"),
    }
    let service = |key: &str| match values.get(key).copied() {
        Some("present") => Some(true),
        Some("absent") => Some(false),
        _ => None,
    };
    let (Some(hns), Some(vmcompute), Some(vfpext)) = (
        service("service_hns"),
        service("service_vmcompute"),
        service("service_vfpext"),
    ) else {
        return unknown("missing or malformed service state");
    };
    let Some(build) = values
        .get("build")
        .and_then(|value| (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())).then_some(*value))
        .and_then(|value| value.parse::<u32>().ok())
    else {
        return unknown("malformed Windows build");
    };
    let required_absent = !hns || !vmcompute || (build >= 22621 && !vfpext);
    let Some(feature) = values.get("feature").copied() else {
        return unknown("missing feature state");
    };
    if feature == "not-queried" {
        return if required_absent {
            PlatformVerdict::NotEnabled
        } else {
            unknown("the feature was not queried while all required services exist")
        };
    }
    let hypervisor = match values.get("hypervisor").copied() {
        Some("True" | "true") => true,
        Some("False" | "false") => false,
        _ => return unknown("missing or malformed hypervisor state"),
    };
    match feature {
        "error" => return unknown("the feature query failed"),
        "1" => {}
        // Win32_OptionalFeature InstallState: 2 disabled, 3 absent, 4 unknown; no instance or
        // DISM's 0x800f0831 means Windows does not know the feature at all.
        "2" | "3" | "4" | "unknown" | "absent" | "0x800f0831" => return PlatformVerdict::NotEnabled,
        _ => return unknown("malformed feature state"),
    }
    if required_absent {
        return PlatformVerdict::NotEnabled;
    }
    if !hypervisor {
        return PlatformVerdict::VirtualizationOff;
    }
    PlatformVerdict::Ready
}

/// What the installed WSL can do, beyond the general inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFacts {
    /// `wsl --install` accepts a name, a version and not launching the distro.
    pub named_install: Probe<bool>,
    pub release_offered: Probe<bool>,
}

/// Read-only: asks `wsl.exe` for its help and its online list.
pub fn probe_host<S: SystemProbe + ?Sized>(system: &S) -> HostFacts {
    let run = |args: &[&str], timeout| match system.run_bounded(WSL_EXE, args, timeout, MAX_COMMAND_BYTES) {
        Ok(output) if output.timed_out || output.truncated => Err("incomplete output".to_string()),
        Ok(output) => Ok((output.exit_code, decode_windows_text(&output.stdout))),
        Err(error) => Err(error),
    };
    // `--help` exits with 255 even when it works, so only its text counts.
    let named_install = match run(&["--help"], WSL_TIMEOUT) {
        Ok((_, text)) => install_options(&text),
        Err(error) => Probe::Unknown(error),
    };
    let release_offered = match run(&["--list", "--online"], ONLINE_TIMEOUT) {
        Ok((Some(0), text)) if !text.trim().is_empty() => {
            Probe::Present(text.lines().any(|line| line.split_whitespace().next() == Some(RELEASE)))
        }
        Ok((code, _)) => Probe::Unknown(format!("no online list (exit code {code:?})")),
        Err(error) => Probe::Unknown(error),
    };
    HostFacts { named_install, release_offered }
}

/// Option names are not translated. Only the `--install` section counts: others reuse the names.
fn install_options(help: &str) -> Probe<bool> {
    let first = |line: &str| line.split_whitespace().next().unwrap_or("").trim_end_matches(',').to_string();
    let mut lines = help.lines().map(first).skip_while(|word| word != "--install");
    if lines.next().is_none() {
        return Probe::Unknown("no --install section in the WSL help".to_string());
    }
    let options: Vec<String> = lines.take_while(|word| word != "--manage" && word != "--mount").collect();
    Probe::Present(["--name", "--no-launch", "--version"].iter().all(|o| options.iter().any(|x| x == o)))
}

/// What to do with the new distro's `/etc/wsl.conf`, once its content is known.
#[derive(Clone)]
pub enum WslConf {
    /// systemd is already enabled: nothing is written.
    Keep,
    Change(FileStep),
    /// There is a `[boot]` section with another intent: a person decides.
    Review,
}

pub fn wsl_conf(current: Option<&str>) -> WslConf {
    let (mut section, mut boot, mut values) = (String::new(), false, Vec::new());
    // A byte-order mark must not hide the first section.
    for line in current.unwrap_or_default().trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim().to_ascii_lowercase();
        if line.starts_with('[') {
            let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) else { return WslConf::Review };
            section = name.trim().to_string();
            boot |= section == "boot";
        } else if let (true, Some((key, value))) = (section == "boot", line.split_once('=')) {
            if key.trim() == "systemd" {
                values.push(value.trim().to_string());
            }
        }
    }
    if !boot {
        WslConf::Change(FileStep::block("wsl-conf", "etc/wsl.conf", "wsl-boot", "[boot]\nsystemd=true\n"))
    } else if !values.is_empty() && values.iter().all(|value| value == "true") {
        WslConf::Keep
    } else {
        WslConf::Review
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub code: &'static str,
    pub detail: String,
}

/// A read-only command and the machine-readable outcome it must show. The prose shown to the
/// user is derived from the outcome, so the executor and the plan can never disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub command: Vec<String>,
    pub expect: Expect,
}

/// What a check demands of a command's output. `holds` decides it from the captured output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expect {
    /// `wsl --version` reports a version, after a restart if one was asked for.
    WslVersion,
    /// The new distro is listed with WSL2, and `default`, when known, is still the default.
    Listed { distro: String, default: Option<String> },
    /// `id -u` reports a number other than 0.
    UidNonZero,
    /// os-release reports the reference release.
    Release,
    /// `/etc/wsl.conf` enables systemd under `[boot]`.
    SystemdEnabled,
    /// The output equals this text, ignoring surrounding whitespace.
    Exactly(String),
}

impl Expect {
    /// Stable name of the expectation, used in the journal and in the plan.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::WslVersion => "wsl-version",
            Self::Listed { .. } => "listed",
            Self::UidNonZero => "uid-non-zero",
            Self::Release => "release",
            Self::SystemdEnabled => "systemd-enabled",
            Self::Exactly(_) => "exactly",
        }
    }

    /// The encoded extra data of the expectation, or `None`. Distro names cannot contain `|`.
    pub fn arg(&self) -> Option<String> {
        match self {
            Self::Listed { distro, default } => {
                Some(format!("{}|{}", distro, default.clone().unwrap_or_else(|| "-".into())))
            }
            Self::Exactly(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// Rebuilds an expectation from its journal fields.
    pub fn parse(kind: &str, arg: Option<&str>) -> Option<Self> {
        match (kind, arg) {
            ("wsl-version", _) => Some(Self::WslVersion),
            ("listed", Some(arg)) => {
                let (distro, default) = arg.split_once('|')?;
                Some(Self::Listed {
                    distro: distro.to_string(),
                    default: (default != "-").then(|| default.to_string()),
                })
            }
            ("uid-non-zero", _) => Some(Self::UidNonZero),
            ("release", _) => Some(Self::Release),
            ("systemd-enabled", _) => Some(Self::SystemdEnabled),
            ("exactly", Some(text)) => Some(Self::Exactly(text.to_string())),
            _ => None,
        }
    }

    /// The text shown to the user. Derived here so it can never differ from the machine rule.
    pub fn text(&self) -> String {
        match self {
            Self::WslVersion => "a WSL version, after restarting Windows if it asks for it".to_string(),
            Self::Listed { distro, default: Some(default) } => {
                format!("{distro} exists with version 2, and the default distro is still {default}")
            }
            Self::Listed { distro, default: None } => format!("{distro} exists with version 2"),
            Self::UidNonZero => "a number other than 0 (not root)".to_string(),
            Self::Release => format!("VERSION_ID=\"{}\"", release_version()),
            Self::SystemdEnabled => "[boot] with systemd=true".to_string(),
            Self::Exactly(text) => text.clone(),
        }
    }

    /// Decides the expectation from captured command output, whatever the exit code.
    pub fn holds(&self, output: &CommandOutput) -> bool {
        if output.exit_code != Some(0) || output.timed_out || output.truncated {
            return false;
        }
        let text = decode_windows_text(&output.stdout);
        match self {
            Self::WslVersion => parse_wsl_version(&text).is_some(),
            Self::Listed { distro, default } => {
                let Ok(list) = parse_wsl_list(&text) else { return false };
                let present = list
                    .iter()
                    .find(|d| d.name.eq_ignore_ascii_case(distro))
                    .is_some_and(|d| d.version == WslVersion::V2);
                present
                    && default.as_ref().is_none_or(|name| {
                        list.iter().find(|d| d.is_default).is_some_and(|d| d.name.eq_ignore_ascii_case(name))
                    })
            }
            Self::UidNonZero => text.trim().parse::<u32>().is_ok_and(|uid| uid != 0),
            Self::Release => text.contains(&format!("VERSION_ID=\"{}\"", release_version())),
            Self::SystemdEnabled => matches!(wsl_conf(Some(text.trim())), WslConf::Keep),
            Self::Exactly(want) => text.trim() == want,
        }
    }
}

fn release_version() -> &'static str {
    RELEASE.strip_prefix("Ubuntu-").unwrap_or(RELEASE)
}

/// A managed block the durable core would write inside the distro, exactly as it would look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: &'static str,
    pub summary: String,
    /// Windows program and arguments; empty when the step runs none.
    pub command: Vec<String>,
    /// A second command, for the two-command guest step: deliver the program, then run it.
    pub run: Option<Vec<String>>,
    /// The first command receives the guest program on stdin.
    pub stdin: bool,
    pub file: Option<FileChange>,
    pub condition: Option<&'static str>,
    /// The user types in a visible window.
    pub interactive: bool,
    pub needs_admin: bool,
    pub may_restart_windows: bool,
    pub verify: Vec<Check>,
    pub undo: String,
}

impl Step {
    fn new(id: &'static str, summary: String, command: Vec<String>, undo: &str) -> Self {
        Self {
            id,
            summary,
            command,
            run: None,
            stdin: false,
            file: None,
            condition: None,
            interactive: false,
            needs_admin: false,
            may_restart_windows: false,
            verify: Vec::new(),
            undo: undo.to_string(),
        }
    }

    fn check(mut self, args: &[&str], expect: Expect) -> Self {
        self.verify.push(Check { command: wsl(args), expect });
        self
    }

    fn recorded_by(&self) -> &'static str {
        if self.file.is_some() { "durable-core" } else { "host-journal" }
    }

    fn to_json(&self) -> String {
        let file = self.file.as_ref().map_or("null".to_string(), |f| {
            format!("{{\"path\":{},\"text\":{}}}", quote(&f.path), quote(&f.text))
        });
        let run = self.run.as_ref().map_or("null".to_string(), |argv| quote_list(argv));
        let verify: Vec<_> = self.verify.iter().map(|c| format!("{{\"command\":{},\"expect\":{{\"kind\":{},\"text\":{}}}}}", quote_list(&c.command), quote(c.expect.kind()), quote(&c.expect.text()))).collect();
        format!(
            "{{\"id\":{},\"summary\":{},\"recordedBy\":{},\"command\":{},\"run\":{run},\"stdin\":{},\"file\":{file},\"condition\":{},\"interactive\":{},\"needsAdmin\":{},\"mayRestartWindows\":{},\"verify\":[{}],\"undo\":{}}}",
            quote(self.id), quote(&self.summary), quote(self.recorded_by()), quote_list(&self.command),
            self.stdin, self.condition.map_or("null".to_string(), quote), self.interactive, self.needs_admin,
            self.may_restart_windows, verify.join(","), quote(&self.undo)
        )
    }
}

fn wsl(args: &[&str]) -> Vec<String> {
    [WSL].iter().chain(args).map(|s| s.to_string()).collect()
}

/// The exact G3 plan. It has either problems or steps, never both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preparation {
    pub profile: String,
    pub distro: String,
    pub problems: Vec<Problem>,
    /// Non-blocking advisories for this preview; omitted from JSON when there are none.
    pub warnings: Vec<Problem>,
    pub steps: Vec<Step>,
    /// Detection must run again after these steps, before planning the rest.
    pub replan: bool,
    /// Components of the profile for later gates. They are not inspected: the distro is new.
    pub later: Vec<String>,
}

impl Preparation {
    fn steps_json(&self) -> String {
        format!("[{}]", self.steps.iter().map(Step::to_json).collect::<Vec<_>>().join(","))
    }

    /// The complete JSON, with `planId` filled in by the caller. `plan_id` hashes this text with
    /// the placeholder `null`, so the identifier covers every field shown except itself.
    fn to_json_with(&self, plan_id: &str) -> String {
        let problems = problems_json(&self.problems);
        let warnings = if self.warnings.is_empty() {
            String::new()
        } else {
            format!(",\"warnings\":{}", problems_json(&self.warnings))
        };
        let excluded: Vec<_> =
            EXCLUDED.iter().map(|(id, why)| format!("{{\"id\":{},\"reason\":{}}}", quote(id), quote(why))).collect();
        format!(
            "{{\"schemaVersion\":1,\"mode\":\"dry-run\",\"readOnly\":true,\"executable\":{},\"profile\":{},\"distro\":{},\"release\":{},\"status\":{},\"planId\":{plan_id},\"problems\":{problems}{warnings},\"steps\":{},\"replanAfter\":{},\"excluded\":[{}],\"laterComponents\":{}}}",
            !self.steps.is_empty(), quote(&self.profile), quote(&self.distro), quote(RELEASE),
            quote(if self.problems.is_empty() { "ready" } else { "blocked" }),
            self.steps_json(), self.replan, excluded.join(","), quote_list(&self.later)
        )
    }

    /// Changes whenever anything shown to the user changes, so consent can be tied to it.
    pub fn plan_id(&self) -> String {
        sha256_hex(self.to_json_with("null").as_bytes())
    }

    pub fn to_json(&self) -> String {
        self.to_json_with(&quote(&self.plan_id()))
    }
}

fn problems_json(problems: &[Problem]) -> String {
    let items: Vec<_> = problems
        .iter()
        .map(|p| format!("{{\"code\":{},\"detail\":{}}}", quote(p.code), quote(&p.detail)))
        .collect();
    format!("[{}]", items.join(","))
}

/// Names are passed as one argument, but options and path-like names are refused anyway.
pub fn valid_distro_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn checked_later(catalog: &Catalog, profile: &str, name: &str) -> Result<Vec<String>, PlanError> {
    if !valid_distro_name(name) {
        return Err(PlanError::new("invalid-distro-name", "use letters, digits, '.', '_' or '-', up to 64"));
    }
    let mut later = catalog.resolve_order(profile)?;
    if !later.iter().any(|id| id == "wsl2") {
        return Err(PlanError::new("profile-without-wsl", "the profile does not need WSL2"));
    }
    later.retain(|id| id != "wsl2");
    Ok(later)
}

fn finish_preparation(
    profile: &str,
    name: &str,
    later: Vec<String>,
    planned: Result<(Vec<Step>, bool), Vec<Problem>>,
    warnings: Vec<Problem>,
) -> Preparation {
    let mut out = Preparation {
        profile: profile.to_string(),
        distro: name.to_string(),
        problems: Vec::new(),
        warnings,
        steps: Vec::new(),
        replan: false,
        later,
    };
    match planned {
        Ok((steps, replan)) => (out.steps, out.replan) = (steps, replan),
        Err(problems) => out.problems = problems,
    }
    // Detection must run again after any step: the distro now exists, and the rest of the
    // profile needs fresh facts (previous review R3-2).
    out.replan |= !out.steps.is_empty();
    out
}

/// Plans a new distro called `name`. An existing one is never a target.
pub fn prepare(
    catalog: &Catalog,
    profile: &str,
    inventory: &Inventory,
    facts: &HostFacts,
    name: &str,
) -> Result<Preparation, PlanError> {
    let later = checked_later(catalog, profile, name)?;
    Ok(finish_preparation(profile, name, later, plan_steps(inventory, facts, name), Vec::new()))
}

fn absent_wsl_plan(inventory: &Inventory) -> Result<(Vec<Step>, bool), Vec<Problem>> {
    let problem = |code, detail: &str| Problem { code, detail: detail.to_string() };
    let build = match &inventory.windows_host {
        Probe::Present(host) => host.build.split('.').next().and_then(|b| b.parse::<u32>().ok()),
        _ => None,
    };
    match build {
        None => Err(vec![problem("windows-unknown", "the Windows build could not be read")]),
        Some(build) if build < MIN_WINDOWS_BUILD => {
            Err(vec![problem("windows-too-old", "WSL needs Windows build 19041 or later")])
        }
        Some(_) => Ok((vec![install_platform()], true)),
    }
}

fn facts_problems(facts: &HostFacts) -> Vec<Problem> {
    let problem = |code, detail: &str| Problem { code, detail: detail.to_string() };
    let mut problems = Vec::new();
    match &facts.named_install {
        Probe::Present(true) => {}
        Probe::Present(false) => problems.push(problem(
            "wsl-too-old",
            "this WSL cannot install a named distro; updating it affects every distro, so it is not planned",
        )),
        _ => problems.push(problem("wsl-options-unknown", "the WSL install options could not be read")),
    }
    match &facts.release_offered {
        Probe::Present(true) => {}
        Probe::Present(false) => problems.push(problem("release-not-offered", "WSL does not offer the release here")),
        _ => problems.push(problem("release-unknown", "the online list could not be read")),
    }
    problems
}

fn distro_plan(name: &str, default: Option<String>) -> Result<(Vec<Step>, bool), Vec<Problem>> {
    let problem = |code, detail: &str| Problem { code, detail: detail.to_string() };
    let WslConf::Change(FileStep { target, change: Change::Block { id, body }, .. }) = wsl_conf(None) else {
        return Err(vec![problem("internal", "no planned block for /etc/wsl.conf")]);
    };
    let text = merge_block(b"", &id, &body).map_err(|e| vec![problem("internal", e.code)])?;
    Ok((distro_steps(name, default, format!("/{target}"), String::from_utf8_lossy(&text).into_owned()), false))
}

fn plan_steps(inventory: &Inventory, facts: &HostFacts, name: &str) -> Result<(Vec<Step>, bool), Vec<Problem>> {
    let problem = |code, detail: &str| Problem { code, detail: detail.to_string() };
    let info = match &inventory.wsl {
        Probe::Present(info) => info,
        Probe::Unknown(reason) => return Err(vec![problem("wsl-unknown", reason)]),
        Probe::Absent => return absent_wsl_plan(inventory),
    };

    let mut problems = Vec::new();
    let mut default = None;
    match &info.distros {
        // The running distro must be in the list; otherwise the list cannot rule out a name clash.
        Probe::Present(list)
            if !list.is_empty()
                && !matches!(&inventory.running_distro, Probe::Present(running)
                    if !list.iter().any(|d| d.name.eq_ignore_ascii_case(&running.name))) =>
        {
            if list.iter().any(|d| d.name.eq_ignore_ascii_case(name)) {
                problems.push(problem("distro-exists", "that name is already in use; existing distros are never changed"));
            }
            default = list.iter().find(|d| d.is_default).map(|d| d.name.clone());
        }
        _ => problems.push(problem("distro-list-unknown", "the installed distros could not be listed reliably")),
    }
    // Without WSL2 already working, installing a distro could ask for administrator rights.
    if !matches!(&inventory.running_distro, Probe::Present(d) if d.wsl_version == Probe::Present(WslVersion::V2)) {
        problems.push(problem("wsl2-unproven", "the current distro does not show that WSL2 works on this computer"));
    }
    problems.extend(facts_problems(facts));
    if !problems.is_empty() {
        return Err(problems);
    }
    distro_plan(name, default)
}

/// Native Windows preview for a new distro. `registered` is the authoritative registry evidence
/// (GUID and name): it is required to tell a reliably empty list from a failed or unknown one,
/// and to block a name already registered. The Linux/WSL planner and executor keep using
/// [`prepare`], which still requires a running WSL2 distro.
pub fn prepare_windows(
    catalog: &Catalog,
    profile: &str,
    inventory: &Inventory,
    facts: &HostFacts,
    registered: &Probe<Vec<Registered>>,
    name: &str,
) -> Result<Preparation, PlanError> {
    prepare_windows_with_platform(
        catalog,
        profile,
        inventory,
        facts,
        registered,
        &PlatformVerdict::Unknown("not checked".to_string()),
        name,
    )
}

/// Native Windows preview with the typed platform verdict (P1, P2, P6).
pub fn prepare_windows_with_platform(
    catalog: &Catalog,
    profile: &str,
    inventory: &Inventory,
    facts: &HostFacts,
    registered: &Probe<Vec<Registered>>,
    platform: &PlatformVerdict,
    name: &str,
) -> Result<Preparation, PlanError> {
    if inventory.platform.os != "windows"
        || inventory.platform.in_wsl != Probe::Present(false)
        || inventory.running_distro != Probe::Absent
    {
        return Err(PlanError::new(
            "not-native-windows",
            "the Windows preview needs an inventory taken natively on Windows without a running distro",
        ));
    }
    let later = checked_later(catalog, profile, name)?;
    let (planned, warnings) = plan_windows_steps(inventory, facts, registered, platform, name);
    Ok(finish_preparation(profile, name, later, planned, warnings))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameMatch {
    Same,
    Ambiguous,
    Different,
}

/// ASCII case-insensitivity is the comparison already proven in this planner. Non-ASCII case
/// variants such as Ä/ä or ß/SS are reported as ambiguous instead of claiming Windows treats
/// them equal.
fn name_match(a: &str, b: &str) -> NameMatch {
    if a.eq_ignore_ascii_case(b) {
        NameMatch::Same
    } else if a.to_lowercase() == b.to_lowercase() || a.to_uppercase() == b.to_uppercase() {
        NameMatch::Ambiguous
    } else {
        NameMatch::Different
    }
}

fn duplicate_names<'a>(names: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    for name in names {
        if seen.iter().any(|previous| name_match(previous, name) != NameMatch::Different) {
            return true;
        }
        seen.push(name);
    }
    false
}

/// Local outcome builder that makes warning vs blocker explicit without changing the public
/// `Preparation` schema, which keeps both as `Problem` lists.
struct WindowsFindings {
    blockers: Vec<Problem>,
    warnings: Vec<Problem>,
}

impl WindowsFindings {
    fn new() -> Self {
        Self { blockers: Vec::new(), warnings: Vec::new() }
    }

    fn block(&mut self, code: &'static str, detail: impl Into<String>) {
        self.blockers.push(Problem { code, detail: detail.into() });
    }

    fn warn(&mut self, code: &'static str, detail: impl Into<String>) {
        self.warnings.push(Problem { code, detail: detail.into() });
    }
}

fn valid_registered(list: &[Registered]) -> Result<(), String> {
    let mut guids = BTreeSet::new();
    let names: Vec<&str> = list.iter().map(|entry| entry.name.as_str()).collect();
    for entry in list {
        let guid = entry.guid.trim_start_matches('{').trim_end_matches('}').to_ascii_lowercase();
        if guid.is_empty() || !guids.insert(guid) {
            return Err("the registry contains duplicate or empty distro identifiers".to_string());
        }
    }
    if names.iter().any(|name| name.is_empty()) || duplicate_names(names) {
        return Err("the registry contains duplicate or empty distro names".to_string());
    }
    Ok(())
}

fn plan_windows_steps(
    inventory: &Inventory,
    facts: &HostFacts,
    registered: &Probe<Vec<Registered>>,
    platform: &PlatformVerdict,
    name: &str,
) -> (Result<(Vec<Step>, bool), Vec<Problem>>, Vec<Problem>) {
    let mut findings = WindowsFindings::new();
    let mut info = None;
    let mut wsl_unknown = false;
    match &inventory.wsl {
        Probe::Present(present) => info = Some(present),
        Probe::Unknown(reason) => {
            findings.block("wsl-unknown", reason.clone());
            wsl_unknown = true;
        }
        Probe::Absent => {}
    }
    let mut registered_list = None;
    match registered {
        Probe::Present(list) => registered_list = Some(list.as_slice()),
        Probe::Unknown(reason) => {
            findings.block("registry-unreadable", format!("the registered distros could not be read: {reason}"));
        }
        Probe::Absent => findings.block("registry-unreadable", "the registered distros were not read"),
    }
    if let Some(list) = registered_list {
        if let Err(detail) = valid_registered(list) {
            findings.block("registry-unreadable", detail);
        }
    }
    let target_registered =
        registered_list.is_some_and(|list| list.iter().any(|r| name_match(&r.name, name) != NameMatch::Different));
    if wsl_unknown {
        if target_registered {
            findings.block("distro-exists", "that name is already in use; existing distros are never changed");
        }
        findings.blockers.extend(facts_problems(facts));
        return (Err(findings.blockers), findings.warnings);
    }
    let Some(list) = registered_list else {
        return (Err(findings.blockers), findings.warnings);
    };
    let Some(info) = info else {
        if !list.is_empty() {
            findings.block("wsl-unknown", "WSL is absent but distros are still registered");
            if target_registered {
                findings.block("distro-exists", "that name is already in use; existing distros are never changed");
            }
            findings.blockers.extend(facts_problems(facts));
            return (Err(findings.blockers), findings.warnings);
        }
        if findings.blockers.is_empty() {
            return (absent_wsl_plan(inventory), findings.warnings);
        }
        findings.blockers.extend(facts_problems(facts));
        return (Err(findings.blockers), findings.warnings);
    };
    if !findings.blockers.is_empty() {
        if target_registered {
            findings.block("distro-exists", "that name is already in use; existing distros are never changed");
        }
        findings.blockers.extend(facts_problems(facts));
        return (Err(findings.blockers), findings.warnings);
    }
    let registered = list;
    // P6: the typed platform verdict decides the platform-only and restart cases before the
    // distro list proxy is consulted.
    if matches!(platform, PlatformVerdict::NotEnabled) {
        if target_registered {
            findings.block("distro-exists", "that name is already in use; existing distros are never changed");
        }
        if !findings.blockers.is_empty() {
            return (Err(findings.blockers), findings.warnings);
        }
        return (Ok((vec![install_platform()], true)), findings.warnings);
    }
    if matches!(platform, PlatformVerdict::VirtualizationOff) {
        findings.block(
            "virtualization-off",
            "firmware virtualization is disabled on this computer",
        );
        if target_registered {
            findings.block("distro-exists", "that name is already in use; existing distros are never changed");
        }
        return (Err(findings.blockers), findings.warnings);
    }
    if matches!(platform, PlatformVerdict::RestartRequired) {
        findings.block(
            "pending-restart",
            "WSL was installed and Windows needs to restart before it can work",
        );
        if target_registered {
            findings.block("distro-exists", "that name is already in use; existing distros are never changed");
        }
        return (Err(findings.blockers), findings.warnings);
    }
    let mut default = None;
    let mut known_list = None;
    let mut empty = false;
    match &info.distros {
        Probe::Present(list) => {
            let duplicate_names = duplicate_names(list.iter().map(|d| d.name.as_str()));
            let defaults: Vec<_> = list.iter().filter(|d| d.is_default).collect();
            let ambiguous_names = list
                .iter()
                .any(|d| registered.iter().any(|r| name_match(&d.name, &r.name) == NameMatch::Ambiguous))
                || registered
                    .iter()
                    .any(|r| list.iter().any(|d| name_match(&r.name, &d.name) == NameMatch::Ambiguous));
            let matches_registry = list.len() == registered.len()
                && list.iter().all(|d| registered.iter().any(|r| name_match(&d.name, &r.name) == NameMatch::Same))
                && registered.iter().all(|r| list.iter().any(|d| name_match(&r.name, &d.name) == NameMatch::Same));
            let default_registered = defaults
                .iter()
                .all(|d| registered.iter().any(|r| name_match(&d.name, &r.name) == NameMatch::Same));
            if duplicate_names {
                findings.block("distro-list-unknown", "the WSL list contains duplicate distro names");
            } else if defaults.len() > 1 {
                findings.block("distro-list-unknown", "the WSL list marks more than one default distro");
            } else if ambiguous_names {
                findings.block("distro-list-unknown", "the WSL list and registry differ only by non-ASCII case");
            } else if !default_registered {
                findings.block("distro-list-unknown", "the default distro is not in the registry");
            } else if !matches_registry {
                findings.block("distro-list-unknown", "the WSL list does not match the registered distros");
            } else {
                known_list = Some(list);
                empty = list.is_empty();
                default = defaults.first().map(|d| d.name.clone());
            }
        }
        Probe::Unknown(_) | Probe::Absent => findings.block(
            "distro-list-unknown",
            "the installed distros could not be listed reliably",
        ),
    }
    if target_registered {
        findings.block("distro-exists", "that name is already in use; existing distros are never changed");
    }
    // P6: ready removes the old WSL2-proven warning/blocker; unknown keeps today's proxy.
    if matches!(platform, PlatformVerdict::Unknown(_)) {
        if empty {
            findings.warn(
                "wsl2-unproven",
                "no listed distro proves WSL2 works; the WSL version alone does not prove virtualization",
            );
        } else if let Some(list) = known_list {
            if !list.iter().any(|d| d.version == WslVersion::V2) {
                findings.block("wsl2-unproven", "no listed distro shows that WSL2 works on this computer");
            }
        }
    }
    findings.blockers.extend(facts_problems(facts));
    if !findings.blockers.is_empty() {
        return (Err(findings.blockers), findings.warnings);
    }
    (distro_plan(name, default), findings.warnings)
}

fn install_platform() -> Step {
    let mut step = Step::new(
        "wsl2",
        "Install WSL without a distro".to_string(),
        wsl(&["--install", "--no-distribution"]),
        "Not undone automatically: Windows features may be used by other programs",
    )
    .check(&["--version"], Expect::WslVersion);
    step.needs_admin = true;
    step.may_restart_windows = true;
    step
}

fn distro_steps(name: &str, default: Option<String>, path: String, text: String) -> Vec<Step> {
    // Read-only checks run as the distro's own user; only the guest commands run as root.
    let inside = |args: &[&'static str]| -> Vec<String> {
        wsl(&[&["--distribution", name, "--exec"], args].concat())
    };
    let listed = Expect::Listed { distro: name.to_string(), default };
    let mut user = Step::new(
        "linux-user",
        "First start: you choose the Linux user and password in a visible window, then type exit".to_string(),
        wsl(&["--distribution", name]),
        "Removed together with the distro",
    )
    .check(&["--distribution", name, "--exec", "/usr/bin/id", "-u"], Expect::UidNonZero)
    .check(&["--distribution", name, "--exec", "/usr/bin/cat", "/etc/os-release"], Expect::Release);
    user.interactive = true;

    let mut conf = Step::new(
        "wsl-conf",
        format!(
            "Send the wwm-guest program to {name} over stdin, install it and run it there as root: it enables systemd in /etc/wsl.conf through the durable core"
        ),
        wsl(&[
            "--distribution",
            name,
            "--user",
            "root",
            "--exec",
            "/usr/bin/install",
            "-D",
            "-m",
            "0755",
            "/dev/stdin",
            GUEST_INSTALL_PATH,
        ]),
        "The durable core removes only this block",
    );
    conf.stdin = true;
    conf.run = Some(wsl(&["--distribution", name, "--user", "root", "--exec", GUEST_INSTALL_PATH, name]));
    conf.file = Some(FileChange { path, text });
    conf.condition = Some(
        "Decided by wwm-guest reading the file once the distro exists: nothing is written if systemd is already enabled, and a [boot] section with another intent is left for review",
    );
    conf.verify.push(Check {
        command: inside(&["/usr/bin/cat", "/etc/wsl.conf"]),
        expect: Expect::SystemdEnabled,
    });

    let mut restart = Step::new(
        "distro-restart",
        "Stop only the new distro so that it reads /etc/wsl.conf again".to_string(),
        wsl(&["--terminate", name]),
        "Nothing to undo",
    );
    restart.condition = Some("Only if wsl-conf wrote the file in this run");
    restart.verify.push(Check {
        command: inside(&["/usr/bin/ps", "-p", "1", "-o", "comm="]),
        expect: Expect::Exactly("systemd".to_string()),
    });

    vec![
        Step::new("wsl2", "WSL is already installed: nothing to do".to_string(), Vec::new(), "Nothing to undo")
            .check(&["--version"], Expect::WslVersion),
        Step::new(
            "distro",
            format!("Download {RELEASE} and register it as {name}, without starting it"),
            wsl(&["--install", RELEASE, "--name", name, "--no-launch", "--version", "2"]),
            &format!("{WSL} --unregister {name}: deletes the distro and everything in it. It always asks first, and only for the distro whose identifier this run recorded"),
        )
        .check(&["--list", "--verbose"], listed),
        user,
        conf,
        restart,
    ]
}
