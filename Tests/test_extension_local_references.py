import os
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
from extension_local_references import installed_android


class AndroidDiscoveryTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.home = self.root / "home"
        self.enterContext(patch.object(Path, "home", return_value=self.home))
        self.enterContext(
            patch.dict(os.environ, {"ANDROID_HOME": "", "ANDROID_SDK_ROOT": ""})
        )

    def jar(self, root, version):
        jar = root / "platforms" / f"android-{version}" / "android.jar"
        jar.parent.mkdir(parents=True, exist_ok=True)
        jar.touch()
        return jar

    def test_selects_first_usable_sdk_root(self):
        android_home = self.root / "configured sdk"
        sdk_root = self.root / "legacy-sdk"
        os.environ.update(
            ANDROID_HOME=str(android_home), ANDROID_SDK_ROOT=str(sdk_root)
        )
        choices = (
            self.jar(android_home, "33"),
            self.jar(sdk_root, "34"),
            self.jar(self.home / "Android/Sdk", "35"),
            self.jar(self.home / "Library/Android/sdk", "36"),
        )
        for jar in choices:
            self.assertEqual(installed_android(), jar)
            jar.unlink()
        self.assertIsNone(installed_android())

    def test_version_is_numeric_and_requires_a_regular_file(self):
        sdk_root = self.root / "linux-sdk"
        os.environ["ANDROID_HOME"] = str(sdk_root)
        for version in ("9", "36.2", "37-preview", "37..1", "²"):
            self.jar(sdk_root, version)
        latest = self.jar(sdk_root, "36.10")
        (sdk_root / "platforms/android-38/android.jar").mkdir(parents=True)
        self.assertEqual(installed_android(), latest)

    def test_absent_or_non_directory_roots(self):
        not_a_directory = self.root / "not-a-directory"
        not_a_directory.touch()
        os.environ.update(
            ANDROID_HOME=str(self.root / "missing"),
            ANDROID_SDK_ROOT=str(not_a_directory),
        )
        self.assertIsNone(installed_android())
