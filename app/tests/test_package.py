"""Safe checks for app/package.py: its existing command line contracts and the final
verification of the embedded guest. Nothing is built and no Windows program is run."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
SCRIPT = APP / "package.py"
USAGE = "Usage: package.py <empty or missing folder>"


def package_module():
    spec = importlib.util.spec_from_file_location("wwm_package", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class PackageCliTests(unittest.TestCase):
    def run_package(self, *args):
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), *args],
            cwd=APP,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

    def test_no_arguments_prints_usage_and_fails(self):
        result = self.run_package()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, "")
        self.assertIn(USAGE, result.stderr)
        self.assertEqual(result.stderr.count(USAGE), 1)

    def test_non_empty_folder_is_refused_before_building(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "already-here").write_text("x", encoding="utf-8")
            result = self.run_package(folder)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, "")
        self.assertIn(f"{Path(folder).resolve()} is not empty", result.stderr)


def static_elf(phdrs, payload=b"wwm-guest 0.1.0 WSL_DISTRO_NAME", machine=62):
    header = bytearray(64)
    header[:4] = b"\x7fELF"
    header[4], header[5], header[6] = 2, 1, 1
    header[16:18] = (3).to_bytes(2, "little")
    header[18:20] = machine.to_bytes(2, "little")
    header[20:24] = (1).to_bytes(4, "little")
    header[32:40] = (64).to_bytes(8, "little")
    header[54:56] = (56).to_bytes(2, "little")
    header[56:58] = len(phdrs).to_bytes(2, "little")
    table = bytearray()
    for kind, flags, offset in phdrs:
        entry = bytearray(56)
        entry[0:4] = kind.to_bytes(4, "little")
        entry[4:8] = flags.to_bytes(4, "little")
        entry[8:16] = offset.to_bytes(8, "little")
        table += entry
    return bytes(header) + bytes(table) + payload


class PackageVerificationTests(unittest.TestCase):
    def test_guest_must_be_a_static_x86_64_linux_elf(self):
        pkg = package_module()
        pkg.check_guest_elf(static_elf([(1, 5, 0)]))
        cases = [
            ("magic", b"not an elf" + bytes(120)),
            ("class", static_elf([(1, 5, 0)])[:4] + b"\x01" + static_elf([(1, 5, 0)])[5:]),
            ("machine", static_elf([(1, 5, 0)], machine=3)),
            ("interpreter", static_elf([(1, 5, 0), (3, 4, 0)])),
            ("no-exec", static_elf([(1, 4, 0)])),
            ("missing-marker", static_elf([(1, 5, 0)], payload=b"something else")),
            ("truncated", static_elf([(1, 5, 0)])[:100]),
        ]
        for name, guest in cases:
            with self.subTest(name=name):
                with self.assertRaises(SystemExit) as caught:
                    pkg.check_guest_elf(guest)
                self.assertIn("guest", str(caught.exception))

    def test_embedded_guest_must_appear_byte_for_byte(self):
        pkg = package_module()
        guest = b"\x7fELF guest bytes with a distinctive tail \x00\xff"
        with tempfile.TemporaryDirectory() as folder:
            exe = Path(folder) / "win-wsl-manager.exe"
            exe.write_bytes(b"PE header and section" + guest + b"trailing bytes")
            pkg.check_embedded_guest(exe, guest)

    def test_embedded_guest_check_rejects_missing_or_different_bytes(self):
        pkg = package_module()
        guest = b"\x7fELF exact guest program bytes"
        with tempfile.TemporaryDirectory() as folder:
            exe = Path(folder) / "win-wsl-manager.exe"
            for payload in [
                b"PE without any guest",
                b"PE with truncated " + guest[:-1],
                b"PE with changed bytes " + guest.replace(b"exact", b"other"),
            ]:
                exe.write_bytes(payload)
                with self.assertRaises(SystemExit) as caught:
                    pkg.check_embedded_guest(exe, guest)
                self.assertIn("embedded guest", str(caught.exception))
            with self.assertRaises(SystemExit) as caught:
                pkg.check_embedded_guest(exe, b"")
            self.assertIn("embedded guest", str(caught.exception))

    def test_packaged_folder_must_not_carry_a_sibling_guest(self):
        pkg = package_module()
        with tempfile.TemporaryDirectory() as folder:
            pkg.check_no_sibling_guest(Path(folder))
            for name in ("wwm-guest", "wwm-guest.exe"):
                sibling = Path(folder) / name
                sibling.write_bytes(b"fake")
                with self.assertRaises(SystemExit) as caught:
                    pkg.check_no_sibling_guest(Path(folder))
                self.assertIn("guest", str(caught.exception))
                sibling.unlink()


if __name__ == "__main__":
    unittest.main()
