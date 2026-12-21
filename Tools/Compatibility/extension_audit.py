"""Make entry points for the standalone extension scanner."""

import argparse
import json
import os
import subprocess
import sys
from contextlib import redirect_stdout
from datetime import datetime, timezone
from http.client import HTTPException
from pathlib import Path
from tempfile import mkdtemp
from zipfile import BadZipFile

from catalog.artifacts import ROOT, archive_for, read_json, sanitize
from catalog.snapshot import snapshot
from compatibility_scan import main as scan_packages
from reporting.audit import cases, compare, dashboard


def build_probe():
    command = [
        "cargo",
        "build",
        "--locked",
        "-p",
        "cloudstream-runtime",
        "--bin",
        "runtime-probe",
        "--message-format=json-render-diagnostics",
    ]
    events = subprocess.check_output(command, cwd=ROOT, text=True)
    return next(
        e["executable"]
        for line in events.splitlines()
        if (e := json.loads(line)).get("executable")
        and e["target"]["name"] == "runtime-probe"
    )


def run(action, env, probe=None):
    jobs = int(env.get("JOBS") or 4)
    if not 1 <= jobs <= 8:
        raise ValueError("JOBS must be 1–8")
    key = {"scan": "REPO", "diagnose": "PACKAGE", "regression-check": "CASES"}[action]
    source = env.get(key)
    if not source:
        raise ValueError(f"{action} requires {key}")
    repair = action == "regression-check"
    previous = None
    if repair:
        previous = read_json(Path(source))
        if previous.get("schema") != 1 or not previous.get("cases"):
            raise ValueError("expected generated cases.json")
    elif env.get("BASELINE"):
        previous = cases(read_json(Path(env["BASELINE"])))
    if previous is not None and not previous["cases"]:
        raise ValueError("baseline contains no cases")
    if env.get("OUT"):
        folder = Path(env["OUT"]).resolve()
        folder.mkdir(parents=True, exist_ok=False)
    else:
        root = ROOT / "build/compatibility"
        root.mkdir(parents=True, exist_ok=True)
        folder = Path(
            mkdtemp(
                prefix=datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S-"), dir=root
            )
        )
    print("Output:", folder, flush=True)
    if repair:
        data = Path(source).resolve().parent / "snapshot"
        catalog = read_json(data / "catalog-index.json")
        results = read_json(data / "download-index.json")
        for entry in results:
            if entry["status"] == "downloaded":
                path = archive_for(entry, data, catalog)
                if path.name != entry["file"]:
                    raise ValueError("snapshot filename mismatch")
    else:
        data = folder / "snapshot"
        results = snapshot(data, jobs, **{key.lower(): source})
    failed = [
        f"Download {i}: {r.get('error', 'unavailable')}"
        for i, r in enumerate(results, 1)
        if r["status"] != "downloaded"
    ]
    if len(failed) == len(results):
        raise ValueError("no verified downloads; see snapshot/download-index.json")
    android = env.get("ANDROID_API_JAR")
    index = env.get("ANDROID_API_INDEX")
    with open(os.devnull, "w") as quiet, redirect_stdout(quiet):
        report = scan_packages(
            argv=[
                "--snapshot",
                str(data),
                "--probe",
                str(probe or build_probe()),
                "--jobs",
                str(jobs),
                "--output",
                str(folder / "scan.json"),
                *(["--android-api-jar", android] if android else []),
                *(["--android-api-index", index] if index else []),
            ],
            api_report=folder / "api.md",
            live_report=folder / "live.json",
        )
    issues = compare(previous, report, repair) if previous else []
    dashboard(folder, report, issues, failed, generate_cases=not repair)
    print(
        f"{len(report['packages'])} unique packages, {len(failed)} download failures, {len(issues)} regression failures"
    )
    print("Dashboard:", folder / "index.html")
    return int(
        bool(failed or issues or any(p.get("probe_error") for p in report["packages"]))
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["scan", "diagnose", "regression-check"])
    parser.add_argument("--probe", type=Path, help="Use a prebuilt runtime-probe")
    args = parser.parse_args()
    try:
        sys.exit(run(args.action, os.environ, args.probe))
    except (
        ValueError,
        KeyError,
        BadZipFile,
        HTTPException,
        OSError,
        subprocess.CalledProcessError,
    ) as error:
        sys.exit(sanitize(str(error)))
