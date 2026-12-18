"""Verify the asset contract without fetching or executing any fixtures."""

import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
spec = importlib.util.spec_from_file_location(
    "fixture_inventory", SCRIPTS / "fixture_inventory.py"
)
assert spec and spec.loader
fixtures = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixtures)


class FixtureInventoryTests(unittest.TestCase):
    def test_only_listed_suffixes_use_the_pinned_base(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            inventory = {
                name: "a" * 64
                for name in ("catalog.cs3", "annotation.dex", "sample.apk")
            }
            (folder / "packages.json").write_text(json.dumps(inventory))
            with (
                patch.object(fixtures, "FOLDER", folder),
                patch.object(fixtures, "check_files") as check,
            ):
                self.assertEqual(fixtures.verify(fetch=True), inventory)
                self.assertEqual(check.call_count, 3)
                for call, name in zip(check.call_args_list, inventory, strict=True):
                    path = Path(name)
                    self.assertEqual(
                        call.args, (folder, [{"name": path.stem, "sha256": "a" * 64}])
                    )
                    self.assertEqual(
                        call.kwargs,
                        {
                            "fetch": True,
                            "base_url": fixtures.BASE_URL,
                            "suffix": path.suffix,
                            "fetch_target": "fixtures-fetch",
                        },
                    )
                self.assertIn(fixtures.REVISION, fixtures.BASE_URL)

    def test_bad_inventory_cannot_start_a_download(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            with (
                patch.object(fixtures, "FOLDER", folder),
                patch.object(fixtures, "check_files") as check,
            ):
                for inventory in (
                    {"../outside.cs3": "a" * 64},
                    {"unknown.zip": "a" * 64},
                    {"wrong.dex": "not-a-hash"},
                ):
                    with self.subTest(inventory=inventory):
                        (folder / "packages.json").write_text(json.dumps(inventory))
                        with self.assertRaisesRegex(
                            ValueError, "Invalid fixture inventory"
                        ):
                            fixtures.verify(fetch=True)
                check.assert_not_called()
