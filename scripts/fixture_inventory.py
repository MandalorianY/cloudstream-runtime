"""Build and verify first-party fixtures from the reviewed checkout."""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FOLDER = ROOT / "Tests/Fixtures"
STAMP = ".built-fixtures.json"
SUFFIXES = {".apk", ".cs3", ".dex"}
BUILDERS = (
    ("build-core-fixtures.sh",),
    ("build-settings-fixture.sh",),
    ("build-custom-settings-fixture.sh",),
    ("build-isolation-fixture.sh",),
    ("build-isolation-fixture.sh", "--concurrency"),
    ("build-isolation-fixture.sh", "--catalog"),
    ("build-security-fixtures.sh",),
)


def fixture_names():
    entries = json.loads((FOLDER / "packages.json").read_text())
    if (
        not isinstance(entries, list)
        or not entries
        or any(
            not isinstance(name, str)
            or not re.fullmatch(r"[a-z0-9][a-z0-9.-]*", name)
            or Path(name).suffix not in SUFFIXES
            for name in entries
        )
        or len(entries) != len(set(entries))
    ):
        raise ValueError("Invalid fixture inventory")
    return entries


def source_files():
    return sorted(
        {
            FOLDER / "packages.json",
            ROOT / "scripts/android_sdk.py",
            ROOT / "scripts/fixture_inventory.py",
            *(ROOT / "scripts" / command[0] for command in BUILDERS),
            *(path for path in (ROOT / "Tests/Sources").rglob("*") if path.is_file()),
        }
    )


def digest(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Missing or unsafe fixture input: {path.name}")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def source_key():
    files = {path.relative_to(ROOT).as_posix(): digest(path) for path in source_files()}
    return hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()


def verify():
    names = fixture_names()
    try:
        stamp = FOLDER / STAMP
        if stamp.is_symlink():
            raise ValueError("Invalid fixture receipt")
        receipt = json.loads(stamp.read_text())
        if not isinstance(receipt, dict) or receipt.get("source") != source_key():
            raise ValueError("Fixture sources have changed")
        expected = receipt.get("files")
        if not isinstance(expected, dict) or set(expected) != set(names):
            raise ValueError("Fixture inventory changed")
        for name in names:
            if digest(FOLDER / name) != expected[name]:
                raise ValueError(f"Fixture checksum changed: {name}")
    except (OSError, ValueError) as error:
        raise ValueError(f"{error}. Run 'make fixtures-build'.") from None
    return expected


def build():
    try:
        return verify()
    except ValueError:
        pass

    names = fixture_names()
    key = source_key()
    # Existing builders write relative to their checkout; a failed invocation
    # should leave the last complete bundle alone.
    with tempfile.TemporaryDirectory(prefix=".fixtures-", dir=FOLDER) as temp:
        output = Path(temp)
        for source in source_files():
            target = output / source.relative_to(ROOT)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
        for script, *args in BUILDERS:
            subprocess.run(
                ["bash", str(output / "scripts" / script), *args], check=True
            )

        generated = output / "Tests/Fixtures"
        actual = {file.name for file in generated.iterdir() if file.suffix in SUFFIXES}
        if actual != set(names):
            raise ValueError(
                f"Fixture outputs differ from inventory: {sorted(actual ^ set(names))}"
            )
        if source_key() != key:
            raise ValueError("Fixture sources changed during the build; run it again")
        files = {name: digest(generated / name) for name in names}
        stamp = output / STAMP
        stamp.write_text(
            json.dumps({"source": key, "files": files}, sort_keys=True) + "\n"
        )
        for name in names:
            os.replace(generated / name, FOLDER / name)
        os.replace(stamp, FOLDER / STAMP)
    return verify()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument(
        "--build", action="store_true", help="Build missing or stale fixtures"
    )
    mode.add_argument(
        "--check", action="store_true", help="Verify fixture bytes offline"
    )
    try:
        build() if parser.parse_args().build else verify()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
    print("Test fixtures verified.")
