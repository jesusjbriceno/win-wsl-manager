#!/usr/bin/env python3
"""Validates the actual cross-built package and guest bytes on Linux. Nothing is skipped:
missing files, a non-static/wrong ELF, wrong guest bytes, a sibling guest or personal paths fail.
Usage: check_packaged.py <packaged-folder> <built-guest-file>"""
import importlib.util
import sys
from pathlib import Path

APP = Path(__file__).resolve().parents[2]


def package_module():
    spec = importlib.util.spec_from_file_location("wwm_package", APP / "package.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    guest_file = Path(sys.argv[2])
    exe = folder / "win-wsl-manager.exe"
    if not exe.is_file():
        sys.exit(f"missing packaged executable: {exe}")
    if not guest_file.is_file():
        sys.exit(f"missing built guest: {guest_file}")
    guest = guest_file.read_bytes()
    pkg = package_module()
    pkg.check_guest_elf(guest)
    pkg.check_embedded_guest(exe, guest)
    pkg.check_no_sibling_guest(folder)
    pkg.check_no_personal_paths(exe)
    print(
        f"{exe.name}: {len(guest)} guest bytes exact, static x86_64 ELF, no sibling guest, "
        f"no personal paths in {folder}"
    )


if __name__ == "__main__":
    main()
