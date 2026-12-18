"""Public compatibility gates must compare capabilities, not catalog churn."""

import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
import public_ci
import public_report as ci
from catalog.snapshot import snapshot, write_json


class PublicReports(unittest.TestCase):
    def setUp(self):
        self.row = {
            "version": 1,
            "sha256": "a" * 64,
            "verdict": ci.READY,
            "providers": ["b" * 64],
            "phases": [
                [None, "discover", "output"],
                [0, "home", "HTTP required"],
                [0, "search", "output"],
                [None, "settings", "opened"],
            ],
            "missing": [],
        }
        self.previous, _ = ci.report("cs-karma", {"One": copy.deepcopy(self.row)}, None)

    def test_change_tracking_handles_same_version_rebuilds(self):
        self.row["sha256"] = "c" * 64
        result, text = ci.report(
            "cs-karma", {"One": self.row, "Two": self.row}, self.previous
        )
        self.assertEqual(result["changes"]["updated"], ["One"])
        self.assertEqual(result["changes"]["new"], ["Two"])
        self.assertEqual(result["previous_versions"]["One"]["sha256"], "a" * 64)
        self.assertIn("new bytes", text)
        self.assertFalse(result["failures"])
        self.row["version"] = 2
        later, _ = ci.report("cs-karma", {"One": self.row}, self.previous)
        self.assertEqual(later["changes"]["updated"], ["One"])
        removed, _ = ci.report("cs-karma", {"Two": self.row}, self.previous)
        self.assertEqual(removed["changes"]["removed"], ["One"])

    def test_lost_evidence_fails_even_for_an_updated_package(self):
        self.row.update(
            version=2,
            sha256="d" * 64,
            providers=[],
            verdict="offline_activation_failed",
        )
        self.row["phases"] = [[None, "discover", "failed"]]
        result, text = ci.report("cs-karma", {"One": self.row}, self.previous)
        self.assertIn("One", result["failures"])
        for expected in (
            "lost readiness",
            "provider lost",
            "home: HTTP required",
            "settings: opened",
            "search: output",
        ):
            self.assertIn(expected, text)

    def test_improved_transport_is_not_a_regression(self):
        self.row["phases"][1][-1] = "output"
        result, _ = ci.report("cs-karma", {"One": self.row}, self.previous)
        self.assertFalse(result["failures"])

    def test_group_direct_api_gaps_and_gate_only_new_ones(self):
        symbol = "Landroid/example/Test;->run()V"
        self.row["missing"] = [[0, "home", symbol]]
        now = {"One": self.row, "Two": self.row}
        result, _ = ci.report("cs-karma", now, self.previous)
        self.assertEqual(result["missing_apis"], {symbol: ["One", "Two"]})
        self.assertEqual(list(result["failures"]), ["One"])
        repeat, _ = ci.report("cs-karma", now, result)
        self.assertFalse(repeat["failures"])

    def test_invalid_baseline_and_probe_errors_cannot_pass(self):
        with self.assertRaises(ValueError):
            ci.report("phisher98", {"One": self.row}, self.previous)
        self.row["verdict"] = ci.ERROR
        result, _ = ci.report("cs-karma", {"One": self.row}, None)
        self.assertIn("One", result["failures"])

    def test_aliases_share_probe_without_publishing_diagnostics(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            [item] = snapshot(
                folder, 1, package=Path(__file__).parent / "Fixtures/catalog.cs3"
            )
            entry = {"version": 1, "fileHash": "sha256-" + item["sha256"]}
            write_json(
                folder / "catalog-index.json",
                {item["url"]: [dict(entry, internalName=n) for n in ("One", "Two")]},
            )
            guest = {
                "sha256": item["sha256"],
                "offline_verdict": ci.READY,
                "providers": [{"name": "private provider"}],
                "phases": [{"phase": "discover", "error": "private error"}],
                "gaps": [
                    {
                        "origin": "offline",
                        "phase": "discover",
                        "after_stubbed_io": True,
                        "symbol": "private hint",
                    },
                    {
                        "origin": "offline",
                        "phase": "discover",
                        "after_stubbed_io": False,
                        "symbol": "https://private.example",
                    },
                ],
            }
            obs = public_ci.observations({"packages": [guest]})
            current = ci.inventory(folder, obs)
            data, text = ci.report("cs-karma", current, None)
            self.assertEqual(set(current), {"One", "Two"})
            self.assertNotIn("private", json.dumps(data) + text)
            self.assertEqual(len(data["missing_apis"]), 1)
            with self.assertRaises(ValueError):
                ci.inventory(folder, [])
            obs[0]["phases"][0][-1] = "::error::private"
            with self.assertRaises(ValueError):
                ci.inventory(folder, obs)
