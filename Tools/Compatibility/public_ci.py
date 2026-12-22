"""Fetch reviewed public catalogs separately from network-disabled guest execution."""

import argparse
import json
import sys
from contextlib import redirect_stderr, redirect_stdout
from hashlib import sha256
from os import devnull
from pathlib import Path

from catalog.public import REPOSITORIES as REPOSITORIES
from catalog.public import verified as verified
from catalog.snapshot import snapshot
from compatibility_scan import main as scan_packages
from reporting.audit import failures, phases, state
from reporting.review import candidate_keys
from scanner.preflight import direct_calls, preflight_error


def check_coverage(expected, report):
    packages = report["packages"]
    if len(packages) != len(expected) or {p["sha256"] for p in packages} != expected:
        raise ValueError("Incomplete probe coverage")


def observations(report):
    """Keep direct DEX references separate from observed VM failures."""
    return [observation(row) for row in report["packages"]]


def observation(row):
    candidates = direct_calls(row["dependency_preflight"])
    return {
        "sha256": row["sha256"],
        "verdict": "probe_unavailable"
        if row.get("probe_error") or preflight_error(row["dependency_preflight"])
        else row["offline_verdict"],
        **candidate_keys(candidates),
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
