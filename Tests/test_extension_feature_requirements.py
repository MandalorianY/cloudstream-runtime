import json
import sys
import unittest
from hashlib import sha256
from io import BytesIO
from pathlib import Path
from struct import pack
from tempfile import TemporaryDirectory
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
from evidence.observations import native_report_evidence
from reporting.feature_requirements import feature_requirements
from scanner.local_references import LocalDeclarations


def fixture_class(name, parent, methods):
    # Minimal classfile with a constant pool, superclass and abstract method declarations.
    def utf8(text):
        return pack(">BH", 1, len(text)) + text.encode()

    pool = utf8(name) + pack(">BH", 7, 1) + utf8(parent) + pack(">BH", 7, 3)
    declarations = b""
    for index, (member, signature, flags) in enumerate(methods):
        pool += utf8(member) + utf8(signature)
        declarations += pack(">HHHH", flags, 5 + index * 2, 6 + index * 2, 0)
    return (
        pack(">IHHH", 0xCAFEBABE, 0, 52, 5 + 2 * len(methods))
        + pool
        + pack(">HHHHHH", 1, 2, 4, 0, 0, len(methods))
        + declarations
        + b"\0\0"
    )


def package(gaps, events=()):
    return {
        "plugin_class": "demo.Plugin",
        "sha256": "a" * 64,
        "dependency_preflight": {"gaps": gaps},
        "phases": [{"phase": "home", "http_attempts": 1, "output_count": 1}],
        "gaps": list(events),
    }


def report(rows, cache=None):
    return feature_requirements(
        rows,
        LocalDeclarations(rows, [], cache=cache),
        lambda owner, _: "package",
        lambda symbol: False,
    )


def native(
    provider: str | None = "First", observed_at="2026-12-17T17:00:00Z", **fields
):
    return {
        "provider": provider,
        "platform": "ios_simulator",
        "observed_at": observed_at,
        **fields,
    }


def native_coverage(*evidence, providers=("First",)):
    row = {
        **package([]),
        "providers": [{"name": provider} for provider in providers],
        "device_evidence": evidence,
    }
    return report([row])["probe_coverage"]["native_package_statuses"]


class FeatureRequirementsTests(unittest.TestCase):
    def test_inherited_signatures_share_one_target_without_loading_an_aar(self):
        with TemporaryDirectory() as directory:
            cache = Path(directory)
            path = cache / "org.ui/ui/1/hash/ui-1.aar"
            path.parent.mkdir(parents=True)
            data = BytesIO()
            with ZipFile(data, "w") as jar:
                jar.writestr(
                    "lib/Parent.class", fixture_class("lib/Parent", "lib/Base", [])
                )
                jar.writestr(
                    "lib/Base.class",
                    fixture_class(
                        "lib/Base",
                        "java/lang/Object",
                        [
                            ("width", "()I", 1),
                            ("secret", "()I", 2),
                            ("<init>", "()V", 1),
                        ],
                    ),
                )
            with ZipFile(path, "w") as aar:
                aar.writestr("classes.jar", data.getvalue())
            gaps = [
                {
                    "symbol": "Ldemo/" + symbol,
                    "kind": "method",
                    "package_ancestors": ["Llib/Parent;"],
                    "possible_features": ["settings"],
                }
                for symbol in (
                    "A;->width()I",
                    "B;->width()I",
                    "B;->width(I)I",
                    "B;->secret()I",
                    "B;-><init>()V",
                )
            ]
            result = report([package(gaps)], cache)
            candidates = [
                t for t in result["targets"] if t["route"] == "library_candidate"
            ]
            self.assertEqual(len(candidates), 1)
            target = candidates[0]
            self.assertEqual(target["symbol"], "Llib/Base;->width()I")
            self.assertEqual(target["artifacts"], ["org.ui:ui:1"])
            self.assertEqual(len(target["references"]), 2)
            self.assertEqual(target["features"]["settings"]["static"], 1)
            self.assertEqual(
                result["routes_by_original_owner"]["package"]["unresolved"], 3
            )

    def test_separates_static_evidence_stubbed_network_and_unmatched_device_gaps(self):
        symbol = "Llib/Example;"
        result = report(
            [
                package(
                    [
                        {
                            "symbol": symbol,
                            "kind": "class",
                            "possible_features": ["search", "home"],
                        }
                    ],
                    [
                        {
                            "symbol": symbol,
                            "kind": "class",
                            "origin": "offline",
                            "phase": "home",
                            "after_stubbed_io": True,
                        },
                        {
                            "symbol": "Lother;",
                            "kind": "class",
                            "origin": "device",
                            "phase": "streams",
                            "after_stubbed_io": False,
                        },
                    ],
                )
            ]
        )
        features = result["features"]
        self.assertEqual(features["home"]["offline"], {"external_input_required": 1})
        self.assertEqual(features["home"]["observed_targets"], 0)
        self.assertEqual(features["search"]["static_only_targets"], 1)
        self.assertEqual(features["playback"]["device_targets"], 1)
        self.assertEqual(features["playback"]["offline"], {"not_run": 1})

    def test_matrix_covers_shared_features_once_and_excludes_blocked_registration(self):
        def row(name, *features):
            gap = {
                "symbol": "Lui/Example;",
                "kind": "class",
                "possible_features": list(features),
            }
            return {
                **package([gap]),
                "offline_verdict": "ready_for_live_test",
                "name": name,
                "sha256": name * 64,
            }

        rows = [
            row("a", "home"),
            row("b", "settings", "home"),
            row("c", "playback"),
            {**row("d", "search"), "offline_verdict": "no_providers_registered"},
        ]
        cases = report(rows)["suggested_live_matrix"]
        self.assertEqual([case["extension"] for case in cases], ["b", "c"])
        self.assertTrue(cases[0]["open_settings"])
        self.assertNotIn("open_settings", cases[1])
        self.assertEqual(cases, report(list(reversed(rows)))["suggested_live_matrix"])

    def test_lookups_and_partial_provider_results_are_not_proof_of_failure_or_success(
        self,
    ):
        row = package([])
        row["providers"] = [{"name": "First"}, {"name": "Second"}]
        row["phases"].append(
            {
                "phase": "home",
                "provider_index": 1,
                "output_count": 1,
                "lookups": {"symbols": ["Landroid/view/View;->getWidth()I"]},
            }
        )
        row["playback_probes"] = [
            {
                "phase": "streams",
                "input": "placeholder",
                "provider_index": 1,
                "output_count": 1,
                "linkage_hints": [
                    {
                        "phase": "streams",
                        "kind": "class",
                        "symbol": "Llib/X;",
                        "after_stubbed_io": False,
                        "provider_index": 1,
                    }
                ],
            }
        ]
        row["device_evidence"] = [
            native(
                home_status="passed", search_status="failed", settings_status="opened"
            )
        ]
        row["native_playback"] = {"status": "audio_video_observed"}
        result = report([row])
        coverage = result["probe_coverage"]
        self.assertEqual(coverage["lookup_counts"]["home"], 1)
        self.assertEqual(
            coverage["native_package_statuses"]["search"], {"mixed_providers": 1}
        )
        self.assertEqual(
            coverage["native_package_statuses"]["playback"], {"unverified": 1}
        )
        self.assertEqual(result["features"]["home"]["offline"], {"mixed_providers": 1})
        self.assertEqual(result["features"]["playback"]["observed_targets"], 0)
        self.assertEqual(result["features"]["playback"]["conditional_targets"], 1)
        self.assertEqual(result["targets"][0]["evidence"][0]["provider"], "Second")

    def test_native_coverage_keeps_sibling_failures_independent_of_receipt_order(self):
        first = native(home_status="passed")
        second = native("Second", home_status="failed")
        unknown = native("Other", home_status="passed")
        for observations in ((first, second, unknown), (unknown, second, first)):
            coverage = native_coverage(*observations, providers=("First", "Second"))
            self.assertEqual(coverage["home"], {"mixed_providers": 1})
        repaired = native("Second", "2026-12-17T18:00:00Z", home_status="passed")
        self.assertEqual(
            native_coverage(first, repaired, second, providers=("First", "Second"))[
                "home"
            ],
            {"passed": 1},
        )
        self.assertEqual(native_coverage(unknown)["home"], {"unverified": 1})

    def test_search_retries_require_matching_query_and_platform(self):
        first = native(search_status="failed", catalog_query="Exact sample")
        repaired = native(
            observed_at="2026-12-17T18:00:00Z",
            search_status="passed",
            catalog_query_sha256=sha256(b"Exact sample").hexdigest(),
        )
        different = (
            {
                **repaired,
                "catalog_query_sha256": sha256(b"Different sample").hexdigest(),
            },
            {**repaired, "platform": "ios_iphone"},
            {**repaired, "observed_at": "2026-12-17T18:00:00+01:00"},
        )
        for receipt in different:
            with self.subTest(receipt=receipt):
                self.assertEqual(
                    native_coverage(first, receipt)["search"], {"mixed_observations": 1}
                )
        self.assertEqual(native_coverage(first, repaired)["search"], {"passed": 1})
        home = native(
            home_status="passed", catalog_route="home", outcome="catalog_observed"
        )
        self.assertEqual(native_coverage(home)["search"], {"unverified": 1})

    def test_native_search_receipt_carries_only_the_validated_query_digest(self):
        digest = sha256(b"Exact sample").hexdigest()
        with TemporaryDirectory() as folder:
            path = Path(folder) / "native.json"
            for value, expected in ((digest, digest), ("not a digest", None)):
                path.write_text(
                    json.dumps(
                        {
                            "packageFingerprint": "a" * 64,
                            "provider": "First",
                            "phase": "search",
                            "searchStatus": "passed",
                            "catalogQuerySHA256": value,
                        }
                    )
                )
                observation = native_report_evidence(path, "ios_simulator")
                self.assertIsNotNone(observation)
                self.assertEqual(observation["catalog_query_sha256"], expected)
                self.assertIsNone(observation["catalog_query"])

    def test_playback_scope_keeps_failures_and_requires_the_actual_provider(self):
        playback = native(
            title="Exact sample",
            catalog_route="home",
            outcome="played",
            playback_provider="First",
            stream_count=1,
            playback_time_advanced=True,
            frame_width=1280,
            frame_height=720,
            audio_evidence="decoded_pcm",
            audio_frame_count=100,
        )
        self.assertEqual(
            native_coverage(playback)["playback"], {"audio_video_observed": 1}
        )
        for unproved in (
            {**playback, "playback_provider": "Second"},
            {**playback, "playback_provider": None},
            {**playback, "test_exit_code": 1},
            {**playback, "platform": "android_emulator"},
        ):
            self.assertEqual(native_coverage(unproved)["playback"], {"unverified": 1})
        failed = {
            **playback,
            "catalog_route": "search",
            "catalog_query": "Exact sample",
            "outcome": "playback_failed",
            "observed_at": "2026-12-17T16:00:00Z",
        }
        self.assertEqual(
            native_coverage(failed, playback)["playback"], {"mixed_observations": 1}
        )
        self.assertEqual(native_coverage(playback)["search"], {"unverified": 1})

    def test_settings_keeps_native_platform_and_does_not_require_a_provider(self):
        phone = native(None, platform="ios_iphone", settings_status="opened")
        simulator = native(None, settings_status="failed")
        self.assertEqual(
            native_coverage(phone, providers=())["settings"], {"opened": 1}
        )
        self.assertEqual(
            native_coverage(phone, simulator)["settings"], {"mixed_observations": 1}
        )

    def test_untouched_metadata_and_native_code_are_not_library_candidates(self):
        result = report(
            [
                package(
                    [
                        {"kind": "native_method", "symbol": "LA;->native()V"},
                        {"kind": "class", "symbol": "LB;", "instruction_references": 0},
                    ]
                )
            ]
        )
        self.assertEqual(
            {row["route"] for row in result["targets"]},
            {"native_required", "reference_only"},
        )
