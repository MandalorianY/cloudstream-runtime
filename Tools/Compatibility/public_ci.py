"""Fetch reviewed public catalogs separately from network-disabled guest execution."""

import argparse
import json
import sys
from contextlib import redirect_stderr, redirect_stdout
from hashlib import sha256
from os import devnull
from pathlib import Path

from catalog_snapshot import snapshot
from compatibility_scan import archive_for, read_json
from compatibility_scan import main as scan_packages
from extension_report import failures, phases, state

REPOSITORIES = {
    "cs-karma": "https://raw.githubusercontent.com/Kraptor123/Cs-Karma/master/repo.json",
    "phisher98": "https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/builds/repo.json",
}


def verified(folder):
    catalog = read_json(folder / "catalog-index.json")
    rows = read_json(folder / "download-index.json")
    if (
        not rows
        or len(rows) != len(catalog)
        or {r["url"] for r in rows} != set(catalog)
    ):
        raise ValueError("Incomplete catalog")
    for row in rows:
        entries = catalog[row["url"]]
        if (
            row["status"] != "downloaded"
            or not entries
            or any(
                item.get("fileHash") != "sha256-" + row["sha256"] for item in entries
            )
        ):
            raise ValueError("Missing or unverified download")
        if archive_for(row, folder, catalog).name != row["file"]:
            raise ValueError("Unexpected package filename")
    return {r["sha256"] for r in rows}


def check_coverage(expected, report):
    packages = report["packages"]
    if len(packages) != len(expected) or {p["sha256"] for p in packages} != expected:
        raise ValueError("Incomplete probe coverage")


def observations(report):
    """Emit only offline evidence. Never export guest strings as provider names."""
    return [
        {
            "sha256": row["sha256"],
            "verdict": "probe_unavailable"
            if row.get("probe_error")
            else row["offline_verdict"],
            "providers": [
                sha256(p["name"].encode()).hexdigest() for p in row.get("providers", [])
            ],
            "phases": [
                [index, phase, state(item)]
                for (index, phase), item in phases(row).items()
            ],
            "missing": [
                [gap.get("provider_index"), gap["phase"], gap["symbol"]]
                for gap in failures(row)
            ],
        }
        for row in report["packages"]
    ]


def scan(folder, probe):
    expected = verified(folder)
    with open(devnull, "w") as quiet, redirect_stdout(quiet), redirect_stderr(quiet):
        try:
            data = scan_packages(
                argv=["--snapshot", str(folder), "--probe", str(probe), "--jobs", "2"],
                public_observations=True,
            )
        except SystemExit as error:
            raise ValueError("Offline scanner failed") from error
    check_coverage(expected, data)
    return observations(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--fetch", choices=REPOSITORIES)
    mode.add_argument("--probe", type=Path)
    args = parser.parse_args()
    try:
        if args.fetch:
            snapshot(args.folder, 4, repo=REPOSITORIES[args.fetch])
            print(len(verified(args.folder)), "unique packages verified")
        else:
            print(json.dumps(scan(args.folder, args.probe)))
    except Exception:  # noqa: BLE001 - prevent guest-controlled diagnostics in public logs
        # Never pass remote URLs, guest messages or raw scanner diagnostics to Actions.
        sys.exit(
            "Catalog verification failed" if args.fetch else "Offline scanner failed"
        )
