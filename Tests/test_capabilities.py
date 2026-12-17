"""The advertised host vocabulary must cover the interpreter's wire commands."""

import json
from pathlib import Path
import re
import unittest
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
GROUPS = json.loads((ROOT / "Contracts/v1/capabilities.json").read_text())["groups"]


class CapabilityContract(unittest.TestCase):
    def test_wire_commands_are_documented(self):
        self.assertEqual(
            set(GROUPS),
            {"transport", "browser", "environment", "storage", "resources", "events"},
        )
        native = ROOT / "Vendor/dexvm/src/vm/native"
        for folder, commands in (
            (
                "android",
                GROUPS["browser"]["operations"]
                + GROUPS["environment"]["operations"]
                + GROUPS["transport"]["cookies"],
            ),
            ("okhttp", GROUPS["transport"]["websocket"]),
        ):
            observed = set()
            for source in (native / folder).rglob("*.rs"):
                observed.update(re.findall(r'"op"\s*:\s*"(\w+)"', source.read_text()))
            self.assertTrue(observed)
            self.assertEqual(observed - set(commands), set())

    def test_every_operation_has_a_result_and_all_references_resolve(self):
        folder = ROOT / "Adapters/Cloudstream/Contracts/v1"
        request, response = (
            json.loads((folder / f"{name}.schema.json").read_text())
            for name in ("request", "response")
        )
        for operation in request["properties"]["operation"]["enum"]:
            self.assertIn(operation, response["$defs"])
        broker = json.loads((ROOT / "Contracts/v1/broker.schema.json").read_text())
        for schema in request, response, broker:
            for ref in re.findall(r'"\$ref": "([^"]+)"', json.dumps(schema)):
                self.assertTrue(ref.startswith("#/$defs/"))
                self.assertIn(ref.split("/")[-1], schema["$defs"])
        for group, expected in {
            "browser": GROUPS["browser"]["operations"]
            + GROUPS["environment"]["operations"]
            + GROUPS["transport"]["cookies"],
            "websocket": GROUPS["transport"]["websocket"],
        }.items():
            choices = broker["$defs"][group]["oneOf"]
            self.assertCountEqual(
                [c["properties"]["op"]["const"] for c in choices], expected
            )

    def test_native_contract_is_current(self):
        subprocess.run(
            [sys.executable, str(ROOT / "scripts/generate-native.py"), "--check"],
            check=True,
        )
        spec = json.loads((ROOT / "Contracts/v1/native.json").read_text())
        bits = list(spec["services"].values())
        self.assertEqual(len(set(bits)), len(bits))
        self.assertTrue(all(b > 0 and not b & (b - 1) for b in bits))
        codes = list(spec["errors"].values())
        self.assertEqual(len(set(codes)), len(codes))
