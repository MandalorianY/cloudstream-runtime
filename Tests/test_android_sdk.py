import os
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
from android_sdk import sdk_root

D8 = "build-tools/37.0.0/d8"
KOTLIN_D8 = "build-tools/36.0.0/d8"


class AndroidSdkTests(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(TemporaryDirectory()))
        self.linux = self.home / "Android/Sdk"
        self.mac = self.home / "Library/Android/sdk"
        self.enterContext(patch.object(Path, "home", return_value=self.home))
        self.enterContext(
            patch.dict(os.environ, {"ANDROID_HOME": "", "ANDROID_SDK_ROOT": ""})
        )

    def install(self, root, *files):
        for file in files:
            target = root / file
            target.parent.mkdir(parents=True, exist_ok=True)
            target.touch()

    def test_selects_one_default_with_every_required_file(self):
        self.install(self.linux, D8)
        self.install(self.mac, KOTLIN_D8)
        with patch.object(sys, "platform", "linux"):
            self.assertEqual(sdk_root(D8, KOTLIN_D8), self.linux)
            self.install(self.mac, D8)
            self.assertEqual(sdk_root(D8, KOTLIN_D8), self.mac)
            self.install(self.linux, KOTLIN_D8)
            self.assertEqual(sdk_root(D8, KOTLIN_D8), self.linux)
        with patch.object(sys, "platform", "darwin"):
            self.assertEqual(sdk_root(D8, KOTLIN_D8), self.mac)

    def test_explicit_incomplete_roots_are_not_replaced(self):
        self.install(self.linux, D8)
        preferred = self.home / "intentionally missing sdk"
        legacy = self.home / "legacy-sdk"
        os.environ.update(ANDROID_HOME=str(preferred), ANDROID_SDK_ROOT=str(legacy))
        self.assertEqual(sdk_root(D8), preferred)
        os.environ["ANDROID_HOME"] = ""
        self.assertEqual(sdk_root(D8), legacy)

    def test_missing_roots_use_host_default_for_diagnostics(self):
        for host, default in (("linux", self.linux), ("darwin", self.mac)):
            with self.subTest(host=host), patch.object(sys, "platform", host):
                self.assertEqual(sdk_root(D8), default)

    def test_shell_entry_prints_path_with_spaces(self):
        configured = self.home / "sdk with spaces"
        os.environ["ANDROID_HOME"] = str(configured)
        output = subprocess.check_output(
            [sys.executable, "-B", SCRIPTS / "android_sdk.py", D8], text=True, timeout=5
        )
        self.assertEqual(output, f"{configured}\n")
