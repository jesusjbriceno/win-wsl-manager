//! Embeds the icon, the version shown by Windows and the manifest in the executable, and builds
//! the static Linux guest (`wwm-guest`) from `engine/Cargo.toml` into the output folder so the
//! application carries it as bytes instead of a separate file.

use std::env;
use std::path::PathBuf;
use std::process::Command;

const GUEST_TARGET: &str = "x86_64-unknown-linux-musl";

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=windows/app.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    build_guest();
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    // windres hands its arguments to a shell, which would drop plain quotes.
    let quote = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") { "\\\"" } else { "\"" };
    let macros = [
        format!("VERSION_NUMBERS={},0", version.replace('.', ",")),
        format!("VERSION_TEXT={quote}{version}{quote}"),
    ];
    embed_resource::compile("windows/app.rc", &macros).manifest_required().unwrap();
}

/// Builds the guest from the project's own source, offline and locked, in a target folder of its
/// own under this build's `OUT_DIR` (which follows `CARGO_TARGET_DIR`). The child Cargo can then
/// run while the outer Cargo keeps its target lock, and no stale prebuilt file is reused.
fn build_guest() {
    for path in ["../engine/Cargo.toml", "../engine/Cargo.lock", "../engine/src"] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let engine = manifest.join("../engine");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = out.join("guest-target");
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(&engine)
        .args(["build", "--manifest-path", "Cargo.toml", "--bin", "wwm-guest", "--release"])
        .args(["--target", GUEST_TARGET, "--locked", "--offline", "--target-dir"])
        .arg(&target);
    apply_remaps(&mut command);
    let output = command.output().expect("cannot run cargo to build wwm-guest");
    if !output.status.success() {
        panic!("cannot build wwm-guest:\n{}", String::from_utf8_lossy(&output.stderr));
    }
    let built = target.join(GUEST_TARGET).join("release").join("wwm-guest");
    let destination = out.join("wwm-guest");
    std::fs::copy(&built, &destination)
        .unwrap_or_else(|error| panic!("cannot copy {}: {error}", built.display()));
}

/// Keeps the builder's folders out of the guest too, like `package.py` does for the application.
/// Only path remaps cross into the nested Linux build: Windows linker flags and other target
/// flags from the outer build must not reach it. More specific folders go last.
fn apply_remaps(command: &mut Command) {
    let mut inherited = Vec::new();
    if let Ok(value) = env::var("CARGO_ENCODED_RUSTFLAGS") {
        inherited.extend(value.split('\x1f').filter(|flag| !flag.is_empty()).map(str::to_owned));
    }
    if inherited.is_empty() {
        if let Ok(value) = env::var("RUSTFLAGS") {
            inherited.extend(value.split_whitespace().map(str::to_owned));
        }
    }
    let mut remaps = Vec::new();
    for flag in inherited {
        if flag.starts_with("--remap-path-prefix=") {
            push_remap(&mut remaps, flag);
        }
    }
    for flag in remap_flags() {
        push_remap(&mut remaps, flag);
    }
    remaps.sort_by_key(|(length, _)| *length);
    let all: Vec<String> = remaps.into_iter().map(|(_, flag)| flag).collect();
    command.env("CARGO_ENCODED_RUSTFLAGS", all.join("\x1f"));
    command.env_remove("RUSTFLAGS");
    for (key, _) in env::vars_os() {
        if let Some(key) = key.to_str() {
            if key.starts_with("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_") {
                command.env_remove(key);
            }
        }
    }
}

fn push_remap(remaps: &mut Vec<(usize, String)>, flag: String) {
    let Some(rest) = flag.strip_prefix("--remap-path-prefix=") else { return };
    let prefix = rest.split('=').next().unwrap_or("").len();
    if !remaps.iter().any(|(_, existing)| existing == &flag) {
        remaps.push((prefix, flag));
    }
}

fn remap_flags() -> Vec<String> {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let project = manifest.parent().unwrap_or(&manifest).to_path_buf();
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|value| !value.is_empty()))
        .map(PathBuf::from);
    let cargo_home = env::var_os("CARGO_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|folder| folder.join(".cargo")));
    let mut folders: Vec<(PathBuf, &str)> = Vec::new();
    let mut add = |folder: PathBuf, name: &'static str| {
        if folder.as_os_str().is_empty() || folders.iter().any(|(existing, _)| existing == &folder) {
            return;
        }
        folders.push((folder, name));
        if let Ok(resolved) = folders.last().unwrap().0.canonicalize() {
            if resolved != folders.last().unwrap().0 {
                folders.push((resolved, name));
            }
        }
    };
    if let Some(home) = home {
        add(home, "home");
    }
    add(project, "win-wsl-manager");
    if let Some(cargo_home) = cargo_home {
        add(cargo_home, "cargo");
    }
    folders.sort_by_key(|(folder, _)| folder.as_os_str().len());
    folders
        .into_iter()
        .map(|(folder, name)| format!("--remap-path-prefix={}=/{}", folder.display(), name))
        .collect()
}
