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

    def test_review_is_exact_and_required_even_without_a_previous_catalog(self):
        socket = "Ljava/net/Socket;->connect(Ljava/net/SocketAddress;I)V"
        overload = socket.replace(";I)", ";)")
        for symbol, feature, expected in (
            (socket, "playback", False),
            (overload, "playback", True),
            (socket, "search", True),
            ("Lunknown/Unmapped;", None, True),
        ):
            with self.subTest(symbol=symbol, feature=feature):
                row = dict(
                    self.row,
                    direct_candidates=[symbol],
                    feature_candidates=[f"{feature}:method:{symbol}"]
                    if feature
                    else [],
                )
                row["review"] = ci.review(row)
                data, text = ci.report("cs-karma", {"New": row}, None)
                self.assertEqual("New" in data["failures"], expected)
                self.assertEqual(bool(data["unreviewed"]), expected)
                self.assertFalse(data["missing_apis"])
                self.assertIn(symbol, text if expected else json.dumps(data))
                if not expected:
                    self.assertIn("sockets", text)
                    row["missing"] = [[0, "streams", symbol]]
                    result, _ = ci.report("cs-karma", {"New": row}, None)
                    self.assertIn("New", result["failures"])

    def test_review_cannot_disclose_receiver_details_or_exception_text(self):
        secret = "Lthing;->run()V via https://private.example"
        row = dict(self.row, direct_candidates=[secret], feature_candidates=[])
        review = ci.review(row)
        self.assertNotIn("private", json.dumps(review))
        self.assertTrue(review["unreviewed"])

    def test_unmapped_instruction_is_not_hidden_by_a_clean_feature_review(self):
        from scanner.preflight import preflight_review

        symbol = "Lunknown/Unmapped;"
        gap = {
            "kind": "class",
            "symbol": symbol,
            "instruction_references": 1,
            "scope": "package",
            "possible_features": [],
        }
        preflight = {
            "gaps": [gap],
            "package_decode_errors": 0,
            "shared_decode_errors": 0,
        }
        row = dict(self.row, name="New", dependency_preflight=preflight)
        result = preflight_review(row, {"playback"}, {})
        self.assertFalse(result["candidates"])
        self.assertEqual(result["unmapped"], [symbol])
        self.assertEqual(result["groups"], {"unreviewed": [symbol]})

    def test_static_gaps_survive_update_even_when_placeholder_cannot_reach_them(self):
        symbol = "Lkotlinx/coroutines/channels/SendChannel$-CC;"
        self.row.update(direct_candidates=[], version=2)
        baseline, _ = ci.report(
            "cs-karma", {"One": copy.deepcopy(self.row)}, self.previous
        )
        self.row.update(sha256="c" * 64, direct_candidates=[symbol])
        result, text = ci.report("cs-karma", {"One": self.row}, baseline)
        self.assertIn("One", result["failures"])
        self.assertIn(symbol, text)
        self.assertFalse(result["missing_apis"])
        self.assertEqual(self.row["verdict"], ci.READY)
        repeat, _ = ci.report("cs-karma", {"One": self.row}, result)
        self.assertFalse(repeat["failures"])

    def test_existing_gap_on_new_feature_fails_without_new_symbol(self):
        symbol = "Landroid/webkit/WebStorage;"
        self.row.update(direct_candidates=[symbol], feature_candidates=["home:class:" + symbol])
        baseline, _ = ci.report("cs-karma", {"One": copy.deepcopy(self.row)}, None)
        self.row["feature_candidates"].append("playback:class:" + symbol)
        result, text = ci.report("cs-karma", {"One": self.row}, baseline)
        self.assertIn("One", result["failures"])
        self.assertIn("playback:class:" + symbol, text)
        self.assertFalse(result["missing_apis"])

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
        self.assertEqual(list(result["failures"]), ["One", "Two"])
        repeat, _ = ci.report("cs-karma", now, result)
        self.assertFalse(repeat["failures"])

    def test_first_discovery_linkage_failure_cannot_become_a_green_baseline(self):
        self.row.update(
            verdict="offline_activation_linkage_gap",
            missing=[[None, "discover", "Ljava/util/concurrent/SynchronousQueue;"]],
        )
        result, _ = ci.report("cs-karma", {"New": self.row}, None)
        self.assertIn("New", result["failures"])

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
                "dependency_preflight": {
                    "gaps": [],
                    "package_decode_errors": 0,
                    "shared_decode_errors": 0,
                },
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
            obs[0]["direct_candidates"] = ["Lunknown/FirstInstall;"]
            obs[0]["missing"] = []
            initial, _ = ci.report("cs-karma", ci.inventory(folder, obs), None)
            self.assertEqual(initial["unreviewed"], ["Lunknown/FirstInstall;"])
            self.assertEqual(set(initial["failures"]), {"One", "Two"})
            self.assertEqual(len(data["missing_apis"]), 1)
            with self.assertRaises(ValueError):
                ci.inventory(folder, [])
            obs[0]["phases"][0][-1] = "::error::private"
            with self.assertRaises(ValueError):
                ci.inventory(folder, obs)
