"""Verify the generated fixture contract without executing guest bytecode."""

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
spec = importlib.util.spec_from_file_location(
    "fixture_inventory", SCRIPTS / "fixture_inventory.py"
)
assert spec and spec.loader
fixtures = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixtures)


class FixtureInventoryTests(unittest.TestCase):
    def test_build_publishes_and_reuses_only_a_complete_current_bundle(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            folder = root / "Tests/Fixtures"
            folder.mkdir(parents=True)
            package = folder / "test.cs3"
            (folder / "packages.json").write_text(json.dumps([package.name]))
            (root / "scripts").mkdir()
            script = root / "scripts/build-fixture.sh"
            script.write_text(
                'printf fixture > "$(dirname "$0")/../Tests/Fixtures/test.cs3"\n'
            )
            for name in ("android_sdk.py", "fixture_inventory.py"):
                (root / "scripts" / name).touch()

            with patch.multiple(
                fixtures, ROOT=root, FOLDER=folder, BUILDERS=((script.name,),)
            ):
                hashes = fixtures.build()
                self.assertEqual(package.read_bytes(), b"fixture")
                self.assertEqual(fixtures.verify(), hashes)
                with patch.object(fixtures.subprocess, "run") as run:
                    self.assertEqual(fixtures.build(), hashes)
                    run.assert_not_called()
                package.write_bytes(b"tampered")
                with self.assertRaisesRegex(ValueError, "make fixtures-build"):
                    fixtures.verify()
                self.assertEqual(fixtures.build(), hashes)
                script.write_text("exit 1\n")
                with self.assertRaisesRegex(ValueError, "Fixture sources have changed"):
                    fixtures.verify()
                with self.assertRaises(fixtures.subprocess.CalledProcessError):
                    fixtures.build()
                self.assertEqual(package.read_bytes(), b"fixture")

    def test_inventory_rejects_nonfiles_unknown_suffixes_and_duplicates(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            with patch.object(fixtures, "FOLDER", folder):
                for entries in (
                    ["../outside.cs3"],
                    ["bad.zip"],
                    ["a.dex", "a.dex"],
                    {},
                ):
                    with self.subTest(entries=entries):
                        (folder / "packages.json").write_text(json.dumps(entries))
                        with self.assertRaisesRegex(
                            ValueError, "Invalid fixture inventory"
                        ):
                            fixtures.fixture_names()
