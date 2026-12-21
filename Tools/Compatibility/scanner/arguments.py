"""Define the existing standalone and consumer-integrated command-line options."""

import argparse
from pathlib import Path

from catalog.artifacts import ROOT


def scanner_parser(
    description,
    live_evidence,
    build_root,
    public_observations,
    *,
    api_report,
    live_report,
):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument(
        "--snapshot",
        type=Path,
        required=True,
        help="Directory holding download-index.json, catalog-index.json and packages/",
    )
    parser.add_argument(
        "--probe", type=Path, default=ROOT / "target/debug/runtime-probe"
    )
    parser.add_argument(
        "--reuse-scan",
        type=Path,
        help="Reuse completed offline checks from a report with the same probe",
    )
    parser.add_argument(
        "--replay-dir",
        type=Path,
        help="Replay local <sha256>.json responses for matching packages, with no network fallback",
    )
    parser.add_argument(
        "--preflight-only",
        action="store_true",
        help="Check linkage without running guest code",
    )
    parser.add_argument(
        "--dependency-reference",
        action="append",
        default=[],
        metavar="COORDINATE=JAR",
        help="Match missing symbols to a local group:artifact:version JAR (repeatable)",
    )
    parser.add_argument(
        "--local-references",
        action="store_true",
        help="Find declarations in the installed Android SDK and local Gradle JARs/AARs, without loading code",
    )
    parser.add_argument(
        "--gradle-cache",
        type=Path,
        help="Override Gradle files-2.1 directory for --local-references",
    )
    parser.add_argument(
        "--android-reference",
        type=Path,
        help="Optional exact-package Android linkage scan JSON",
    )
    parser.add_argument(
        "--android-playback",
        type=Path,
        help="Require iOS playback for these observed Android samples",
    )
    parser.add_argument(
        "--android-api-index",
        type=Path,
        help="Generated framework index for the selected Android SDK jar",
    )
    parser.add_argument(
        "--android-api-jar",
        type=Path,
        help="Optional Android SDK android.jar for grouping inherited APIs",
    )
    parser.add_argument(
        "--maintained-source",
        type=str.lower,
        action="append",
        default=[],
        help="Only scan this verified non-archived owner/repository (repeatable)",
    )
    parser.add_argument(
        "--require-current-android",
        action="store_true",
        help="Exclude catalog-disabled packages and packages without current Android linkage",
    )
    parser.add_argument(
        "--simulator-report",
        type=Path,
        action="append",
        default=[],
        help="Saved simulator playback report from the consuming iOS app",
    )
    parser.add_argument(
        "--evidence",
        type=Path,
        action="append",
        default=[],
        help="Optional exact SHA-256 playback observations JSON",
    )
    parser.add_argument(
        "--iphone-report",
        type=Path,
        action="append",
        default=[],
        help="Optional native repository-compatibility.json copied from the physical iPhone",
    )
    parser.add_argument("--jobs", type=int, default=4, choices=range(1, 9))
    parser.add_argument("--limit", type=int, help="Limit packages for a smoke run")
    parser.set_defaults(
        write_api_report=api_report,
        write_live_matrix=live_report,
        live_matrix=None,
        device=None,
        derived_data=None,
        skip_live_build=False,
        strict_preflight=False,
        cases_only=False,
    )
    if live_evidence is not None:
        parser.add_argument(
            "--write-api-report",
            type=Path,
            help="Write a Markdown feature and missing API index",
        )
        parser.add_argument(
            "--write-live-matrix",
            type=Path,
            help="Export representative exact-package auto-sample cases; does not launch a device",
        )
        parser.add_argument(
            "--live-matrix",
            type=Path,
            help="Require native playback for JSON cases with sha256, extension and query",
        )
        parser.add_argument(
            "--device", help="Simulator UDID for --live-matrix or --android-playback"
        )
        parser.add_argument(
            "--derived-data",
            type=Path,
            default=(build_root or ROOT) / "Build/DerivedData",
        )
        parser.add_argument(
            "--skip-live-build",
            action="store_true",
            help="Reuse already-built simulator tests",
        )
        parser.add_argument(
            "--strict-preflight",
            action="store_true",
            help="Stop before native tests on direct candidate APIs or incomplete scans",
        )
        parser.add_argument(
            "--cases-only",
            action="store_true",
            help="Scan only packages named in playback cases",
        )
    parser.add_argument("--output", type=Path, required=not public_observations)
    return parser
