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
    return subprocess.run(["cargo", *args], cwd=APP, check=True, stdout=subprocess.PIPE, text=True).stdout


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
    text = notices()
    messages = cargo("build", "--locked", "--release", "--target", TARGET, "--message-format", "json")
    exe = loader = None
    for message in map(json.loads, messages.splitlines()):
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            exe = Path(message["executable"])
        if message["reason"] == "build-script-executed" and "webview2-com-sys" in message["package_id"]:
            loader = Path(message["out_dir"]) / "x64/WebView2Loader.dll"
    if not exe or not loader:
        sys.exit("the build did not produce the executable and the WebView2 loader")
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(exe, out)
    shutil.copy(loader, out)
    shutil.copy(APP.parent / "LICENSE", out / "LICENSE.txt")
    (out / "THIRD-PARTY-NOTICES.txt").write_text(text, encoding="utf-8", newline="\r\n")
    print(out, *sorted(os.listdir(out)), sep="\n  ")


main()
