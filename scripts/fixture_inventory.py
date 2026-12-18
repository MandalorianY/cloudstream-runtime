"""Install or verify the pinned binary test fixtures without tracking them in Git."""

import argparse
import json
from pathlib import Path
import re
import runpy

ROOT = Path(__file__).resolve().parents[1]
check_files = runpy.run_path(str(ROOT / "scripts/sdk_inventory.py"))["check_files"]
FOLDER = ROOT / "Tests/Fixtures"
REVISION = "35b6f30b013ecf1c19397049ded4b2a56ff3e8af"
BASE_URL = f"https://raw.githubusercontent.com/MandalorianY/cloudstream-runtime/{REVISION}/Tests/Fixtures"
SUFFIXES = (".apk", ".cs3", ".dex")


def verify(*, fetch=False):
    inventory = json.loads((FOLDER / "packages.json").read_text())
    if not isinstance(inventory, dict) or not inventory:
        raise ValueError("Invalid fixture inventory")
    groups = {}
    for filename, digest in inventory.items():
        name = Path(filename)
        if (
            filename != name.name
            or name.suffix not in SUFFIXES
            or not isinstance(digest, str)
            or not re.fullmatch(r"[a-f0-9]{64}", digest)
        ):
            raise ValueError("Invalid fixture inventory")
        groups.setdefault(name.suffix, []).append({"name": name.stem, "sha256": digest})
    for suffix, entries in groups.items():
        check_files(
            FOLDER,
            entries,
            fetch=fetch,
            base_url=BASE_URL,
            suffix=suffix,
            fetch_target="fixtures-fetch",
        )
    return inventory


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument(
        "--fetch", action="store_true", help="Fetch missing or invalid fixtures"
    )
    mode.add_argument(
        "--check", action="store_true", help="Verify fixture bytes offline"
    )
    try:
        verify(fetch=parser.parse_args().fetch)
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
    print("Test fixtures verified.")
