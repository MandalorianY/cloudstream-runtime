"""Generate checked-in bindings so Cargo and Swift builds share one ordered SDK."""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ADAPTER = ROOT / "Adapters/Cloudstream"


def check_files(folder, entries):
    names = [entry["name"] for entry in entries]
    if (
        not names
        or len(set(names)) != len(names)
        or any(not re.fullmatch(r"[a-z0-9-]+", n) for n in names)
    ):
        raise ValueError("Invalid SDK inventory")
    if {p.stem for p in folder.glob("*.dex")} - set(names):
        raise ValueError("Unexpected SDK library inventory")

    for item in entries:
        path = folder / (item["name"] + ".dex")
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink: {path.name}")
        if path.is_file():
            with path.open("rb") as source:
                if hashlib.file_digest(source, "sha256").hexdigest() == item["sha256"]:
                    continue
            problem = "SDK digest mismatch"
        else:
            problem = "Missing SDK binary"
        raise ValueError(f"{problem}: {path.name}. Run 'make sdk-build'.")


def inventory():
    entries = json.loads((ADAPTER / "SDK/inventory.json").read_text())
    folder = ROOT / "Resources/Cloudstream"
    check_files(folder, entries)
    return entries, folder


def verify(write=False):
    entries, folder = inventory()
    names = [entry["name"] for entry in entries]
    header = "// Generated from SDK/inventory.json by scripts/sdk_inventory.py.\n"
    rust = header + "pub const SDK_HASHES: &[&str] = &[\n"
    rust += "".join(f'    "{item["sha256"]}",\n' for item in entries) + "];\n"
    rust += "#[cfg(test)]\npub const BUNDLED_SDK: &[&[u8]] = &[\n"
    rust += (
        "".join(
            f"    include_bytes!({json.dumps('../../../Resources/Cloudstream/' + n + '.dex')}),\n"
            for n in names
        )
        + "];\n"
    )
    swift = "/" + header + "enum CS3Libraries {\n\tstatic let names = [\n"
    swift += ",\n".join(f'\t\t"{n}"' for n in names) + "\n\t]\n}\n"
    for path, content in [
        (ADAPTER / "src/bundled_sdk.rs", rust),
        (ROOT / "Hosts/Apple/Cloudstream/Contracts/CS3Libraries.swift", swift),
    ]:
        if write:
            path.write_text(content)
        elif path.read_text() != content:
            raise ValueError("Stale SDK binding; run python3 scripts/sdk_inventory.py")
    notices = json.loads((ADAPTER / "SDK/notices.json").read_text())
    files = sorted((ADAPTER / "SDK/Licenses").glob("*.txt")) + sorted(
        folder.glob("*-LICENSE.txt")
    )
    actual = {
        p.relative_to(ROOT).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in files
    }
    if actual != notices:
        raise ValueError(
            "SDK notices changed; review upstream licenses and SDK/notices.json"
        )
    return sorted([*folder.glob("*.dex"), *files])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--build",
        action="store_true",
        help="Build missing or invalid SDK from verified upstream JARs",
    )
    mode.add_argument(
        "--check",
        action="store_true",
        help="Verify SDK bytes, bindings and notices offline",
    )
    args = parser.parse_args()
    try:
        if args.build:
            from sdk_build import build

            build()
            print("SDK binaries verified.")
        else:
            verify(write=not args.check)
            if args.check:
                print("SDK binaries, bindings and notices verified.")
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
