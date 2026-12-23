use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{Inventory, Probe, ToolInfo, WslVersion};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanError {
    pub code: String,
    pub message: String,
}

impl PlanError {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into() }
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PlanError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeSpec {
    Tool(String),
    Wsl2,
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentDef {
    pub id: String,
    pub requires: Vec<String>,
    pub probe: ProbeSpec,
    pub min_version: Option<String>,
    pub pin: Option<String>,
    pub acceptance: Option<String>,
}

impl ComponentDef {
    fn base(id: &str, probe: ProbeSpec, requires: &[&str]) -> Self {
        Self {
            id: id.to_string(),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            probe,
            min_version: None,
            pin: None,
            acceptance: None,
        }
    }

    pub fn tool(id: &str, requires: &[&str]) -> Self {
        Self::base(id, ProbeSpec::Tool(id.to_string()), requires)
    }

    pub fn wsl2() -> Self {
        Self::base("wsl2", ProbeSpec::Wsl2, &[])
    }

    pub fn unsupported(id: &str, reason: &str, requires: &[&str]) -> Self {
        Self::base(id, ProbeSpec::Unsupported(reason.to_string()), requires)
    }

    pub fn with_min_version(mut self, constraint: &str) -> Self {
        self.min_version = Some(constraint.to_string());
        self
    }

    pub fn with_pin(mut self, pin: &str) -> Self {
        self.pin = Some(pin.to_string());
        self
    }

    pub fn with_acceptance(mut self, acceptance: &str) -> Self {
        self.acceptance = Some(acceptance.to_string());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDef {
    pub extends: Vec<String>,
    pub roots: Vec<String>,
}

impl ProfileDef {
    pub fn new(extends: &[&str], roots: &[&str]) -> Self {
        Self {
            extends: extends.iter().map(|s| s.to_string()).collect(),
            roots: roots.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub profiles: BTreeMap<String, ProfileDef>,
    pub components: BTreeMap<String, ComponentDef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanStatus { Ready, Partial, Pending, Blocked }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus { PresentCompatible, Planned, Pending, Conflict, Unsupported, Blocked }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { None, Install, ResolvePreflight, ManualReview, Unsupported, Blocked }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceState { Present, Absent, Unknown, NotProbed }

impl PlanStatus {
    pub fn label(self) -> &'static str {
        match self { Self::Ready => "ready", Self::Partial => "partial", Self::Pending => "pending", Self::Blocked => "blocked" }
    }
}
impl StepStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::PresentCompatible => "present-compatible", Self::Planned => "planned",
            Self::Pending => "pending", Self::Conflict => "conflict",
            Self::Unsupported => "unsupported", Self::Blocked => "blocked",
        }
    }
}
impl Action {
    fn for_status(status: StepStatus) -> Self {
        match status {
            StepStatus::PresentCompatible => Self::None, StepStatus::Planned => Self::Install,
            StepStatus::Pending => Self::ResolvePreflight, StepStatus::Conflict => Self::ManualReview,
            StepStatus::Unsupported => Self::Unsupported, StepStatus::Blocked => Self::Blocked,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none", Self::Install => "install",
            Self::ResolvePreflight => "resolve-preflight", Self::ManualReview => "manual-review",
            Self::Unsupported => "unsupported", Self::Blocked => "blocked",
        }
    }
}
impl PresenceState {
    fn label(self) -> &'static str {
        match self { Self::Present => "present", Self::Absent => "absent", Self::Unknown => "unknown", Self::NotProbed => "not-probed" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub id: String,
    pub requires: Vec<String>,
    pub presence: PresenceState,
    pub presence_reason: Option<String>,
    pub version: Option<String>,
    pub source: Option<String>,
    pub status: StepStatus,
    pub action: Action,
    pub ready: bool,
    pub reasons: Vec<String>,
    pub blocked_by: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub profile: String,
    pub status: PlanStatus,
    pub components: Vec<PlanStep>,
}

impl Plan {
    pub fn ready(&self) -> bool { self.status == PlanStatus::Ready }

    pub fn to_json(&self) -> String {
        let count = |wanted: StepStatus| self.components.iter().filter(|s| s.status == wanted).count();
        let mut out = format!(
            "{{\"schemaVersion\":1,\"mode\":\"dry-run\",\"readOnly\":true,\"profile\":{},\"status\":{},\"ready\":{},\"counts\":{{\"presentCompatible\":{},\"planned\":{},\"pending\":{},\"conflict\":{},\"unsupported\":{},\"blocked\":{}}},\"components\":[",
            quote(&self.profile), quote(self.status.label()), self.ready(),
            count(StepStatus::PresentCompatible), count(StepStatus::Planned),
            count(StepStatus::Pending), count(StepStatus::Conflict),
            count(StepStatus::Unsupported), count(StepStatus::Blocked),
        );
        for (index, step) in self.components.iter().enumerate() {
            if index > 0 { out.push(','); }
            let presence = match step.presence {
                PresenceState::Present => format!(
                    "{{\"status\":\"present\",\"version\":{},\"source\":{}}}",
                    quote_option(step.version.as_deref()), quote_option(step.source.as_deref())
                ),
                PresenceState::Absent => "{\"status\":\"absent\"}".to_string(),
                other => format!(
                    "{{\"status\":{},\"reason\":{}}}",
                    quote(other.label()), quote(step.presence_reason.as_deref().unwrap_or(""))
                ),
            };
            out.push_str(&format!(
                "{{\"id\":{},\"requires\":{},\"presence\":{},\"status\":{},\"action\":{},\"ready\":{},\"reasons\":{},\"blockedBy\":{}}}",
                quote(&step.id), quote_list(&step.requires), presence, quote(step.status.label()),
                quote(step.action.label()), step.ready, quote_list(&step.reasons), quote_list(&step.blocked_by)
            ));
        }
        out.push_str("]}");
        out
    }
}

pub(crate) fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn quote_list(values: &[String]) -> String {
    format!("[{}]", values.iter().map(|v| quote(v)).collect::<Vec<_>>().join(","))
}

fn quote_option(value: Option<&str>) -> String {
    value.map(quote).unwrap_or_else(|| "null".to_string())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64
        && id.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DebianVersion {
    epoch: u64,
    upstream: String,
    revision: String,
}

impl DebianVersion {
    fn parse(text: &str) -> Result<Self, PlanError> {
        let bad = || PlanError::new("invalid-version", "unsupported Debian version syntax");
        if text.is_empty() || text.contains(char::is_whitespace) { return Err(bad()); }
        let (epoch, rest) = match text.split_once(':') {
            Some((epoch, rest)) => {
                if epoch.is_empty() || !epoch.bytes().all(|b| b.is_ascii_digit()) { return Err(bad()); }
                (epoch.parse().map_err(|_| bad())?, rest)
            }
            None => (0, text),
        };
        let (upstream, revision) = match rest.rsplit_once('-') {
            Some((upstream, revision)) => {
                if revision.is_empty() { return Err(bad()); }
                (upstream, revision)
            }
            None => (rest, ""),
        };
        // Text such as "unknown" would otherwise sort above every numeric version.
        if !upstream.starts_with(|c: char| c.is_ascii_digit()) || !valid_chars(upstream, true) || !valid_chars(revision, false) {
            return Err(bad());
        }
        Ok(Self { epoch, upstream: upstream.to_string(), revision: revision.to_string() })
    }

    fn compare(&self, other: &Self) -> Ordering {
        self.epoch.cmp(&other.epoch)
            .then_with(|| verrev_cmp(&self.upstream, &other.upstream))
            .then_with(|| verrev_cmp(&self.revision, &other.revision))
    }
}

fn valid_chars(text: &str, allow_hyphen: bool) -> bool {
    text.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'~')
            || (allow_hyphen && (b == b'-' || b == b':'))
    })
}

fn debian_order(c: u8) -> i32 {
    if c == b'~' { -1 }
    else if c == 0 || c.is_ascii_digit() { 0 }
    else if c.is_ascii_alphabetic() { c as i32 }
    else { c as i32 + 256 }
}

fn verrev_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let mut first_diff = 0i32;
        while (i < a.len() && !a[i].is_ascii_digit()) || (j < b.len() && !b[j].is_ascii_digit()) {
            let ac = debian_order(a.get(i).copied().unwrap_or(0));
            let bc = debian_order(b.get(j).copied().unwrap_or(0));
            if ac != bc { return ac.cmp(&bc); }
            i += 1; j += 1;
        }
        while i < a.len() && a[i] == b'0' { i += 1; }
        while j < b.len() && b[j] == b'0' { j += 1; }
        while i < a.len() && j < b.len() && a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            if first_diff == 0 { first_diff = a[i] as i32 - b[j] as i32; }
            i += 1; j += 1;
        }
        if i < a.len() && a[i].is_ascii_digit() { return Ordering::Greater; }
        if j < b.len() && b[j].is_ascii_digit() { return Ordering::Less; }
        if first_diff != 0 { return first_diff.cmp(&0); }
    }
    Ordering::Equal
}

struct Constraint {
    gte: bool,
    version: DebianVersion,
}

fn parse_constraint(text: &str) -> Result<Constraint, PlanError> {
    let trimmed = text.trim();
    let (gte, rest) = if let Some(rest) = trimmed.strip_prefix(">=") {
        (true, rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('=') {
        (false, rest.trim())
    } else {
        (false, trimmed)
    };
    if rest.is_empty() || rest.starts_with(['>', '<', '!', '~', '^']) {
        return Err(PlanError::new("invalid-constraint", "unsupported version constraint"));
    }
    let version = DebianVersion::parse(rest)
        .map_err(|_| PlanError::new("invalid-constraint", "unsupported version constraint"))?;
    Ok(Constraint { gte, version })
}

fn satisfies(version: &str, constraint: &Constraint) -> Result<bool, PlanError> {
    let parsed = DebianVersion::parse(version)?;
    let order = parsed.compare(&constraint.version);
    Ok(if constraint.gte { order != Ordering::Less } else { order == Ordering::Equal })
}

fn check_cycles(
    id: &str,
    edges: &dyn Fn(&str) -> Vec<String>,
    done: &mut BTreeSet<String>,
    stack: &mut Vec<String>,
) -> Result<(), PlanError> {
    if done.contains(id) { return Ok(()); }
    if let Some(pos) = stack.iter().position(|item| item == id) {
        let mut chain = stack[pos..].to_vec();
        chain.push(id.to_string());
        return Err(PlanError::new("cycle", format!("cycle: {}", chain.join(" -> "))));
    }
    stack.push(id.to_string());
    for next in edges(id) { check_cycles(&next, edges, done, stack)?; }
    stack.pop();
    done.insert(id.to_string());
    Ok(())
}

impl Catalog {
    pub fn builtin() -> Self {
        let mut catalog = Catalog::default();
        let tools = [
            ("bash", &[][..]), ("git", &[][..]), ("curl", &[][..]), ("wget", &[][..]),
            ("jq", &[][..]), ("ripgrep", &[][..]), ("fd", &[][..]), ("fzf", &[][..]),
            ("zoxide", &[][..]), ("eza", &[][..]), ("starship", &[][..]),
            ("lazygit", &["git"][..]), ("delta", &["git"][..]), ("fastfetch", &[][..]),
            ("node", &[][..]), ("npm", &["node"][..]), ("python3", &[][..]),
            ("pip3", &["python3"][..]), ("go", &[][..]), ("dotnet", &[][..]), ("neovim", &[][..]),
        ];
        catalog.components.insert("wsl2".to_string(), ComponentDef::wsl2());
        for (id, requires) in tools {
            let component = ComponentDef::tool(id, requires);
            catalog.components.insert(component.id.clone(), component);
        }
        let unsupported = [
            ("nerd-font", "no verified font asset/install recipe in this read-only slice", &[][..]),
            ("ghostty", "no verified Ubuntu 26.04 terminal recipe in this read-only slice", &["nerd-font"][..]),
            ("gentle-shell-gpui", "no pinned release/checksum in catalog", &[][..]),
            ("opencode", "provider/auth recipe not in read-only plan slice", &[][..]),
            ("nvim-portable", "no pinned Neovim release/checksum in catalog", &[][..]),
            ("nvim-devtop", "no verified Neovim profile recipe in this slice", &["nvim-portable"][..]),
        ];
        for (id, reason, requires) in unsupported {
            let component = ComponentDef::unsupported(id, reason, requires);
            catalog.components.insert(component.id.clone(), component);
        }
        let profiles = [
            ("wsl-base", ProfileDef::new(&[], &["wsl2", "bash", "git", "curl", "wget"])),
            ("cli", ProfileDef::new(&["wsl-base"], &[
                "jq", "ripgrep", "fd", "fzf", "zoxide", "eza", "starship", "lazygit", "delta", "fastfetch",
            ])),
            ("devtop", ProfileDef::new(&["cli"], &[
                "node", "npm", "python3", "pip3", "go", "dotnet", "ghostty", "nerd-font",
                "gentle-shell-gpui", "opencode", "nvim-portable", "nvim-devtop",
            ])),
        ];
        for (id, profile) in profiles { catalog.profiles.insert(id.to_string(), profile); }
        catalog
    }

    pub fn validate(&self) -> Result<(), PlanError> {
        for (id, profile) in &self.profiles {
            if !valid_id(id) { return Err(PlanError::new("invalid-id", "invalid profile id")); }
            for parent in &profile.extends {
                if !valid_id(parent) { return Err(PlanError::new("invalid-id", "invalid profile reference")); }
                if !self.profiles.contains_key(parent) {
                    return Err(PlanError::new("missing-dependency", format!("profile {id} extends unknown profile {parent}")));
                }
            }
            for root in &profile.roots {
                if !valid_id(root) { return Err(PlanError::new("invalid-id", "invalid component reference")); }
                if !self.components.contains_key(root) {
                    return Err(PlanError::new("missing-dependency", format!("profile {id} requires unknown component {root}")));
                }
            }
        }
        for (id, component) in &self.components {
            if !valid_id(id) || component.id != *id {
                return Err(PlanError::new("invalid-id", "invalid component id"));
            }
            for dependency in &component.requires {
                if !valid_id(dependency) { return Err(PlanError::new("invalid-id", "invalid dependency reference")); }
                if !self.components.contains_key(dependency) {
                    return Err(PlanError::new("missing-dependency", format!("component {id} requires unknown component {dependency}")));
                }
            }
            if let Some(constraint) = &component.min_version { parse_constraint(constraint)?; }
        }
        let profile_edges = |id: &str| self.profiles.get(id).map(|p| p.extends.clone()).unwrap_or_default();
        let mut done = BTreeSet::new();
        for id in self.profiles.keys() { check_cycles(id, &profile_edges, &mut done, &mut Vec::new())?; }
        let component_edges = |id: &str| self.components.get(id).map(|c| c.requires.clone()).unwrap_or_default();
        let mut done = BTreeSet::new();
        for id in self.components.keys() { check_cycles(id, &component_edges, &mut done, &mut Vec::new())?; }
        Ok(())
    }

    pub fn resolve_order(&self, profile: &str) -> Result<Vec<String>, PlanError> {
        self.validate()?;
        if !valid_id(profile) { return Err(PlanError::new("invalid-id", "invalid profile id syntax")); }
        if !self.profiles.contains_key(profile) { return Err(PlanError::new("unknown-profile", "unknown profile")); }
        let mut roots = Vec::new();
        let mut seen = BTreeSet::new();
        self.collect_roots(profile, &mut seen, &mut roots);
        let mut order = Vec::new();
        let mut done = BTreeSet::new();
        for root in roots { self.visit_component(&root, &mut done, &mut order); }
        Ok(order)
    }

    fn collect_roots(&self, profile: &str, seen: &mut BTreeSet<String>, roots: &mut Vec<String>) {
        if !seen.insert(profile.to_string()) { return; }
        if let Some(def) = self.profiles.get(profile) {
            for parent in &def.extends { self.collect_roots(parent, seen, roots); }
            roots.extend(def.roots.iter().cloned());
        }
    }

    fn visit_component(&self, id: &str, done: &mut BTreeSet<String>, order: &mut Vec<String>) {
        if !done.insert(id.to_string()) { return; }
        if let Some(component) = self.components.get(id) {
            for dependency in &component.requires {
                self.visit_component(dependency, done, order);
            }
        }
        order.push(id.to_string());
    }

    pub fn plan(&self, profile: &str, inventory: &Inventory) -> Result<Plan, PlanError> {
        let order = self.resolve_order(profile)?;
        let mut steps = Vec::with_capacity(order.len());
        let mut statuses = BTreeMap::new();
        for id in order {
            let def = &self.components[&id];
            let mut eval = evaluate(def, inventory);
            let mut blocked_by = Vec::new();
            if eval.status != StepStatus::Unsupported {
                for dependency in &def.requires {
                    let ready = matches!(statuses.get(dependency), Some(StepStatus::PresentCompatible) | Some(StepStatus::Planned));
                    if !ready { blocked_by.push(dependency.clone()); }
                }
                if !blocked_by.is_empty() {
                    eval.status = StepStatus::Blocked;
                    eval.reasons.push(format!("blocked by dependency: {}", blocked_by.join(", ")));
                }
            }
            let ready = matches!(eval.status, StepStatus::PresentCompatible | StepStatus::Planned);
            let step = PlanStep {
                id: id.clone(),
                requires: def.requires.clone(),
                presence: eval.presence,
                presence_reason: eval.presence_reason,
                version: eval.version,
                source: eval.source,
                status: eval.status,
                action: Action::for_status(eval.status),
                ready,
                reasons: eval.reasons,
                blocked_by,
            };
            statuses.insert(id, step.status);
            steps.push(step);
        }
        let has_blocked = steps.iter().any(|s| matches!(s.status, StepStatus::Blocked | StepStatus::Conflict));
        let has_pending = steps.iter().any(|s| s.status == StepStatus::Pending);
        let has_unsupported = steps.iter().any(|s| s.status == StepStatus::Unsupported);
        let status = if has_blocked { PlanStatus::Blocked }
            else if has_pending { PlanStatus::Pending }
            else if has_unsupported { PlanStatus::Partial }
            else { PlanStatus::Ready };
        Ok(Plan { profile: profile.to_string(), status, components: steps })
    }
}

pub fn plan_builtin(profile: &str, inventory: &Inventory) -> Result<Plan, PlanError> {
    Catalog::builtin().plan(profile, inventory)
}

struct Evaluated {
    presence: PresenceState,
    presence_reason: Option<String>,
    version: Option<String>,
    source: Option<String>,
    status: StepStatus,
    reasons: Vec<String>,
}

fn evaluate(def: &ComponentDef, inventory: &Inventory) -> Evaluated {
    match &def.probe {
        ProbeSpec::Unsupported(reason) => Evaluated {
            presence: PresenceState::NotProbed,
            presence_reason: Some(reason.clone()),
            version: None,
            source: None,
            status: StepStatus::Unsupported,
            reasons: vec![reason.clone()],
        },
        ProbeSpec::Wsl2 => evaluate_wsl2(def, inventory),
        ProbeSpec::Tool(tool_id) => evaluate_tool(def, tool_id, inventory),
    }
}

fn evaluate_wsl2(def: &ComponentDef, inventory: &Inventory) -> Evaluated {
    match &inventory.running_distro {
        Probe::Present(distro) => match &distro.wsl_version {
            Probe::Present(WslVersion::V2) => Evaluated {
                presence: PresenceState::Present,
                presence_reason: None,
                version: Some("wsl2".to_string()),
                source: Some("running_distro".to_string()),
                status: StepStatus::PresentCompatible,
                reasons: Vec::new(),
            },
            Probe::Present(version) => {
                let label = version.label();
                let reason = if *version == WslVersion::V1 {
                    "WSL2 is required; WSL1 conversion is blocked pending backup and consent".to_string()
                } else {
                    format!("unsupported WSL version {label}; WSL2 required")
                };
                Evaluated {
                    presence: PresenceState::Present,
                    presence_reason: None,
                    version: Some(label),
                    source: Some("running_distro".to_string()),
                    status: StepStatus::Conflict,
                    reasons: vec![reason],
                }
            }
            Probe::Unknown(reason) => unknown_eval(format!("WSL version unknown: {reason}")),
            Probe::Absent => unknown_eval("WSL version unavailable".to_string()),
        },
        Probe::Unknown(reason) => unknown_eval(format!("WSL inventory unavailable: {reason}")),
        Probe::Absent => absent_eval(def),
    }
}

fn evaluate_tool(def: &ComponentDef, tool_id: &str, inventory: &Inventory) -> Evaluated {
    let tools = match &inventory.tools {
        Probe::Present(tools) => tools,
        Probe::Absent => return unknown_eval("tool inventory absent".to_string()),
        Probe::Unknown(reason) => return unknown_eval(format!("tool inventory unavailable: {reason}")),
    };
    let Some(entry) = tools.iter().find(|tool| tool.id == tool_id) else {
        return unknown_eval("tool id not reported by inventory".to_string());
    };
    match &entry.status {
        Probe::Present(info) => present_eval(def, info),
        Probe::Absent => absent_eval(def),
        Probe::Unknown(reason) => unknown_eval(format!("presence unknown: {reason}")),
    }
}

fn present_eval(def: &ComponentDef, info: &ToolInfo) -> Evaluated {
    let mut status = StepStatus::PresentCompatible;
    let mut reasons = Vec::new();
    if let Some(text) = &def.min_version {
        match parse_constraint(text) {
            Ok(constraint) => match &info.version {
                Some(version) => match satisfies(version, &constraint) {
                    Ok(true) => {}
                    Ok(false) => {
                        status = StepStatus::Conflict;
                        reasons.push(format!("installed version {version} does not satisfy {text}"));
                    }
                    Err(_) => {
                        status = StepStatus::Pending;
                        reasons.push(format!("installed version unsupported for constraint {text}"));
                    }
                },
                None => {
                    status = StepStatus::Pending;
                    reasons.push(format!("installed version not evidenced for constraint {text}"));
                }
            },
            Err(error) => {
                status = StepStatus::Pending;
                reasons.push(error.message);
            }
        }
    }
    Evaluated {
        presence: PresenceState::Present,
        presence_reason: None,
        version: info.version.clone(),
        source: Some(info.source.clone()),
        status,
        reasons,
    }
}

fn absent_eval(def: &ComponentDef) -> Evaluated {
    let mut reasons = Vec::new();
    if def.pin.is_none() { reasons.push("unresolved pin: no pinned version/checksum in catalog".to_string()); }
    if def.acceptance.is_none() { reasons.push("unverified recipe: no acceptance evidence".to_string()); }
    if let (Some(pin), Some(text)) = (&def.pin, &def.min_version) {
        if let Ok(constraint) = parse_constraint(text) {
            match satisfies(pin, &constraint) {
                Ok(true) => {}
                Ok(false) => reasons.push(format!("pinned version {pin} does not satisfy {text}")),
                Err(_) => reasons.push(format!("pinned version unsupported for {text}")),
            }
        }
    }
    let status = if reasons.is_empty() { StepStatus::Planned } else { StepStatus::Pending };
    Evaluated {
        presence: PresenceState::Absent,
        presence_reason: None,
        version: None,
        source: None,
        status,
        reasons,
    }
}

fn unknown_eval(detail: String) -> Evaluated {
    Evaluated {
        presence: PresenceState::Unknown,
        presence_reason: Some(detail.clone()),
        version: None,
        source: None,
        status: StepStatus::Pending,
        reasons: vec![format!("presence unknown: {detail}")],
    }
}
