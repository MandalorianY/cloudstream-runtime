import copy
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from Conformance.Runner import matrix

ROOT = Path(__file__).parent / "Conformance"


class PlatformReport(unittest.TestCase):
    def setUp(self):
        self.manifest = json.loads((ROOT / "platforms.json").read_text())
        self.rows = matrix.declarations(self.manifest)

    def test_execution_contracts_are_required_but_player_is_not(self):
        self.assertNotIn("playback", self.manifest["capabilities"])
        ios = self.manifest["platforms"]["ios"]
        self.assertTrue(
            {"isolated", "in_process", "challenges"}.issubset(ios["required"])
        )
        self.assertIn("in_process", self.manifest["platforms"]["tvos"]["required"])
        ios["implemented"].remove("isolated")
        ios["missing"] = {"isolated": "removed"}
        with self.assertRaises(ValueError):
            matrix.declarations(self.manifest)

    def test_webview_does_not_verify_challenge_or_isolation(self):
        matrix.observe(
            self.rows, "ios", {"webview": {"status": "passed", "evidence": "opened"}}
        )
        errors = matrix.missing_evidence(self.manifest, self.rows)
        self.assertIn("ios/challenges: required evidence missing", errors)
        self.assertIn("ios/isolated: required evidence missing", errors)
        self.assertNotIn("tvos/challenges: required evidence missing", errors)
        for host, profile in self.manifest["platforms"].items():
            matrix.observe(
                self.rows,
                host,
                {
                    name: {"status": "passed", "evidence": "fixture"}
                    for name in profile["required"]
                },
            )
        self.assertEqual(matrix.missing_evidence(self.manifest, self.rows), [])

    def test_browser_is_not_headless_javascript(self):
        self.assertEqual(self.rows["tvos"]["webview"]["status"], "limited")
        self.assertEqual(self.rows["tvos"]["javascript"]["status"], "unverified")
        self.assertEqual(self.rows["ios"]["webview"]["status"], "unverified")

    def test_manifest_must_classify_every_feature_once(self):
        for name in ("webview", "dex"):
            manifest = copy.deepcopy(self.manifest)
            manifest["platforms"]["tvos"]["implemented"].append(name)
            with self.assertRaises(ValueError):
                matrix.declarations(manifest)
        self.manifest["platforms"]["ios"]["implemented"].pop()
        with self.assertRaises(ValueError):
            matrix.declarations(self.manifest)

    def test_evidence_and_regression(self):
        previous = copy.deepcopy(self.rows)
        matrix.observe(
            previous, "ios", {"webview": {"status": "passed", "evidence": "test probe"}}
        )
        self.assertEqual(
            matrix.regressions(previous, self.rows),
            ["ios/webview: verified → unverified"],
        )
        self.assertEqual(matrix.regressions(self.rows, previous), [])
        with self.assertRaises(ValueError):
            matrix.observe(
                self.rows,
                "tvos",
                {"webview": {"status": "passed", "evidence": "queue"}},
            )
        with self.assertRaises(ValueError):
            matrix.observe(
                self.rows, "ios", {"webview": {"status": "passed", "evidence": ""}}
            )

    def test_downgrade_and_removed_platform(self):
        current = copy.deepcopy(self.rows)
        current["ios"]["http"]["status"] = "limited"
        del current["tvos"]
        problems = matrix.regressions(self.rows, current)
        self.assertIn("ios/http: unverified → limited", problems)
        self.assertIn("tvos/dex: unverified → removed", problems)

    def test_scan_content_not_session_creation(self):
        scan = {
            "packages": [
                {
                    "name": "Fixture",
                    "sha256": "abc",
                    "phases": [
                        {"phase": "home", "browser_sessions": 1},
                        {
                            "phase": "streams",
                            "provider_index": 2,
                            "browser_content_attempts": 1,
                        },
                        {"phase": "search", "http_attempts": 1},
                    ],
                }
            ]
        }
        browser, http = matrix.extension_gaps(scan, self.rows)
        self.assertEqual(browser["platforms"], ["tvos", "reference"])
        self.assertEqual(browser["provider_index"], 2)
        self.assertEqual(http["platforms"], ["reference"])

    def test_failed_probe_writes_both_reports_even_when_groups_pass(self):
        expected = json.loads((ROOT / "Expected/host.json").read_text())
        fixture = json.loads((ROOT / "Fixtures/host.json").read_text())["package"]
        expected["package"]["fingerprint"] = hashlib.sha256(
            (ROOT.parents[1] / fixture["archive"]).read_bytes()
        ).hexdigest()
        expected["http"] = json.loads((ROOT / "Expected/network.json").read_text())
        expected["capabilities"] = {
            "dex": {"status": "failed", "evidence": "fixture rejected"}
        }
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            probe = folder / "probe.py"
            probe.write_text(f"print({json.dumps(expected)!r})")
            result = subprocess.run(
                [
                    sys.executable,
                    str(ROOT / "Runner/run.py"),
                    "--output",
                    work,
                    "--platform",
                    "reference",
                    "--host",
                    sys.executable,
                    str(probe),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 1, result.stderr)
            report = json.loads((folder / "report.json").read_text())
            self.assertEqual(report["groups"]["browser"], "passed")
            self.assertEqual(report["errors"], ["reference/dex: failed"])
            self.assertIn("fixture rejected", (folder / "report.md").read_text())
