from pathlib import Path
import runpy
import tempfile
import unittest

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
