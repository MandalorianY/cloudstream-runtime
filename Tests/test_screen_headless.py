import argparse
import sys
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch


def module(filename):
    path = (Path(__file__).resolve().parents[1] / "Tools/Compatibility") / filename
    sys.path.insert(0, str(path.parent))
    spec = importlib.util.spec_from_file_location(path.stem, path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


screen = module("screen-headless.py")


class HeadlessTests(unittest.TestCase):
    def test_real_links_are_never_native_playback_evidence(self):
        links = dict(phase="streams", input="episode", output_count=2, first_source_prefix="HLS playlist")
        self.assertEqual(screen.stage(links, "plugin")["status"], "links_only")
        self.assertEqual(screen.stage(dict(links, input="placeholder"), "plugin")["status"], "unverified")
        self.assertTrue(screen.stage(dict(links, http_attempts=1), "plugin")["partial"])
        blocked = dict(phase="streams", input="none", status="blocked_missing_input")
        self.assertEqual(screen.stage(blocked, "plugin")["status"], "blocked_missing_input")

    def test_search_and_browser_failures_are_kept_separate(self):
        self.assertEqual(screen.stage(dict(phase="search", output_count=4, title_matched=False),
                                      "plugin")["status"], "title_unmatched")
        self.assertEqual(screen.stage(dict(phase="home", browser_content_attempts=1),
                                      "plugin")["status"], "browser_required")

    def test_guest_range_is_not_a_standalone_playable_source(self):
        prefix = "guest session required; 296 local segments; MPEG-TS segment"
        check = dict(phase="streams", input="episode", output_count=1, source_prefixes=[prefix])
        blocked = screen.stage(check, "plugin")
        self.assertEqual(blocked["status"], "guest_session_required")
        self.assertNotIn("media_prefix_index", blocked)
        check.update(output_count=2, source_prefixes=[prefix, "HLS playlist; MPEG-TS segment"])
        mixed = screen.stage(check, "plugin")
        self.assertEqual(mixed["guest_session_indices"], [0])
        self.assertEqual(mixed["media_prefix_index"], 1)
        self.assertEqual(mixed["status"], "links_only")

    def test_second_source_can_have_the_only_readable_media_prefix(self):
        streams = screen.stage(dict(phase="streams", input="episode", output_count=2,
                                    source_prefixes=["HLS playlist; segment HTTP 403",
                                                     "HLS playlist; MPEG-TS segment"]), "plugin")
        self.assertEqual(streams["media_prefix_index"], 1)
        self.assertEqual(streams["status"], "links_only")
        self.assertEqual(screen.summary(dict(name="fixture", streams=streams))[2], "source 2")

    def test_home_retry_preserves_original_failure_and_matches_provider(self):
        p = dict(name="fixture", index=2, home=dict(output_count=10),
                 search=dict(query_source="provided"), streams=dict(status="blocked_missing_input"))
        alt = dict(p, streams=dict(status="links_only"))
        with patch.object(screen, "inspect", side_effect=[
                dict(providers=[p]), dict(providers=[dict(alt, index=1), alt], observed_at="later")]):
            row = screen.screen_package(dict(sha256="digest"), argparse.Namespace(retry_home=True),
                                        {}, {"digest": {"fixture": "known"}})
        self.assertEqual(row["providers"][0]["streams"]["status"], "blocked_missing_input")
        self.assertEqual(row["providers"][0]["home_retry"]["index"], 2)
