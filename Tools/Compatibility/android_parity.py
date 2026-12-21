"""Compare a first-party DEX fixture on a selected Android device and dexvm."""

import argparse
import hashlib
import json
import secrets
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]


def observations(output):
    values = {}
    for line in output.splitlines():
        key, sep, value = line.partition("=")
        if not sep or not key or key in values:
            raise ValueError("invalid or duplicate probe observation")
        values[key] = value
    if not values:
        raise ValueError("no probe observations")
    return values


def compare(android, guest):
    left, right = observations(android), observations(guest)
    mismatches = sorted(
        k for k in left.keys() | right.keys() if left.get(k) != right.get(k)
    )
    return {"android": left, "dexvm": right, "mismatches": mismatches}


def run(*args, timeout=90):
    return subprocess.run(
        args, check=True, cwd=ROOT, timeout=timeout, text=True, stdout=subprocess.PIPE
    ).stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--sdk", required=True, type=Path)
    args = parser.parse_args()
    sdk = args.sdk.resolve()
    jar = sdk / "platforms/android-36/android.jar"
    adb = [sdk / "platform-tools/adb", "-s", args.serial]
    with TemporaryDirectory() as tmp:
        dex = Path(tmp) / "classes.dex"
        source = Path(__file__).with_name("FrameworkProbe.java")
        run("javac", "--release", "8", "-classpath", jar, "-d", tmp, source)
        run(
            sdk / "build-tools/36.0.0/d8",
            "--min-api",
            "26",
            "--lib",
            jar,
            "--output",
            tmp,
            Path(tmp) / "FrameworkProbe.class",
        )
        guest = run(
            "cargo",
            "run",
            "--quiet",
            "--locked",
            "-p",
            "cloudstream-runtime",
            "--example",
            "android_parity",
            "--",
            dex,
            timeout=900,
        )
        api = int(run(*adb, "shell", "getprop", "ro.build.version.sdk"))
        if api < 26:
            parser.error("device API 26 or higher required")
        remote = "/data/local/tmp/cloudstream-" + secrets.token_hex(12) + ".dex"
        try:
            run(*adb, "push", dex, remote)
            run(*adb, "shell", "chmod", "444", remote)
            android = run(*adb, "shell", "dalvikvm", "-cp", remote, "FrameworkProbe")
        finally:
            run(*adb, "shell", "rm", "-f", remote)
        report = compare(android, guest)
        report.update(api=api, dex_sha256=hashlib.sha256(dex.read_bytes()).hexdigest())
        print(json.dumps(report, indent=2, sort_keys=True))
        return int(bool(report["mismatches"]))


if __name__ == "__main__":
    raise SystemExit(main())
