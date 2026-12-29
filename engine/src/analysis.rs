//! The read-only analysis of ONE existing distro (T5a; rules N4-N10, E1-E7): what is
//! installed, where from, which version, and small notes the page can offer actions for.
//!
//! Differences from the older Windows-side `detect_tools` (lib.rs): that one inventories the
//! machine that RUNS the manager (dpkg status file plus a few fixed paths); this one walks one
//! real distro through a constant read-only script, sees the login shell's own PATH, known
//! install places (Homebrew, NVM, `~/.dotnet`, `~/.local/bin`, `~/go/bin`, `~/.cargo/bin`,
//! `/opt`, `/usr/local`, snap) and reports versions, origins and notes. `plan.rs` checks tools
//! while BUILDING a new distro; this one only looks at a distro the user already has.
//!
//! The script never writes and never asks for a password: it runs as the distro's default
//! user through `wsl -d NAME --exec` (no `-u`), so `sudo` would hang it. Distros of other
//! programs (Docker Desktop's helpers) are only marked here (`other_program`, N2); the page
//! never offers them, and no other name is special anywhere in the engine.

use std::collections::HashMap;
use std::time::Duration;

use crate::apply::Cancel;
use crate::host::Host;
use crate::store::StoreError;
use crate::{decode_windows_text, CommandOutput};

/// How long a single `--list` answer may take (same budget as the backup's running check).
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// What the script leaves free at the end: the slowest single component (`git`: its version, or
/// its two settings, up to 12 s each) must still fit once its last check of the clock passed.
const SCRIPT_MARGIN: Duration = Duration::from_secs(30);

/// One analysis group: the component ids it covers and whether the page ticks it by default.
pub struct Group {
    pub id: &'static str,
    pub default: bool,
    pub tools: &'static [&'static str],
}

/// The four fixed groups. Only the basic group is ticked by default (E1).
static GROUPS: [Group; 4] = [
    Group {
        id: "basic",
        default: true,
        tools: &["bash", "git", "curl", "wget", "jq"],
    },
    Group {
        id: "terminal",
        default: false,
        tools: &[
            "ripgrep", "fd", "fzf", "zoxide", "eza", "starship", "lazygit", "delta", "fastfetch",
            "ghostty", "nerd-font",
        ],
    },
    Group {
        id: "development",
        default: false,
        tools: &["node", "npm", "python3", "pip3", "go", "dotnet", "opencode"],
    },
    Group {
        id: "editor",
        default: false,
        tools: &["neovim"],
    },
];

/// The component groups, in page order.
pub fn groups() -> &'static [Group] {
    &GROUPS
}

/// Documented minimum versions. **None is agreed yet** (F2): until the user agrees one, no
/// component can ever read as `old`. The mechanism below stays, ready for the first entry.
static MINIMUMS: &[(&str, (u64, u64))] = &[];

fn documented_minimum(id: &str) -> Option<(u64, u64)> {
    MINIMUMS.iter().find(|entry| entry.0 == id).map(|entry| entry.1)
}

/// Distros that belong to other programs (Docker Desktop's helpers): the page must keep them
/// out of the analysis list, exactly like out of every other distro list (N2). No other name
/// is special anywhere in the engine.
pub fn other_program(name: &str) -> bool {
    name.eq_ignore_ascii_case("docker-desktop") || name.eq_ignore_ascii_case("docker-desktop-data")
}

/// How long the script may run: it walks PATH and known places, and asks the login shell once.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub script: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            script: Duration::from_secs(120),
        }
    }
}

/// What is known about one component of one distro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolState {
    /// Found and, where a minimum is documented, not older than it.
    Ready,
    /// Found but older than its documented minimum (E5).
    Old,
    /// Not in the login shell's PATH, but found in a known install place (N5).
    NotFoundByTerminal,
    /// Found nowhere.
    Missing,
    /// The script could not answer for this component — never read as `missing` (N5).
    NotChecked,
}

impl ToolState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ToolState::Ready => "ready",
            ToolState::Old => "old",
            ToolState::NotFoundByTerminal => "not-found-by-terminal",
            ToolState::Missing => "missing",
            ToolState::NotChecked => "not-checked",
        }
    }
}

/// Whether the distro's default login shell answered with its PATH (N4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginShell {
    Ok,
    Failed,
    Unknown,
}

impl LoginShell {
    pub fn as_str(&self) -> &'static str {
        match self {
            LoginShell::Ok => "ok",
            LoginShell::Failed => "failed",
            LoginShell::Unknown => "unknown",
        }
    }
}

/// Whether the distro was analysed, or a start needs the user's consent first (N8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalysisState {
    Analysed,
    NeedsStart,
}

impl AnalysisState {
    pub fn as_str(&self) -> &'static str {
        match self {
            AnalysisState::Analysed => "analysed",
            AnalysisState::NeedsStart => "needs-start",
        }
    }
}

/// One component's result: name, state, version, origin, notes — never file contents or paths
/// (E2). `configs` carries the generic folder names of Neovim configurations found (N6);
/// `copies` carries the origin words of every other copy of the same component (N5, F6).
#[derive(Clone, Debug)]
pub struct ToolResult {
    pub id: &'static str,
    pub group: &'static str,
    pub state: ToolState,
    pub version: Option<String>,
    pub origin: Option<&'static str>,
    pub notes: Vec<&'static str>,
    pub configs: Vec<String>,
    pub copies: Vec<&'static str>,
}

/// The analysis of one distro.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub guid: String,
    pub name: String,
    pub state: AnalysisState,
    /// The script started the distro because the user allowed it (N8).
    pub started: bool,
    /// The distro's default user is root (N5): the result says so.
    pub default_user_root: bool,
    pub login_shell: LoginShell,
    pub tools: Vec<ToolResult>,
}

impl Analysis {
    pub fn needs_start(&self) -> bool {
        self.state == AnalysisState::NeedsStart
    }

    /// The JSON form the page reads: names, states, versions, origins, notes — no paths, no
    /// file contents (E2).
    pub fn to_json(&self) -> String {
        let mut json = String::from("{\"guid\":");
        json_str(&mut json, &self.guid);
        json.push_str(",\"name\":");
        json_str(&mut json, &self.name);
        json.push_str(",\"state\":");
        json_str(&mut json, self.state.as_str());
        json.push_str(&format!(
            ",\"started\":{},\"defaultUserRoot\":{},\"loginShell\":",
            self.started, self.default_user_root
        ));
        json_str(&mut json, self.login_shell.as_str());
        json.push_str(",\"tools\":[");
        for (index, tool) in self.tools.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str("{\"id\":");
            json_str(&mut json, tool.id);
            json.push_str(",\"group\":");
            json_str(&mut json, tool.group);
            json.push_str(",\"state\":");
            json_str(&mut json, tool.state.as_str());
            json.push_str(",\"version\":");
            match &tool.version {
                Some(version) => json_str(&mut json, version),
                None => json.push_str("null"),
            }
            json.push_str(",\"origin\":");
            match tool.origin {
                Some(origin) => json_str(&mut json, origin),
                None => json.push_str("null"),
            }
            json.push_str(",\"notes\":[");
            for (index, note) in tool.notes.iter().enumerate() {
                if index > 0 {
                    json.push(',');
                }
                json_str(&mut json, note);
            }
            json.push_str("],\"configs\":[");
            for (index, config) in tool.configs.iter().enumerate() {
                if index > 0 {
                    json.push(',');
                }
                json_str(&mut json, config);
            }
            json.push_str("],\"copies\":[");
            for (index, copy) in tool.copies.iter().enumerate() {
                if index > 0 {
                    json.push(',');
                }
                json_str(&mut json, copy);
            }
            json.push_str("]}");
        }
        json.push_str("]}");
        json
    }
}

pub(crate) fn json_str(json: &mut String, text: &str) {
    json.push('"');
    for c in text.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            c if (c as u32) < 0x20 => json.push_str(&format!("\\u{:04x}", c as u32)),
            c => json.push(c),
        }
    }
    json.push('"');
}

/// The constant read-only script. One answer line per fact (`fact<TAB>id<TAB>value`, values
/// escaped) and one final `WWM-END<TAB><count>` line. `/bin/sh`-compatible (dash); it writes
/// nothing, asks no password, starts at `/` so `git` never reads a repository's settings, and
/// asks the user's login shell once for its PATH and the commands it knows by name.
///
/// argv: `<budget-seconds> <id...>`. Past the budget the remaining components answer `miss`
/// (not checked) instead of the whole answer being lost (F11).
pub const ANALYSIS_SCRIPT: &str = r##"## Win WSL Manager: read-only analysis of this one distro (E1-E7, N4-N5, N2, N7, N8).
## Runs as the distro's default user via `wsl -d NAME --exec /bin/sh -c <this> sh <budget> <ids...>`.
## It writes nothing and asks for no password. Answers with `fact<TAB>id<TAB>value`
## lines (values escaped, no paths leave the distro) and one final `WWM-END<TAB><count>`.

cd / || exit 1

## The tools are only asked for their version; these keep them from leaving logs or caches.
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1 DOTNET_NOLOGO=1
export npm_config_logs_max=0 npm_config_update_notifier=false PYTHONDONTWRITEBYTECODE=1

budget=${1:-0}; shift

t0=$(date +%s 2>/dev/null)
nl='
'
## The script's own `timeout`, found before the user's PATH is used.
limit=$(command -v timeout 2>/dev/null)
time_left() {
  [ "$budget" -ge 1 ] || return 1
  now=$(date +%s 2>/dev/null)
  ## Without a clock nothing says there is time left.
  [ -n "$t0" ] && [ -n "$now" ] || return 1
  [ "$((now - t0))" -lt "$budget" ]
}

n=0
out() { printf '%s\t%s\t%s\n' "$1" "$2" "$3"; n=$((n + 1)); }

esc() { printf '%s' "$1" | tr '\n\r\t\\' '\001\002\003\004' | sed -e 's/\x04/\\\\/g' -e 's/\x01/\\n/g' -e 's/\x02/\\r/g' -e 's/\x03/\\t/g'; }

## Windows mounts are known from the real mount list (9p, drvfs, virtiofs), not only /mnt/<letter> (F7).
winmounts=
if [ -r /proc/mounts ]; then
  while IFS=' ' read -r dev mp fstype rest; do
    case $fstype in
      9p|drvfs|virtiofs) winmounts="$winmounts$mp$nl" ;;
    esac
  done < /proc/mounts
fi

## Its own subshell: it is also called while a PATH is being split by colons.
is_win_entry() (
  case $1 in
    /mnt/[a-zA-Z]/*|/mnt/[a-zA-Z]) exit 0 ;;
  esac
  IFS=$nl; set -f
  for m in $winmounts; do
    case $1 in
      "$m"/*|"$m") exit 0 ;;
    esac
  done
  exit 1
)

uid=$(id -u 2>/dev/null)
out user - "$(esc "${uid:-?}")"

user_name=$(id -un 2>/dev/null)
shell=$(getent passwd "$user_name" 2>/dev/null | cut -d: -f7)
[ -n "$shell" ] || shell=$(grep "^${user_name}:" /etc/passwd 2>/dev/null | cut -d: -f7)

## The user's own shell is asked once, bounded; a greeting or a hang cannot forge facts
## because only the text between the marker characters is read (N4). The time limit ends
## with KILL, because an interactive shell ignores TERM. `sed` quits at the end marker (mawk
## would wait for a full buffer), and a mark of our own follows `timeout`: programs left behind
## by the start-up files may hold the output open, but not the answer (F4). After the PATH the
## shell is asked, by name, which commands it knows (F5); `|| true` survives a `set -e`.
m1=$(printf '\037'); m2=$(printf '\036'); m3=$(printf '\034'); m4=$(printf '\035'); m5=$(printf '\027')
answer=
if [ -n "$shell" ] && time_left && [ -n "$limit" ]; then
  answer=$({ "$limit" -k 2 10 "$shell" -l -i -c 'printf "\037%s\036\n" "$PATH"
printf "\034\n"
printf "\nbash\t"; command -v bash || true
printf "\ngit\t"; command -v git || true
printf "\ncurl\t"; command -v curl || true
printf "\nwget\t"; command -v wget || true
printf "\njq\t"; command -v jq || true
printf "\nripgrep\t"; command -v rg || true
printf "\nfd\t"; command -v fd || true
printf "\nfd\t"; command -v fdfind || true
printf "\nfzf\t"; command -v fzf || true
printf "\nzoxide\t"; command -v zoxide || true
printf "\neza\t"; command -v eza || true
printf "\nstarship\t"; command -v starship || true
printf "\nlazygit\t"; command -v lazygit || true
printf "\ndelta\t"; command -v delta || true
printf "\nfastfetch\t"; command -v fastfetch || true
printf "\nghostty\t"; command -v ghostty || true
printf "\nnode\t"; command -v node || true
printf "\nnpm\t"; command -v npm || true
printf "\npython3\t"; command -v python3 || true
printf "\npip3\t"; command -v pip3 || true
printf "\ngo\t"; command -v go || true
printf "\ndotnet\t"; command -v dotnet || true
printf "\nopencode\t"; command -v opencode || true
printf "\nneovim\t"; command -v nvim || true
printf "\n\035\n"' </dev/null 2>/dev/null; printf '\n%s\n' "$m5"; } | sed -e "/$m4/q" -e "/$m5/q")
fi
## Only a whole answer counts: cut before the end mark, what it does not name is unknown.
lpath=; cmdblock=
case $answer in
  *"$m1"*"$m2"*"$m3"*"$m4"*)
    lpath=${answer##*"$m1"}
    lpath=${lpath%%"$m2"*}
    cmdblock=${answer##*"$m3"}
    cmdblock=${cmdblock%%"$m4"*}
    ;;
esac
shellstate=failed
lfiltered=
if [ -n "$lpath" ]; then
  shellstate=ok
  ## Entries on Windows drives never count as installed in Linux, by /mnt/<letter> and by
  ## the real mount list (E3, F7).
  set -f
  oldifs=$IFS; IFS=:
  for entry in $lpath; do
    case $entry in
      /mnt/[a-zA-Z]/*|/mnt/[a-zA-Z]|'') ;;
      *) is_win_entry "$entry" || lfiltered="$lfiltered$entry:" ;;
    esac
  done
  IFS=$oldifs
  set +f
  lfiltered=${lfiltered%:}
fi
out shell - "$shellstate"

## With the shell failed, the standard PATH is searched instead (F1); the engine then reads
## a tool found there as ready, and one found only in a known place or nowhere as not checked.
in_path() (
  if [ "$shellstate" = ok ]; then search=$lfiltered; else search=$PATH; fi
  IFS=:; set -f
  for entry in $search; do
    case $entry in /*) ;; *) continue ;; esac
    [ -f "$entry/$1" ] && [ -x "$entry/$1" ] || continue
    ## A link to a Windows program does not hide a Linux one further on (F7).
    is_win_entry "$(real_of "$entry/$1")" && continue
    printf '%s' "$entry/$1"
    exit 0
  done
  exit 1
)

## What the shell said about one component, one answer per line: a path, a name or an alias.
said() { printf '%s\n' "$cmdblock" | sed -n "s/^$1	//p"; }

## The program the shell itself names, as a path or as an alias to a path. It covers what
## cannot be searched for, like the `~` that bash accepts inside PATH.
shell_file() {
  said "$1" | {
    while IFS= read -r a; do
      case $a in
        "alias "*=*)
          a=${a#*=}; a=${a#[\'\"]}; a=${a%[\'\"]}
          ## The first word, unless the whole text is a file: its folder may have spaces.
          [ -f "$a" ] || a=${a%% *}
          ## Another program, or a launcher that then runs the tool, is not the tool.
          same=
          for name in $(bin_names "$1"); do
            case ${a##*/} in "$name"|"$name".*) same=y ;; esac
          done
          [ -n "$same" ] || continue
          ;;
      esac
      case $a in "~/"*) a=$HOME/${a#"~/"} ;; esac
      case $a in /*) ;; *) continue ;; esac
      [ -f "$a" ] && [ -x "$a" ] || continue
      is_win_entry "$(real_of "$a")" && continue
      printf '%s' "$a"
      exit 0
    done
    exit 1
  }
}

## The shell knows the name without a file behind it: `f` a function, `a` an alias (F5).
shellknows() {
  said "$1" | {
    while IFS= read -r a; do
      case $a in
        ''|/*) ;;
        "alias "*) printf a; exit 0 ;;
        *) printf f; exit 0 ;;
      esac
    done
    exit 1
  }
}

known_place() {
  if [ -n "$HOME" ]; then
    for d in "$HOME/.local/bin" "$HOME/bin" "$HOME/.cargo/bin" "$HOME/go/bin" "$HOME/.dotnet" "$HOME/.dotnet/tools" "$HOME/.opencode/bin" "$HOME/.fzf/bin" "$HOME/.linuxbrew/bin" "$HOME/.linuxbrew/sbin"; do
      [ -f "$d/$1" ] && [ -x "$d/$1" ] && { printf '%s' "$d/$1"; return 0; }
    done
  fi
  for d in /home/linuxbrew/.linuxbrew/bin /home/linuxbrew/.linuxbrew/sbin; do
    [ -f "$d/$1" ] && [ -x "$d/$1" ] && { printf '%s' "$d/$1"; return 0; }
  done
  if [ -n "$HOME" ] && [ -d "$HOME/.nvm/versions/node" ]; then
    for d in "$HOME/.nvm/versions/node"/*/bin; do
      [ -f "$d/$1" ] && [ -x "$d/$1" ] && { printf '%s' "$d/$1"; return 0; }
    done
  fi
  for d in /usr/bin /bin /opt/*/bin /opt/*/ /usr/local/bin /usr/local/sbin /usr/local/go/bin /snap/bin; do
    [ -f "$d/$1" ] && [ -x "$d/$1" ] && { printf '%s' "$d/$1"; return 0; }
  done
  return 1
}

## Ubuntu and other distros ship some tools under different names (E4); both names count.
bin_names() {
  case $1 in
    ripgrep) printf 'rg' ;;
    fd) printf 'fd\nfdfind' ;;
    neovim) printf 'nvim' ;;
    *) printf '%s' "$1" ;;
  esac
}

find_in() { # $1: path|place, $2: id
  for name in $(bin_names "$2"); do
    if [ "$1" = path ]; then found=$(in_path "$name"); else found=$(known_place "$name"); fi
    [ -n "$found" ] && { printf '%s' "$found"; return 0; }
  done
  return 1
}

real_of() {
  real=$(readlink -f "$1" 2>/dev/null) || real=
  [ -n "$real" ] || real=$1
  printf '%s' "$real"
}

## Where a tool comes from, as a word: the page shows it, no paths travel (E2, E4).
origin_of() {
  case $1 in
    *.nvm/*) printf nvm; return ;;
  esac
  if [ -n "$HOME" ]; then
    case $1 in
      "$HOME"/.linuxbrew/*) printf brew; return ;;
      "$HOME"/*) printf user; return ;;
    esac
  fi
  case $1 in
    /home/linuxbrew/*) printf brew ;;
    /opt/*) printf opt ;;
    /snap/*) printf snap ;;
    /usr/local/*) printf local ;;
    *) printf system ;;
  esac
}

## Runs a tool, bounded, with its own folder and the user's PATH first: the npm of NVM needs
## the node next to it.
## A program it leaves behind cannot hold the answer. Without `timeout` nothing is run.
ask() {
  [ -n "$limit" ] || return 0
  tool=$1; shift
  { PATH="${tool%/*}:${lfiltered:+$lfiltered:}$PATH" "$limit" -k 2 10 "$tool" "$@" </dev/null 2>/dev/null
    printf '\n%s\n' "$m5"; } | sed -n -e "/$m5/q" -e p
}

## `apt` is only claimed when the package database confirms the file (E4); merged folders
## count too, so a file under /bin is also asked for without /usr (F9).
is_apt() {
  command -v dpkg >/dev/null 2>&1 || return 1
  dpkg -S "$1" >/dev/null 2>&1 && return 0
  case $1 in
    /bin/*) dpkg -S "/usr/bin/${1#/bin/}" >/dev/null 2>&1 && return 0 ;;
    /sbin/*) dpkg -S "/usr/sbin/${1#/sbin/}" >/dev/null 2>&1 && return 0 ;;
  esac
  return 1
}

version_of() { # $1: binary, $2: id — the first lines only, with a length limit (F8)
  case $2 in
    go) vopt=version ;;
    *) vopt=--version ;;
  esac
  ask "$1" "$vopt" | head -n 3 | head -c 400
}

## Every other copy of the tool, in the PATH, the system folders and the known places (F6):
## one fact per different copy, its origin word, no paths.
cseen=
scan_dirs() {
  printf '%s\n' /usr/bin /bin /usr/local/bin /usr/local/sbin /usr/local/go/bin /snap/bin
  if [ -d /opt ]; then
    for d in /opt/*/bin /opt/*/; do printf '%s\n' "$d"; done
  fi
  printf '%s\n' /home/linuxbrew/.linuxbrew/bin /home/linuxbrew/.linuxbrew/sbin
  if [ -n "$HOME" ]; then
    printf '%s\n' "$HOME/.local/bin" "$HOME/bin" "$HOME/.cargo/bin" "$HOME/go/bin" "$HOME/.dotnet" "$HOME/.dotnet/tools" "$HOME/.opencode/bin" "$HOME/.fzf/bin" "$HOME/.linuxbrew/bin" "$HOME/.linuxbrew/sbin"
    if [ -d "$HOME/.nvm/versions/node" ]; then
      for d in "$HOME/.nvm/versions/node"/*/bin; do printf '%s\n' "$d"; done
    fi
  fi
}
add_copy() { # id, candidate, primary_real
  r=$(real_of "$2")
  is_win_entry "$r" && return 0
  [ "$r" = "$3" ] && return 0
  case "$nl$cseen" in *"$nl$r$nl"*) return 0 ;; esac
  cseen="$cseen$r$nl"
  out copy "$1" "$(origin_of "$r")"
}
copies_of() { # id, primary_real
  dirs=$(scan_dirs)
  for name in $(bin_names "$1"); do
    oldifs=$IFS; IFS=$nl; set -f
    for d in $dirs; do
      [ -f "$d/$name" ] && [ -x "$d/$name" ] && add_copy "$1" "$d/$name" "$2"
    done
    IFS=$oldifs; set +f
    p=$(in_path "$name")
    [ -n "$p" ] && add_copy "$1" "$p" "$2"
  done
}

for id in "$@"; do
  ## Past the safe point the rest is not checked instead of losing the whole answer (F11).
  if ! time_left; then
    out miss "$id" -
    continue
  fi
  case $id in
    nerd-font)
      ## Nerd Fonts by font files, in the user's font folders, their subfolders,
      ## /usr/local/share/fonts and /usr/share/fonts (E6, F10).
      c=0
      if [ -n "$HOME" ]; then
        for d in "$HOME/.local/share/fonts" "$HOME/.fonts"; do
          [ -d "$d" ] || continue
          for f in "$d"/* "$d"/*/*; do
            case $f in *NerdFont*|*"Nerd Font"*|*Nerd_Font*) c=$((c + 1)) ;; esac
          done
        done
      fi
      for d in /usr/local/share/fonts /usr/share/fonts; do
        [ -d "$d" ] || continue
        for f in "$d"/* "$d"/*/*; do
          case $f in *NerdFont*|*"Nerd Font"*|*Nerd_Font*) c=$((c + 1)) ;; esac
        done
      done
      if [ "$c" -gt 0 ]; then out fonts nerd-font -; else out none nerd-font -; fi
      ;;
    *)
      ## What the shell itself would run comes first: its version is the one shown.
      found=$(shell_file "$id"); k=
      [ -n "$found" ] || found=$(find_in path "$id")
      byshell=$(shellknows "$id")
      [ -n "$found" ] || { k=$(find_in place "$id"); found=$k; }
      if [ -n "$found" ]; then
        r=$(real_of "$found")
        ## A binary that lands on a Windows drive after following links never counts (F7).
        is_win_entry "$r" && found= && k=
      fi
      if [ -z "$found" ]; then
        ## A name the shell knows with no program behind it proves nothing (F5).
        if [ -n "$byshell" ]; then out cmd "$id" "$byshell"; else out none "$id" -; fi
        continue
      fi
      ## `where`: in the searched PATH. `known`: only in a known place (N5).
      if [ -n "$k" ]; then
        out known "$id" -
      else
        out where "$id" -
      fi
      [ -n "$byshell" ] && out cmd "$id" "$byshell"
      out origin "$id" "$(origin_of "$r")"
      out apt "$id" "$(is_apt "$r" && printf y || printf n)"
      cseen=
      copies_of "$id" "$r"
      v=
      if time_left; then
        v=$(version_of "$found" "$id")
        [ -n "$v" ] && out ver "$id" "$(esc "$v")"
      fi
      case $id in
        git)
          [ -n "$v" ] && time_left || continue
          gn=$(ask "$found" config --get user.name)
          ge=$(ask "$found" config --get user.email)
          out gitname git "$( [ -n "$gn" ] && printf y || printf n )"
          out gitemail git "$( [ -n "$ge" ] && printf y || printf n )"
          ;;
        dotnet)
          ## An SDK next to the dotnet binary itself (works for ~/.dotnet and apt installs,
          ## because /usr/bin/dotnet is a link into the real folder).
          sdk=${r%/*}/sdk
          out sdk dotnet "$( [ -d "$sdk" ] && printf y || printf n )"
          ;;
        neovim)
          ## Every configuration found is listed by its generic folder name (N6): the user
          ## chooses; the engine assumes none of them, not even its own.
          configs=
          if [ -n "$HOME" ] && [ -d "$HOME/.config" ]; then
            for d in "$HOME/.config"/*/; do
              [ -f "${d}init.lua" ] || [ -f "${d}init.vim" ] || continue
              name=${d%/}; name=$(printf '%s' "${name##*/}" | tr '\037' '?')
              [ -n "$configs" ] && configs="$configs$m1"
              configs="$configs$(esc "$name")"
            done
          fi
          [ -n "$configs" ] && out configs neovim "$configs"
          ;;
      esac
      ;;
  esac
done

printf 'WWM-END\t%s\n' "$n"
exit 0
"##;

fn cancelled() -> StoreError {
    StoreError::new("cancelled", "the analysis was cancelled")
}

/// The ids the page asked for, deduplicated, in group order. Unknown ids are refused before
/// anything runs at all (E1).
fn ticked_tools(ids: &[String]) -> Result<Vec<(&'static str, &'static str)>, StoreError> {
    let mut ticked: Vec<(&'static str, &'static str)> = vec![];
    for group in groups() {
        for tool in group.tools {
            if ids.iter().any(|asked| asked == *tool) && !ticked.iter().any(|found| found.0 == *tool) {
                ticked.push((tool, group.id));
            }
        }
    }
    let unknown = ids.iter().any(|asked| !ticked.iter().any(|found| found.0 == asked.as_str()));
    if unknown {
        return Err(StoreError::new(
            "unknown-id",
            "the analysis only knows the component ids of its own groups",
        ));
    }
    Ok(ticked)
}

/// One `--list` answer: names, or `None` when the answer is unreadable, late, cut or the
/// analysis was cancelled — never guessed (A2/A3 pattern of the backup search).
fn list_names(host: &dyn Host, args: &[&str], timeout: Duration, cancel: &Cancel) -> Option<Vec<String>> {
    // Asking for the running ones may exit with an error when there are none.
    let may_fail = args.contains(&"--running");
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    match host.run_read_only_until_cancelled(&args, timeout, cancel) {
        Ok(output)
            if !output.timed_out
                && !output.truncated
                && !cancel.is_cancelled()
                && (may_fail || output.exit_code == Some(0)) =>
        Some(
            decode_windows_text(&output.stdout)
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect(),
        ),
        _ => None,
    }
}

/// Refuses a list query that cannot be answered honestly.
fn list_names_or_error(
    host: &dyn Host,
    args: &[&str],
    what: &'static str,
    cancel: &Cancel,
) -> Result<Vec<String>, StoreError> {
    match list_names(host, args, LIST_TIMEOUT, cancel) {
        Some(names) => Ok(names),
        None if cancel.is_cancelled() => Err(cancelled()),
        None => Err(StoreError::new("state-unreadable", what)),
    }
}

/// Analyses one existing distro. Refuses unknown component ids, an unknown GUID or a renamed
/// distro before anything runs (E1). A stopped distro is entered only with the user's consent
/// (`allow_start`, N8); its running state is asked right before entering. A cancelled, late,
/// cut or unreadable script answer leaves every component `not-checked`, never `missing` (N5).
pub fn analyse(
    host: &dyn Host,
    guid: &str,
    ids: &[String],
    allow_start: bool,
    limits: Limits,
    cancel: &Cancel,
) -> Result<Analysis, StoreError> {
    let ticked = ticked_tools(ids)?;
    if ticked.is_empty() {
        return Err(StoreError::new("nothing-chosen", "choose at least one component"));
    }
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let registry = host.registered().map_err(|error| StoreError::new("registry-unreadable", error))?;
    let entry = registry
        .iter()
        .find(|entry| entry.guid == guid)
        .ok_or_else(|| StoreError::new("unknown-distro", "the distro is not registered"))?;

    // A renamed or unregistered distro is refused before anything runs in it (E1).
    let all = list_names_or_error(host, &["--list", "--quiet"], "the distro list is unreadable", cancel)?;
    if !all.iter().any(|name| name == &entry.name) {
        return Err(StoreError::new(
            "distro-changed",
            "the distro's name no longer appears in WSL; re-open the page and try again",
        ));
    }
    if cancel.is_cancelled() {
        return Err(cancelled());
    }

    // Asked right before entering: `wsl -d` would start a distro that just stopped (N8).
    let running = list_names_or_error(
        host,
        &["--list", "--running", "--quiet"],
        "the list of running distros is unreadable",
        cancel,
    )?;
    let is_running = running.iter().any(|name| name == &entry.name);

    let mut analysis = Analysis {
        guid: entry.guid.clone(),
        name: entry.name.clone(),
        state: AnalysisState::Analysed,
        started: false,
        default_user_root: false,
        login_shell: LoginShell::Unknown,
        tools: ticked
            .iter()
            .map(|(id, group)| ToolResult {
                id,
                group,
                state: ToolState::NotChecked,
                version: None,
                origin: None,
                notes: vec![],
                configs: vec![],
                copies: vec![],
            })
            .collect(),
    };
    if !is_running && !allow_start {
        analysis.state = AnalysisState::NeedsStart;
        return Ok(analysis);
    }
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    analysis.started = !is_running;

    // The script's own budget: the whole time limit minus a margin for the answer to come
    // back; past it the script answers `miss` for the rest instead of being killed whole (F11).
    let budget = limits.script.saturating_sub(SCRIPT_MARGIN).as_secs().max(1).to_string();
    let mut argv: Vec<String> = [
        "-d",
        entry.name.as_str(),
        "--exec",
        "/bin/sh",
        "-c",
        ANALYSIS_SCRIPT,
        "sh",
        budget.as_str(),
    ]
    .iter()
    .map(|part| part.to_string())
    .collect();
    argv.extend(ticked.iter().map(|(id, _)| id.to_string()));
    let facts = match host.run_read_only_until_cancelled(&argv, limits.script, cancel) {
        Ok(output) if script_answer_ok(&output, cancel) => parse_facts(&output.stdout, &ticked),
        _ => None,
    };
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    match facts {
        Some(facts) => apply_facts(&mut analysis, &facts),
        // No answer: whether the distro was started at all is asked, not supposed.
        None if analysis.started => {
            let running = list_names(host, &["--list", "--running", "--quiet"], LIST_TIMEOUT, cancel);
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            // Without an answer it may have been started: that is not denied.
            analysis.started = running.is_none_or(|names| names.contains(&analysis.name));
        }
        None => {}
    }
    Ok(analysis)
}

/// A script answer is only read when it arrived whole, in time, uncancelled and with a clean
/// exit; anything else is unreadable and stays not checked (N5).
pub(crate) fn script_answer_ok(output: &CommandOutput, cancel: &Cancel) -> bool {
    !output.timed_out && !output.truncated && output.exit_code == Some(0) && !cancel.is_cancelled()
}

/// The fact keys the script may answer with; anything else rejects the whole answer.
const FACT_KEYS: [&str; 16] = [
    "user", "shell", "where", "known", "none", "miss", "cmd", "apt", "ver", "origin", "copy",
    "configs", "fonts", "gitname", "gitemail", "sdk",
];

/// The origin words the script may answer with (E2, E4).
const ORIGIN_KEYS: [&str; 7] = ["user", "brew", "nvm", "opt", "snap", "local", "system"];

/// The parsed fact lines of one trusted script answer. `copy` facts repeat: one per different
/// copy of the same component (F6); every other fact appears once.
struct Facts {
    map: HashMap<String, String>,
    copies: HashMap<String, Vec<String>>,
}

impl Facts {
    fn key(key: &str, id: &str) -> String {
        format!("{key}\u{1f}{id}")
    }

    fn get(&self, key: &str, id: &str) -> Option<&str> {
        self.map.get(&Self::key(key, id)).map(String::as_str)
    }

    fn has(&self, key: &str, id: &str) -> bool {
        self.map.contains_key(&Self::key(key, id))
    }

    fn copies_of(&self, id: &str) -> &[String] {
        self.copies.get(id).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Parses a script answer. A line that is not exactly `fact<TAB>id<TAB>value` with a known
/// fact key, a known component id and a plausible value rejects the WHOLE answer: a forged or
/// damaged answer must never become facts (N4, E6).
fn parse_facts(stdout: &[u8], ticked: &[(&'static str, &'static str)]) -> Option<Facts> {
    let text = decode_windows_text(stdout);
    let mut lines: Vec<&str> = text.lines().map(|line| line.trim_end_matches('\r')).collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    let last = lines.pop()?;
    let mut end = last.split('\t');
    if end.next() != Some("WWM-END") {
        return None;
    }
    let count: usize = end.next()?.parse().ok()?;
    if end.next().is_some() || count != lines.len() {
        return None;
    }
    let mut map = HashMap::new();
    let mut copies: HashMap<String, Vec<String>> = HashMap::new();
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 3 {
            return None;
        }
        let key = FACT_KEYS.iter().find(|known| **known == fields[0])?;
        let id = fields[1];
        let value = fields[2];
        // Global facts answer with `-`; component facts only for the ids that were asked.
        if (*key == "user" || *key == "shell") != (id == "-") {
            return None;
        }
        if id != "-" && !ticked.iter().any(|(ticked_id, _)| *ticked_id == id) {
            return None;
        }
        if !value_ok(key, value) {
            return None;
        }
        if *key == "copy" {
            // One fact per different copy (F6); a repeated origin word adds nothing.
            let list = copies.entry(id.to_string()).or_default();
            if !list.iter().any(|seen| seen == value) {
                list.push(value.to_string());
            }
            continue;
        }
        if map.insert(Facts::key(key, id), value.to_string()).is_some() {
            return None;
        }
    }
    // The global facts the script always answers with must be there.
    if !map.contains_key(&Facts::key("user", "-")) || !map.contains_key(&Facts::key("shell", "-")) {
        return None;
    }
    Some(Facts { map, copies })
}

fn value_ok(key: &str, value: &str) -> bool {
    match key {
        "where" | "known" | "none" | "miss" | "fonts" => value == "-",
        "cmd" => value == "f" || value == "a",
        "apt" | "gitname" | "gitemail" | "sdk" => value == "y" || value == "n",
        "shell" => value == "ok" || value == "failed",
        "user" => value.bytes().all(|b| b.is_ascii_digit()) || value == "?",
        "origin" | "copy" => ORIGIN_KEYS.contains(&value),
        // `ver` and `configs` travel escaped: one line, no raw tabs or newlines.
        _ => !value.contains('\n') && !value.contains('\r') && !value.contains('\t'),
    }
}

/// Turns trusted facts into tool results. A component without its expected fact stays
/// `not-checked` — never `missing` (N5).
fn apply_facts(analysis: &mut Analysis, facts: &Facts) {
    if let Some(uid) = facts.get("user", "-") {
        analysis.default_user_root = uid == "0";
    }
    analysis.login_shell = match facts.get("shell", "-") {
        Some("ok") => LoginShell::Ok,
        Some("failed") => LoginShell::Failed,
        _ => LoginShell::Unknown,
    };
    // F1: without the login shell's PATH, only the standard folders were searched, so only
    // a tool found there can be called ready; a known-place hit or a miss is not checked.
    let shell_ok = analysis.login_shell == LoginShell::Ok;
    for tool in &mut analysis.tools {
        let id = tool.id;
        if id == "nerd-font" {
            tool.state = if facts.has("fonts", id) {
                ToolState::Ready
            } else if facts.has("none", id) {
                ToolState::Missing
            } else {
                ToolState::NotChecked
            };
            continue;
        }
        if facts.has("miss", id) {
            // F11: past the safe point; not checked, and the answer is otherwise kept.
            tool.state = ToolState::NotChecked;
            continue;
        }
        if facts.has("none", id) {
            tool.state = if shell_ok { ToolState::Missing } else { ToolState::NotChecked };
            continue;
        }
        let in_path = facts.has("where", id);
        let in_place = facts.has("known", id);
        let by_shell = facts.has("cmd", id);
        if !in_path && !in_place && !by_shell {
            continue; // no answer for this component: not checked, never missing (N5)
        }
        // F5: the shell knows the name, but no program was found behind it: it may work or
        // not, so it is neither ready nor missing.
        if by_shell && !in_path && !in_place {
            tool.notes = vec!["loaded-by-shell"];
            continue;
        }
        tool.origin = if facts.get("apt", id) == Some("y") {
            Some("apt")
        } else {
            origin_word(facts.get("origin", id))
        };
        tool.version = facts
            .get("ver", id)
            .and_then(|raw| unescape(raw))
            .and_then(|text| version_token(&text));
        // F1: a tool in the standard folders is ready even with the shell failed; a known
        // place is only "not found by the terminal" when the login PATH was really asked.
        tool.state = if in_path {
            // F3: a version that cannot be read is "not checked", never "ready" (E5).
            if tool.version.is_some() {
                ToolState::Ready
            } else {
                ToolState::NotChecked
            }
        } else if by_shell {
            // A function in front of NVM's own program is its lazy loading: the terminal finds
            // it on first use. Any other name may not reach the program found.
            if tool.origin == Some("NVM") && facts.get("cmd", id) == Some("f") && tool.version.is_some() {
                ToolState::Ready
            } else {
                ToolState::NotChecked
            }
        } else if shell_ok {
            ToolState::NotFoundByTerminal
        } else {
            ToolState::NotChecked
        };
        // F2: `old` only where a minimum is agreed — none is, today.
        if let Some(version) = &tool.version {
            if let Some(minimum) = documented_minimum(id) {
                if let Some(actual) = parse_version(version) {
                    if actual < minimum {
                        tool.state = ToolState::Old;
                    }
                }
            }
        }
        let mut notes: Vec<&'static str> = vec![];
        if by_shell {
            notes.push("loaded-by-shell");
        }
        if id == "git" {
            if facts.get("gitname", id) == Some("n") {
                notes.push("git-no-name");
            }
            if facts.get("gitemail", id) == Some("n") {
                notes.push("git-no-email");
            }
        }
        if id == "dotnet" && facts.get("sdk", id) == Some("n") {
            notes.push("dotnet-no-sdk");
        }
        if id == "neovim" {
            if let Some(raw) = facts.get("configs", id) {
                notes.push("nvim-configs");
                tool.configs = raw
                    .split('\u{1f}')
                    .filter(|name| !name.is_empty())
                    .map(unescape)
                    .collect::<Option<Vec<String>>>()
                    .unwrap_or_default();
            }
        }
        tool.notes = notes;
        tool.copies = copy_words(facts, id);
    }
}

fn copy_words(facts: &Facts, id: &str) -> Vec<&'static str> {
    let mut words: Vec<&'static str> = vec![];
    for key in facts.copies_of(id) {
        if let Some(word) = origin_word(Some(key)) {
            if !words.contains(&word) {
                words.push(word);
            }
        }
    }
    words
}

fn origin_word(key: Option<&str>) -> Option<&'static str> {
    match key {
        Some("user") => Some("user folder"),
        Some("brew") => Some("Homebrew"),
        Some("nvm") => Some("NVM"),
        Some("opt") => Some("/opt"),
        Some("snap") => Some("snap"),
        Some("local") => Some("/usr/local"),
        Some("system") => Some("system"),
        _ => None,
    }
}

/// The first token like `digits.digits(.digits)*` in the first lines of a version text (F8):
/// a lone number, a date or a commit id is not a version. Returns the major and minor, for
/// the minimum comparison.
pub fn parse_version(text: &str) -> Option<(u64, u64)> {
    let token = version_token(text)?;
    let mut parts = token.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor))
}

/// The version as the number only (F8), like `22.4.0` from `v22.4.0` or `2.43.0` from
/// `git version 2.43.0`; `eza` gives it in the second line, `lazygit` after a commit id.
fn version_token(text: &str) -> Option<String> {
    for line in text.lines().take(3) {
        let bytes = line.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index].is_ascii_digit() {
                if let Some((token, count)) = read_version_at(bytes, index) {
                    if count >= 2 {
                        return Some(token);
                    }
                    index += token.len(); // a lone number is not a version: keep scanning
                    continue;
                }
            }
            index += 1;
        }
    }
    None
}

fn read_version_at(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    let mut components: Vec<String> = vec![];
    let mut index = start;
    loop {
        let begin = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == begin {
            break;
        }
        components.push(String::from_utf8(bytes[begin..index].to_vec()).ok()?);
        if index + 1 < bytes.len() && bytes[index] == b'.' && bytes[index + 1].is_ascii_digit() {
            index += 1;
        } else {
            break;
        }
    }
    if components.is_empty() {
        return None;
    }
    Some((components.join("."), components.len()))
}

/// Reverses the script's escaping: `\\n`, `\\r`, `\\t` and `\\\\` back to their characters.
fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return None, // a broken escape rejects the answer
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}
