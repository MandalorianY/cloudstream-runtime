#!/usr/bin/env python3
"""The system-discovery observation exception must not admit rendering dependencies."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location('runtime_boundaries', Path(__file__).with_name('check-boundaries.py'))
GATE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GATE)


class SystemDiscoveryBoundaries(unittest.TestCase):
    def errors(self, name, module):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'Cargo.toml').write_text('[workspace]\nmembers = []\n')
            target = root / 'Hosts/Apple/iOS/Client' / name
            target.parent.mkdir(parents=True)
            target.write_text('import ' + module + '\n')
            return GATE.check(root)

    def test_system_registration_can_use_observation(self):
        self.assertEqual(self.errors('RuntimeHelperDiscovery.swift', 'Observation'), [])

    def test_other_runtime_files_still_reject_observation(self):
        self.assertTrue(self.errors('RuntimeHelperLauncher.swift', 'Observation'))

    def test_system_registration_still_rejects_rendering_and_persistence(self):
        for module in ['SwiftUI', 'UIKit', 'SwiftData', 'Observation; import UIKit']:
            with self.subTest(module=module):
                self.assertTrue(self.errors('RuntimeHelperDiscovery.swift', module))


if __name__ == '__main__':
    unittest.main()
