"""Public Apple source profiles and managed resource export."""

from pathlib import Path
import hashlib
import json
import runpy
import shutil
import re
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CLOUDSTREAM = ROOT / "Hosts/Apple/Cloudstream/host.json"


def sources(profile, manifest=CLOUDSTREAM):
    adapter = manifest.resolve().parent
    definition = json.loads(manifest.read_text())

    def swift(folder):
        return sorted((ROOT / folder).glob("*.swift"))

    def specified(key):
        return [adapter / path for path in definition[key]]

    base = swift("Hosts/Apple/Contracts") + swift("Hosts/Apple/Execution")
    if profile == "ios-isolated-helper":
        result = (
            base
            + swift("Hosts/Apple/Execution/Isolated")
            + swift("Hosts/Apple/Execution/Isolated/Helper")
            + specified("helperSources")
        )
    elif profile == "ios-isolated-client":
        result = (
            base
            + swift("Hosts/Apple/Browser")
            + swift("Hosts/Apple/Execution/Isolated")
            + swift("Hosts/Apple/Execution/Isolated/Client")
            + specified("clientSources")
        )
    elif profile == "apple-in-process":
        result = (
            base
            + swift("Hosts/Apple/Browser")
            + swift("Hosts/Apple/Execution/InProcess")
            + specified("clientSources")
            + specified("inProcessSources")
        )
    else:
        raise ValueError("Unknown Apple host profile: " + profile)
    for path in result:
        if (
            not path.resolve().is_relative_to(ROOT)
            or not path.is_file()
            or path.suffix != ".swift"
        ):
            raise ValueError("Invalid runtime source: " + str(path))
    if len({p.name for p in result}) != len(result):
        raise ValueError("Duplicate exported runtime source")
    return result


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sdk_resources():
    return runpy.run_path(str(ROOT / "scripts/sdk_inventory.py"))["verify"]()


def stage_files(files, destination, *, record=None, generated=False):
    """Retire only unmodified, previously exported files. Never adopt unrelated files."""
    destination.mkdir(parents=True, exist_ok=True)
    record = record or destination / ".runtime-resources.json"
    record.parent.mkdir(parents=True, exist_ok=True)
    if record.is_symlink():
        raise ValueError("Invalid export record")
    old = json.loads(record.read_text()) if record.exists() else {}
    if not isinstance(old, dict) or any(
        Path(n).name != n or not n or n.startswith(".") or "\\" in n for n in old
    ):
        raise ValueError("Invalid resource name")
    mapping = {p.name: p for p in files}
    if len(mapping) != len(files):
        raise ValueError("Duplicate exported filename")
    current = {name: digest(path) for name, path in mapping.items()}
    unchanged = set()
    for name in old.keys() | current.keys():
        target = destination / name
        if target.is_symlink():
            raise ValueError("Symlink in resource export: " + name)
        if not target.exists():
            continue
        existing = digest(target)
        if existing == current.get(name):
            unchanged.add(name)
        elif not generated and existing != old.get(name):
            raise ValueError("Unmanaged resource conflict: " + name)
    for name, path in mapping.items():
        if name not in unchanged:
            shutil.copy2(path, destination / name)
    for name in old.keys() - current.keys():
        target = destination / name
        if target.exists() and digest(target) == old[name]:
            target.unlink()
    if current != old:
        record.write_text(json.dumps(current, sort_keys=True))


def stage_fixtures(destination, *, record=None):
    verify = runpy.run_path(str(ROOT / "scripts/fixture_inventory.py"))["verify"]
    fixtures = ROOT / "Tests/Fixtures"
    # Verify all expected bytes before replacing or retiring existing exports.
    files = [fixtures / name for name in verify()]
    # The certificate is a Rust-only input. Do not copy it over consumer test data.
    files.extend(sorted(fixtures.glob("*-LICENSE.txt")))
    stage_files(files, destination, record=record)


def apple_tests():
    return sorted((ROOT / "Tests/Apple").glob("*.swift"))


def stage_apple_tests(destination, *, module, record):
    """Compile the shared helper suites against a consumer's signed test host."""
    if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", module):
        raise ValueError("Invalid consumer module")
    with tempfile.TemporaryDirectory() as folder:
        files = []
        for source in apple_tests():
            target = Path(folder) / source.name
            target.write_text(f"@testable import {module}\n" + source.read_text())
            files.append(target)
        stage_files(files, destination, record=record, generated=True)
