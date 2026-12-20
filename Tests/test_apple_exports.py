import hashlib
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

api = runpy.run_path(
    str(Path(__file__).resolve().parents[1] / "scripts/apple_exports.py")
)


class AppleExports(unittest.TestCase):
    def test_inventory_and_profiles(self):
        resources = api["sdk_resources"]()
        filenames = {p.name for p in resources}
        self.assertEqual(len(filenames), len(resources))
        self.assertTrue(
            {
                "Apache-2.0.txt",
                "Cryptography.txt",
                "NiceHttp.txt",
                "Cloudstream-SDK-LICENSE.txt",
                "Rhino-LICENSE.txt",
                "dexvm-LICENSE.txt",
                "jackson-core-NOTICE.txt",
                "jackson-databind-NOTICE.txt",
                "jackson-module-kotlin-NOTICE.txt",
            }
            <= filenames
        )
        names = {p.name for p in api["sources"]("apple-in-process")}
        self.assertIn("InProcessRuntimeClient.swift", names)
        self.assertIn("RuntimeHTTPBroker.swift", names)
        for profile, source in [
            ("ios-isolated-client", "IsolatedRuntimeClient.swift"),
            ("ios-isolated-helper", "RuntimeHelperHandler.swift"),
        ]:
            self.assertIn(
                source, {p.name for p in api["sources"](profile) if p.is_file()}
            )
        self.assertNotIn("IsolatedRuntimeClient.swift", names)
        for source in ("RuntimeHelperPackets.swift", "RuntimeMemoryBudget.swift"):
            self.assertNotIn(source, names)
            for profile in ("ios-isolated-client", "ios-isolated-helper"):
                self.assertIn(source, {p.name for p in api["sources"](profile)})
        self.assertNotIn("CloudstreamHelperExecution.swift", names)

    def test_callbacks_exported_only_with_native_execution(self):
        for profile in ("apple-in-process", "ios-isolated-helper", "ios-isolated-client"):
            with self.subTest(profile=profile):
                names = {p.name for p in api["sources"](profile) if p.is_file()}
                executes = profile != "ios-isolated-client"
                self.assertEqual("CloudstreamRuntimeExecution.swift" in names, executes)
                self.assertIn("RuntimeWire.swift", names)
                self.assertIn("RuntimeHostExecuting.swift", names)
                self.assertEqual("CS3CallbackExchange.swift" in names, executes)
                self.assertEqual("CS3ProgramCache.swift" in names, executes)

    def test_unchanged_export_reads_each_file_only_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            original = Path(tmp) / "fixture.dex"
            original.write_bytes(b"fixture")
            stage = api["stage_files"]
            stage([original], out)
            digest = Mock(wraps=api["digest"])
            with patch.dict(stage.__globals__, digest=digest):
                stage([original], out)
            self.assertEqual(digest.call_count, 2)

    def test_retire_managed_files_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            original = Path(tmp) / "old.dex"
            original.write_bytes(b"old")
            api["stage_files"]([original], out)
            consumer = out / "local.dex"
            consumer.write_bytes(b"local")
            api["stage_files"]([], out)
            self.assertFalse((out / original.name).exists())
            self.assertEqual(consumer.read_bytes(), b"local")
            original.rename(Path(tmp) / consumer.name)
            with self.assertRaises(ValueError):
                api["stage_files"]([Path(tmp) / consumer.name], out)
            self.assertEqual(consumer.read_bytes(), b"local")

    def test_fixture_export_does_not_replace_consumer_certificate(self):
        with tempfile.TemporaryDirectory() as tmp:
            certificate = Path(tmp) / "x509-certificate.pem"
            certificate.write_bytes(b"local")
            api["stage_fixtures"](Path(tmp))
            self.assertEqual(certificate.read_bytes(), b"local")

    def test_missing_fixture_preserves_previous_export(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "runtime"
            fixtures = root / "Tests/Fixtures"
            fixtures.mkdir(parents=True)
            package = fixtures / "reference.cs3"
            package.write_bytes(b"fixture")
            verify = runpy.run_path(str(api["ROOT"] / "scripts/fixture_inventory.py"))[
                "verify"
            ]
            digest = hashlib.sha256(package.read_bytes()).hexdigest()
            (fixtures / "packages.json").write_text(json.dumps([package.name]))
            (fixtures / ".built-fixtures.json").write_text(
                json.dumps(
                    {
                        "source": "synthetic",
                        "files": {package.name: digest},
                    }
                )
            )
            out = Path(tmp) / "out"
            stage_fixtures = api["stage_fixtures"]
            with (
                patch.dict(stage_fixtures.__globals__, {"ROOT": root}),
                patch.dict(
                    verify.__globals__,
                    {"FOLDER": fixtures, "source_key": lambda: "synthetic"},
                ),
                patch.object(runpy, "run_path", return_value={"verify": verify}),
            ):
                stage_fixtures(out)
                record = out / ".runtime-resources.json"
                previous = record.read_bytes()
                package.unlink()
                with self.assertRaisesRegex(ValueError, "make fixtures-build"):
                    stage_fixtures(out)
            self.assertEqual((out / package.name).read_bytes(), b"fixture")
            self.assertEqual(record.read_bytes(), previous)

    def test_bind_shared_suites_to_a_consumer_module(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "tests"
            record = Path(tmp) / "tests.json"
            api["stage_apple_tests"](out, module="Example_App", record=record)
            suite = out / "RuntimeHelperContractTests.swift"
            self.assertTrue(
                suite.read_text().startswith("@testable import Example_App\n")
            )
            with self.assertRaises(ValueError):
                api["stage_apple_tests"](out, module="invalid-name", record=record)
            api["stage_apple_tests"](out, module="SecondApp", record=record)
            self.assertTrue(
                suite.read_text().startswith("@testable import SecondApp\n")
            )
