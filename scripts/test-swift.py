"""Run Swift Testing directly against the runtime sources in a disposable macOS harness."""

import shutil
import subprocess
from pathlib import Path
import tempfile

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as temporary:
    work = Path(temporary)
    (work / "Package.swift").write_text("""// swift-tools-version: 6.3
import PackageDescription
let package = Package(name: "HostChecks", platforms: [.macOS(.v26)],
    targets: [.testTarget(name: "HostTests")])
""")
    tests = work / "Tests/HostTests"
    tests.mkdir(parents=True)
    for folder in (
        "Hosts/Apple/Contracts",
        "Hosts/Apple/Cloudstream/Contracts",
        "Hosts/Apple/Execution/Isolated",
        "Hosts/Apple/Execution",
        "Hosts/Apple/Execution/InProcess",
        "Tests/Swift",
    ):
        for source in (root / folder).glob("*.swift"):
            shutil.copyfile(source, tests / source.name)
    subprocess.run(["xcrun", "swift", "test"], cwd=work, check=True)
