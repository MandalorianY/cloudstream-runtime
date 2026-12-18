"""Regression checks for the source export boundary; uses only the standard library."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent


class IOSExportTests(unittest.TestCase):
    def setUp(self):
        (ROOT / "build").mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(
            dir=ROOT / "build", prefix="export-test-"
        )
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name)
        self.client = self.base / "client"
        self.helper = self.base / "helper"
        self.manifest = self.base / "host.json"
        self.define()

    def define(self, client=(), helper=()):
        self.manifest.write_text(
            json.dumps(
                {
                    "clientSources": list(client),
                    "helperSources": list(helper),
                    "executionFactory": "{ _ in FixtureExecution() }",
                }
            )
        )

    def export(self, *, client=None, helper=None, point="extensionExecution"):
        return subprocess.run(
            [
                sys.executable,
                str(ROOT / "scripts/prepare-ios-host.py"),
                "--client-output",
                str(client or self.client),
                "--helper-output",
                str(helper or self.helper),
                "--host-bundle-id",
                "org.example.consumer",
                "--extension-point",
                point,
                "--adapter-manifest",
                str(self.manifest),
            ],
            capture_output=True,
            text=True,
        )

    def snapshot(self):
        return {
            str(path.relative_to(self.base)): path.read_bytes()
            for path in self.base.rglob("*")
            if path.is_file() and path != self.manifest
        }

    def export_in_process(self, *extra):
        return subprocess.run(
            [
                sys.executable,
                str(ROOT / "scripts/prepare-ios-host.py"),
                "--in-process-only",
                "--client-output",
                str(self.client),
                "--adapter-manifest",
                str(self.manifest),
                *extra,
            ],
            capture_output=True,
            text=True,
        )

    def test_in_process_export_does_not_require_helper_metadata(self):
        self.manifest.write_text('{"clientSources": [], "inProcessSources": []}')
        result = self.export_in_process()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.client / "InProcessRuntimeClient.swift").is_file())
        self.assertFalse((self.client / "IsolatedRuntimeClient.swift").exists())
        self.assertFalse((self.client / "RuntimeHelperHandler.swift").exists())
        self.assertFalse(self.helper.exists())

    def test_in_process_only_rejects_helper_flags_without_writing(self):
        result = self.export_in_process("--helper-output", str(self.helper))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cannot be combined", result.stderr)
        self.assertFalse(self.client.exists())
        self.assertFalse(self.helper.exists())

    def test_missing_helper_source_does_not_partially_update_client(self):
        self.assertEqual(self.export().returncode, 0)
        before = self.snapshot()
        self.define(helper=["missing.swift"])
        self.assertNotEqual(self.export().returncode, 0)
        self.assertEqual(self.snapshot(), before)

    def test_duplicate_source_is_rejected_before_writing(self):
        self.define(client=["../../Hosts/Apple/Contracts/RuntimeHelperWire.swift"])
        result = self.export()
        self.assertIn("Duplicate exported", result.stderr)
        self.assertFalse(self.client.exists())
        self.assertFalse(self.helper.exists())

    def test_overlapping_destinations_are_rejected(self):
        result = self.export(helper=self.client / "helper")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.client.exists())

    def test_canonical_runtime_destination_is_rejected(self):
        self.assertNotEqual(
            self.export(client=ROOT / "Hosts/Apple/Contracts").returncode, 0
        )
        self.assertFalse(self.helper.exists())

    def test_unmanaged_source_is_preserved(self):
        self.client.mkdir()
        source = self.client / "RuntimeHelperWire.swift"
        source.write_text("// Consumer-owned code\n")
        before = self.snapshot()
        self.assertNotEqual(self.export().returncode, 0)
        self.assertEqual(self.snapshot(), before)

    def test_invalid_cleanup_record_cannot_delete_outside_the_export(self):
        self.assertEqual(self.export().returncode, 0)
        record = self.helper / ".runtime-sources.json"
        record.write_text('["../keep.swift"]')
        keep = self.base / "keep.swift"
        keep.write_text("// Consumer-owned code\n")
        before = self.snapshot()
        self.assertNotEqual(self.export().returncode, 0)
        self.assertEqual(self.snapshot(), before)

    def test_source_symlink_cannot_escape_the_runtime(self):
        with tempfile.TemporaryDirectory() as outside:
            source = Path(outside) / "outside.swift"
            source.write_text("// Outside source\n")
            (self.base / "escape.swift").symlink_to(source)
            self.define(helper=["escape.swift"])
            self.assertNotEqual(self.export().returncode, 0)
            self.assertFalse(self.client.exists())

    def test_stale_adapter_files_are_removed_and_consumer_files_preserved(self):
        (self.base / "FirstAdapter.swift").write_text("struct FirstAdapter {}\n")
        self.define(helper=["FirstAdapter.swift"])
        self.assertEqual(self.export().returncode, 0)
        consumer = self.helper / "Consumer.swift"
        consumer.write_text("// Consumer-owned code\n")
        self.define()
        self.assertEqual(self.export().returncode, 0)
        self.assertFalse((self.helper / "FirstAdapter.swift").exists())
        self.assertEqual(consumer.read_text(), "// Consumer-owned code\n")
        self.assertIn(
            "ZZRuntimeEntry.swift",
            json.loads((self.helper / ".runtime-sources.json").read_text()),
        )

    def test_unicode_and_placeholder_text_survive_metadata_substitution(self):
        point = "é@EXECUTION_FACTORY@"
        self.assertEqual(self.export(point=point).returncode, 0)
        self.assertIn(
            'name: "' + point + '"', (self.helper / "ZZRuntimeEntry.swift").read_text()
        )


if __name__ == "__main__":
    unittest.main()
