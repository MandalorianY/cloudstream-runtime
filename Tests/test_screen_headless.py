import argparse
import contextlib
import importlib.util
import io
import json
import os
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch


def module(filename):
    path = (Path(__file__).resolve().parents[1] / "Tools/Compatibility") / filename
    sys.path.insert(0, str(path.parent))
    spec = importlib.util.spec_from_file_location(path.stem, path)
    if spec is None or spec.loader is None:
        raise ImportError("Cannot load test module")
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


screen = module("screen-headless.py")

from screening import probe as screen_probe
from screening import replay as screen_replay


class HeadlessTests(unittest.TestCase):
    def test_scope_is_explicit_in_transport_environment_and_report(self):
        row = dict(sha256="digest", name="fixture", version=1)
        args = argparse.Namespace(
            snapshot=Path("snapshot"),
            probe=Path("probe"),
            timeout=1,
            allow_host=["catalog.example"],
        )
        with (
            patch.dict(os.environ, {screen.ALLOW_HOSTS_ENV: '["stale.example"]'}),
            patch.object(screen.scan, "archive_for", return_value=Path("fixture.cs3")),
            patch.object(screen.scan, "manifest_plugin_class", return_value="fixture"),
            patch.object(
                screen.subprocess, "run", return_value=argparse.Namespace(returncode=1)
            ) as run,
        ):
            screen.inspect(row, args, {}, {})
            env = run.call_args.kwargs["env"]
            self.assertEqual(
                json.loads(env[screen.ALLOW_HOSTS_ENV]), ["catalog.example"]
            )
            args.allow_host = []
            screen.inspect(row, args, {}, {})
            self.assertNotIn(screen.ALLOW_HOSTS_ENV, run.call_args.kwargs["env"])
        with TemporaryDirectory() as directory:
            path = Path(directory) / "report.json"
            screen.publish(path, [row], ["catalog.example"])
            self.assertEqual(
                json.loads(path.read_text())["network_policy"],
                {"mode": "exact_allowlist", "hosts": ["catalog.example"]},
            )
            screen.publish(path, [row])
            self.assertNotIn("network_policy", json.loads(path.read_text()))

    def test_batch_coalesces_checkpoints_and_writes_final_result(self):
        package_digests = [f"{i:064x}" for i in range(10)]
        packages = [
            dict(sha256=digest, name=f"fixture{i}", version=1)
            for i, digest in enumerate(package_digests)
        ]
        queries = {digest: {"fixture": None} for digest in package_digests}

        def result(row, *_):
            return dict(
                row,
                providers=[],
                discover={"status": "blocked"},
                blocked="discovery_incomplete",
                platform="headless_https",
            )

        with TemporaryDirectory() as directory:
            root = Path(directory)
            query_path = root / "queries.json"
            query_path.write_text(json.dumps(queries))
            output = root / "result.json"
            argv = [
                "screen",
                "--snapshot",
                directory,
                "--audit",
                "audit.json",
                "--probe",
                "probe",
                "--output",
                str(output),
                "--resolve-only",
                "--queries",
                str(query_path),
                "--allow-host",
                "catalog.example",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(
                    screen.scan, "read_json", side_effect=[{}, {"packages": packages}]
                ),
                patch.object(screen, "screen_package", side_effect=result),
                patch.object(screen, "perf_counter", return_value=0),
                patch.object(screen, "publish", wraps=screen.publish) as publish,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(screen.main(), 1)
            self.assertEqual(publish.call_count, 2)
            self.assertEqual(
                [call.kwargs["batch"]["finished"] for call in publish.call_args_list],
                [1, 10],
            )
            self.assertEqual(json.loads(output.read_text())["batch"]["finished"], 10)

    def test_empty_screen_replaces_stale_results_without_running_a_probe(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "catalog-index.json").write_text("{}")
            audit = root / "audit.json"
            audit.write_text('{"packages": []}')
            output = root / "result.json"
            output.write_text('{"packages": [{"sha256": "stale"}]}')
            argv = [
                "screen",
                "--snapshot",
                directory,
                "--audit",
                str(audit),
                "--probe",
                "probe",
                "--output",
                str(output),
                "--all",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(screen, "screen_package") as inspect,
            ):
                self.assertEqual(screen.main(), 0)
                inspect.assert_not_called()
            self.assertEqual(json.loads(output.read_text()), {"packages": []})

    def test_resolver_returns_failure_for_a_blocked_package_with_observed_sources(self):
        digest = "a" * 64
        package = {"sha256": digest, "name": "fixture", "version": 1}
        row = package | {
            "platform": "headless_https",
            "blocked": "invalid package, catalog, or probe data: KeyError",
            "providers": [
                {
                    "name": "fixture",
                    "resolution": {"status": "resolved", "source_count": 1},
                }
            ],
        }
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "catalog-index.json").write_text("{}")
            audit = root / "audit.json"
            audit.write_text(json.dumps({"packages": [package]}))
            queries = root / "queries.json"
            queries.write_text(json.dumps({digest: {"fixture": None}}))
            output = root / "result.json"
            argv = [
                "screen",
                "--snapshot",
                directory,
                "--audit",
                str(audit),
                "--probe",
                "probe",
                "--output",
                str(output),
                "--resolve-only",
                "--queries",
                str(queries),
                "--allow-host",
                "catalog.example",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(screen, "screen_package", return_value=row),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(screen.main(), 1)
            report = json.loads(output.read_text())
            self.assertEqual(report["packages"][0]["blocked"], row["blocked"])
            self.assertEqual(report["batch"]["finished"], 1)

    def test_real_links_are_never_native_playback_evidence(self):
        links = dict(
            phase="streams",
            input="episode",
            output_count=2,
            first_source_prefix="HLS playlist",
        )
        self.assertEqual(screen.stage(links, "plugin")["status"], "links_only")
        self.assertEqual(
            screen.stage(dict(links, input="placeholder"), "plugin")["status"],
            "unverified",
        )
        self.assertTrue(screen.stage(dict(links, http_attempts=1), "plugin")["partial"])
        blocked = dict(phase="streams", input="none", status="blocked_missing_input")
        self.assertEqual(
            screen.stage(blocked, "plugin")["status"], "blocked_missing_input"
        )

    def test_search_and_browser_failures_are_kept_separate(self):
        self.assertEqual(
            screen.stage(
                dict(phase="search", output_count=4, title_matched=False), "plugin"
            )["status"],
            "title_unmatched",
        )
        self.assertEqual(
            screen.stage(dict(phase="home", browser_content_attempts=1), "plugin")[
                "status"
            ],
            "browser_required",
        )

    def test_guest_range_is_not_a_standalone_playable_source(self):
        prefix = "guest session required; 296 local segments; MPEG-TS segment"
        check = dict(
            phase="streams", input="episode", output_count=1, source_prefixes=[prefix]
        )
        blocked = screen.stage(check, "plugin")
        self.assertEqual(blocked["status"], "guest_session_required")
        self.assertNotIn("media_prefix_index", blocked)
        check.update(
            output_count=2, source_prefixes=[prefix, "HLS playlist; MPEG-TS segment"]
        )
        mixed = screen.stage(check, "plugin")
        self.assertEqual(mixed["guest_session_indices"], [0])
        self.assertEqual(mixed["media_prefix_index"], 1)
        self.assertEqual(mixed["status"], "links_only")

    def test_second_source_can_have_the_only_readable_media_prefix(self):
        streams = screen.stage(
            dict(
                phase="streams",
                input="episode",
                output_count=2,
                source_prefixes=[
                    "HLS playlist; segment HTTP 403",
                    "HLS playlist; MPEG-TS segment",
                ],
            ),
            "plugin",
        )
        self.assertEqual(streams["media_prefix_index"], 1)
        self.assertEqual(streams["status"], "links_only")
        self.assertEqual(
            screen.summary(dict(name="fixture", streams=streams))[2], "source 2"
        )

    def test_home_retry_preserves_original_failure_and_matches_provider(self):
        p = dict(
            name="fixture",
            index=2,
            home=dict(output_count=10),
            search=dict(query_source="provided"),
            streams=dict(status="blocked_missing_input"),
        )
        alt = dict(p, streams=dict(status="links_only"))
        with patch.object(
            screen_probe,
            "inspect",
            side_effect=[
                dict(providers=[p]),
                dict(providers=[dict(alt, index=1), alt], observed_at="later"),
            ],
        ):
            row = screen.screen_package(
                dict(sha256="digest"),
                argparse.Namespace(retry_home=True),
                {},
                {"digest": {"fixture": "known"}},
            )
        self.assertEqual(
            row["providers"][0]["streams"]["status"], "blocked_missing_input"
        )
        self.assertEqual(row["providers"][0]["home_retry"]["index"], 2)

    def test_strict_scope_requires_complete_provider_targets(self):
        digest = "a" * 64
        selected = {digest: {}}
        self.assertTrue(screen.valid_targets({digest: {"Fixture": None}}, selected))
        self.assertTrue(screen.valid_targets({digest: {"Fixture": "Film"}}, selected))
        for queries in (
            {},
            {digest: {}},
            {digest: {"Fixture": ""}},
            {digest: {"Fixture": ["Film", "Two"]}},
            {digest: {"Fixture": "\ud800"}},
            {digest: {"": None}},
            {digest: {"Fixture": None}, "extra": {}},
        ):
            with self.subTest(queries=queries):
                self.assertFalse(screen.valid_targets(queries, selected))
        with self.assertRaises(ValueError):
            json.loads(
                '{"Fixture":null,"Fixture":"Film"}',
                object_pairs_hook=screen.unique_object,
            )

    def test_exact_episode_target_uses_existing_playback_case_shape(self):
        digest = "a" * 64
        target = {"targetTitle": "Series", "targetEpisode": {"season": 1, "number": 1}}
        self.assertTrue(
            screen.valid_targets({digest: {"Fixture": target}}, {digest: {}})
        )
        for invalid in (
            {"number": True},
            {"number": 2**63},
            {"season": -1},
            {"variant": "unknown"},
            {"url": "https://outside.example"},
        ):
            query = target | {"targetEpisode": target["targetEpisode"] | invalid}
            with self.subTest(invalid=invalid):
                self.assertFalse(
                    screen.valid_targets({digest: {"Fixture": query}}, {digest: {}})
                )

    def test_exact_episode_resolution_rejects_another_episode_and_partial_details(self):
        episode = {"season": 1, "number": 1}
        stages = {
            "home": {"status": "not_requested"},
            "search": {"status": "output_observed"},
            "details": {
                "status": "output_observed",
                "episode": 15,
                "season": None,
                "partial": True,
            },
            "streams": {"status": "links_only", "input": "episode", "output_count": 1},
        }
        report = screen.resolution(stages, from_home=False, target_episode=episode)
        self.assertEqual(
            (report["phase"], report["status"], report["source_count"]),
            ("details", "episode_not_found", 0),
        )
        stages["details"].update(episode=1, season=1)
        report = screen.resolution(stages, from_home=False, target_episode=episode)
        self.assertEqual(report["status"], "partial")
        stages["details"].pop("partial")
        report = screen.resolution(stages, from_home=False, target_episode=episode)
        self.assertEqual(report["status"], "resolved")
        self.assertEqual(report["target_episode"], episode)

    def test_exact_episode_fixture_proof_must_match_the_requested_coordinates(self):
        wanted = {"season": 1, "number": 1, "variant": "Subbed"}
        target = {"targetTitle": "Series", "targetEpisode": wanted}
        stages = {
            "home": {"status": "not_requested"},
            "search": {
                "status": "output_observed",
                "query_source": "provided",
                "title_matched": True,
            },
            "details": screen.stage(
                {
                    "phase": "details",
                    "output_count": 1,
                    "title": "Series",
                    "episode": 1,
                    "season": 1,
                    "variant": "Subbed",
                    "data": "https://outside.example/private",
                },
                "fixture",
            ),
            "streams": {"status": "links_only", "input": "episode", "output_count": 1},
        }
        provider = {
            "name": "Fixture",
            "index": 0,
            "native_playback": "not_tested",
            **stages,
            "resolution": screen.resolution(
                stages, from_home=False, target_episode=wanted
            ),
        }
        report = {
            "platform": "headless_replay",
            "observed_at": "2026-01-01T00:00:00+00:00",
            "discover": {"status": "output_observed"},
            "providers": [provider],
        }
        self.assertNotIn("outside.example", json.dumps(report))
        self.assertTrue(screen.complete_proof(report, {"Fixture": target}))
        extra = report | {
            "providers": [
                provider | {"resolution": provider["resolution"] | {"extra": "future"}}
            ]
        }
        self.assertTrue(screen.complete_proof(extra, {"Fixture": target}))
        for wrong in ({"season": 2}, {"episode": 15}, {"variant": "Dubbed"}):
            with self.subTest(wrong=wrong):
                provider["details"] = stages["details"] | wrong
                self.assertFalse(screen.complete_proof(report, {"Fixture": target}))

    def test_resolution_reports_evidence_boundary_and_first_blocking_stage(self):
        phases = {
            "home": {"status": "not_requested"},
            "search": {"status": "output_observed"},
            "details": {"status": "output_observed"},
            "streams": {
                "status": "links_only",
                "input": "standalone",
                "output_count": 2,
            },
        }
        result = screen.resolution(phases, from_home=False)
        self.assertEqual(
            result,
            dict(
                phase="streams",
                status="resolved",
                input="title",
                source_count=2,
                media_prefix="not_sampled",
                decoded="not_tested",
            ),
        )
        self.assertEqual(screen.resolution(phases, from_home=True)["phase"], "home")
        phases["streams"]["partial"] = True
        self.assertEqual(
            screen.resolution(phases, from_home=False)["status"], "partial"
        )
        phases["search"]["status"] = "title_unmatched"
        self.assertEqual(screen.resolution(phases, from_home=False)["phase"], "search")

    def test_resolution_keeps_partial_input_distinct_from_complete_proof(self):
        for from_home in (True, False):
            entry = "home" if from_home else "search"
            other = "search" if from_home else "home"
            for partial in (entry, "details", "streams"):
                with self.subTest(entry=entry, partial=partial):
                    phases = {
                        entry: {"status": "output_observed"},
                        other: {"status": "not_requested"},
                        "details": {"status": "output_observed"},
                        "streams": {
                            "status": "links_only",
                            "input": "episode",
                            "output_count": 2,
                        },
                    }
                    phases[partial]["partial"] = True
                    result = screen.resolution(phases, from_home=from_home)
                    self.assertEqual(
                        (result["status"], result["phase"], result["source_count"]),
                        ("partial", partial, 2),
                    )

    def test_resolver_rejects_missing_scope_or_fixture_before_spawn(self):
        with TemporaryDirectory() as directory:
            path = Path(directory)
            digest = "a" * 64
            url = "local://fixture"
            (path / "catalog-index.json").write_text(
                json.dumps({url: [{"name": "Fixture", "version": 1}]})
            )
            (path / "download-index.json").write_text(
                json.dumps([{"sha256": digest, "url": url, "status": "downloaded"}])
            )
            query = path / "queries.json"
            query.write_text(json.dumps({digest: {"Fixture": None}}))
            out = path / "report.json"
            common = [
                "screen-headless.py",
                "--resolve-only",
                "--snapshot",
                str(path),
                "--probe",
                "/DO-NOT-EXECUTE",
                "--output",
                str(out),
                "--queries",
                str(query),
            ]
            for extra, message in (
                ([], "exactly one"),
                (
                    ["--digest", digest, "--allow-host", "fixture.example"],
                    "from --queries only",
                ),
                (["--all", "--allow-host", "fixture.example"], "from --queries only"),
                (["--replay-dir", directory], "no network fallback"),
                (
                    ["--replay-dir", directory, "--allow-host", "fixture.example"],
                    "exactly one",
                ),
            ):
                with (
                    self.subTest(extra=extra),
                    patch.object(sys, "argv", common + extra),
                    patch.object(screen.subprocess, "run") as run,
                    contextlib.redirect_stderr(io.StringIO()) as err,
                ):
                    with self.assertRaises(SystemExit) as exc:
                        screen.main()
                    self.assertEqual(exc.exception.code, 2)
                    self.assertIn(message, err.getvalue())
                    run.assert_not_called()
                    self.assertFalse(out.exists())

    def test_replay_does_not_invoke_http_helper_or_export_unrequested_providers(self):
        def phase(name, index=0, **kwargs):
            return dict(phase=name, provider_index=index, **kwargs)

        probe = dict(
            resolve_only=True,
            targets_valid=True,
            transport="fixture_replay",
            replay_sha256="b" * 64,
            settings=dict(status="not_run"),
            providers=[dict(index=0, name="Fixture"), dict(index=1, name="Other")],
            phases=[
                phase("discover", output_count=2),
                phase("home", status="not_requested"),
                phase("search", output_count=1, title_matched=True),
                phase("home", 1, status="not_requested"),
                phase("search", 1, status="not_requested"),
            ],
            playback_probes=[
                phase("details", output_count=1),
                phase("streams", output_count=2, input="standalone"),
                phase("details", 1, status="not_requested"),
                phase("streams", 1, status="not_requested"),
            ],
        )
        args = argparse.Namespace(
            snapshot=Path("snapshot"),
            probe=Path("probe"),
            timeout=1,
            allow_host=[],
            resolve_only=True,
            replay_dir=Path("replay"),
        )
        row = dict(sha256="digest", name="fixture", version=1)
        with (
            patch.object(screen.scan, "archive_for", return_value=Path("fixture.cs3")),
            patch.object(screen.scan, "manifest_plugin_class", return_value="fixture"),
            patch.object(
                screen.subprocess,
                "run",
                return_value=argparse.Namespace(returncode=0, stdout=json.dumps(probe)),
            ) as run,
        ):
            report = screen.inspect(row, args, {}, {"digest": {"Fixture": "Film"}})
        command = run.call_args.args[0]
        self.assertEqual(command[1], "--compatibility-offline")
        self.assertEqual(
            command[-3:], ["--replay", Path("replay/digest.json"), "--resolve-only"]
        )
        self.assertEqual([x["name"] for x in report["providers"]], ["Fixture"])
        self.assertEqual(report["providers"][0]["resolution"]["status"], "resolved")
        self.assertEqual(report["providers"][0]["native_playback"], "not_tested")
        self.assertNotIn("dependency_preflight", report)
        self.assertEqual(report["replay_sha256"], "b" * 64)

    def test_malformed_provider_metadata_blocks_only_that_package(self):
        def phase(name):
            return {"phase": name, "provider_index": 0}

        probe = {
            "transport": "headless_https",
            "settings": {"status": "not_run"},
            "providers": [{"index": 0, "name": "Fixture"}],
            "phases": [
                phase("discover") | {"output_count": 1},
                phase("home"),
                phase("search"),
            ],
            "playback_probes": [phase("details"), phase("streams")],
        }
        args = argparse.Namespace(
            snapshot=Path("snapshot"), probe=Path("probe"), timeout=1, allow_host=[]
        )
        row = dict(sha256="digest", name="fixture", version=1)
        for malformed in (
            [],
            probe | {"settings": []},
            probe | {"providers": [{"index": 0, "name": 1}]},
        ):
            with (
                self.subTest(malformed=malformed),
                patch.object(
                    screen.scan, "archive_for", return_value=Path("fixture.cs3")
                ),
                patch.object(
                    screen.scan, "manifest_plugin_class", return_value="fixture"
                ),
                patch.object(
                    screen.subprocess,
                    "run",
                    return_value=argparse.Namespace(
                        returncode=0, stdout=json.dumps(malformed)
                    ),
                ),
            ):
                result = screen.inspect(row, args, {}, {})
                self.assertIn(
                    "invalid package, catalog, or probe data", result["blocked"]
                )
                self.assertEqual(result["providers"], [])

    def test_only_complete_untampered_replay_proof_can_be_reused(self):
        digest = "a" * 64
        row = dict(sha256=digest, name="Fixture", version=1)
        stages = dict(
            home=dict(status="not_requested"),
            search=dict(
                status="output_observed", query_source="provided", title_matched=True
            ),
            details=dict(status="output_observed", title="Film"),
            streams=dict(status="links_only", input="standalone", output_count=2),
        )
        provider = dict(
            index=0,
            name="Fixture",
            native_playback="not_tested",
            resolution=screen.resolution(stages, from_home=False),
            **stages,
        )
        old = dict(
            sha256=digest,
            package="Fixture",
            version=1,
            platform="headless_replay",
            observed_at="2026-01-01T00:00:00+00:00",
            providers=[provider],
            proof_key="key",
            discover=dict(status="output_observed"),
        )
        old["proof_fingerprint"] = screen.proof_fingerprint(old)
        args = argparse.Namespace(snapshot=Path("snapshot"))
        targets = {"Fixture": "Film"}
        with (
            patch.object(
                screen.scan, "archive_for", return_value=Path("fixture.cs3")
            ) as archive,
            patch.object(screen.scan, "manifest_plugin_class", return_value="fixture"),
        ):
            self.assertTrue(screen.reusable(row, old, "key", targets, args, {}))
            self.assertTrue(
                screen.reusable(
                    row, dict(old, evidence="reused_replay"), "key", targets, args, {}
                )
            )
            self.assertFalse(
                screen.reusable(row, old, "different_key", targets, args, {})
            )
            self.assertFalse(
                screen.reusable(row, old, "key", {"Fixture": "Other title"}, args, {})
            )
            self.assertFalse(
                screen.reusable(row, old, "key", targets | {"Other": None}, args, {})
            )
            self.assertFalse(
                screen.reusable(
                    row, dict(old, blocked="modified"), "key", targets, args, {}
                )
            )
            changed = dict(old, observed_at="2026-01-02T00:00:00+00:00")
            self.assertFalse(screen.reusable(row, changed, "key", targets, args, {}))
            partial = dict(
                old,
                providers=[
                    dict(provider, details=dict(stages["details"], partial=True))
                ],
            )
            partial["proof_fingerprint"] = screen.proof_fingerprint(partial)
            self.assertFalse(screen.reusable(row, partial, "key", targets, args, {}))
            archive.side_effect = ValueError("archive mismatch")
            self.assertFalse(screen.reusable(row, old, "key", targets, args, {}))

    def test_batch_only_saves_proof_for_the_fixture_consumed_by_the_probe(self):
        digest = "a" * 64
        package = dict(sha256=digest, name="Fixture", version=1)
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "catalog-index.json").write_text("{}")
            audit = root / "audit.json"
            audit.write_text(json.dumps({"packages": [package]}))
            queries = root / "queries.json"
            queries.write_text(json.dumps({digest: {"Fixture": None}}))
            output = root / "result.json"
            fixture = root / (digest + ".json")
            fixture.write_text("{}")
            expected = screen.scan.sha256(fixture)
            argv = [
                "screen",
                "--snapshot",
                directory,
                "--audit",
                str(audit),
                "--probe",
                "probe",
                "--output",
                str(output),
                "--resolve-only",
                "--queries",
                str(queries),
                "--replay-dir",
                directory,
            ]
            for consumed in (expected, "b" * 64, None):
                with self.subTest(consumed=consumed):
                    phases = {
                        "home": {"status": "output_observed"},
                        "search": {"status": "not_requested"},
                        "details": {"status": "output_observed", "title": "Film"},
                        "streams": {
                            "status": "links_only",
                            "input": "standalone",
                            "output_count": 1,
                        },
                    }
                    row = package | {
                        "platform": "headless_replay",
                        "observed_at": "2026-01-01T00:00:00+00:00",
                        "discover": {"status": "output_observed"},
                        "providers": [
                            phases
                            | {
                                "name": "Fixture",
                                "index": 0,
                                "native_playback": "not_tested",
                                "resolution": screen.resolution(phases, from_home=True),
                            }
                        ],
                    }
                    if consumed:
                        row["replay_sha256"] = consumed
                    with (
                        patch.object(sys, "argv", argv),
                        patch.object(screen, "replay_config", return_value="config"),
                        patch.object(screen, "screen_package", return_value=row),
                        contextlib.redirect_stdout(io.StringIO()),
                    ):
                        self.assertEqual(screen.main(), 0)
                    saved = json.loads(output.read_text())["packages"][0]
                    self.assertEqual("proof_key" in saved, consumed == expected)
                    self.assertEqual("proof_fingerprint" in saved, consumed == expected)

    def test_replay_key_changes_when_sample_fixture_or_config_changes(self):
        digest = "a" * 64
        row = dict(sha256=digest, name="Fixture", version=1)
        with TemporaryDirectory() as directory:
            path = Path(directory)
            fixture = path / (digest + ".json")
            fixture.write_text("{}")
            key = screen.replay_key("config1", row, {"Fixture": None}, path)
            self.assertNotEqual(
                key, screen.replay_key("config1", row, {"Fixture": "Film"}, path)
            )
            self.assertNotEqual(
                key, screen.replay_key("config2", row, {"Fixture": None}, path)
            )
            fixture.write_text("[]")
            self.assertNotEqual(
                key, screen.replay_key("config1", row, {"Fixture": None}, path)
            )
            fixture.unlink()
            self.assertIsNone(
                screen.replay_key("config1", row, {"Fixture": None}, path)
            )

    def test_replay_configuration_binds_extracted_probe_code(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            tools = root / "Tools/Compatibility"
            tools.mkdir(parents=True)
            for name in screen_replay.REPLAY_SOURCE_FILES:
                source = tools / name
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text(name)
            sdk = root / "Resources/Cloudstream"
            sdk.mkdir(parents=True)
            library = sdk / "fixture.dex"
            library.write_bytes(b"fixture bytecode")
            inventory = root / "Adapters/Cloudstream/SDK/inventory.json"
            inventory.parent.mkdir(parents=True)
            inventory.write_text(
                json.dumps([{"name": "fixture", "sha256": screen.scan.sha256(library)}])
            )
            probe = root / "runtime-probe"
            probe.write_bytes(b"fixture probe")
            args = argparse.Namespace(probe=probe, jobs=1, timeout=1)
            with (
                patch.object(screen_replay, "HERE", tools),
                patch.dict(os.environ, {"CLOUDSTREAM_SDK_DIR": str(sdk)}),
            ):
                old = screen.replay_config(args)
                self.assertIsNotNone(old)
                (tools / "screening/probe.py").write_text("changed probe behavior")
                self.assertNotEqual(screen.replay_config(args), old)
                (tools / "evidence/linkage.py").unlink()
                self.assertIsNone(screen.replay_config(args))

    def test_resume_rejects_duplicate_rows_and_live_report(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "old.json"
            row = {"sha256": "a" * 64}
            for policy, packages in (
                (screen.REPLAY_POLICY, [row, row]),
                ({"mode": "exact_allowlist", "hosts": ["catalog.example"]}, [row]),
            ):
                path.write_text(
                    json.dumps(
                        {
                            "mode": "source_resolution",
                            "packages": packages,
                            "network_policy": policy,
                        }
                    )
                )
                with self.assertRaises(ValueError):
                    screen.previous_proofs(path)

    def test_triage_distinguishes_direct_linkage_source_http_and_generic_errors(self):
        def row(phase, status, **details):
            return {
                "providers": [
                    {phase: details, "resolution": {"phase": phase, "status": status}}
                ]
            }

        rows = [
            row("details", "linkage_error", symbol="Lfixture;->missing()V"),
            row("streams", "runtime_error", https={"404": 1}),
            row("streams", "runtime_error"),
            row("search", "title_unmatched"),
            row("home", "browser_required"),
            row("details", "transport_blocked"),
            row("search", "transport_blocked", https={"HTTPS policy": 1}),
            dict(blocked="package timeout", providers=[]),
        ]
        result = screen.batch_summary(rows, len(rows), screen.perf_counter())
        self.assertEqual(
            result["triage"],
            {
                "runtime_diagnostics": {
                    "details:linkage_error Lfixture;->missing()V": 1
                },
                "needs_review": {"streams:runtime_error": 1},
                "external_or_sample": {
                    "streams:HTTP 404": 1,
                    "search:title_unmatched": 1,
                    "home:browser_required": 1,
                    "details:transport_blocked": 1,
                    "search:outside test scope": 1,
                    "package:package timeout": 1,
                },
            },
        )

    def test_triage_keeps_confirmed_linkage_when_http_fails(self):
        def row(phase, **data):
            result = screen.stage(
                {
                    "phase": phase,
                    "http_attempts": 0,
                    "browser_content_attempts": 0,
                    "https": {"200": 1, "404": 1},
                    **data,
                },
                "fixture",
            )
            return {
                "providers": [
                    {
                        phase: result,
                        "resolution": {"phase": phase, "status": result["status"]},
                    }
                ]
            }

        error = "NoSuchMethodError: Lfixture;->missing()V"
        rows = [
            row("details", input="catalog", error=error),
            row("search", query_source="provided", error=error),
            row("details", input="placeholder", error=error),
            row("search", query_source="placeholder", error=error),
            row("home"),
            row("streams", input="episode", error=error, http_attempts=1),
        ]
        self.assertEqual(
            screen.batch_summary(rows, len(rows), screen.perf_counter())["triage"],
            {
                "runtime_diagnostics": {
                    "details:linkage_error Lfixture;->missing()V": 1,
                    "search:linkage_error Lfixture;->missing()V": 1,
                },
                "needs_review": {},
                "external_or_sample": {
                    "details:HTTP 404": 1,
                    "search:HTTP 404": 1,
                    "home:HTTP 404": 1,
                    "streams:HTTP 404": 1,
                },
            },
        )

    def test_scoped_prefixes_keep_the_original_source_indices(self):
        check = dict(
            phase="streams",
            input="episode",
            output_count=4,
            source_prefix_indices=[1, 2],
            source_prefixes=[
                "guest session required; 3 local segments; MPEG-TS segment",
                "HLS playlist; MPEG-TS segment",
            ],
        )
        result = screen.stage(check, "fixture")
        self.assertEqual(result["source_prefix_indices"], [1, 2])
        self.assertNotIn("first_source_prefix", result)
        self.assertEqual(result["guest_session_indices"], [1])
        self.assertEqual(result["media_prefix_index"], 2)
        self.assertEqual(
            screen.summary(dict(name="fixture", streams=result)),
            ("fixture", "primary", "source 3", "HLS playlist; MPEG-TS segment"),
        )

    def test_invalid_scoped_prefix_indices_never_report_readable_prefix(self):
        check = dict(
            phase="streams",
            input="episode",
            output_count=3,
            source_prefixes=["ISO BMFF", "ISO BMFF"],
        )
        for indices in ([2, 2], [1, 3], [True, 1], [1], [-1, 2]):
            with self.subTest(indices=indices):
                result = screen.stage(
                    check | {"source_prefix_indices": indices}, "fixture"
                )
                self.assertEqual(result["status"], "prefix_inconclusive")
                self.assertNotIn("media_prefix_index", result)
        result = screen.stage(
            check
            | {"source_prefix_indices": [1, 2], "first_source_prefix": "ISO BMFF"},
            "fixture",
        )
        self.assertEqual(result["status"], "prefix_inconclusive")

    def test_unscoped_prefix_cannot_describe_a_nonexistent_source(self):
        check = {"phase": "streams", "input": "episode", "output_count": 1}
        for extra in (
            {"source_prefixes": ["unrecognised", "ISO BMFF"]},
            {"source_prefixes": ["ISO BMFF"], "first_source_prefix": "Ogg"},
        ):
            with self.subTest(extra=extra):
                stage = screen.stage(check | extra, "fixture")
                self.assertEqual(stage["status"], "prefix_inconclusive")
                self.assertNotIn("media_prefix_index", stage)

    def test_live_timing_is_numeric_masked_and_aggregated_across_observed_phases(self):
        masked = screen.stage(
            {
                "phase": "home",
                "output_count": 1,
                "phase_elapsed_ms": 21,
                "http_metrics": {
                    "request_attempts": 3,
                    "worker_launches": 1,
                    "fast_policy_denials": 2,
                    "queue_wait_ms": 0,
                    "transport_ms": 18,
                    "unexpected": "https://private.example/cookie",
                    "bad": True,
                },
            },
            "fixture",
        )
        rows = [
            {
                "platform": "headless_https",
                "discover": {"phase_elapsed_ms": 3},
                "providers": [
                    {
                        "home": masked,
                        "home_retry": {"home": masked},
                        "search": {"status": "not_requested"},
                    }
                ],
            },
            {"platform": "headless_replay", "providers": [{"home": masked}]},
        ]
        self.assertEqual(
            screen.live_phase_totals(rows),
            {
                "discover": {"observed_phases": 1, "phase_elapsed_ms": 3},
                "home": {
                    "observed_phases": 2,
                    "phase_elapsed_ms": 42,
                    "request_attempts": 6,
                    "worker_launches": 2,
                    "fast_policy_denials": 4,
                    "queue_wait_ms": 0,
                    "transport_ms": 36,
                },
            },
        )
        self.assertNotIn("private.example", json.dumps(masked))

    def test_transport_timeout_and_budget_not_reported_as_runtime_regression(self):
        rows = [
            {
                "providers": [
                    {
                        "search": {
                            "status": "transport_blocked",
                            "https": {"transport deadline": 2},
                        },
                        "resolution": {
                            "phase": "search",
                            "status": "transport_blocked",
                        },
                    }
                ]
            },
            {
                "providers": [
                    {
                        "home": {
                            "status": "transport_blocked",
                            "probe_cutoff": "request_limit",
                        },
                        "resolution": {"phase": "home", "status": "transport_blocked"},
                    }
                ]
            },
        ]
        self.assertEqual(
            screen.batch_summary(rows, 2, screen.perf_counter())["triage"],
            {
                "runtime_diagnostics": {},
                "needs_review": {},
                "external_or_sample": {
                    "search:transport deadline": 1,
                    "home:request_limit": 1,
                },
            },
        )
