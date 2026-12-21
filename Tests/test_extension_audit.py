"""Network-free tests for the standalone compatibility workflow."""

import copy
from hashlib import sha256
import json
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest
from typing import TypedDict, NotRequired
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
from catalog import snapshot as snapshot
from reporting import audit as report
import public_ci
from extension_audit import run

PACKAGE = Path(__file__).parent / "Fixtures/concurrent-lookup.cs3"


class PackageRow(TypedDict):
    name: str
    version: int
    sha256: str
    offline_verdict: str
    providers: list[dict]
    gaps: list[dict]
    phases: list[dict]
    probe_error: NotRequired[str]
    playback_probes: NotRequired[list[dict]]
    settings: NotRequired[dict]


class Scan(TypedDict):
    packages: list[PackageRow]
    feature_requirements: dict[str, list[dict]]
    scanned_at: str
    probe_sha256: str


class AuditTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.row = PackageRow(
            name="Test",
            version=1,
            sha256="d" * 64,
            offline_verdict="ready_for_live_test",
            providers=[dict(index=0, name="A"), dict(index=1, name="B")],
            gaps=[],
            phases=[
                dict(phase="discover", output_count=2),
                dict(phase="home", provider_index=1, output_count=3),
            ],
        )
        self.scan = Scan(
            packages=[self.row],
            feature_requirements={"targets": []},
            scanned_at="today",
            probe_sha256="b" * 64,
        )

    def test_evidence_and_reporting_do_not_import_cli_or_transport(self):
        tools = Path(__file__).resolve().parents[1] / "Tools/Compatibility"
        subprocess.run(
            [
                sys.executable,
                "-I",
                "-c",
                """
import sys
sys.path.insert(0, sys.argv[1])
import evidence.coverage
import reporting.audit
assert 'compatibility_scan' not in sys.modules
assert 'headless_http' not in sys.modules
""",
                str(tools),
            ],
            check=True,
        )

    def test_exact_local_bytes_and_tamper_detection(self):
        folder = self.folder / "snapshot"
        [item] = snapshot.snapshot(folder, 2, package=PACKAGE)
        archive = folder / "packages" / item["file"]
        self.assertEqual(archive.read_bytes(), PACKAGE.read_bytes())
        archive.write_bytes(b"changed")
        fixture = self.folder / "cases.json"
        snapshot.write_json(fixture, report.cases(self.scan))
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            run(
                "regression-check",
                {"CASES": str(fixture), "OUT": str(self.folder / "test")},
            )

    def test_diagnose_uses_supplied_probe_without_cargo(self):
        output = self.folder / "diagnose"
        binary = Path("/usr/local/bin/runtime-probe")
        with (
            patch("extension_audit.build_probe") as build_probe,
            patch("extension_audit.scan_packages", return_value=self.scan) as scan,
            patch("extension_audit.dashboard"),
        ):
            self.assertEqual(
                run(
                    "diagnose",
                    {
                        "PACKAGE": str(PACKAGE),
                        "OUT": str(output),
                        "ANDROID_API_JAR": "test sdk/android.jar",
                    },
                    binary,
                ),
                0,
            )
        build_probe.assert_not_called()
        args = scan.call_args.kwargs["argv"]
        self.assertEqual(args[args.index("--probe") + 1], str(binary))
        self.assertEqual(
            args[args.index("--android-api-jar") + 1], "test sdk/android.jar"
        )
        self.assertEqual(
            scan.call_args.kwargs["api_report"], output.resolve() / "api.md"
        )
        self.assertEqual(
            scan.call_args.kwargs["live_report"], output.resolve() / "live.json"
        )

    def test_all_catalogs_and_invalid_packages(self):
        repo = "https://example.org/repo.json"
        body = PACKAGE.read_bytes()
        digest = sha256(body).hexdigest()
        urls = [f"https://example.org/{i}" for i in range(3)]
        data = {
            repo: json.dumps(
                dict(manifestVersion=1, pluginLists=[repo + "1", repo + "2"])
            ).encode()
        }
        plugins = [
            dict(
                internalName=str(i),
                url=url,
                version=1,
                fileSize=len(body),
                fileHash="sha256-" + digest,
            )
            for i, url in enumerate(urls)
        ]
        plugins[1]["fileHash"] = "sha256-" + "0" * 64
        plugins[2]["fileSize"] = len(body) + 1
        data[repo + "1"] = json.dumps(plugins[:1]).encode()
        data[repo + "2"] = json.dumps(plugins[1:]).encode()
        with patch.object(
            snapshot, "fetch", side_effect=lambda url, limit: data.get(url, body)
        ):
            rows = snapshot.snapshot(self.folder, 3, repo=repo)
        self.assertEqual(
            [x["status"] for x in rows], ["downloaded", "failed", "failed"]
        )
        self.assertEqual(
            [p.stem for p in (self.folder / "packages").iterdir()], [digest]
        )

    def test_public_ci_requires_a_publisher_digest_and_rechecks_bytes(self):
        [row] = snapshot.snapshot(self.folder, 1, package=PACKAGE)
        with self.assertRaisesRegex(ValueError, "unverified"):
            public_ci.verified(self.folder)
        index = self.folder / "catalog-index.json"
        catalog = json.loads(index.read_text())
        catalog[row["url"]][0]["fileHash"] = "sha256-" + row["sha256"]
        snapshot.write_json(index, catalog)
        self.assertEqual(public_ci.verified(self.folder), {row["sha256"]})
        (self.folder / "packages" / row["file"]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            public_ci.verified(self.folder)

    def test_public_ci_rejects_partial_or_duplicate_scans(self):
        expected = {self.row["sha256"]}
        public_ci.check_coverage(expected, self.scan)
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            public_ci.check_coverage(expected | {"f" * 64}, self.scan)
        self.scan["packages"].append(self.row)
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            public_ci.check_coverage(expected, self.scan)

    def test_regression_and_missing_digest_are_not_passes(self):
        baseline = report.cases(self.scan)
        self.assertFalse(report.compare(baseline, self.scan))
        self.row["phases"].pop()
        self.row["providers"].pop()
        self.assertEqual(len(report.compare(baseline, self.scan)), 2)
        self.row["sha256"] = "c" * 64
        self.assertIn("cannot compare", report.compare(baseline, self.scan)[0])

    def test_failure_is_a_repair_case_not_a_new_regression(self):
        before = report.cases(self.scan)
        self.row["gaps"] = [
            dict(
                origin="offline",
                after_stubbed_io=False,
                symbol="Lexample/Api;",
                phase="search",
                provider_index=1,
            )
        ]
        self.row["phases"].append(
            dict(phase="search", provider_index=1, error="missing")
        )
        self.assertTrue(report.compare(before, self.scan))
        fixture = report.cases(self.scan)
        self.assertFalse(report.compare(fixture, self.scan))
        self.assertTrue(report.compare(fixture, self.scan, repair=True))
        self.row["gaps"].clear()
        self.assertTrue(report.compare(fixture, self.scan, repair=True))
        self.row["phases"][-1] = dict(phase="search", provider_index=1, output_count=1)
        self.assertFalse(report.compare(fixture, self.scan, repair=True))

    def test_http_and_placeholders_are_not_passes(self):
        self.assertEqual(
            report.state({"output_count": 1, "input": "placeholder"}), "placeholder"
        )
        self.assertEqual(report.state({"http_attempts": 2}), "HTTP required")
        self.assertEqual(
            report.state({"browser_content_attempts": 1}), "browser required"
        )

    def test_prioritize_by_unique_observed_packages(self):
        evidence = {"source": "offline", "sha256": "hash"}
        static = dict(route="unresolved", symbol="static", packages=10, evidence=[])
        observed = dict(
            route="vm_review",
            symbol="observed",
            packages=1,
            evidence=[evidence, evidence],
        )
        self.scan["feature_requirements"]["targets"] = [static, observed]
        first, second = report.priorities(self.scan)
        self.assertEqual(
            (first["symbol"], first["observed"], second["observed"]), ("observed", 1, 0)
        )

    def test_report_escapes_guest_text_and_marks_provider_specific_risks(self):
        self.row["providers"][1]["name"] = "<script>bad()</script>"
        self.row["playback_probes"] = [
            dict(phase="streams", provider_index=1, browser_content_attempts=1)
        ]
        self.row["settings"] = dict(phase="settings", http_attempts=1)
        original = copy.deepcopy(self.scan)
        report.dashboard(self.folder, self.scan, [], [])
        html = (self.folder / "index.html").read_text()
        self.assertNotIn("<script>", html)
        self.assertIn("&lt;script&gt;", html)
        risks = json.loads((self.folder / "platform-risks.json").read_text())
        self.assertEqual(risks[0]["platforms"], ["tvos", "reference"])
        self.assertEqual(risks[1]["phase"], "settings")
        self.assertEqual(original, self.scan)
