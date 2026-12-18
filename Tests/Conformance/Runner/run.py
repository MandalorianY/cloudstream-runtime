"""Offline conformance. Never count an absent, renamed or ignored test as a pass."""

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

import matrix

ROOT = Path(__file__).resolve().parents[1]


def load(path):
    return json.loads((ROOT / path).read_text())


def shared(cases):
    names = sorted({name for group in cases.values() for name in group})
    result = subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "--workspace",
            "--lib",
            "--no-fail-fast",
            "--",
            "--exact",
            "--test-threads=2",
            *names,
        ],
        cwd=ROOT.parents[1],
        stdout=subprocess.PIPE,
        text=True,
    )
    passed = set(re.findall(r"^test (\S+) \.\.\. ok$", result.stdout, re.M))
    if result.returncode:
        print(result.stdout, file=sys.stderr)
    groups = {}
    for group, tests in cases.items():
        missing = sorted(set(tests) - passed)
        groups[group] = "failed" if missing else "passed"
        print(f"{group}:", "failed: " + ", ".join(missing) if missing else "passed")
    return groups, result.returncode or passed != set(names), {}


def external(command):
    fixtures = load("Fixtures/host.json")
    fixtures["http"] = load("Fixtures/network.json")
    expected = load("Expected/host.json")
    expected["http"] = load("Expected/network.json")
    archive = ROOT.parents[1] / fixtures["package"]["archive"]
    with archive.open("rb") as stream:
        expected["package"]["fingerprint"] = hashlib.file_digest(
            stream, "sha256"
        ).hexdigest()
    if set(expected) != set(fixtures) or set(expected) != set(
        load("Scenarios/cases.json")
    ):
        sys.exit("Incomplete scenario inventory")
    result = subprocess.run(
        command,
        cwd=ROOT.parents[1],
        input=json.dumps(fixtures),
        capture_output=True,
        text=True,
        timeout=120,
    )
    if result.returncode:
        sys.exit(result.stderr or "Host failed")
    actual = json.loads(result.stdout)
    groups = {}
    for group, want in expected.items():
        if group not in actual:
            print(f"{group}: unsupported")
            groups[group] = "unsupported"
        elif json.dumps(actual[group], sort_keys=True) != json.dumps(
            want, sort_keys=True
        ):
            print(f"{group}: failed (expected {want!r}, got {actual[group]!r})")
            groups[group] = "failed"
        else:
            print(f"{group}: passed")
            groups[group] = "passed"
    return (
        groups,
        any(v != "passed" for v in groups.values()),
        actual.get("capabilities", {}),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", nargs="+", help="Host probe executable and arguments")
    parser.add_argument("--platform", help="Profile measured by the host probe")
    parser.add_argument("--scan", type=Path, help="Compatibility scan JSON")
    parser.add_argument(
        "--evidence", type=Path, help="Native measurements keyed by platform"
    )
    parser.add_argument(
        "--require-evidence",
        action="store_true",
        help="Require measurements for mandatory capabilities",
    )
    parser.add_argument(
        "--baseline", type=Path, help="Previous report or platform manifest"
    )
    parser.add_argument(
        "--output", type=Path, default=ROOT.parents[1] / "build/conformance"
    )
    args = parser.parse_args()
    manifest = load("platforms.json")
    rows = matrix.declarations(manifest)
    if args.platform and (not args.host or args.platform not in rows):
        parser.error("--platform requires --host and a known platform profile")
    errors = []
    groups, failed, observations = (
        external(args.host) if args.host else shared(load("Scenarios/cases.json"))
    )
    if failed:
        errors.append("Offline conformance failed")
    if args.platform:
        matrix.observe(rows, args.platform, observations)
    elif observations:
        parser.error("Host capability observations require --platform")
    if args.platform != "reference":
        reference = subprocess.run(
            [
                "cargo",
                "run",
                "--locked",
                "-p",
                "cloudstream-runtime",
                "--example",
                "reference",
            ],
            cwd=ROOT.parents[1],
        )
        matrix.observe(
            rows,
            "reference",
            {
                name: dict(
                    status="failed" if reference.returncode else "passed",
                    evidence="Offline reference executable: fixture invocation batch",
                )
                for name in ("dex", "in_process")
            },
        )
    if args.evidence:
        for host, measurements in json.loads(args.evidence.read_text()).items():
            matrix.observe(rows, host, measurements)
    for host, cells in rows.items():
        errors.extend(
            f"{host}/{name}: failed"
            for name, cell in cells.items()
            if cell["status"] == "failed"
        )
    if args.require_evidence:
        errors.extend(matrix.missing_evidence(manifest, rows))
    if args.baseline:
        previous = json.loads(args.baseline.read_text())
        baseline = (
            previous["results"]
            if "results" in previous
            else matrix.declarations(previous)
        )
        errors.extend(matrix.regressions(baseline, rows))
    risks = (
        matrix.extension_gaps(json.loads(args.scan.read_text()), rows)
        if args.scan
        else None
    )
    report = dict(
        manifest=manifest,
        results=rows,
        errors=errors,
        groups=groups,
        risks=risks,
        scope=args.platform or ("external probe" if args.host else "shared Rust"),
    )
    matrix.write(report, args.output)
    print("Capability reports:", args.output)
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
