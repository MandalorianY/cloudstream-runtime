import hashlib
import io
import json
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import sdk_inventory


class SDKDownloadTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.path = self.folder / "example.dex"
        self.entries = [{"name": "example", "sha256": hashlib.sha256(b"ok").hexdigest()}]

    @patch("urllib.request.urlopen")
    def test_missing_is_offline_then_fetch_once(self, download):
        with self.assertRaisesRegex(ValueError, "example.dex.*make sdk-fetch"):
            sdk_inventory.check_files(self.folder, self.entries)
        download.assert_not_called()
        download.return_value = io.BytesIO(b"ok")
        for _ in range(2):
            sdk_inventory.check_files(self.folder, self.entries, fetch=True)
        download.assert_called_once()
        self.assertEqual(self.path.read_bytes(), b"ok")

    @patch("urllib.request.urlopen")
    def test_bad_download_never_replaces_existing_file(self, download):
        self.path.write_bytes(b"old")
        download.return_value = io.BytesIO(b"wrong")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            sdk_inventory.check_files(self.folder, self.entries, fetch=True)
        self.assertEqual(self.path.read_bytes(), b"old")
        download.return_value = io.BytesIO(b"ok")
        sdk_inventory.check_files(self.folder, self.entries, fetch=True)
        self.assertEqual(self.path.read_bytes(), b"ok")


    @patch("urllib.request.urlopen")
    def test_cold_fetch_runs_four_at_a_time_and_warm_fetch_uses_cache(self, download):
        self.entries = [
            {"name": f"lib-{i}", "sha256": hashlib.sha256(f"bytes-{i}".encode()).hexdigest()}
            for i in range(8)
        ]
        batch = threading.Barrier(4)

        def fetch(url, *, timeout):
            i = int(url.rsplit("-", 1)[1].removesuffix(".dex"))
            batch.wait(timeout=2)
            return io.BytesIO(f"bytes-{i}".encode())

        download.side_effect = fetch
        sdk_inventory.check_files(self.folder, self.entries, fetch=True)
        self.assertEqual(download.call_count, 8)
        sdk_inventory.check_files(self.folder, self.entries, fetch=True)
        self.assertEqual(download.call_count, 8)
        self.assertEqual(len(list(self.folder.iterdir())), 8)

    @patch("urllib.request.urlopen")
    def test_fetch_pinned_fixture_uses_its_origin_and_suffix(self, download):
        origin = "https://example.invalid/pinned/Tests/Fixtures"
        download.return_value = io.BytesIO(b"ok")
        sdk_inventory.check_files(
            self.folder, self.entries, fetch=True, base_url=origin, suffix=".cs3"
        )
        download.assert_called_once_with(f"{origin}/example.cs3", timeout=60)
        self.assertEqual((self.folder / "example.cs3").read_bytes(), b"ok")
        self.assertFalse(self.path.exists())

    @patch("urllib.request.urlopen")
    def test_missing_fixture_names_its_fetch_target_and_rejects_symlinks(self, download):
        fixture = self.folder / "example.cs3"
        options = {"suffix": ".cs3", "fetch_target": "fixtures-fetch"}
        with self.assertRaisesRegex(ValueError, "example.cs3.*make fixtures-fetch"):
            sdk_inventory.check_files(self.folder, self.entries, **options)
        fixture.symlink_to(self.folder / "does-not-exist")
        with self.assertRaisesRegex(ValueError, "Unexpected symlink: example.cs3"):
            sdk_inventory.check_files(self.folder, self.entries, fetch=True, **options)
        download.assert_not_called()
        self.assertTrue(fixture.is_symlink())

    def test_check_rejects_stale_generated_binding(self):
        script = self.folder / "scripts/sdk_inventory.py"
        script.parent.mkdir()
        shutil.copyfile(sdk_inventory.__file__, script)
        adapter = self.folder / "Adapters/Cloudstream"
        sdk = adapter / "SDK"
        sdk.mkdir(parents=True)
        (sdk / "inventory.json").write_text(json.dumps(self.entries))
        (sdk / "notices.json").write_text("{}")
        (adapter / "src").mkdir()
        (self.folder / "Hosts/Apple/Cloudstream/Contracts").mkdir(parents=True)
        resources = self.folder / "Resources/Cloudstream"
        resources.mkdir(parents=True)
        (resources / "example.dex").write_bytes(b"ok")

        command = [sys.executable, "-B", str(script)]
        subprocess.run(command, check=True, capture_output=True)
        subprocess.run([*command, "--check"], check=True, capture_output=True)
        binding = adapter / "src/bundled_sdk.rs"
        binding.write_text(binding.read_text() + "// stale\n")
        failed = subprocess.run([*command, "--check"], capture_output=True, text=True)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("Stale SDK binding", failed.stderr)
