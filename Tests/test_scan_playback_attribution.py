"""Scanner report evidence must stay attached to the stage and provider that ran."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
import compatibility_scan as scan


class PlaybackAttributionTests(unittest.TestCase):
    def setUp(self):
        self.case = {
            "sha256": "0" * 64,
            "title": "Sample",
            "provider": "Example",
            "media": "both",
            "episode": None,
            "home_status": "passed",
            "search_status": "passed",
            "observed_at": "2026-12-06T11:00:00Z",
        }
        self.decode = {
            "platform": "ios_simulator",
            "observed_at": "2026-12-06T11:01:00Z",
            "outcome": "played",
            "phase": "media_observed",
            "title": "Sample",
            "catalog_query": "Sample",
            "provider": "Example",
            "sample_kind": "standalone",
            "home_status": "passed",
            "search_status": "passed",
            "stream_count": 1,
            "video_evidence": "decoded_frame",
            "video_display_ready": True,
            "playback_time_advanced": True,
            "audio_evidence": "decoded_pcm",
            "audio_frame_count": 512,
        }

    def parity(self, *records):
        return scan.playback_parity(
            [self.case], [{"sha256": self.case["sha256"], "device_evidence": records}]
        )[0]

    def test_only_the_requested_providers_playback_counts(self):
        diverted = {**self.decode, "playback_provider": "Fallback"}
        row = self.parity(diverted)
        self.assertEqual(row["result"], "ios_evidence_incomplete")
        self.assertEqual(row["catalog_parity"]["home"]["result"], "passed")
        self.assertEqual(
            scan.runtime_outcome(
                {"device_evidence": [diverted], "offline_verdict": "probe_unavailable"}
            ),
            "probe_unavailable",
        )
        self.assertEqual(
            self.parity(
                {**diverted, "observed_at": "2026-12-06T11:03:00Z"}, self.decode
            )["result"],
            "passed",
        )

    def test_a_catalog_only_receipt_does_not_replace_playback(self):
        catalog = {
            "platform": "ios_simulator",
            "observed_at": "2026-12-06T11:02:00Z",
            "phase": "home",
            "outcome": "catalog_observed",
            "title": "Sample",
            "catalog_query": "Sample",
            "provider": "Example",
            "sample_kind": "standalone",
            "home_status": "failed",
            "search_status": "unverified",
        }
        row = self.parity(catalog, self.decode)
        self.assertEqual(row["result"], "passed")
        self.assertEqual(row["catalog_parity"]["home"]["result"], "ios_failed")
        self.assertEqual(row["catalog_parity"]["search"]["result"], "passed")
        self.assertEqual(
            scan.runtime_outcome({"device_evidence": [catalog, self.decode]}),
            "playback_observed",
        )
        self.assertEqual(
            scan.runtime_outcome({"device_evidence": [catalog]}),
            "catalog_observed_playback_unverified",
        )
