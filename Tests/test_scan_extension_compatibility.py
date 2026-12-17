from contextlib import redirect_stdout
import io
import importlib.util
import hashlib
import json
from pathlib import Path
import plistlib
from tempfile import TemporaryDirectory
from threading import Event
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
import compatibility_scan as scan


def observation(phase, **fields):
    return {"phase": phase, "http_attempts": 0, "browser_content_attempts": 0, **fields}


class ScanTests(unittest.TestCase):
    def test_device_and_artifact_flags_belong_to_host_entry_point(self):
        def help_for(live_evidence=None):
            output = io.StringIO()
            with redirect_stdout(output), self.assertRaises(SystemExit) as stopped:
                scan.main(live_evidence, argv=["--help"])
            self.assertEqual(stopped.exception.code, 0)
            return output.getvalue()

        standalone = help_for()
        host = help_for(lambda *args: [])
        for flag in (
            "--device", "--live-matrix", "--derived-data", "--skip-live-build",
            "--strict-preflight", "--cases-only", "--write-api-report", "--write-live-matrix",
        ):
            self.assertNotIn(flag, standalone)
            self.assertIn(flag, host)
        self.assertIn("--replay-dir", standalone)
        self.assertIn("--simulator-report", standalone)

    def test_provider_matrix_rejects_missing_or_misassigned_stages(self):
        row = {
            "providers": [{"index": 0}, {"index": 1}],
            "phases": [observation("discover", output_count=2)]
            + [
                observation(stage, provider_index=i)
                for i in range(2)
                for stage in ("home", "search")
            ],
            "playback_probes": [
                observation(stage, provider_index=i)
                for i in range(2)
                for stage in ("details", "streams")
            ],
        }
        self.assertTrue(scan.reusable_phases(row))
        row["playback_probes"][-1]["provider_index"] = 0
        self.assertFalse(scan.reusable_phases(row))
        row["playback_probes"].pop()
        self.assertFalse(scan.valid_probes(row))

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

    def test_lookup_descriptors_disambiguate_missing_fields_and_jni(self):
        phase = observation(
            "settings", lookups={"symbols": ["Lfoo/A;->count:I", "Lfoo/B;->start(I)V"]}
        )
        field = scan.probe_gap(phase, "x.Plugin", "no field count in foo.A")
        if field is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(field["symbol"], "Lfoo/A;->count:I")
        error = "native method start (I)V has no JNI bridge (JNI unsupported)"
        jni = scan.probe_gap(phase, "x.Plugin", error)
        if jni is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(jni["symbol"], "Lfoo/B;->start(I)V")
        phase["lookups"]["symbols"].append("Lfoo/C;->start(I)V")
        self.assertIsNone(scan.probe_gap(phase, "x.Plugin", error))

    def test_guest_trace_identifies_runtime_array_and_compose_failures(self):
        cast = scan.extract_gap(
            observation(
                "home",
                error="Exception java.lang.ClassCastException: byte[][] cannot be cast to [Ljava/lang/Object;",
            ),
            "example.Extension",
        )
        if cast is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            (cast["owner"], cast["kind"], cast["symbol"]),
            ("DEX VM", "array_assignability", "[[B -> [Ljava/lang/Object;"),
        )
        invalid = scan.extract_gap(
            observation(
                "home",
                error="Exception java.lang.ClassCastException: byte[] cannot be cast to [Ljava/lang/Object;",
            ),
            "example.Extension",
        )
        self.assertIsNone(invalid)
        method = scan.extract_gap(
            observation(
                "settings",
                error="Execution failed: java.lang.IllegalArgumentException: Compose platform method "
                "Landroidx/compose/runtime/EffectsKt;.createCompositionCoroutineScope("
                "Lkotlin/coroutines/CoroutineContext;Landroidx/compose/runtime/Composer;)Lkotlinx/coroutines/CoroutineScope;;",
            ),
            "example.Extension",
        )
        if method is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            (method["owner"], method["kind"], method["symbol"]),
            (
                "Android compatibility",
                "method",
                "Landroidx/compose/runtime/EffectsKt;->"
                "createCompositionCoroutineScope(Lkotlin/coroutines/CoroutineContext;"
                "Landroidx/compose/runtime/Composer;)Lkotlinx/coroutines/CoroutineScope;",
            ),
        )

    def test_preflight_ranks_exact_observed_gaps_ahead_of_annotation_metadata(self):
        factory = "Ljava/security/KeyPairGenerator;->getInstance(Ljava/lang/String;)Ljava/security/KeyPairGenerator;"
        annotation = "Lkotlin/Metadata;"
        reference = type(
            "References", (), {"candidates": lambda self, symbol: [symbol]}
        )()
        observed = {
            "outcome": "runtime_blocked",
            "phase": "home",
            "detail": "P-256 (secp256r1)",
            "error": "no method getInstance (Ljava/lang/String;)Ljava/security/KeyPairGenerator; found (on Ljava/security/KeyPairGenerator;)",
        }
        gap = scan.observed_gap(observed, "example.Extension", "bridge")
        row = {
            "name": "Example",
            "version": 2,
            "sha256": "a" * 64,
            "source_repo": "org/repo",
            "plugin_class": "example.Extension",
            "gaps": [gap],
            "device_evidence": [],
            "dependency_preflight": {
                "package_methods_checked": 2,
                "literal_requirements": [
                    {"selector": "ec_curve", "value": "secp256r1"}
                ],
                "dynamic_lookup_sites": [{"count": 1}],
                "gaps": [
                    {"kind": "class", "symbol": annotation, "scope": "package"},
                    {
                        "kind": "method",
                        "symbol": factory,
                        "scope": "package",
                        "instruction_references": 3,
                        "sites": [
                            {
                                "method": "Lexample/Extension;->home()V",
                                "dex_index": 0,
                                "code_unit": 5,
                            }
                        ],
                    },
                ],
            },
        }
        summary = scan.summarize_preflight([row], reference)
        self.assertEqual(summary["candidate_artifacts"], {factory: 1})
        self.assertEqual(
            [(gap["symbol"], gap["observed"]) for gap in summary["gaps_ranked"]],
            [(factory, 1), (annotation, 0)],
        )
        self.assertEqual(
            summary["gaps_ranked"][0]["observations"][0]["detail"], "P-256 (secp256r1)"
        )
        self.assertEqual(summary["gaps_ranked"][0]["instruction_references"], 3)
        self.assertEqual(summary["gaps_ranked"][0]["site_examples"][0]["code_unit"], 5)
        self.assertEqual(
            summary["literal_requirements"],
            [{"selector": "ec_curve", "value": "secp256r1", "packages": 1}],
        )
        self.assertEqual(summary["dynamic_lookup_sites"], 1)
        _, triage = scan.summarize_triage([row])
        self.assertEqual(triage[0]["evidence"], "bridge")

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

    def test_exact_linkage_gap_before_external_input_blocks_activation(self):
        phase = observation(
            "discover", error="class not found: Lkotlinx/coroutines/flow/StateFlowKt;"
        )
        gap = scan.extract_gap(phase, "example.Extension")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(gap["owner"], "Kotlin coroutines")
        self.assertEqual(gap["symbol"], "Lkotlinx/coroutines/flow/StateFlowKt;")
        self.assertEqual(scan.verdict([phase], [gap]), "offline_activation_linkage_gap")

    def test_fixture_input_does_not_make_a_linkage_gap_unconditional(self):
        phase = observation(
            "discover",
            http_attempts=1,
            error="no method getFilesDir ()Ljava/io/File; found (on Landroid/content/Context;",
        )
        gap = scan.extract_gap(phase, "example.Extension")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            gap["symbol"], "Landroid/content/Context;->getFilesDir()Ljava/io/File;"
        )
        self.assertEqual(gap["owner"], "Android compatibility")
        self.assertTrue(gap["after_stubbed_io"])
        self.assertEqual(scan.verdict([phase], [gap]), "discovery_requires_live_inputs")

    def test_plugin_without_registered_providers_has_no_playback_entry_point(self):
        discovery = observation("discover", error="Plugin registered no providers")
        self.assertEqual(scan.verdict([discovery], []), "no_providers_registered")

    def test_registration_is_readiness_to_test_only(self):
        phases = [
            observation("discover", output_count=1),
            observation("home", http_attempts=1, error="runtime cancelled"),
            observation("search", http_attempts=1, output_count=0),
        ]
        self.assertEqual(scan.verdict(phases, []), "ready_for_live_test")

    def test_deadlines_before_external_input_are_inconclusive_and_retried(self):
        deadline = "fatal: runtime cancelled or execution deadline exceeded"
        discovery = observation("discover", error=deadline)
        self.assertEqual(scan.verdict([discovery], []), "probe_unavailable")
        self.assertTrue(scan.retryable({"phases": [discovery]}))
        discovery = observation("discover", output_count=1)
        home = observation("home", error=deadline)
        self.assertEqual(scan.verdict([discovery, home], []), "probe_unavailable")
        self.assertFalse(
            scan.retryable(
                {"phases": [observation("home", error=deadline, http_attempts=1)]}
            )
        )
        self.assertTrue(
            scan.retryable(
                {"phases": [], "probe_error": "offline probe deadline exceeded"}
            )
        )

    def test_package_local_linkage_is_distinct_from_platform_api(self):
        phase = observation(
            "discover", error="class not found: Lexample/extension/Provider;"
        )
        local = scan.extract_gap(phase, "example.extension.Plugin")
        if local is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(local["owner"], "Extension package")
        phase = observation(
            "home",
            error="resolution error: no field totalMem in android.app.ActivityManager$MemoryInfo",
        )
        gap = scan.extract_gap(phase, "example.extension.Plugin")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            gap["symbol"], "Landroid/app/ActivityManager$MemoryInfo;->totalMem"
        )

    def test_static_field_and_android_json_errors_keep_their_full_signatures(self):
        phase = observation(
            "discover",
            error="resolution error: no static field ZERO Ljava/math/BigInteger; in Ljava/math/BigInteger;",
        )
        gap = scan.extract_gap(phase, "example.extension.Plugin")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            gap["symbol"], "Ljava/math/BigInteger;->ZERO:Ljava/math/BigInteger;"
        )
        self.assertEqual(gap["owner"], "Java compatibility")
        phase = observation(
            "home",
            error="method not found: no method optInt (II)I found (on Lorg/json/JSONArray; starting from Ljava/lang/Object;)",
        )
        gap = scan.extract_gap(phase, "example.extension.Plugin")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(gap["symbol"], "Lorg/json/JSONArray;->optInt(II)I")
        self.assertEqual(gap["owner"], "Android compatibility")

    def test_inherited_android_methods_group_under_the_shared_declaration(self):
        api = scan.AndroidApi(None)
        api.classes.update(
            {
                "android.app.Application": ("android.content.ContextWrapper", set()),
                "android.app.Activity": ("android.content.ContextWrapper", set()),
                "android.content.ContextWrapper": (
                    "android.content.Context",
                    {"getFilesDir()Ljava/io/File;"},
                ),
                "android.content.Context": (
                    "java.lang.Object",
                    {"getFilesDir()Ljava/io/File;"},
                ),
            }
        )
        expected = "Landroid/content/Context;->getFilesDir()Ljava/io/File;"
        self.assertEqual(
            api.canonical("Landroid/app/Application;->getFilesDir()Ljava/io/File;"),
            expected,
        )
        self.assertEqual(
            api.canonical("Landroid/app/Activity;->getFilesDir()Ljava/io/File;"),
            expected,
        )
        missing = "Landroid/app/Activity;->unknown()V"
        self.assertEqual(api.canonical(missing), missing)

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

    def test_current_scope_excludes_legacy_and_requires_matching_reference(self):
        packages = [
            {
                "sha256": key,
                "status": "downloaded",
                "catalog_status": status,
                "url": f"https://raw.githubusercontent.com/{source}/branch/file.cs3",
            }
            for key, status, source in [
                ("active", 1, "example/current"),
                ("archived", 1, "example/archived"),
                ("down", 0, "example/current"),
                ("changed", 1, "example/current"),
                ("legacy", 1, "example/current"),
            ]
        ]
        reference = {
            "active": {"unresolved": {"prerelease": []}},
            "legacy": {
                "unresolved": {
                    "prerelease": [["CloudStream SDK", "class absent", "Missing"]]
                }
            },
        }
        selected, excluded = scan.scope_packages(
            packages, reference, {"example/current"}, True
        )
        self.assertEqual([row["sha256"] for row in selected], ["active"])
        self.assertEqual(
            excluded,
            {
                "outside_maintained_sources": 1,
                "marked_down_in_catalog": 1,
                "no_exact_current_android_reference": 1,
                "unresolved_on_current_android": 1,
            },
        )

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

    def test_triage_groups_packages_at_the_offline_boundary_without_guessing_codecs(
        self,
    ):
        packages = [
            {
                "name": f"Example {index}",
                "sha256": f"{index:064x}",
                "source_repo": f"group/{index % 12}",
                "offline_verdict": "ready_for_live_test",
                "gaps": [],
                "device_evidence": [],
                "phases": [
                    observation("discover", output_count=1),
                    observation("search", http_attempts=1),
                ],
            }
            for index in range(3000)
        ]
        counts, ranked = scan.summarize_triage(packages)
        self.assertEqual(counts, {"external_input_required": 3000})
        self.assertEqual(ranked[0]["repositories"], 12)
        self.assertEqual(len(ranked[0]["examples"]), 3)
        self.assertEqual(
            packages[0]["playback_triage"][0]["evidence"], "offline_boundary"
        )

    def test_fixture_replay_is_never_reused_as_an_offline_probe(self):
        phases = [
            observation("discover", output_count=1),
            observation("home"),
            observation("search"),
        ]
        with TemporaryDirectory() as directory:
            snapshot = Path(directory)
            (snapshot / "packages").mkdir()
            archive = snapshot / "packages/example.cs3"
            with ZipFile(archive, "w") as stream:
                stream.writestr("manifest.json", '{"pluginClassName":"example.Plugin"}')
            meta = {
                "sha256": scan.sha256(archive),
                "name": "Example",
                "version": 1,
                "file": archive.name,
                "url": "https://example.test/owner/repo/example.cs3",
                "catalog_repo": "https://example.test/repo.json",
            }
            fixture = snapshot / (meta["sha256"] + ".json")
            fixture.write_text(json.dumps({"sha256": meta["sha256"], "responses": []}))
            output = {
                "transport": "fixture_replay",
                "phases": phases,
                "dependency_preflight": {},
            }
            with patch.object(scan.subprocess, "run") as probe:
                probe.return_value = scan.subprocess.CompletedProcess(
                    [], 0, stdout=json.dumps(output)
                )
                replay = scan.run_package(
                    meta,
                    "probe",
                    snapshot,
                    {},
                    [],
                    {"phases": phases},
                    replay_dir=snapshot,
                )
                self.assertEqual(probe.call_args.args[0][-2:], ["--replay", fixture])
                self.assertEqual(replay["transport"], "fixture_replay")
                self.assertFalse(scan.reusable_phases(replay))
                self.assertFalse(replay["offline_reused"])
                output["transport"] = "offline"
                probe.return_value = scan.subprocess.CompletedProcess(
                    [], 0, stdout=json.dumps(output)
                )
                plain = scan.run_package(meta, "probe", snapshot, {}, [], replay)
                self.assertNotIn("--replay", probe.call_args.args[0])
                self.assertFalse(plain["offline_reused"])
                self.assertEqual(probe.call_count, 2)

    def test_settings_probe_reports_its_symbol_without_changing_catalog_verdict(self):
        phases = [
            observation("discover", output_count=1),
            observation("home"),
            observation("search"),
        ]
        settings = observation(
            "settings",
            status="failed",
            error="java.lang.IllegalArgumentException: Compose platform method "
            "Landroidx/compose/runtime/EffectsKt;.exampleMethod()V",
        )
        with TemporaryDirectory() as directory:
            snapshot = Path(directory)
            (snapshot / "packages").mkdir()
            archive = snapshot / "packages/example.cs3"
            with ZipFile(archive, "w") as stream:
                stream.writestr("manifest.json", '{"pluginClassName":"example.Plugin"}')
            meta = {
                "sha256": scan.sha256(archive),
                "name": "Example",
                "version": 1,
                "file": archive.name,
                "url": "https://example.test/owner/repo/example.cs3",
                "catalog_repo": "https://example.test/repo.json",
            }
            output = json.dumps(
                {"phases": phases, "settings": settings, "dependency_preflight": {}}
            )
            with patch.object(scan.subprocess, "run") as probe:
                probe.return_value = type(
                    "Process", (), {"returncode": 0, "stdout": output}
                )()
                result = scan.run_package(meta, "probe", snapshot, {}, [])
            self.assertEqual(result["offline_verdict"], "ready_for_live_test")
            self.assertEqual(result["settings"]["status"], "failed")
            self.assertEqual(result["gaps"][0]["phase"], "settings")
            self.assertEqual(
                result["gaps"][0]["symbol"],
                "Landroidx/compose/runtime/EffectsKt;->exampleMethod()V",
            )
            self.assertNotEqual(scan.playback_triage(result)[0]["stage"], "settings")

    def test_linkage_error_from_a_settings_exception_is_ranked(self):
        phase = observation(
            "settings", error="java.lang.NoClassDefFoundError: Landroid/widget/Spinner;"
        )
        gap = scan.extract_gap(phase, "example.Plugin")
        if gap is None:
            self.fail("Expected a compatibility gap")
        self.assertEqual(
            (gap["phase"], gap["kind"], gap["symbol"]),
            ("settings", "class", "Landroid/widget/Spinner;"),
        )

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

    def test_reuses_only_completed_probes_and_checks_the_package_bytes(self):
        with TemporaryDirectory() as directory:
            snapshot = Path(directory)
            (snapshot / "packages").mkdir()
            archive_path = snapshot / "packages/example.cs3"
            with ZipFile(archive_path, "w") as archive:
                archive.writestr(
                    "manifest.json", '{"pluginClassName":"example.Plugin"}'
                )
            digest = scan.sha256(archive_path)
            meta = {
                "sha256": digest,
                "name": "Example",
                "version": 1,
                "file": archive_path.name,
                "url": "https://example.test/owner/repo/example.cs3",
                "catalog_repo": "https://example.test/repo.json",
            }
            cached = {
                "phases": [
                    observation("discover", error="Plugin registered no providers")
                ]
            }
            self.assertTrue(scan.reusable_phases(cached))
            self.assertFalse(
                scan.reusable_phases(
                    {**cached, "probe_error": "offline probe deadline exceeded"}
                )
            )
            with patch.object(scan.subprocess, "run") as probe:
                result = scan.run_package(meta, "probe", snapshot, {}, [], cached)
                self.assertTrue(result["offline_reused"])
                probe.assert_not_called()
                with ZipFile(archive_path, "a") as archive:
                    archive.writestr("different.txt", "Different bytes")
                probe.return_value = type(
                    "Process",
                    (),
                    {"returncode": 1, "stderr": "package integrity mismatch"},
                )()
                changed = scan.run_package(meta, "probe", snapshot, {}, [], cached)
                self.assertFalse(changed["offline_reused"])
                self.assertEqual(changed["probe_error"], "package integrity mismatch")
                probe.assert_called_once()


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
