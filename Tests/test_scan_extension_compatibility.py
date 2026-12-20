from contextlib import redirect_stdout
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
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
            "--device",
            "--live-matrix",
            "--derived-data",
            "--skip-live-build",
            "--strict-preflight",
            "--cases-only",
            "--write-api-report",
            "--write-live-matrix",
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

    def test_probe_matrix_rejects_malformed_rows_and_noninteger_counters(self):
        phases = [
            observation("discover", output_count=1),
            observation("home", provider_index=0),
            observation("search", provider_index=0),
        ]
        playback = [
            observation("details", provider_index=0),
            observation("streams", provider_index=0),
        ]
        row = dict(phases=phases, providers=[{"index": 0}], playback_probes=playback)
        self.assertTrue(scan.valid_probes(row))
        self.assertTrue(scan.valid_probes({"phases": phases}))
        for invalid in (
            None,
            {"phases": [None]},
            {**row, "providers": None},
            {**row, "providers": [0]},
            {**row, "providers": [{"index": False}]},
            {**row, "playback_probes": {}},
            {**row, "playback_probes": [None, playback[1]]},
            {**row, "phases": [dict(phases[0], output_count=True), *phases[1:]]},
            {**row, "phases": [dict(phases[0], output_count=1.0), *phases[1:]]},
            {**row, "phases": [dict(phases[0], http_attempts=-1), *phases[1:]]},
            {
                **row,
                "phases": [phases[0], dict(phases[1], provider_index=False), phases[2]],
            },
        ):
            with self.subTest(invalid=invalid):
                try:
                    self.assertFalse(scan.valid_probes(invalid))
                except (AttributeError, TypeError) as error:
                    self.fail(
                        f"Malformed probe must be rejected, not raise {type(error).__name__}"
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

    def test_scopes_all_listings_before_probing_identical_bytes_once(self):
        with TemporaryDirectory() as directory:
            snapshot = Path(directory)
            (snapshot / "packages").mkdir()
            archive = snapshot / "packages/example.cs3"
            with ZipFile(archive, "w") as fixture:
                fixture.writestr(
                    "manifest.json", '{"pluginClassName":"example.Plugin"}'
                )
            digest = scan.sha256(archive)
            mirror = "https://example.test/owner/archived/a.cs3"
            upstream = "https://example.test/owner/current/b.cs3"
            catalog = {
                url: [
                    {
                        "catalog_repo": url + ".json",
                        "internalName": name,
                        "name": name,
                        "version": 1,
                        "status": status,
                    }
                    for name, status in rows
                ]
                for url, rows in (
                    (mirror, [("Mirror", 1)]),
                    (upstream, [("Down", 0), ("Active", 1)]),
                )
            }
            reference = snapshot / "reference.json"
            reference.write_text(
                json.dumps(
                    {"packages": [{"sha256": digest, "unresolved": {"prerelease": []}}]}
                )
            )
            preflight = {
                "package_decode_errors": 0,
                "shared_decode_errors": 0,
                "gaps": [],
            }
            probe_output = scan.subprocess.CompletedProcess(
                [], 0, stdout=json.dumps({"dependency_preflight": preflight})
            )
            reports = []
            for urls in ([mirror, upstream], [upstream, mirror]):
                (snapshot / "catalog-index.json").write_text(json.dumps(catalog))
                (snapshot / "download-index.json").write_text(
                    json.dumps(
                        [
                            {
                                "url": url,
                                "status": "downloaded",
                                "sha256": digest,
                                "file": archive.name,
                            }
                            for url in urls
                        ]
                    )
                )
                with (
                    redirect_stdout(io.StringIO()),
                    patch.object(
                        scan.subprocess, "run", return_value=probe_output
                    ) as probe,
                ):
                    report = scan.main(
                        argv=[
                            "--snapshot",
                            str(snapshot),
                            "--probe",
                            str(archive),
                            "--preflight-only",
                            "--jobs",
                            "1",
                            "--android-reference",
                            str(reference),
                            "--require-current-android",
                            "--maintained-source",
                            "owner/current",
                            "--output",
                            str(snapshot / "scan.json"),
                        ]
                    )
                probe.assert_called_once()
                [package] = report["packages"]
                self.assertEqual(
                    (package["sha256"], package["name"]), (digest, "Active")
                )
                self.assertEqual(report["excluded_from_scope"], {})
                self.assertEqual(
                    {
                        listing["name"]: listing["scope_exclusion"]
                        for listing in package["catalog_listings"]
                    },
                    {
                        "Active": None,
                        "Down": "marked_down_in_catalog",
                        "Mirror": "outside_maintained_sources",
                    },
                )
                reports.append(package)
                catalog[upstream].reverse()
            self.assertEqual(*reports)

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
                for invalid in (
                    [],
                    {
                        **output,
                        "transport": "fixture_replay",
                        "dependency_preflight": [],
                    },
                    {**output, "transport": "fixture_replay", "settings": ["invalid"]},
                ):
                    with self.subTest(invalid=invalid):
                        probe.return_value = scan.subprocess.CompletedProcess(
                            [], 0, stdout=json.dumps(invalid)
                        )
                        rejected = scan.run_package(
                            meta, "probe", snapshot, {}, [], replay_dir=snapshot
                        )
                        self.assertEqual(
                            rejected.get("probe_error"), "invalid offline probe report"
                        )
                        self.assertFalse(rejected["offline_reused"])
                        self.assertEqual(rejected["phases"], [])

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


if __name__ == "__main__":
    unittest.main()
