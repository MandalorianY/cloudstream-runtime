"""Fetch reviewed public catalogs separately from network-disabled guest execution."""
import argparse
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from catalog_snapshot import snapshot
from compatibility_scan import archive_for, read_json

REPOSITORIES = {
    "eclipsia": "https://codefloe.com/eclipsia/cloudstream/raw/branch/main/repo.json",
    "phisher": "https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/builds/repo.json",
}


def verified(folder):
    catalog = read_json(folder / "catalog-index.json")
    rows = read_json(folder / "download-index.json")
    if not rows or len(rows) != len(catalog) or {r["url"] for r in rows} != set(catalog):
        raise ValueError("Incomplete catalog")
    for row in rows:
        entries = catalog[row["url"]]
        if row["status"] != "downloaded" or not entries or any(
            item.get("fileHash") != "sha256-" + row["sha256"] for item in entries
        ):
            raise ValueError("Missing or unverified download")
        if archive_for(row, folder, catalog).name != row["file"]:
            raise ValueError("Unexpected package filename")
    return {r["sha256"] for r in rows}


def summarize(expected, report):
    packages = report["packages"]
    if len(packages) != len(expected) or {p["sha256"] for p in packages} != expected:
        raise ValueError("Incomplete probe coverage")
    providers = sum(len(p.get("providers", [])) for p in packages)
    ready = sum(p["offline_verdict"] == "ready_for_live_test" for p in packages)
    errors = sum(bool(p.get("probe_error")) or p["offline_verdict"] == "probe_unavailable" for p in packages)
    return len(packages), providers, ready, errors


def scan(folder, probe):
    expected = verified(folder)
    with TemporaryDirectory() as work:
        report = Path(work) / "report.json"
        subprocess.run([sys.executable, Path(__file__).with_name("compatibility_scan.py"),
                        "--snapshot", folder, "--probe", probe, "--jobs", "2", "--output", report],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return summarize(expected, read_json(report))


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
            print(*scan(args.folder, args.probe))
    except Exception:
        # Never pass remote URLs, guest messages or raw scanner diagnostics to Actions.
        sys.exit("Catalog verification failed" if args.fetch else "Offline scanner failed")
