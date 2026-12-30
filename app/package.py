#!/usr/bin/env python3
"""Builds the Windows application and gathers what has to be distributed: the executable, the
WebView2 loader and the licenses. Usage: package.py <empty or missing folder>"""
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

APP = Path(__file__).resolve().parent
TARGET = "x86_64-pc-windows-gnu"
LICENSE_NAMES = ("license", "licence", "copying", "notice", "unlicense")


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=APP, check=True, stdout=subprocess.PIPE, text=True, env=environment()).stdout


def environment():
    """The compiler writes source paths into the program: the folders of whoever builds it are
    replaced by neutral names. More specific folders go last, because the last match wins."""
    folders = [(Path.home(), "home"), (APP.parent, "win-wsl-manager"), (cargo_home(), "cargo")]
    folders.sort(key=lambda folder: len(str(folder[0])))
    flags = [f"--remap-path-prefix={folder}=/{name}" for folder, name in folders]
    given = os.environ.get("CARGO_ENCODED_RUSTFLAGS", "").split("\x1f") + os.environ.get("RUSTFLAGS", "").split()
    return {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join([*filter(None, given), *flags])}


def cargo_home():
    return Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo").resolve()


def check_no_personal_paths(exe):
    data = exe.read_bytes().lower()
    for folder in {Path.home(), APP.parent, cargo_home()}:
        for text in {str(folder).lower(), folder.as_posix().lower()}:
            if text.encode() in data or text.encode("utf-16-le") in data:
                sys.exit("the executable contains a folder of this computer")


def check_guest_elf(guest):
    """The embedded guest must be a static x86_64 Linux ELF with the wwm-guest markers."""
    def fail(reason):
        sys.exit(f"the embedded guest is not a static x86_64 Linux ELF: {reason}")
    if len(guest) < 64:
        fail("truncated ELF header")
    if guest[:4] != b"\x7fELF":
        fail("bad magic")
    if guest[4] != 2 or guest[5] != 1:
        fail("not ELF64 little-endian")
    if int.from_bytes(guest[18:20], "little") != 62:
        fail("not x86_64")
    offset = int.from_bytes(guest[32:40], "little")
    entry_size = int.from_bytes(guest[54:56], "little")
    count = int.from_bytes(guest[56:58], "little")
    if entry_size != 56 or offset + count * entry_size > len(guest):
        fail("invalid program header table")
    executable_load = False
    for index in range(count):
        start = offset + index * entry_size
        kind = int.from_bytes(guest[start:start + 4], "little")
        flags = int.from_bytes(guest[start + 4:start + 8], "little")
        if kind == 3:
            fail("asks for a dynamic interpreter")
        if kind == 1 and flags & 1:
            executable_load = True
    if not executable_load:
        fail("has no executable load segment")
    if b"wwm-guest 0.1.0" not in guest or b"WSL_DISTRO_NAME" not in guest:
        fail("does not contain the wwm-guest program markers")


def check_embedded_guest(exe, guest):
    """The guest must appear byte for byte in the executable, not as a name or a prefix."""
    if not guest or guest not in exe.read_bytes():
        sys.exit(f"the executable does not contain the embedded guest: {exe}")


def check_no_sibling_guest(folder):
    for name in ("wwm-guest", "wwm-guest.exe"):
        if (Path(folder) / name).exists():
            sys.exit(f"{folder} carries the guest as a separate file: {name}")


def library_notices():
    """The crates inside Rust's own standard library, which `cargo tree` does not list."""
    root = subprocess.run(["rustc", "--print", "sysroot"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
    file = Path(root) / "share/doc/rust/COPYRIGHT-library.html"
    if not file.is_file():
        sys.exit(f"{file} is missing: install the toolchain's documentation")
    return file


def license_texts(package):
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(LICENSE_NAMES))
    if not files and package["name"].startswith("webview2-com"):
        files = [APP / "licenses/webview2-com.txt"]
    if not files:
        sys.exit(f"no license text for {package['name']}")
    return [f.read_text(encoding="utf-8", errors="replace").strip() for f in files]


def notices():
    tree = cargo("tree", "--locked", "--target", TARGET, "-e", "normal", "--prefix", "none", "-f", "{p}")
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    texts = {}  # Many packages share the same text: it is printed once.
    for package in packages:
        if package["source"] and (package["name"], "v" + package["version"]) in linked:
            label = f"{package['name']} {package['version']} ({package['license']})"
            for text in license_texts(package):
                texts.setdefault(text, []).append(label)
    loader = (APP / "licenses/webview2-loader.txt").read_text(encoding="utf-8").strip()
    texts.setdefault(loader, []).append("Microsoft WebView2 loader (WebView2Loader.dll)")
    for file in sorted((APP / "licenses").glob("toolchain-*.txt")):
        texts.setdefault(file.read_text(encoding="utf-8").strip(), []).append(file.stem.removeprefix("toolchain-") + " (runtime library)")
    line = "=" * 80
    return "Win WSL Manager includes the following third-party software.\n" + "".join(
        f"\n{line}\n" + "\n".join(sorted(set(labels))) + f"\n{line}\n\n{text}\n" for text, labels in texts.items()
    )


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = Path(sys.argv[1]).resolve()
    if out.exists() and any(out.iterdir()):
        sys.exit(f"{out} is not empty")
    text, library = notices(), library_notices()
    messages = cargo("build", "--locked", "--release", "--target", TARGET, "--message-format", "json")
    exe = loader = app_out = None
    for message in map(json.loads, messages.splitlines()):
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            exe = Path(message["executable"])
        if message["reason"] == "build-script-executed":
            if "webview2-com-sys" in message["package_id"]:
                loader = Path(message["out_dir"]) / "x64/WebView2Loader.dll"
            elif "#win-wsl-manager@" in message["package_id"]:
                app_out = Path(message["out_dir"])
    guest_file = app_out / "wwm-guest" if app_out else None
    if not exe or not loader or not guest_file or not guest_file.is_file():
        sys.exit("the build did not produce the executable, the WebView2 loader and the embedded guest")
    guest = guest_file.read_bytes()
    check_guest_elf(guest)
    check_no_personal_paths(exe)
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(exe, out)
    shutil.copy(loader, out)
    shutil.copy(APP.parent / "LICENSE", out / "LICENSE.txt")
    (out / "THIRD-PARTY-NOTICES.txt").write_text(text, encoding="utf-8", newline="\r\n")
    shutil.copyfile(library, out / "RUST-LIBRARY-NOTICES.html")
    check_embedded_guest(out / exe.name, guest)
    check_no_sibling_guest(out)
    print(out, *sorted(os.listdir(out)), sep="\n  ")


if __name__ == "__main__":
    main()
