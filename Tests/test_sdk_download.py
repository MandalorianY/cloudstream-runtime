"""Verify the SDK input boundary without contacting upstream."""

import hashlib
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch
from urllib.request import HTTPRedirectHandler

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import sdk_build
import sdk_inventory


class SDKInputs(unittest.TestCase):
    def test_from_known_upstream_repositories(self):
        cache = Path("cache")
        for group, base, coordinates in (
            ("org.example", sdk_build.MAVEN, "org/example"),
            ("com.github.Blatzar", sdk_build.JITPACK, "com/github/Blatzar"),
        ):
            item = {
                "group": group,
                "artifact": "Example",
                "version": "1.0",
                "file": "Example-1.0.jar",
                "sha256": "a" * 64,
            }
            url, digest, path = sdk_build.artifact(item, cache)
            self.assertEqual(url, f"{base}/{coordinates}/Example/1.0/Example-1.0.jar")
            self.assertEqual(
                path, cache / group / "Example/1.0" / digest / item["file"]
            )

    def test_bad_upstream_bytes_do_not_replace_a_local_file(self):
        with tempfile.TemporaryDirectory() as work:
            target = Path(work) / "classes.jar"
            target.write_bytes(b"old")
            digest = hashlib.sha256(b"approved").hexdigest()
            with patch.object(sdk_build, "urlopen") as opener:
                response = MagicMock()
                opener.return_value.__enter__.return_value = response
                response.read.return_value = b"wrong"
                with self.assertRaisesRegex(ValueError, "checksum"):
                    sdk_build.download("https://example.test/asset", digest, target)
                self.assertEqual(target.read_bytes(), b"old")
                response.read.return_value = b"approved"
                sdk_build.download(
                    "https://example.test/asset",
                    digest,
                    target,
                    accept="application/octet-stream",
                )
                self.assertEqual(
                    opener.call_args.args[0].get_header("Accept"),
                    "application/octet-stream",
                )
                self.assertEqual(target.read_bytes(), b"approved")
                opener.reset_mock()
                sdk_build.download("https://example.test/asset", digest, target)
                opener.assert_not_called()

    def test_sdk_asset_token_is_not_forwarded_on_redirect(self):
        with tempfile.TemporaryDirectory() as work, patch.object(sdk_build, "urlopen") as opener:
            target = Path(work) / "classes.jar"
            jar = b"approved"
            opener.return_value.__enter__.return_value.read.return_value = jar
            sdk_build.download(
                f"{sdk_build.CLOUDSTREAM_ASSETS}/123",
                hashlib.sha256(jar).hexdigest(),
                target,
                accept="application/octet-stream",
                token="test-token",
            )
            request = opener.call_args.args[0]
            self.assertEqual(request.get_header("Authorization"), "Bearer test-token")
            redirected = HTTPRedirectHandler().redirect_request(
                request, None, 302, "Found", {}, "https://release-assets.githubusercontent.com/asset"
            )
            self.assertIsNone(redirected.get_header("Authorization"))
            self.assertEqual(target.read_bytes(), jar)

    def test_dex_validation_requires_an_approved_file(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            entries = [
                {"name": "example", "sha256": hashlib.sha256(b"good").hexdigest()}
            ]
            with self.assertRaisesRegex(ValueError, "make sdk-build"):
                sdk_inventory.check_files(folder, entries)
            (folder / "example.dex").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "digest mismatch"):
                sdk_inventory.check_files(folder, entries)
            (folder / "example.dex").write_bytes(b"good")
            sdk_inventory.check_files(folder, entries)
            (folder / "extra.dex").write_bytes(b"extra")
            with self.assertRaisesRegex(ValueError, "Unexpected SDK library"):
                sdk_inventory.check_files(folder, entries)

    def test_symlink_output_is_not_followed(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            (folder / "example.dex").symlink_to("target")
            entries = [
                {"name": "example", "sha256": hashlib.sha256(b"good").hexdigest()}
            ]
            with self.assertRaisesRegex(ValueError, "Unexpected symlink"):
                sdk_inventory.check_files(folder, entries)


if __name__ == "__main__":
    unittest.main()
