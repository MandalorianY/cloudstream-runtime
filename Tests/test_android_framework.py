import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
from android_parity import compare
from scanner.android_framework import generate, read_index
from scanner.local_references import LocalDeclarations


class FrameworkTests(unittest.TestCase):
    def test_compare_does_not_pass_empty_or_partial_evidence(self):
        for bad in ["", "noise", "a=1\na=2"]:
            with self.assertRaises(ValueError):
                compare(bad, bad)
        report = compare("a=1\nb=", "a=2\nc=3")
        self.assertEqual(report["mismatches"], ["a", "b", "c"])
        self.assertEqual(compare("b=\na=1", "a=1\nb=")["mismatches"], [])

    def test_index_preserves_overloads_and_checks_jar_identity(self):
        from unittest.mock import patch

        from scanner.dependency_references import ClassInfo

        with TemporaryDirectory() as tmp:
            jar, index = Path(tmp) / "android.jar", Path(tmp) / "index.json"
            with ZipFile(jar, "w") as archive:
                archive.writestr("android/A.class", b"A")
                archive.writestr("android/B.class", b"B")
            methods = {"f(I)V", "f()V"}
            with patch(
                "scanner.android_framework.class_info",
                side_effect=[
                    ClassInfo(None, (), methods, methods),
                    ClassInfo("Landroid/A;", (), set(), set()),
                ],
            ):
                generate(jar, index)
            refs = LocalDeclarations([], [], jar, android_index=index)
            self.assertEqual(refs.canonical("Landroid/B;->f(I)V"), "Landroid/A;->f(I)V")
            self.assertEqual(refs.canonical("Landroid/B;->f(J)V"), "Landroid/B;->f(J)V")
            jar.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                read_index(jar, index)

    def test_cached_advisories_do_not_become_linkage_failures(self):
        from scanner.preflight import (
            cached_instructions,
            preflight_review,
            save_instructions,
        )

        notices = [
            {
                "kind": "noop_native",
                "symbol": "Landroid/app/Activity;->onCreate(Landroid/os/Bundle;)V",
            }
        ]
        data = {
            "gaps": [],
            "package_decode_errors": 0,
            "shared_decode_errors": 0,
            "platform_advisories": notices,
        }
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "cache"
            save_instructions(path, "probe", "package", data)
            row = {
                "name": "test",
                "version": 1,
                "sha256": "package",
                "dependency_preflight": cached_instructions(path, "probe", "package"),
            }
            review = preflight_review(row, {"playback"}, {})
            self.assertEqual(review["platform_advisories"], notices)
            self.assertEqual(review["status"], "NO_DIRECT_FLAGS")
