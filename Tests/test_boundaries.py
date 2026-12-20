"""Negative checks proving the architectural gate detects dependency leaks."""

import importlib.util
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location(
    "runtime_boundaries", ROOT / "scripts/check-boundaries.py"
)
if SPEC is None or SPEC.loader is None:
    raise ImportError("Cannot load test module")
GATE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GATE)


class BoundaryTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.write("Cargo.toml", '[workspace]\nmembers = ["Core"]\n')
        for folder in ["Core", "Bridge", "Vendor/dexvm", "Adapters/Cloudstream"]:
            self.write(
                folder + "/Cargo.toml",
                '[package]\nname = "fixture"\nversion = "0.1.0"\n',
            )

    def write(self, relative, content):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)

    def assert_rejected(self, text):
        self.assertTrue(
            any(text in error for error in GATE.check(self.root)), GATE.check(self.root)
        )

    def test_valid_minimal_layout_and_repeat_checks_have_no_shared_state(self):
        self.assertEqual(GATE.check(self.root), [])
        self.write("Hosts/Apple/Execution/Isolated/Client/Leak.swift", "import SwiftUI\n")
        self.assert_rejected("detached from rendering")
        self.write("Hosts/Apple/Execution/Isolated/Client/Leak.swift", "import Foundation\n")
        self.assertEqual(GATE.check(self.root), [])

    def test_platform_selection_stays_out_of_portable_host_and_core(self):
        for name in (
            "Core/src/lib.rs",
            "Bridge/src/host.rs",
            "Adapters/Cloudstream/src/lib.rs",
        ):
            with self.subTest(name=name):
                self.write(name, '#[cfg(target_os = "ios")]\nfn run() {}\n')
                self.assert_rejected("platform selection belongs in a host binding")
                self.write(name, "")

    def test_tools_and_libraries_follow_runtime_boundaries(self):
        for name, source, error in (
            (
                "Tools/Probe/build.py",
                'CONSUMER = "Cloudstream/Data"\n',
                "depends on a consuming application checkout",
            ),
            (
                "Libraries/Media/Subtitles/Fake.swift",
                "import SwiftUI\n",
                "Swift exports belong under Hosts/Apple",
            ),
            (
                "Libraries/Media/Subtitles/src/lib.rs",
                '#[cfg(target_os = "ios")]\nfn run() {}\n',
                "platform selection belongs in a host binding",
            ),
            (
                "Libraries/Media/Subtitles/Cargo.toml",
                '[package]\nname = "fixture"\nversion = "0.1.0"\n'
                '[target.x86_64-apple-darwin.dependencies]\nfoo = "1"\n',
                "target-specific dependencies belong in a host binding",
            ),
        ):
            with self.subTest(name=name):
                self.write(name, source)
                self.assert_rejected(error)
                (self.root / name).unlink()

    def test_standalone_executes_runtime_probe_tests(self):
        spec = importlib.util.spec_from_file_location(
            "verify_standalone", ROOT / "scripts/verify-standalone.py"
        )
        self.assertIsNotNone(spec)
        assert spec is not None and spec.loader is not None
        verifier = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(verifier)
        with (
            patch.object(verifier.sys, "argv", ["verify-standalone.py"]),
            patch.object(verifier.shutil, "copytree"),
            patch.object(verifier.subprocess, "run") as subprocess_run,
            redirect_stdout(StringIO()),
        ):
            verifier.main()
        probe_tests = [
            call
            for call in subprocess_run.call_args_list
            if call.args[0]
            == [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cloudstream-runtime",
                "--bin",
                "runtime-probe",
            ]
        ]
        self.assertEqual(len(probe_tests), 1)
        self.assertEqual(probe_tests[0].kwargs["cwd"].name, "Runtime")
        self.assertTrue(probe_tests[0].kwargs["check"])

    def test_native_linkage_and_swift_stay_in_their_backends(self):
        for name, source, error in (
            (
                "Vendor/dexvm/src/vm/foo.rs",
                '#[link(name="Security", kind="framework")]',
                "native framework linkage",
            ),
            ("Contracts/Packets.swift", "import XPC", "Swift exports belong"),
            (
                "Hosts/Apple/Execution/Packets.swift",
                "import XPC",
                "isolated helper dependency",
            ),
        ):
            with self.subTest(name=name):
                self.write(name, source)
                self.assert_rejected(error)
                (self.root / name).unlink()

    def test_generic_host_cannot_reference_a_new_adapter_type(self):
        self.write("Hosts/Apple/Cloudstream/New.swift", "struct NewSDKHandler {}\n")
        self.write("Hosts/Apple/Execution/Isolated/Helper/Leak.swift", "let handler: NewSDKHandler\n")
        self.assert_rejected("generic host depends on an ecosystem")

    def test_generic_host_cannot_import_or_call_the_new_native_abi(self):
        self.write(
            "Hosts/Apple/Execution/Isolated/Client/Leak.swift",
            "import ExtensionRuntime\ner_runtime_abi_version()\n",
        )
        self.assert_rejected("native ABI calls belong")

    def test_system_registration_can_use_observation(self):
        self.write(
            "Hosts/Apple/Execution/Isolated/Client/RuntimeHelperDiscovery.swift",
            "import Observation\n",
        )
        self.assertEqual(GATE.check(self.root), [])

    def test_other_runtime_files_still_reject_observation(self):
        self.write(
            "Hosts/Apple/Execution/Isolated/Client/RuntimeHelperLauncher.swift", "import Observation\n"
        )
        self.assert_rejected("detached from rendering")

    def test_system_registration_still_rejects_rendering_and_persistence(self):
        for module in ("SwiftUI", "UIKit", "SwiftData", "Observation; import UIKit"):
            with self.subTest(module=module):
                self.write(
                    "Hosts/Apple/Execution/Isolated/Client/RuntimeHelperDiscovery.swift",
                    f"import {module}\n",
                )
                self.assert_rejected("detached from rendering")

    def test_scoped_ui_import_in_a_template_is_detected(self):
        self.write(
            "Hosts/Apple/Execution/Isolated/Helper/Entry.swift.template",
            "import struct SwiftUI.Text\n",
        )
        self.assert_rejected("detached from rendering")

    def test_multiline_embedded_resource_in_vendor_must_be_self_contained(self):
        self.write(
            "Vendor/dexvm/src/fixture.rs",
            'include_bytes!(\n "../../../../outside.dex"\n);\n',
        )
        self.assert_rejected("embedded resource is not self-contained")

    def test_product_source_check_only_defers_declared_generated_fixtures(self):
        source = "Core/src/reference.rs"
        fixture = "example.dex"
        self.write(source, 'include_bytes!("../../Tests/Fixtures/example.dex");\n')
        self.assert_rejected("embedded resource is not self-contained")
        self.assertEqual(GATE.check(self.root, [fixture]), [])
        self.write(source, 'include_bytes!("../../Tests/Fixtures/missing.dex");\n')
        self.assertTrue(GATE.check(self.root, [fixture]))
        self.write(source, 'include_bytes!("../../Tests/Fixtures/example.dex");\n')
        fixtures = self.root / "Tests/Fixtures"
        fixtures.mkdir(parents=True)
        (fixtures / fixture).symlink_to(self.root.parent / "elsewhere.dex")
        self.assertTrue(GATE.check(self.root, [fixture]))

    def test_global_native_registry_cannot_be_reintroduced(self):
        self.write("Vendor/dexvm/src/native.rs", "static GLOBAL_NATIVES: Registry;\n")
        self.assert_rejected("native registration must be owned by a context")

    def test_all_dependency_kinds_and_target_tables_follow_the_same_rule(self):
        for table in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "target.'cfg(unix)'.dependencies",
        ]:
            with self.subTest(table=table):
                self.write(
                    "Core/Cargo.toml",
                    '[package]\nname="core"\nversion="0.1.0"\n['
                    + table
                    + ']\nadapter={path="../Adapters/Cloudstream"}\n',
                )
                self.assert_rejected("core must not depend on adapters")

    def test_workspace_inherited_dependency_cannot_hide_a_core_back_edge(self):
        self.write(
            "Cargo.toml",
            '[workspace]\nmembers=["Core"]\n[workspace.dependencies]\nadapter={path="Adapters/Cloudstream"}\n',
        )
        self.write(
            "Core/Cargo.toml",
            '[package]\nname="core"\nversion="0.1.0"\n[dependencies]\nadapter={workspace=true}\n',
        )
        self.assert_rejected("core must not depend on adapters")

    def test_build_dependency_cannot_escape_the_checkout(self):
        self.write(
            "Bridge/Cargo.toml",
            '[package]\nname="bridge"\nversion="0.1.0"\n[build-dependencies]\napp={path="../../consumer"}\n',
        )
        self.assert_rejected("dependency escapes the runtime checkout")


if __name__ == "__main__":
    unittest.main()
