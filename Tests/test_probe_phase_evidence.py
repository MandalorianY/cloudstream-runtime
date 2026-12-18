"""The scanner and headless tool distinguish observations from complete proof."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
from evidence.coverage import offline_statuses, stage_status
from screening.probe import resolution, stage


class ProbePhaseEvidenceTests(unittest.TestCase):
    def test_external_input_is_not_empty_and_partial_links_are_not_complete(self):
        check = {
            "phase": "streams",
            "input": "episode",
            "stopped_at_external_input": True,
        }
        self.assertEqual(stage_status(check), "external_input_required")
        self.assertEqual(stage(check, "fixture.Plugin")["status"], "transport_blocked")

        check["output_count"] = 2
        self.assertEqual(stage_status(check), "external_input_required")
        observed = stage(check, "fixture.Plugin")
        self.assertEqual(observed["status"], "links_only")
        self.assertTrue(observed["partial"])
        phases = {
            "home": {"status": "output_observed"},
            "details": {"status": "output_observed"},
            "streams": observed,
        }
        result = resolution(phases, from_home=True)
        self.assertEqual((result["status"], result["source_count"]), ("partial", 2))
        self.assertEqual(result["decoded"], "not_tested")

    def test_placeholder_or_unknown_stream_input_is_not_a_source_observation(self):
        for input_kind in ("placeholder", None):
            with self.subTest(input=input_kind):
                phase = {"phase": "streams", "input": input_kind, "output_count": 1}
                self.assertEqual(stage_status(phase), "unverified")
                self.assertEqual(stage(phase, "fixture.Plugin")["status"], "unverified")
                phases = {
                    "home": {"status": "output_observed"},
                    "details": {"status": "output_observed"},
                    "streams": phase | {"status": "links_only"},
                }
                self.assertEqual(
                    resolution(phases, from_home=True)["status"], "unverified"
                )
                summary = offline_statuses({"phases": [], "playback_probes": [phase]})
                self.assertEqual(
                    summary["playback"],
                    "placeholder_only" if input_kind == "placeholder" else "unverified",
                )

    def test_resolution_does_not_promote_zero_or_noninteger_sources(self):
        for count in (0, True, 1.0, -1):
            with self.subTest(count=count):
                phases = {
                    "home": {"status": "output_observed"},
                    "details": {"status": "output_observed"},
                    "streams": {"status": "links_only", "output_count": count},
                }
                result = resolution(phases, from_home=True)
                self.assertEqual(result["status"], "empty")
                self.assertEqual(result["source_count"], 0)

    def test_receipt_must_observe_links_not_just_claim_resolution(self):
        phases = {
            "home": {"status": "output_observed"},
            "details": {"status": "output_observed"},
            "streams": {"status": "resolved", "input": "episode", "output_count": 1},
        }
        self.assertEqual(resolution(phases, from_home=True)["status"], "unverified")
