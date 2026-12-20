"""Keep external actions pinned even when a workflow calls a local composite."""

import runpy
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
with patch.object(sys, "path", [str(SCRIPTS), *sys.path]):
    action_pin_problems = runpy.run_path(str(SCRIPTS / "check-repository.py"))[
        "action_pin_problems"
    ]


class ActionPinTests(unittest.TestCase):
    def test_external_pins_in_workflows_and_composites(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = [
                ".github/workflows/check.yml",
                ".github/actions/check/action.yml",
                ".github/actions/other/action.yaml",
            ]
            for name in paths:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(
                    f"steps:\n  - uses: actions/cache@{'0' * 40}\n"
                    "  - uses: ./.github/actions/local\n"
                    "  - uses: actions/checkout@v7\n"
                )
            self.assertCountEqual(
                action_pin_problems(root),
                [
                    f"{name}:4: pin the external action to a full commit SHA"
                    for name in paths
                ],
            )
