import json
import subprocess
import sys
import unittest
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools/Compatibility"))
import public_ci
from scanner.package import run_package


class PublicProbeTests(unittest.TestCase):
    def test_public_scan_keeps_dynamic_gates_and_private_errors(self):
        fixtures = Path(__file__).with_name("Fixtures")
        symbol = "Lapp/cloudstream/AbsentFixture;"

        def phase(name, **fields):
            return dict(
                phase=name, http_attempts=0, browser_content_attempts=0, **fields
            )

        with TemporaryDirectory() as work:
            folder = Path(work)
            packages = folder / "packages"
            packages.mkdir()
            probe = folder / "probe"
            probe.touch()
            catalog, downloads, by_role = {}, [], {}
            for role, name in (
                ("settings", "custom-settings.cs3"),
                ("missing", "catalog.cs3"),
                ("crash", "concurrent-lookup.cs3"),
            ):
                payload = (fixtures / name).read_bytes()
                fingerprint = sha256(payload).hexdigest()
                archive = packages / (fingerprint + ".cs3")
                archive.write_bytes(payload)
                url = "https://fixture.invalid/packages/" + name
                row = {
                    "status": "downloaded",
                    "sha256": fingerprint,
                    "file": archive.name,
                    "url": url,
                    "catalog_repo": "fixture",
                    "name": name,
                    "version": 1,
                }
                catalog[url] = [
                    {"fileHash": "sha256-" + fingerprint, "fileSize": len(payload)}
                ]
                downloads.append(row)
                by_role[role] = row
            (folder / "catalog-index.json").write_text(json.dumps(catalog))
            (folder / "download-index.json").write_text(json.dumps(downloads))

            def invoke(command, **_):
                mode, path, _, fingerprint = command[1:]
                self.assertEqual(sha256(path.read_bytes()).hexdigest(), fingerprint)
                if fingerprint == by_role["crash"]["sha256"]:
                    return subprocess.CompletedProcess(command, -9, "", "private error")
                response = {
                    "dependency_preflight": {"fixture": True}
                    if mode == "--compatibility-offline"
                    else {
                        "gaps": [
                            {
                                "symbol": symbol,
                                "kind": "class",
                                "scope": "package",
                                "instruction_references": 1,
                                "possible_features": ["playback"],
                            }
                        ],
                        "package_decode_errors": 0,
                        "shared_decode_errors": 0,
                    },
                    "phases": [phase("discover", output_count=1)],
                    "settings": phase("settings", status="opened"),
                    "providers": [{"index": 0, "name": "private provider"}],
                    "playback_probes": [
                        phase(p, provider_index=0) for p in ("details", "streams")
                    ],
                }
                response["phases"] += [
                    phase(p, provider_index=0) for p in ("home", "search")
                ]
                if fingerprint == by_role["missing"]["sha256"]:
                    response.update(
                        phases=[phase("discover", error="class not found: " + symbol)],
                        providers=[],
                        playback_probes=[],
                        settings={},
                    )
                return subprocess.CompletedProcess(command, 0, json.dumps(response), "")

            with patch("scanner.package.subprocess.run", side_effect=invoke) as child:
                report = public_ci.scan(folder, probe)
                self.assertEqual(child.call_count, len(downloads))
                self.assertTrue(
                    all(
                        call.args[0][1] == "--compatibility-observations"
                        for call in child.call_args_list
                    )
                )
                full = run_package(by_role["settings"], probe, folder, {}, [])
                self.assertEqual(child.call_args.args[0][1], "--compatibility-offline")
                self.assertEqual(full["dependency_preflight"], {"fixture": True})

            observed = {row["sha256"]: row for row in report}
            self.assertEqual(
                observed[by_role["settings"]["sha256"]]["direct_candidates"], [symbol]
            )
            self.assertIn(
                [None, "settings", "opened"],
                observed[by_role["settings"]["sha256"]]["phases"],
            )
            self.assertEqual(
                observed[by_role["missing"]["sha256"]]["missing"],
                [[None, "discover", symbol]],
            )
            self.assertEqual(
                observed[by_role["crash"]["sha256"]]["verdict"], "probe_unavailable"
            )
            self.assertEqual(
                observed[by_role["settings"]["sha256"]]["feature_candidates"],
                ["playback:class:" + symbol],
            )
            self.assertNotIn("private", json.dumps(report))

            (packages / by_role["settings"]["file"]).write_bytes(
                b"not the pinned package"
            )
            with patch("scanner.package.subprocess.run") as child:
                with self.assertRaisesRegex(
                    ValueError, "package size or digest mismatch"
                ):
                    public_ci.scan(folder, probe)
                child.assert_not_called()
