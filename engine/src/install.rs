//! The read-only preview of what would be installed (T5b; rules J1-J3, J5, J7, J8, J12).
//!
//! Library only, dependency-free: this slice builds the preview. The visible terminal, the
//! run and the documentation are later slices; nothing here installs anything.
//!
//! One tool is a candidate only when a fresh analysis of the ticked ids calls it `missing`
//! (J1); ready, old, not-found-by-terminal and not-checked tools are never asked about. The
//! candidates are asked about with ONE constant read-only script, run as the distro's default
//! user with `LC_ALL=C`, bounded in time and output. Per tool the answer is `offered` with
//! the official version, `not-offered` with proof (the archive was read and lacks it, or it
//! only comes from a third-party source), or `unknown` (lists never downloaded, no whole
//! answer, time out, error) — never read as `not-offered`. The result also says whether
//! apt-get exists (J1), whether the default user is root and whether sudo exists (J5), and
//! counts apt's own simulation of what would be added, updated, downgraded and REMOVED — a
//! simulation that fails or wants to remove something is said, never hidden. Official means
//! the ORIGIN of every policy source line for that exact version, decided from apt's own
//! index records (M1) with one shared fail-closed classifier used by both the preview and
//! the post-update install check: any vendor source rejects the version even beside an
//! official one, `/var/lib/dpkg/status` is local state and not a download source, and
//! unmatched, failed or incomplete answers are never treated as official.
//! `previewId` covers GUID, name, ids, packages, versions, counts and notes (J3, M3).

use crate::analysis::{self, other_program, Limits, ToolState};
use crate::apply::Cancel;
use crate::host::Host;
use crate::store::{sha256_hex, StoreError};

/// The package one tool id maps to in the official archive (J2). The page sends ids, never
/// packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// A fixed archive name (`fd` -> `fd-find`, `delta` -> `git-delta`, ...).
    Name(&'static str),
    /// The newest `dotnet-sdk-<n>.0` the official archive offers, decided at preview time.
    Dotnet,
    /// No apt package at all: never offered (`nerd-font`, `opencode`).
    None,
}

/// The constant table (J2), in group order: one entry for every id of `analysis::groups()`.
static PACKAGES: &[(&str, Package)] = &[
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

/// The constant table, in group order, for the documentation and the tests.
pub fn packages() -> &'static [(&'static str, Package)] {
    &PACKAGES
}

#[macro_export]
macro_rules! wwm_source_classifier {
    () => {
        r##"
## Shared fail-closed archive-source classifier (T5b; M1). Used by the read-only
## preview and by the post-update check of the install script, so both decide alike.
## `apt-get indextargets` gives the DESCRIPTION of every index target whose Origin is
## exactly Ubuntu or Debian and whose list file was downloaded. For one `<package>\t<version>`
## pair on stdin, `wwm_classify_sources` answers `<state>\t<package>\t<version>`:
##   official  - that exact version has at least one official source line and no
##               downloadable non-official source line for that version;
##   vendor    - a downloadable non-official source line (even beside an official one);
##   status    - only `/var/lib/dpkg/status` (local installed state), no download source;
##   unmatched - no source line, unknown version/package, or an unrecognized source;
##   failed    - apt-cache policy failed, or index/lists data was not available.
## Fail closed: only `official` may be treated as coming from the official archive.
wwm_offdesc=
wwm_offlist=0
wwm_index_ok=0

wwm_load_index() {
  wwm_offdesc=
  wwm_offlist=0
  wwm_index_ok=0
  lists_dir=/var/lib/apt/lists
  its=$(LC_ALL=C apt-get indextargets 2>/dev/null)
  [ $? -eq 0 ] || return 0
  wwm_index_ok=1
  pending=
  desc=
  nl='
'
  oldifs=$IFS
  IFS=$nl
  set -f
  for line in $its; do
    case $line in
      'MetaKey: '*) pending=; desc= ;;
      'Filename: '*) pending=${line#Filename: } ;;
      'Description: '*) desc=${line#Description: } ;;
      'Origin: '*)
        origin=${line#Origin: }
        if { [ "$origin" = Ubuntu ] || [ "$origin" = Debian ]; } && [ -n "$pending" ] && [ -n "$desc" ]; then
          f=${pending##*/}
          set +f
          for g in "$lists_dir/$f"*; do
            if [ -e "$g" ]; then
              wwm_offlist=1
              case "$nl$wwm_offdesc" in
                *"$nl$desc$nl"*) ;;
                *) wwm_offdesc="$wwm_offdesc$desc$nl" ;;
              esac
              break
            fi
          done
          set -f
        fi ;;
    esac
  done
  set +f
  IFS=$oldifs
}

wwm_classify_sources() (
  tab=$(printf '\t')
  nl='
'
  pairs=
  while IFS= read -r pair || [ -n "$pair" ]; do
    [ -n "$pair" ] && pairs="$pairs$pair$nl"
  done
  [ -n "$pairs" ] || return 0
  oldifs=$IFS
  IFS=$nl
  set -f
  set --
  for pair in $pairs; do
    pkg=${pair%%"$tab"*}
    ver=${pair#*"$tab"}
    [ -n "$pkg" ] && [ "$ver" != "$pair" ] && set -- "$@" "$pkg"
  done
  set +f
  IFS=$oldifs
  if [ "$wwm_index_ok" != 1 ] || [ "$wwm_offlist" != 1 ]; then
    oldifs=$IFS
    IFS=$nl
    set -f
    for pair in $pairs; do
      pkg=${pair%%"$tab"*}
      ver=${pair#*"$tab"}
      printf 'failed\t%s\t%s\n' "$pkg" "$ver"
    done
    set +f
    IFS=$oldifs
    return 0
  fi
  pol=$(LC_ALL=C apt-cache policy -- "$@" 2>/dev/null)
  polrc=$?
  oldifs=$IFS
  IFS=$nl
  set -f
  for pair in $pairs; do
    pkg=${pair%%"$tab"*}
    ver=${pair#*"$tab"}
    if [ "$polrc" != 0 ] || [ -z "$pkg" ] || [ "$ver" = "$pair" ] || [ -z "$ver" ]; then
      printf 'failed\t%s\t%s\n' "$pkg" "$ver"
      continue
    fi
    curpkg=
    curver=
    official=0
    vendor=0
    status=0
    unmatched=0
    found=0
    for line in $pol; do
      t=${line#"${line%%[! ]*}"}
      case $t in
        '*** '*) t=${t#'*** '} ;;
      esac
      case $t in
        *' '*) ;;
        *:*) curpkg=${t%:}; curver=; continue ;;
      esac
      f1=${t%% *}
      rest=${t#* }
      [ "$rest" = "$t" ] && rest=
      case $rest in
        [0-9]*|-[0-9]*)
          curver=$f1
          if [ "$curpkg" = "$pkg" ] && [ "$curver" = "$ver" ]; then
            found=1
          fi ;;
        *)
          if [ "$curpkg" = "$pkg" ] && [ "$curver" = "$ver" ]; then
            if [ -z "$rest" ]; then
              unmatched=$((unmatched + 1))
            elif [ "$rest" = /var/lib/dpkg/status ]; then
              status=$((status + 1))
            else
              case "$nl$wwm_offdesc" in
                *"$nl$rest$nl"*) official=$((official + 1)) ;;
                *)
                  case $rest in
                    *://*|file:*|copy:*) vendor=$((vendor + 1)) ;;
                    *) unmatched=$((unmatched + 1)) ;;
                  esac ;;
              esac
            fi
          fi ;;
      esac
    done
    if [ "$vendor" -gt 0 ]; then
      printf 'vendor\t%s\t%s\n' "$pkg" "$ver"
    elif [ "$unmatched" -gt 0 ] || [ "$found" = 0 ]; then
      printf 'unmatched\t%s\t%s\n' "$pkg" "$ver"
    elif [ "$official" -gt 0 ]; then
      printf 'official\t%s\t%s\n' "$pkg" "$ver"
    elif [ "$status" -gt 0 ]; then
      printf 'status\t%s\t%s\n' "$pkg" "$ver"
    else
      printf 'unmatched\t%s\t%s\n' "$pkg" "$ver"
    fi
  done
  set +f
  IFS=$oldifs
)
"##
    };
}

/// The constant read-only preview script. It installs, updates and removes nothing, asks
/// for no password and writes nothing; the host bounds it in time and output. It answers
/// `fact<TAB>value...` lines and one final `WWM-END<TAB><count>`.
///
/// argv: the packages to ask about, run as the distro's default user through
/// `wsl.exe -d NAME --cd / --exec /bin/sh -c <this> sh <packages...>` with LC_ALL=C. The id
/// `dotnet` resolves to the newest `dotnet-sdk-<number>.0` from apt's own package list (J2, K3).
pub const PREVIEW_SCRIPT: &str = concat!(
    r##"## Win WSL Manager: read-only install preview (T5b; J1-J3, J5, J7, J8, J12).
LC_ALL=C
export LC_ALL

cd / || exit 1

n=0
out() { n=$((n + 1)); printf '%s' "$1"; shift; for f in "$@"; do printf '\t%s' "$f"; done; printf '\n'; }
have() { command -v "$1" >/dev/null 2>&1; }

if have apt-get; then out aptget 1; else out aptget 0; fi
if have apt-cache; then out aptcache 1; else out aptcache 0; fi
if [ "$(id -u 2>/dev/null)" = 0 ]; then out root 1; else out root 0; fi
if have sudo; then out sudo 1; else out sudo 0; fi

"##,
    crate::wwm_source_classifier!(),
    r##"
## Load apt's own official index records (Origin exactly Ubuntu or Debian, list file
## downloaded) for the shared fail-closed source classifier.
if have apt-get; then wwm_load_index; fi
if [ "$wwm_offlist" = 1 ]; then out offlist 1; else out offlist 0; fi

## Were ALL the configured package lists downloaded? Otherwise not finding a package proves
## nothing. apt only names a list that is not on disk with --no-release-info, and a normal
## system lacks some: the signed index (InRelease) says which ones exist and are not empty.
lists_complete() (
  targets=$(apt-get indextargets --no-release-info --format '$(METAKEY)|$(FILENAME)' 'Created-By: Packages' 2>/dev/null) || return 1
  [ -n "$targets" ] || return 1
  nl='
'
  IFS=$nl
  set -f
  for target in $targets; do
    key=${target%%|*}
    file=${target#*|}
    file=$lists_dir/${file##*/}
    set +f
    for found in "$file"*; do break; done
    set -f
    [ -e "$found" ] && continue
    flat=$(printf '%s\n' "$key" | sed 's,/,_,g')
    index=${file%"$flat"}
    if [ -f "${index}InRelease" ]; then index=${index}InRelease; else index=${index}Release; fi
    [ -r "$index" ] || return 1
    ## Debian publishes binary-all lists and declares that apt must not download them.
    case $key in
      binary-all/Packages|*/binary-all/Packages)
        declared=$(sed -n 's/^No-Support-for-Architecture-all: *//p' "$index") || return 1
        case " $declared " in *' Packages '*) continue ;; esac ;;
    esac
    sizes=$(sed -n "s,^ [0-9a-f][0-9a-f]*  *\([0-9][0-9]*\) $key\$,\1,p" "$index") || return 1
    if [ -z "$sizes" ]; then
      ## Listed only compressed: it exists, and that size does not say whether it is empty.
      other=$(sed -n "\\, $key\\.[a-z0-9]*\$,p" "$index") || return 1
      [ -z "$other" ] || return 1
    fi
    for size in $sizes; do
      [ "$size" = 0 ] || return 1
    done
  done
  return 0
)
incomplete=1
if [ "$wwm_offlist" = 1 ] && lists_complete; then incomplete=0; fi

## One package's answer from what apt itself would install: the package's own `Inst` line
## of a simulation carries exactly the version apt would use (K2). `offer` with the version
## when the version's source lines are official (M1, via wwm_classify_sources),
## `third` when any eligible source is a vendor, `absent` when an official archive was read and lacks it, `present` when it is
## installed already, or `unknown` when apt cannot answer honestly (K7).
## `dpkg -s` also exits 0 for a removed package that left its configuration behind.
installed() {
  case $(dpkg -s "$1" 2>/dev/null) in
    *"${nl}Status: "*" ok installed$nl"*) return 0 ;;
  esac
  return 1
}
ask() (
  if installed "$1"; then
    printf 'present\t%s\n' "$1"
    exit 0
  fi
  ## The joint simulation answers when it went well and names this package.
  case "$nl$simall" in
    *"${nl}Inst $1 "*) simout=$simall; st=0 ;;
    *) simout=$(apt-get -s install -- "$1" 2>&1); st=$? ;;
  esac
  iline=
  nl='
'
  oldifs=$IFS
  IFS=$nl
  set -f
  for line in $simout; do
    case $line in
      "Inst $1 "*)
        iline=${line#Inst }
        break ;;
    esac
  done
  set +f
  IFS=$oldifs
  if [ -n "$iline" ] && [ "$st" = 0 ]; then
    inner=${iline#*"("}
    inner=${inner%\)*}
    inner=${inner% \[*}
    version=${inner%% *}
    source_state=$(printf '%s\t%s\n' "$1" "$version" | wwm_classify_sources)
    case ${source_state%%"$tab"*} in
      official) printf 'offer\t%s\t%s\n' "$1" "$version" ;;
      vendor) printf 'third\t%s\n' "$1" ;;
      *) printf 'unknown\t%s\n' "$1" ;;
    esac
    exit 0
  fi
  case $simout in
    *"Unable to locate package"*|*"has no installation candidate"*)
      if [ "$wwm_offlist" = 1 ]; then
        ## A package apt knows but will not choose (a pin) is not absent, nor is a failure.
        pol=$(apt-cache policy -- "$1" 2>/dev/null) || pol=failed
        if [ -n "$pol" ] || [ "$incomplete" = 1 ]; then printf 'unknown\t%s\n' "$1"; else printf 'absent\t%s\n' "$1"; fi
      else
        printf 'unknown\t%s\n' "$1"
      fi ;;
    *) printf 'unknown\t%s\n' "$1" ;;
  esac
  exit 0
)

tab=$(printf '\t')
nl='
'
offered=
offers=
simall=
if [ "$wwm_offlist" = 1 ] && have apt-cache && have dpkg; then
  ## One joint simulation of the packages apt can choose and that are not installed, so
  ## that each one does not need its own. If it fails, `ask` asks one by one.
  known=
  pol=$(apt-cache policy -- "$@" 2>/dev/null) || pol=
  cur=
  oldifs=$IFS
  IFS=$nl
  set -f
  for line in $pol; do
    case $line in
      '  Candidate: (none)') ;;
      '  Candidate: '*) installed "$cur" || known="$known$cur$nl" ;;
      ' '*) ;;
      *) cur=${line%:} ;;
    esac
  done
  if [ -n "$known" ]; then
    simall=$(apt-get -s install -- $known 2>&1) || simall=
  fi
  set +f
  IFS=$oldifs
  for arg in "$@"; do
    case $arg in
      dotnet)
        ## The candidates come from apt's own package list, never a fixed table (K3), and
        ## are ordered by their number, newest first; names must be exactly
        ## dotnet-sdk-<number>.0. The first official one wins.
        cands=$(apt-cache pkgnames dotnet-sdk- 2>/dev/null)
        cst=$?
        if [ "$cst" -ne 0 ]; then
          out unknown dotnet
          continue
        fi
        ## Without these tools the filter would answer nothing, which proves nothing.
        if ! have sed || ! have sort; then
          out unknown dotnet
          continue
        fi
        cands=$(printf '%s\n' "$cands" | sed -n 's/^dotnet-sdk-\([0-9][0-9]*\)\.0$/\1/p' | sort -rn | sed -e 's/^/dotnet-sdk-/' -e 's/$/.0/')
        best=
        ver=
        third=
        unsure=
        if [ -n "$cands" ]; then
          oldifs=$IFS
          IFS=$nl
          set -f
          for c in $cands; do
            res=$(ask "$c")
            case $res in
              'offer'*)
                best=${res#offer$tab}
                best=${best%%$tab*}
                ver=${res##*$tab}
                break ;;
              third*) third=1 ;;
              *) unsure=1 ;;
            esac
          done
          set +f
          IFS=$oldifs
        fi
        if [ -n "$best" ]; then
          out offer dotnet "$best" "$ver"
          offered="$offered$best$nl"
          offers=1
        elif [ -n "$third" ] && [ -z "$unsure" ]; then
          out third dotnet
        elif [ -n "$cands" ] || [ "$incomplete" = 1 ]; then
          out unknown dotnet
        else
          out absent dotnet
        fi
        continue ;;
    esac
    res=$(ask "$arg")
    case $res in
      'offer'*)
        pkg=${res#offer$tab}
        pkg=${pkg%%$tab*}
        ver=${res##*$tab}
        out offer "$arg" "$pkg" "$ver"
        offered="$offered$pkg$nl"
        offers=1 ;;
      'third'*) out third "$arg" ;;
      'absent'*) out absent "$arg" ;;
      'present'*) out present "$arg" ;;
      *) out unknown "$arg" ;;
    esac
  done

  ## apt's own simulation of ALL offered packages (K5: without --no-remove, so a removal
  ## or a downgrade shows up instead of failing the whole simulation). A simulation that
  ## fails, a removal or a downgrade, and extra packages from unofficial sources are said.
  if [ -n "$offers" ]; then
    oldifs=$IFS
    IFS=$nl
    set -f
    set -- $offered
    set +f
    IFS=$oldifs
    simout=$(apt-get -s install -- "$@" 2>&1)
    st=$?
    thirdextra=
    sumline=
    pairs=
    oldifs=$IFS
    IFS=$nl
    set -f
    for line in $simout; do
      case $line in
        'Inst '*)
          inner=${line#Inst }
          pkg=${inner%% *}
          pairs="$pairs$pkg$tab"
          inner=${inner#*"("}
          inner=${inner%\)*}
          inner=${inner% \[*}
          pairs="$pairs${inner%% *}$nl" ;;
        *[0-9]' upgraded'*)
          sumline=$line ;;
      esac
    done
    extras=
    [ -n "$pairs" ] && extras=$(printf '%s\n' "$pairs" | wwm_classify_sources)
    for line in $pairs; do
      pkg=${line%%$tab*}
      ver=${line#*$tab}
      case "$nl$extras$nl" in
        *"${nl}official$tab$pkg$tab$ver$nl"*) ;;
        *"${nl}vendor$tab$pkg$tab$ver$nl"*) thirdextra=1 ;;
        ## apt did not say where it comes from, or the answer was incomplete:
        ## the simulation proves nothing (fail closed).
        *) st=1 ;;
      esac
    done
    set +f
    IFS=$oldifs
    up=$(printf '%s\n' "$sumline" | sed -e 's/^\([0-9][0-9]*\) upgraded.*/\1/')
    new=$(printf '%s\n' "$sumline" | sed -e 's/^.*, \([0-9][0-9]*\) newly installed.*/\1/')
    rem=$(printf '%s\n' "$sumline" | sed -e 's/^.*, \([0-9][0-9]*\) to remove.*/\1/')
    dg=$(printf '%s\n' "$sumline" | sed -e 's/^.*, \([0-9][0-9]*\) downgraded.*/\1/' -e t -e d)
    [ -n "$dg" ] || dg=0
    [ -n "$thirdextra" ] && out extrathird
    if [ "$st" = 0 ] && [ -n "$up" ] && [ -n "$new" ] && [ -n "$rem" ]; then
      out sim "$new" "$up" "$dg" "$rem"
    else
      out simfail
    fi
  fi
fi

printf 'WWM-END\t%s\n' "$n"
exit 0
"##
);

fn package_of(id: &str) -> Option<&'static Package> {
    PACKAGES.iter().find(|(known, _)| *known == id).map(|(_, pkg)| pkg)
}

/// What the archive answer says about one missing tool (J3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferState {
    /// The official archive offers it.
    Offered,
    /// Proved not to come from the official archive.
    NotOffered,
    /// apt could not answer honestly; never read as `not-offered` (J3).
    Unknown,
}

impl OfferState {
    pub fn as_str(&self) -> &'static str {
        match self {
            OfferState::Offered => "offered",
            OfferState::NotOffered => "not-offered",
            OfferState::Unknown => "unknown",
        }
    }
}

/// One missing tool's preview (J3).
#[derive(Clone, Debug)]
pub struct PreviewTool {
    pub id: &'static str,
    pub group: &'static str,
    /// The archive package the id maps to; `None` for tools with no apt package and while
    /// the dotnet package stays unresolved.
    pub package: Option<String>,
    pub state: OfferState,
    /// The version apt itself would install (K2), only when `offered`.
    pub version: Option<String>,
    /// For `not-offered`: `no-package`, `not-in-archive` or `third-party`. For `unknown`:
    /// `no-apt-get`, `no-apt-cache`, `lists-never-downloaded`, `already-installed`,
    /// `no-answer`, `timed-out` or `error`.
    pub reason: Option<&'static str>,
}

/// The read-only preview of what would be installed (J3).
#[derive(Clone, Debug)]
pub struct Preview {
    pub guid: String,
    pub name: String,
    pub state: analysis::AnalysisState,
    /// The distro was started because the user allowed it (N8).
    pub started: bool,
    /// Whether apt-get exists (J1) — asked, never guessed: `None` when nothing was asked.
    pub apt_get: Option<bool>,
    /// Whether the default user is root (J5).
    pub root: Option<bool>,
    /// Whether sudo exists (J5).
    pub sudo: Option<bool>,
    /// Whether an official list (Origin exactly Ubuntu or Debian) was downloaded (K4).
    pub lists: Option<bool>,
    /// apt's own simulation: packages that would be ADDED (newly installed); `None` = unknown.
    pub extra_packages: Option<u32>,
    /// Packages that would be updated (upgraded); `None` = unknown.
    pub updated_packages: Option<u32>,
    /// Packages that would be DOWNGRADED; `None` = unknown.
    pub downgraded_packages: Option<u32>,
    /// Packages that would be REMOVED — never hidden; `None` = unknown.
    pub remove_packages: Option<u32>,
    pub notes: Vec<&'static str>,
    /// Only the tools a fresh analysis calls `missing` (J1).
    pub tools: Vec<PreviewTool>,
    /// The id installing needs (J3): over GUID, name, ids, packages, versions, counts and
    /// notes (M3).
    pub id: String,
}

impl Preview {
    /// The JSON form the page reads: states, versions, counts and the id — no paths, no
    /// raw apt text (E2, J3).
    pub fn to_json(&self) -> String {
        let mut json = String::from("{\"guid\":");
        analysis::json_str(&mut json, &self.guid);
        json.push_str(",\"name\":");
        analysis::json_str(&mut json, &self.name);
        json.push_str(",\"state\":");
        analysis::json_str(&mut json, self.state.as_str());
        json.push_str(&format!(
            ",\"started\":{},\"aptGet\":{},\"root\":{},\"sudo\":{},\"lists\":{},",
            self.started,
            bool_json(self.apt_get),
            bool_json(self.root),
            bool_json(self.sudo),
            bool_json(self.lists)
        ));
        json.push_str(&format!(
            "\"extraPackages\":{},\"updatedPackages\":{},\"downgradedPackages\":{},\"removePackages\":{},\"notes\":[",
            number_json(self.extra_packages),
            number_json(self.updated_packages),
            number_json(self.downgraded_packages),
            number_json(self.remove_packages)
        ));
        for (index, note) in self.notes.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            analysis::json_str(&mut json, note);
        }
        json.push_str("],\"tools\":[");
        for (index, tool) in self.tools.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str("{\"id\":");
            analysis::json_str(&mut json, tool.id);
            json.push_str(",\"group\":");
            analysis::json_str(&mut json, tool.group);
            json.push_str(",\"package\":");
            match tool.package.as_deref() {
                Some(package) => analysis::json_str(&mut json, package),
                None => json.push_str("null"),
            }
            json.push_str(",\"state\":");
            analysis::json_str(&mut json, tool.state.as_str());
            json.push_str(",\"version\":");
            match &tool.version {
                Some(version) => analysis::json_str(&mut json, version),
                None => json.push_str("null"),
            }
            json.push_str(",\"reason\":");
            match tool.reason {
                Some(reason) => analysis::json_str(&mut json, reason),
                None => json.push_str("null"),
            }
            json.push('}');
        }
        json.push_str("],\"previewId\":");
        analysis::json_str(&mut json, &self.id);
        json.push('}');
        json
    }
}

fn bool_json(value: Option<bool>) -> String {
    match value {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    }
}

fn number_json(value: Option<u32>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}


/// One candidate: a tool a fresh analysis calls `missing` (J1), with its archive package.
struct Candidate {
    id: &'static str,
    group: &'static str,
    kind: &'static Package,
    /// The package asked about; `None` while the dotnet candidate is unresolved and for
    /// tools with no apt package at all.
    package: Option<&'static str>,
    /// What travels to the script: the package name, or `dotnet` for its SDK candidates.
    arg: Option<&'static str>,
}

impl Candidate {
    fn of(id: &'static str, group: &'static str) -> Self {
        let kind = package_of(id).expect("the analysis only knows its own ids");
        let (package, arg) = match kind {
            Package::Name(name) => (Some(*name), Some(*name)),
            Package::Dotnet => (None, Some("dotnet")),
            Package::None => (None, None),
        };
        Self { id, group, kind, package, arg }
    }
}

fn cancelled() -> StoreError {
    StoreError::new("cancelled", "the preview was cancelled")
}

/// The whole script answer; anything else is unreadable and never read as `not-offered`.
enum Answer {
    Whole(RawAnswer),
    /// The whole answer is unusable for this reason; nothing may be read from it.
    Bad(&'static str),
}

/// The whole script answer, only when every fact is sane.
struct RawAnswer {
    apt_get: bool,
    apt_cache: bool,
    root: bool,
    sudo: bool,
    /// An official list (Origin exactly Ubuntu or Debian) was downloaded (K4).
    official_lists: bool,
    /// (asked arg, package, version) — the version and origin apt itself would install.
    offers: Vec<(String, String, String)>,
    third: Vec<String>,
    absent: Vec<String>,
    present: Vec<String>,
    unknown: Vec<String>,
    /// (newly installed, upgraded, downgraded, removed) from apt's own simulation.
    sim: Option<(u32, u32, u32, u32)>,
    simfail: bool,
    /// Some package of the simulation comes from a source that is not official.
    extra_third: bool,
}

/// A Debian version text: digits, letters and the version punctuation only, so a hostile
/// archive cannot smuggle fact lines or paths (E7 pattern).
fn valid_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && text
            .chars()
            .all(|c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '+' | ':' | '~' | '^' | '-'))
}

/// An archive package name.
fn valid_package(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '+' || c == '-')
}

/// Parses the script answer; any unknown fact key, bad value, missing or wrong end mark
/// makes the WHOLE answer unusable (E7 pattern). Every fact about a package must name one
/// of the arguments that were sent (K7: exit codes and texts are told apart by the script).
fn parse_answer(stdout: &[u8], args: &[&str]) -> Result<RawAnswer, ()> {
    let text = String::from_utf8_lossy(stdout);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    let count = match lines.last().and_then(|line| line.strip_prefix("WWM-END\t")) {
        Some(count) => count,
        None => return Err(()),
    };
    let facts = u32::try_from(lines.len() - 1).map_err(|_| ())?;
    if count.parse::<u32>() != Ok(facts) {
        return Err(());
    }
    let mut raw = RawAnswer {
        apt_get: false,
        apt_cache: false,
        root: false,
        sudo: false,
        official_lists: false,
        offers: vec![],
        third: vec![],
        absent: vec![],
        present: vec![],
        unknown: vec![],
        sim: None,
        simfail: false,
        extra_third: false,
    };
    for line in &lines[..lines.len() - 1] {
        let fields: Vec<&str> = line.split('\t').collect();
        match (fields[0], &fields[1..]) {
            ("aptget" | "aptcache" | "root" | "sudo" | "offlist", [value]) => {
                let flag = match *value {
                    "0" => false,
                    "1" => true,
                    _ => return Err(()),
                };
                match fields[0] {
                    "aptget" => raw.apt_get = flag,
                    "aptcache" => raw.apt_cache = flag,
                    "root" => raw.root = flag,
                    "sudo" => raw.sudo = flag,
                    _ => raw.official_lists = flag,
                }
            }
            ("offer", [asked, package, version]) => {
                if !args.contains(asked) || !valid_package(package) || !valid_version(version) {
                    return Err(());
                }
                raw.offers.push((
                    (*asked).to_string(),
                    (*package).to_string(),
                    (*version).to_string(),
                ));
            }
            ("third" | "absent" | "present" | "unknown", [asked]) => {
                if !args.contains(asked) {
                    return Err(());
                }
                match fields[0] {
                    "third" => raw.third.push((*asked).to_string()),
                    "absent" => raw.absent.push((*asked).to_string()),
                    "present" => raw.present.push((*asked).to_string()),
                    _ => raw.unknown.push((*asked).to_string()),
                }
            }
            ("sim", [added, updated, downgraded, removed]) => {
                let parsed = (
                    added.parse::<u32>(),
                    updated.parse::<u32>(),
                    downgraded.parse::<u32>(),
                    removed.parse::<u32>(),
                );
                match parsed {
                    (Ok(added), Ok(updated), Ok(downgraded), Ok(removed)) => {
                        raw.sim = Some((added, updated, downgraded, removed))
                    }
                    _ => return Err(()),
                }
            }
            ("simfail", []) => raw.simfail = true,
            ("extrathird", []) => raw.extra_third = true,
            _ => return Err(()),
        }
    }
    Ok(raw)
}

/// One candidate's answer out of a whole script answer: offered with the version and
/// origin apt itself would install (K2), not-offered with proof, or unknown (J3).
fn tool_of(candidate: &Candidate, raw: &RawAnswer) -> PreviewTool {
    let unknown = |reason| PreviewTool {
        id: candidate.id,
        group: candidate.group,
        package: candidate.package.map(|package| package.to_string()),
        state: OfferState::Unknown,
        version: None,
        reason: Some(reason),
    };
    let not_offered = |package: Option<String>, reason| PreviewTool {
        id: candidate.id,
        group: candidate.group,
        package,
        state: OfferState::NotOffered,
        version: None,
        reason: Some(reason),
    };
    let offered = |package: String, version: String| PreviewTool {
        id: candidate.id,
        group: candidate.group,
        package: Some(package),
        state: OfferState::Offered,
        version: Some(version),
        reason: None,
    };
    // A tool with no apt package at all is never asked about: not-offered with that proof,
    // whatever happened to the script answer (K8).
    if matches!(candidate.kind, Package::None) {
        return not_offered(None, "no-package");
    }
    // Without apt-get, apt-cache or a downloaded OFFICIAL list apt can answer nothing
    // honestly: unknown, never not-offered (J1, J3, K4).
    if !raw.apt_get {
        return unknown("no-apt-get");
    }
    if !raw.apt_cache {
        return unknown("no-apt-cache");
    }
    if !raw.official_lists {
        return unknown("lists-never-downloaded");
    }
    let known = |asked: &str, list: &[String]| list.iter().any(|one| one == asked);
    match candidate.kind {
        Package::Dotnet => match raw.offers.iter().find(|(asked, _, _)| asked == "dotnet") {
            Some((_, package, version)) => offered(package.clone(), version.clone()),
            None if known("dotnet", &raw.third) => not_offered(None, "third-party"),
            None if known("dotnet", &raw.absent) => not_offered(None, "not-in-archive"),
            None if known("dotnet", &raw.present) => unknown("already-installed"),
            None => unknown("no-answer"),
        },
        Package::Name(name) => match raw.offers.iter().find(|(asked, _, _)| asked == *name) {
            Some((_, _, version)) => offered((*name).to_string(), version.clone()),
            None if known(name, &raw.third) => not_offered(Some((*name).to_string()), "third-party"),
            None if known(name, &raw.absent) => {
                not_offered(Some((*name).to_string()), "not-in-archive")
            }
            None if known(name, &raw.present) => unknown("already-installed"),
            None => unknown("no-answer"),
        },
        Package::None => not_offered(None, "no-package"),
    }
}

/// The read-only preview (J3). Runs `analysis::analyse` first and asks only about the tools
/// it calls `missing`, with ONE constant script as the default user, bounded in time and
/// output. A stopped distro is entered only with the user's consent (N8); distros of other
/// programs are refused before anything runs (N2).
pub fn preview(
    host: &dyn Host,
    guid: &str,
    ids: &[String],
    allow_start: bool,
    limits: Limits,
    cancel: &Cancel,
) -> Result<Preview, StoreError> {
    let registry = host
        .registered()
        .map_err(|error| StoreError::new("registry-unreadable", error))?;
    let entry = registry
        .iter()
        .find(|entry| entry.guid == guid)
        .ok_or_else(|| StoreError::new("unknown-distro", "the distro is not registered"))?;
    if other_program(&entry.name) {
        return Err(StoreError::new(
            "other-program-distro",
            "distros of other programs are not analysed or completed",
        ));
    }
    let analysis = analysis::analyse(host, guid, ids, allow_start, limits, cancel)?;
    let ticked: Vec<&str> = analysis.tools.iter().map(|tool| tool.id).collect();
    let candidates: Vec<Candidate> = if analysis.needs_start() {
        vec![]
    } else {
        analysis
            .tools
            .iter()
            .filter(|tool| tool.state == ToolState::Missing)
            .map(|tool| Candidate::of(tool.id, tool.group))
            .collect()
    };
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let base = Preview {
        guid: analysis.guid.clone(),
        name: analysis.name.clone(),
        state: analysis.state,
        started: analysis.started && !analysis.needs_start(),
        apt_get: None,
        root: None,
        sudo: None,
        lists: None,
        extra_packages: None,
        updated_packages: None,
        downgraded_packages: None,
        remove_packages: None,
        notes: vec![],
        tools: vec![],
        id: preview_id_of(&analysis.guid, &analysis.name, &ticked, &[], (None, None, None, None), &[]),
    };
    if analysis.needs_start() {
        return Ok(base);
    }
    if candidates.is_empty() {
        // Nothing to ask about: nothing would be installed, updated or removed.
        return Ok(Preview {
            extra_packages: Some(0),
            updated_packages: Some(0),
            downgraded_packages: Some(0),
            remove_packages: Some(0),
            id: preview_id_of(&analysis.guid, &analysis.name, &ticked, &[], (Some(0), Some(0), Some(0), Some(0)), &[]),
            ..base
        });
    }
    let args: Vec<&str> = candidates.iter().filter_map(|candidate| candidate.arg).collect();
    if args.is_empty() {
        // Only candidates without any apt package: nothing to ask, nothing to install.
        let empty = RawAnswer {
            apt_get: false,
            apt_cache: false,
            root: false,
            sudo: false,
            official_lists: false,
            offers: vec![],
            third: vec![],
            absent: vec![],
            present: vec![],
            unknown: vec![],
            sim: None,
            simfail: false,
            extra_third: false,
        };
        let tools: Vec<PreviewTool> =
            candidates.iter().map(|candidate| tool_of(candidate, &empty)).collect();
        return Ok(Preview {
            extra_packages: Some(0),
            updated_packages: Some(0),
            downgraded_packages: Some(0),
            remove_packages: Some(0),
            id: preview_id_of(&analysis.guid, &analysis.name, &ticked, &tools, (Some(0), Some(0), Some(0), Some(0)), &[]),
            tools,
            ..base
        });
    }
    let mut argv: Vec<String> = [
        "-d",
        analysis.name.as_str(),
        "--cd",
        "/",
        "--exec",
        "/bin/sh",
        "-c",
        PREVIEW_SCRIPT,
        "sh",
    ]
    .iter()
    .map(|part| part.to_string())
    .collect();
    argv.extend(args.iter().map(|arg| arg.to_string()));
    let run = host.run_read_only_until_cancelled(&argv, limits.script, cancel);
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let answer = match run {
        Err(_) => Answer::Bad("error"),
        Ok(output) if output.timed_out => Answer::Bad("timed-out"),
        Ok(output) if !analysis::script_answer_ok(&output, cancel) => Answer::Bad("no-answer"),
        Ok(output) => match parse_answer(&output.stdout, &args) {
            Ok(raw) => Answer::Whole(raw),
            Err(()) => Answer::Bad("no-answer"),
        },
    };
    let mut tools: Vec<PreviewTool> = vec![];
    let mut extra = None;
    let mut updated = None;
    let mut downgraded = None;
    let mut removed = None;
    let mut notes: Vec<&'static str> = vec![];
    match &answer {
        // A bad answer keeps every asked candidate unknown (never not-offered), but a tool
        // with no apt package at all stays not-offered with its own proof (K8).
        Answer::Bad(reason) => {
            for candidate in &candidates {
                if matches!(candidate.kind, Package::None) {
                    tools.push(PreviewTool {
                        id: candidate.id,
                        group: candidate.group,
                        package: None,
                        state: OfferState::NotOffered,
                        version: None,
                        reason: Some("no-package"),
                    });
                } else {
                    tools.push(PreviewTool {
                        id: candidate.id,
                        group: candidate.group,
                        package: candidate.package.map(|package| package.to_string()),
                        state: OfferState::Unknown,
                        version: None,
                        reason: Some(reason),
                    });
                }
            }
        }
        Answer::Whole(raw) => {
            tools = candidates.iter().map(|candidate| tool_of(candidate, raw)).collect();
            if raw.extra_third {
                notes.push("extra-third-party");
            }
            match raw.sim {
                Some((added, upgraded, downgraded_n, remove)) => {
                    extra = Some(added);
                    updated = Some(upgraded);
                    downgraded = Some(downgraded_n);
                    removed = Some(remove);
                    if remove > 0 {
                        notes.push("would-remove");
                    }
                    if downgraded_n > 0 {
                        notes.push("would-downgrade");
                    }
                }
                // No simulation fact: a failure is said (K7); nothing to install is
                // counted 0 only when apt could have answered honestly.
                None if raw.simfail || !raw.offers.is_empty() => {
                    notes.push("simulation-failed");
                }
                None if raw.apt_get && raw.apt_cache && raw.official_lists => {
                    extra = Some(0);
                    updated = Some(0);
                    downgraded = Some(0);
                    removed = Some(0);
                }
                None => {}
            }
        }
    }
    // M6: the counts are null, not 0, when any asked tool is unknown for lack of an
    // answer — the simulation only covers the offered packages, so they would overstate.
    if tools
        .iter()
        .any(|tool| tool.state == OfferState::Unknown && tool.reason != Some("already-installed"))
    {
        extra = None;
        updated = None;
        downgraded = None;
        removed = None;
    }
    let apt_get = match &answer {
        Answer::Whole(raw) => Some(raw.apt_get),
        Answer::Bad(_) => None,
    };
    let root = match &answer {
        Answer::Whole(raw) => Some(raw.root),
        Answer::Bad(_) => None,
    };
    let sudo = match &answer {
        Answer::Whole(raw) => Some(raw.sudo),
        Answer::Bad(_) => None,
    };
    let lists = match &answer {
        Answer::Whole(raw) => Some(raw.official_lists),
        Answer::Bad(_) => None,
    };
    Ok(Preview {
        apt_get,
        root,
        sudo,
        lists,
        extra_packages: extra,
        updated_packages: updated,
        downgraded_packages: downgraded,
        remove_packages: removed,
        id: preview_id_of(&analysis.guid, &analysis.name, &ticked, &tools, (extra, updated, downgraded, removed), &notes),
        notes,
        tools,
        ..base
    })
}

/// The id installing needs (J3): over GUID, name, the ticked ids, every candidate's
/// package, state and version, the counts and the notes (M3).
fn preview_id_of(
    guid: &str, name: &str, ids: &[&str], tools: &[PreviewTool],
    counts: (Option<u32>, Option<u32>, Option<u32>, Option<u32>), notes: &[&str],
) -> String {
    let mut payload = String::from("install-preview-2");
    payload.push_str(&format!("\u{1f}{}\u{1f}{}", guid, name));
    payload.push('\u{1e}');
    payload.push_str(&ids.join("\u{1f}"));
    for tool in tools {
        payload.push('\u{1e}');
        payload.push_str(&format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}",
            tool.id,
            tool.package.as_deref().unwrap_or("-"),
            tool.state.as_str(),
            tool.version.as_deref().unwrap_or("-")
        ));
    }
    payload.push_str(&format!(
        "\u{1e}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        counts.0.map(|n| n.to_string()).unwrap_or_else(|| "-".into()),
        counts.1.map(|n| n.to_string()).unwrap_or_else(|| "-".into()),
        counts.2.map(|n| n.to_string()).unwrap_or_else(|| "-".into()),
        counts.3.map(|n| n.to_string()).unwrap_or_else(|| "-".into())
    ));
    for note in notes {
        payload.push('\u{1e}');
        payload.push_str(note);
    }
    format!("install-preview-{}", &sha256_hex(payload.as_bytes())[..16])
}
