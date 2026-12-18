import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
import compatibility_scan as scan



def observation(phase, **fields):
    return {"phase": phase, "http_attempts": 0, "browser_content_attempts": 0, **fields}


class NativeScanEvidenceTests(unittest.TestCase):
    def test_diagnostics_and_placeholder_inputs_never_become_confirmed_playback_gaps(
        self,
    ):
        phase = observation(
            "streams",
            provider_index=1,
            input="placeholder",
            error="class not found: Llib/Direct;",
            diagnostic_candidates=[
                "Guest compatibility failure: java.lang.NoClassDefFoundError Llib/Caught;",
                "Guest child failed: token=private",
            ],
        )
        self.assertEqual(scan.collect_probe_gaps(phase, "example.Plugin"), [])
        self.assertEqual(
            {gap["symbol"] for gap in phase["linkage_hints"]},
            {"Llib/Direct;", "Llib/Caught;"},
        )
        self.assertNotIn("private", json.dumps(phase))
        phase["input"] = "episode"
        self.assertEqual(
            scan.collect_probe_gaps(phase, "example.Plugin")[0]["provider_index"], 1
        )

    def test_scanner_reports_player_preparation_failures_with_resolved_links(self):
        report = {
            "packageFingerprint": "a" * 64,
            "phase": "playback_failed",
            "streams": "1",
            "preparationError": "None of the enabled sources could play this title.",
        }
        with TemporaryDirectory() as directory:
            path = Path(directory) / "report.json"
            path.write_text(json.dumps(report))
            record = scan.native_report_evidence(path, "ios_simulator")
        self.assertEqual(record["outcome"], "playback_failed")
        self.assertEqual(record["stream_count"], 1)
        self.assertEqual(record["preparation_error"], report["preparationError"])

    def test_auto_sample_keeps_a_missing_search_match_visible_when_playback_passes(
        self,
    ):
        case = {"auto_sample": True}
        features = {
            "settings": "unverified",
            "home": "passed",
            "search": "failed",
            "playback": "passed",
        }
        self.assertEqual(scan.required_feature_failure(case, features), "search_failed")
        self.assertIsNone(
            scan.required_feature_failure(case, {**features, "search": "unsupported"})
        )

    def test_device_diagnostic_supplies_a_gap_in_the_live_activation_path(self):
        observed = {
            "platform": "ios_iphone",
            "outcome": "runtime_blocked",
            "phase": "activation",
            "error": "class not found: Lkotlinx/coroutines/flow/StateFlowKt;",
        }
        gap = scan.playback_gap([observed], "example.Extension")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(gap["origin"], "device")
        self.assertEqual(gap["symbol"], "Lkotlinx/coroutines/flow/StateFlowKt;")

    def test_native_video_without_audio_is_not_full_playback(self):
        with TemporaryDirectory() as directory:
            report = Path(directory) / "report.json"
            record = {
                "extension": "Example",
                "packageFingerprint": "0" * 64,
                "installedVersion": "3",
                "phase": "video_frame",
                "videoWidth": "1280",
                "videoHeight": "720",
                "audioEvidenceCount": "0",
                "playbackTimeAdvanced": "true",
                "streams": "3",
                "observedAt": "2026-12-04T11:10:20Z",
            }
            report.write_text(json.dumps(record))
            evidence = scan.evidence_index([], [report])
            row = {
                "device_evidence": evidence["0" * 64],
                "offline_verdict": "ready_for_live_test",
            }
            self.assertEqual(
                scan.runtime_outcome(row), "video_observed_audio_unverified"
            )

            record.update(phase="playing", audioEvidenceCount="1")
            report.write_text(json.dumps(record))
            evidence = scan.evidence_index([], [report])
            row["device_evidence"] = evidence["0" * 64]
            self.assertEqual(
                scan.runtime_outcome(row), "video_observed_audio_unverified"
            )

            record.update(audioEvidence="decoded_pcm", audioFrameCount="1024")
            report.write_text(json.dumps(record))
            evidence = scan.evidence_index([], [report])
            row["device_evidence"] = evidence["0" * 64]
            self.assertEqual(scan.runtime_outcome(row), "playback_observed")

            record.update(packageFingerprint="a catalog version is not a hash")
            report.write_text(json.dumps(record))
            self.assertIsNone(scan.native_report_evidence(report))

    def test_live_matrix_requires_display_pcm_and_clock_in_a_successful_native_run(
        self,
    ):
        digest = "0" * 64
        case = {
            "sha256": digest,
            "extension": "Example",
            "provider": "Real Provider",
            "title": "Sample",
            "query": "Sample",
        }
        record = {
            "packageFingerprint": digest,
            "provider": "Real Provider",
            "title": "Sample",
            "phase": "media_observed",
            "videoEvidence": "decoded_frame",
            "videoWidth": "1280",
            "videoHeight": "720",
            "videoDisplayReady": "true",
            "playerItemFailed": "false",
            "audioEvidence": "decoded_pcm",
            "audioFrameCount": "1024",
            "playbackTimeAdvanced": "true",
            "streams": "1",
        }
        with TemporaryDirectory() as directory:
            report = Path(directory) / "report.json"

            def result(exit_code=0, **changes):
                observed = {**record, **changes}
                report.write_text(json.dumps(observed))
                return scan.live_result(
                    case, observed, scan.native_report_evidence(report), exit_code
                )

            self.assertEqual(result(), "passed")
            self.assertEqual(result(exit_code=65), "test_failed")
            self.assertEqual(result(title="Other title"), "sample_mismatch")
            self.assertEqual(result(provider="Different provider"), "sample_mismatch")
            self.assertEqual(
                result(playbackProvider="Alternate provider"),
                "playback_provider_mismatch",
            )
            self.assertEqual(result(audioFrameCount="0"), "media_unverified")
            self.assertEqual(result(videoDisplayReady="false"), "media_unverified")
            self.assertEqual(result(playbackTimeAdvanced="false"), "media_unverified")
            self.assertEqual(result(playerItemFailed="true"), "sample_failed")
            self.assertEqual(result(phase="streams"), "media_unverified")

    def test_android_playback_requires_matching_episode_variant_and_fresh_ios_pcm(self):
        digest = "0" * 64
        case = {
            "sha256": digest,
            "title": "Death Note",
            "media": "both",
            "episode": {"season": 1, "number": 1, "variant": "Dubbed"},
            "observed_at": "2026-12-06T11:00:00Z",
        }
        record = {
            "title": "Death note",
            "platform": "ios_simulator",
            "outcome": "played",
            "sample_kind": "episode",
            "episode_season": 1,
            "episode_number": 1,
            "episode_variant": "Dubbed",
            "observed_at": "2026-12-06T11:01:00Z",
            "stream_count": 1,
            "frame_width": 1280,
            "frame_height": 720,
            "playback_time_advanced": True,
            "video_display_ready": True,
            "audio_evidence": "decoded_pcm",
            "audio_frame_count": 1024,
        }

        def check(**changes):
            packages = [{"sha256": digest, "device_evidence": [{**record, **changes}]}]
            return scan.playback_parity([case], packages)[0]["result"]

        self.assertEqual(check(), "passed")
        self.assertEqual(check(test_exit_code=65), "ios_verification_failed")
        self.assertEqual(
            check(audio_evidence="no_pcm_observed"), "ios_evidence_incomplete"
        )
        self.assertEqual(check(episode_number=2), "ios_evidence_incomplete")
        self.assertEqual(check(episode_variant="Subbed"), "ios_evidence_incomplete")
        self.assertEqual(
            check(observed_at="2026-12-06T10:59:59Z"), "ios_evidence_incomplete"
        )
        self.assertEqual(check(outcome="playback_failed"), "ios_playback_failed")
        self.assertEqual(
            check(outcome="details_failed", sample_kind=None), "ios_playback_failed"
        )
        self.assertEqual(
            check(outcome="catalog_empty", title=None, catalog_query="Death Note"),
            "ios_playback_failed",
        )
        self.assertEqual(
            check(outcome="catalog_empty", title=None, catalog_query="Another"),
            "ios_evidence_incomplete",
        )
        self.assertEqual(
            scan.playback_parity(
                [{**case, "result": "failed"}],
                [{"sha256": digest, "device_evidence": []}],
            )[0]["result"],
            "android_playback_failed",
        )
        self.assertEqual(
            scan.playback_parity([case], [])[0]["result"], "package_outside_scan"
        )

    def test_catalog_parity_keeps_a_failed_search_separate_from_playback(self):
        digest = "0" * 64
        case = {
            "sha256": digest,
            "title": "Sample",
            "provider": "Example",
            "media": "both",
            "episode": None,
            "home_status": "passed",
            "search_status": "passed",
            "observed_at": "2026-12-06T11:00:00Z",
        }
        record = {
            "platform": "ios_simulator",
            "observed_at": "2026-12-06T11:01:00Z",
            "outcome": "played",
            "title": "Sample",
            "catalog_query": "Sample",
            "provider": "Example",
            "sample_kind": "standalone",
            "catalog_route": "home",
            "home_status": "passed",
            "search_status": "failed",
            "stream_count": 1,
            "video_evidence": "decoded_frame",
            "video_display_ready": True,
            "playback_time_advanced": True,
            "audio_evidence": "decoded_pcm",
            "audio_frame_count": 512,
        }
        packages = [{"sha256": digest, "device_evidence": [record]}]
        row = scan.playback_parity([case], packages)[0]
        self.assertEqual(row["result"], "passed")
        self.assertEqual(row["catalog_parity"]["home"]["result"], "passed")
        self.assertEqual(row["catalog_parity"]["search"]["result"], "ios_failed")
        both = scan.playback_parity([{**case, "search_status": "failed"}], packages)[0]
        self.assertEqual(both["catalog_parity"]["search"]["result"], "both_failed")
        unrelated = scan.playback_parity(
            [{**case, "query": "Different query"}], packages
        )[0]
        self.assertEqual(
            unrelated["catalog_parity"]["search"]["result"], "ios_unverified"
        )
        self.assertEqual(unrelated["catalog_parity"]["home"]["result"], "passed")

    def test_android_case_requires_advancing_playback_and_explicit_sample(self):
        case = {
            "sha256": "0" * 64,
            "extension": "Example",
            "title": "Sample",
            "android_version": "4.9.1",
            "observed_at": "2026-12-06T11:00:00Z",
            "media": "audio",
            "episode": None,
        }
        with TemporaryDirectory() as directory:
            path = Path(directory) / "android.json"
            path.write_text(json.dumps([case]))
            with self.assertRaises(ValueError):
                scan.android_playback_cases(path)
            case["playback_time_advanced"] = True
            path.write_text(json.dumps([case]))
            self.assertEqual(scan.android_playback_cases(path), [case])

    def test_native_detail_failure_does_not_count_as_no_streams(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "report.json"
            path.write_text(
                json.dumps(
                    {
                        "packageFingerprint": "0" * 64,
                        "phase": "details_failed",
                        "homeItems": "162",
                        "searchError": "HTTP 503 from https://example.com/catalog?token=private",
                    }
                )
            )
            evidence = scan.native_report_evidence(path)
            self.assertEqual(evidence["search_error"], "HTTP 503 from [network URL]")
            self.assertIsNone(evidence["home_error"])
            row = {
                "device_evidence": [evidence],
                "offline_verdict": "ready_for_live_test",
            }
            self.assertEqual(scan.runtime_outcome(row), "title_details_blocked")
            self.assertIsNone(evidence["stream_count"])

    def test_native_pcm_and_video_are_independent_of_each_other_and_of_clock(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "report.json"
            record = {
                "packageFingerprint": "0" * 64,
                "phase": "media_observed",
                "streams": "1",
                "audioEvidence": "decoded_pcm",
                "audioFrameCount": "1024",
                "playbackTimeAdvanced": "true",
                "videoEvidence": "no_frame_observed",
                "mediaRequired": "audio",
            }

            def evidence(**changes):
                path.write_text(json.dumps({**record, **changes}))
                return scan.native_report_evidence(path)

            audio = evidence()
            self.assertEqual(audio["outcome"], "audio_played")
            self.assertEqual(audio["audio_evidence"], "decoded_pcm")
            self.assertEqual(audio["audio_frame_count"], 1024)
            self.assertIsNone(audio["frame_width"])
            self.assertEqual(
                evidence(mediaRequired="both")["outcome"], "audio_observed"
            )

            audiovisual = evidence(
                videoWidth="1280",
                videoHeight="720",
                streamAttempts="2",
                observedStreamAttempt="2",
                firstStreamClockAdvanced="false",
            )
            self.assertEqual(audiovisual["outcome"], "played")
            self.assertEqual(
                scan.native_playback_assessment(audiovisual)["status"],
                "audio_video_observed",
            )
            not_displayed = evidence(
                videoWidth="1280", videoHeight="720", videoDisplayReady="false"
            )
            self.assertEqual(
                scan.native_playback_assessment(not_displayed)["status"],
                "audio_observed",
            )
            self.assertEqual(audiovisual["observed_stream_attempt"], 2)
            self.assertFalse(audiovisual["first_stream_clock_advanced"])
            stalled = evidence(
                videoWidth="1280", videoHeight="720", playbackTimeAdvanced="false"
            )
            self.assertEqual(stalled["outcome"], "media_decoded")
            self.assertEqual(stalled["video_evidence"], "decoded_frame")
            self.assertEqual(stalled["audio_evidence"], "decoded_pcm")

            track_only = evidence(
                videoWidth="1280",
                videoHeight="720",
                audioEvidence="no_pcm_observed",
                audioFrameCount="0",
                audioEvidenceCount="2",
                mediaRequired="video",
            )
            self.assertEqual(track_only["outcome"], "video_played")
            self.assertEqual(track_only["audio_evidence"], "no_pcm_observed")

            row = {
                "source_repo": "example/releases",
                "gaps": [],
                "device_evidence": [audio],
                "offline_verdict": "ready_for_live_test",
                "verdict": "audio_playback_observed",
            }
            media = scan.summarize([row])["ios_media_evidence"]
            self.assertEqual(
                media,
                {
                    "video": {"no_frame_observed": 1},
                    "audio": {"decoded_pcm": 1},
                    "clock": {"advanced": 1},
                },
            )

    def test_triage_keeps_audio_capture_separate_from_pcm_and_transport_failures(self):
        evidence = {
            "platform": "ios_simulator",
            "phase": "media_observed",
            "outcome": "audio_unverified",
            "stream_count": 1,
            "video_display_ready": True,
            "video_evidence": "decoded_frame",
            "audio_evidence": "no_pcm_observed",
            "audio_frame_count": 0,
            "playback_time_advanced": True,
        }
        self.assertEqual(scan.native_triage(evidence), ("audio_pcm_missing", "audio"))
        self.assertEqual(
            scan.native_triage({**evidence, "audio_evidence": "probe_failed"}),
            ("audio_capture_unavailable", "audio"),
        )
        self.assertEqual(
            scan.native_triage({**evidence, "playback_time_advanced": False}),
            ("playback_clock_stalled", "player"),
        )
        self.assertEqual(
            scan.native_triage(
                {
                    **evidence,
                    "outcome": "playback_failed",
                    "failure_code": "NSURLErrorDomain:-1005",
                }
            ),
            ("native_transport_error", "player"),
        )
        self.assertIsNone(scan.native_triage({**evidence, "media_required": "video"}))

    def test_native_feature_errors_are_independent_of_playback_sample(self):
        with TemporaryDirectory() as directory:
            snapshot = Path(directory)
            (snapshot / "packages").mkdir()
            path = snapshot / "packages/test.cs3"
            with ZipFile(path, "w") as archive:
                archive.writestr("manifest.json", '{"pluginClassName":"test.Plugin"}')
            meta = {
                "sha256": scan.sha256(path),
                "name": "Test",
                "version": 1,
                "file": path.name,
                "url": "https://example.test/owner/repo/test.cs3",
                "catalog_repo": "example",
            }
            settings = {
                "phase": "settings_failed",
                "outcome": "settings_observed",
                "platform": "ios_iphone",
                "settings_error": "class not found: Ltest/Dialog;",
            }
            player = {
                "phase": "playing",
                "outcome": "played",
                "platform": "ios_iphone",
                "stream_count": 1,
                "audio_evidence": "decoded_pcm",
                "audio_frame_count": 1,
                "playback_time_advanced": True,
                "video_evidence": "decoded_frame",
                "search_error": "class not found: Ltest/Search;",
            }
            cached = {"phases": [observation("discover", output_count=1)]}
            result = scan.run_package(
                meta, "probe", snapshot, {}, [settings, player], cached
            )
            self.assertEqual(
                result["native_playback"]["status"], "audio_video_observed"
            )
            self.assertEqual(
                [gap["phase"] for gap in result["gaps"]], ["settings", "search"]
            )


class ProtectedRenderingTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "device.json"
        self.report = dict(
            packageFingerprint="a" * 64,
            installedVersion="2",
            provider="TV",
            title="Replay",
            sampleKind="standalone",
            phase="protected_rendering_observed",
            streams="1",
            observedAt="2026-12-13T10:00:00Z",
            probeRunID="run",
            playerItemFailed="false",
            submittedContentKeys="1",
            videoDisplayReady="true",
            videoEvidence="protected_display_ready",
            protectedSeekCompleted="true",
            protectedSeekClockAdvanced="true",
            audioSelectionCount="1",
            audioEvidence="protected_audio_selection_present",
            observedPlaybackSeconds="3.04",
        )

    def read(self, platform="ios_iphone", **changes):
        self.path.write_text(json.dumps({**self.report, **changes}))
        return scan.native_report_evidence(self.path, platform)

    def test_device_render_is_not_clear_audio_video_or_simulator_playback(self):
        receipt = self.read()
        self.assertEqual(
            scan.native_playback_assessment(receipt)["status"],
            "protected_rendering_observed",
        )
        self.assertIsNone(scan.native_triage(receipt))
        self.assertFalse(
            scan.protected_rendering({**receipt, "outcome": "playback_failed"})
        )
        self.assertFalse(
            scan.protected_rendering(self.read(preparationError="unavailable"))
        )
        self.assertNotEqual(receipt["audio_evidence"], "decoded_pcm")
        self.assertNotIn("protected_rendering_observed", scan.PARITY_MEDIA["both"])
        self.assertFalse(scan.protected_rendering(self.read("ios_simulator")))
        for key, value in (
            ("protectedSeekCompleted", "false"),
            ("protectedSeekClockAdvanced", "false"),
            ("submittedContentKeys", "0"),
            ("playerItemFailed", "true"),
            ("audioSelectionCount", "0"),
            ("observedPlaybackSeconds", "nan"),
            ("observedPlaybackSeconds", "2.9"),
            ("videoDisplayReady", "false"),
            ("probeRunID", ""),
        ):
            with self.subTest(key=key):
                self.assertFalse(scan.protected_rendering(self.read(**{key: value})))

    def test_matching_device_receipt_retains_simulator_failure_and_respects_newer_phone_failure(
        self,
    ):
        case = dict(
            sha256="a" * 64,
            provider="TV",
            version=2,
            title="Replay",
            media="both",
            episode=None,
            observed_at="2026-12-13T09:00:00Z",
        )
        failed = self.read(
            "ios_simulator", phase="playback_failed", observedAt="2026-12-13T11:00:00Z"
        )

        def compare(*records):
            return scan.playback_parity(
                [case],
                [{"sha256": case["sha256"], "device_evidence": [failed, *records]}],
            )[0]

        package = {"sha256": case["sha256"], "device_evidence": [failed]}
        fallback = {case["sha256"]: [self.read()]}
        self.assertEqual(
            scan.playback_parity([case], [package], fallback)[0]["result"],
            "protected_rendering_observed",
        )
        package["device_evidence"] = []
        self.assertNotEqual(
            scan.playback_parity([case], [package], fallback)[0]["result"],
            "protected_rendering_observed",
        )
        observed = compare(self.read())
        self.assertEqual(observed["result"], "protected_rendering_observed")
        self.assertEqual(observed["ios"]["simulator"]["status"], "sample_failed")
        self.assertEqual(
            compare(self.read(title="Other"))["result"], "ios_playback_failed"
        )
        self.assertEqual(
            compare(self.read(installedVersion="1"))["result"], "ios_playback_failed"
        )
        self.assertEqual(
            compare(self.read(), {**failed, "platform": "ios_iphone"})["result"],
            "ios_playback_failed",
        )


if __name__ == "__main__":
    unittest.main()
