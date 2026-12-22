#!/usr/bin/env python3
"""Check DEX linkage, offline startup and optional native extension playback."""

import json
import shutil
import subprocess as subprocess
import sys
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import BadZipFile

from catalog.artifacts import DESCRIPTOR as DESCRIPTOR
from catalog.artifacts import PACKAGE_LIMIT as PACKAGE_LIMIT
from catalog.artifacts import ROOT as ROOT
from catalog.artifacts import TOKEN as TOKEN
from catalog.artifacts import URL as URL
from catalog.artifacts import archive_for as archive_for
from catalog.artifacts import manifest_plugin_class as manifest_plugin_class
from catalog.artifacts import read_json as read_json
from catalog.artifacts import sanitize as sanitize
from catalog.artifacts import sha256 as sha256
from catalog.artifacts import source_id as source_id
from catalog.artifacts import valid_digest as valid_digest
from catalog.artifacts import write_report as write_report
from evidence.observations import CATALOG_STATES as CATALOG_STATES
from evidence.observations import OBSERVED_OUTCOMES as OBSERVED_OUTCOMES
from evidence.observations import PARITY_MEDIA as PARITY_MEDIA
from evidence.observations import evidence_index as evidence_index
from evidence.observations import live_result as live_result
from evidence.observations import (
    native_playback_assessment as native_playback_assessment,
)
from evidence.observations import native_report_evidence as native_report_evidence
from evidence.observations import observation_time as observation_time
from evidence.observations import observed_gap as observed_gap
from evidence.observations import playback_gap as playback_gap
from evidence.observations import playback_record as playback_record
from evidence.observations import protected_rendering as protected_rendering
from evidence.observations import protected_signals as protected_signals
from evidence.observations import required_feature_failure as required_feature_failure
from evidence.observations import runtime_outcome as runtime_outcome
from evidence.observations import title_key as title_key
from evidence.parity import android_playback_cases as android_playback_cases
from evidence.parity import catalog_parity as catalog_parity
from evidence.parity import matching_protected_render as matching_protected_render
from evidence.parity import playback_parity as playback_parity
from reporting.priorities import TRIAGE_HINTS as TRIAGE_HINTS
from reporting.priorities import native_triage as native_triage
from reporting.priorities import playback_triage as playback_triage
from reporting.priorities import summarize as summarize
from reporting.priorities import summarize_preflight as summarize_preflight
from reporting.priorities import summarize_triage as summarize_triage
from scanner.arguments import scanner_parser
from evidence.linkage import BLOCKERS as BLOCKERS
from evidence.linkage import PHASES as PHASES
from evidence.linkage import PRIMITIVE_ARRAY_CAST as PRIMITIVE_ARRAY_CAST
from evidence.linkage import PRIMITIVE_DESCRIPTORS as PRIMITIVE_DESCRIPTORS
from evidence.linkage import collect_probe_gaps as collect_probe_gaps
from evidence.linkage import deadline_interrupted as deadline_interrupted
from evidence.linkage import extract_gap as extract_gap
from evidence.linkage import metadata_reference as metadata_reference
from evidence.linkage import owner_decision as owner_decision
from evidence.linkage import probe_gap as probe_gap
from evidence.linkage import retryable as retryable
from evidence.linkage import reusable_phases as reusable_phases
from evidence.linkage import valid_probes as valid_probes
from evidence.linkage import verdict as verdict
from scanner.package import run_package as run_package
from scanner.package import scope_packages as scope_packages
from scanner.preflight import before_live as before_live
from scanner.preflight import cached_instructions as cached_instructions
from scanner.preflight import cipher_requirements as cipher_requirements
from scanner.preflight import direct_calls as direct_calls
from scanner.preflight import feature_coverage as feature_coverage
from scanner.preflight import feature_risks as feature_risks
from scanner.preflight import preflight_error as preflight_error
from scanner.preflight import preflight_review as preflight_review
from scanner.preflight import save_instructions as save_instructions


def main(
    live_evidence=None,
    *,
    build_root=None,
    argv=None,
    public_observations=False,
    api_report=None,
    live_report=None,
):
    from reporting.feature_requirements import feature_requirements
    from scanner.dependency_references import DependencyReferences, reference_argument
    from scanner.local_references import LocalDeclarations, installed_android

    parser = scanner_parser(
        __doc__,
        live_evidence,
        build_root,
        public_observations,
        api_report=api_report,
        live_report=live_report,
    )
    args = parser.parse_args(argv)
    if public_observations and (
        args.device
        or args.live_matrix
        or args.preflight_only
        or args.replay_dir
        or args.reuse_scan
    ):
        parser.error("Public observations require a fresh offline scan")
    outputs = [
        path.resolve()
        for path in (args.output, args.write_live_matrix, args.write_api_report)
        if path
    ]
    if len(set(outputs)) < len(outputs):
        parser.error(
            "Use separate paths for the JSON report, API index and live matrix"
        )
    if args.write_live_matrix:
        if args.preflight_only or args.device:
            parser.error(
                "--write-live-matrix requires offline execution and a separate output path"
            )
    if args.gradle_cache and not args.local_references:
        parser.error("--gradle-cache requires --local-references")
    cache = None
    if args.local_references:
        cache = args.gradle_cache or Path.home() / ".gradle/caches/modules-2/files-2.1"
        if not cache.is_dir():
            parser.error(f"Gradle cache missing: {cache}")
    try:
        coordinates = [reference_argument(value) for value in args.dependency_reference]
        if len({coordinate for coordinate, _ in coordinates}) != len(coordinates):
            raise ValueError("duplicate dependency reference coordinate")
        references = DependencyReferences(coordinates)
    except (OSError, ValueError, BadZipFile) as error:
        parser.error(str(error))
    if args.replay_dir and (
        not args.replay_dir.is_dir()
        or args.preflight_only
        or args.device
        or args.live_matrix
    ):
        parser.error("--replay-dir requires a directory and an offline execution scan")
    if args.preflight_only and (args.device or args.live_matrix):
        parser.error("--preflight-only cannot run a live device playback matrix")
    snapshot = args.snapshot.resolve()
    catalogs = read_json(snapshot / "catalog-index.json")
    archive_rows = read_json(snapshot / "download-index.json")
    static = {}
    if args.android_reference:
        static = {
            row["sha256"]: row for row in read_json(args.android_reference)["packages"]
        }
    if args.android_api_jar is not None and not args.android_api_jar.is_file():
        parser.error("--android-api-jar requires an existing jar")
    if args.android_api_index and (
        not args.android_api_jar or not args.android_api_index.is_file()
    ):
        parser.error(
            "--android-api-index requires an existing index and --android-api-jar"
        )
    if args.require_current_android and not args.android_reference:
        parser.error("--require-current-android requires --android-reference")
    evidence = evidence_index(args.evidence, args.iphone_report, args.simulator_report)
    listings = (
        {**listing, **row, "catalog_status": listing.get("status")}
        for row in archive_rows
        if row["status"] == "downloaded"
        for listing in catalogs[row["url"]]
    )
    selected, excluded = scope_packages(
        listings,
        static,
        set(args.maintained_source),
        args.require_current_android,
    )
    if args.limit is not None:
        if args.limit < 1:
            parser.error("--limit must be positive")
        selected = selected[: args.limit]
    if not selected:
        parser.error("snapshot contains no downloaded packages")

    if args.live_matrix and not args.device:
        parser.error("--live-matrix requires --device")
    if args.device and not (args.live_matrix or args.android_playback):
        parser.error("--device requires --live-matrix or --android-playback")
    try:
        android_cases = (
            android_playback_cases(args.android_playback)
            if args.android_playback
            else []
        )
        live_cases = read_json(args.live_matrix) if args.live_matrix else []
        if args.live_matrix and (not isinstance(live_cases, list) or not live_cases):
            raise ValueError("Live playback requires a nonempty array of cases")
        selected_hashes = {row["sha256"] for row in selected}
        for case in live_cases:
            if (
                not isinstance(case, dict)
                or not all(
                    isinstance(case.get(key), str) and case[key].strip()
                    for key in ("sha256", "extension")
                )
                or case.get("media", "both") not in PARITY_MEDIA
            ):
                raise ValueError(
                    "Each live case requires sha256, extension and valid optional media"
                )
            if case.get("auto_sample") is True:
                if any(
                    case.get(field) is not None
                    for field in ("query", "title", "episode")
                ):
                    raise ValueError(
                        "An auto_sample case chooses its own query, title and episode"
                    )
            elif (
                "auto_sample" in case
                and case["auto_sample"] is not False
                or not isinstance(case.get("query"), str)
                or not case["query"].strip()
            ):
                raise ValueError("Each live case requires query or auto_sample: true")
            if case["sha256"] not in selected_hashes:
                raise ValueError(
                    f"Live case references a package outside the selected snapshot: {case['sha256']}"
                )
            if not isinstance(case.get("open_settings", False), bool):
                raise ValueError("open_settings must be boolean")
            if "settings_plan" in case and (
                not isinstance(case["settings_plan"], list) or not case["settings_plan"]
            ):
                raise ValueError(
                    "A live case settings_plan must contain action and reopen steps"
                )
            if any(
                case.get(feature + "_status", "unverified") not in CATALOG_STATES
                for feature in ("home", "search")
            ):
                raise ValueError("Invalid live case Home or Search result")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    if args.cases_only:
        case_hashes = {case["sha256"] for case in live_cases + android_cases}
        selected = [row for row in selected if row["sha256"] in case_hashes]
        if not selected:
            parser.error(
                "--cases-only requires playback cases in the selected snapshot"
            )
        selected_hashes = {row["sha256"] for row in selected}
    if args.device and not args.live_matrix:
        live_cases = [
            {
                **case,
                "query": case.get("query", case["title"]),
                "automatic_playback": True,
            }
            for case in android_cases
            if case["sha256"] in selected_hashes
            and case.get("result", "passed") == "passed"
        ]
    live = []
    if live_cases:
        if live_evidence is None:
            parser.error("Live cases require a live evidence callback")
        before_live(
            selected,
            live_cases,
            snapshot,
            args.probe,
            args.jobs,
            args.output.with_name(args.output.stem + ".preflight.json"),
            args.strict_preflight,
        )
        live = live_evidence(
            live_cases,
            selected,
            args.device,
            args.derived_data.resolve(),
            args.output,
            args.skip_live_build,
            snapshot,
        )
    for attempt in live:
        if attempt.get("evidence"):
            records = evidence[attempt["sha256"]]
            records.insert(0, attempt["evidence"])
            records.sort(key=observation_time, reverse=True)

    rows = []
    with TemporaryDirectory(prefix="cloudstream-compatibility-") as directory:
        probe = Path(directory) / "runtime-probe"
        shutil.copy2(args.probe, probe)
        probe_digest = sha256(probe)
        cached = {}
        if args.reuse_scan:
            previous = read_json(args.reuse_scan)
            if (
                previous.get("schema_version") == 1
                and previous.get("probe_sha256") == probe_digest
            ):
                cached = {
                    row["sha256"]: row
                    for row in previous["packages"]
                    if (
                        "gaps" in row.get("dependency_preflight", {})
                        if args.preflight_only
                        else reusable_phases(row)
                    )
                }
            else:
                print(
                    "Offline cache uses a different probe or report version. Running fresh checks.",
                    file=sys.stderr,
                )
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            jobs = pool.map(
                lambda row: run_package(
                    row,
                    probe,
                    snapshot,
                    static,
                    evidence.get(row["sha256"], []),
                    cached.get(row["sha256"]),
                    args.preflight_only,
                    args.replay_dir,
                    public_observations=public_observations,
                ),
                selected,
            )
            for i, row in enumerate(jobs, 1):
                rows.append(row)
                if i % 100 == 0:
                    print(
                        f"{i}/{len(selected)} packages checked",
                        file=sys.stderr,
                        flush=True,
                    )
        retry = []
        if args.jobs > 1 and sum(not row["offline_reused"] for row in rows) > 1:
            retry = [
                (index, meta)
                for index, (meta, row) in enumerate(zip(selected, rows))
                if retryable(row)
            ]
        if retry:
            print(
                f"Retrying {len(retry)} timed-out probes serially",
                file=sys.stderr,
                flush=True,
            )
            for index, meta in retry:
                row = rows[index]
                rows[index] = run_package(
                    meta,
                    probe,
                    snapshot,
                    static,
                    evidence.get(row["sha256"], []),
                    preflight_only=args.preflight_only,
                    replay_dir=args.replay_dir,
                    public_observations=public_observations,
                )
    if public_observations:
        return {"packages": rows}
    parity_rows = rows
    if args.device and android_cases:
        fresh_evidence = defaultdict(list)
        for attempt in live:
            if attempt.get("evidence"):
                fresh_evidence[attempt["sha256"]].append(attempt["evidence"])
        parity_rows = [
            {**row, "device_evidence": fresh_evidence[row["sha256"]]} for row in rows
        ]
    phone_fallback = (
        evidence_index([], args.iphone_report)
        if args.device and args.iphone_report
        else None
    )
    parity = playback_parity(android_cases, parity_rows, phone_fallback)
    review_counts = Counter()
    unreviewed = set()
    for row in rows:
        review = preflight_review(
            row, {"discover", "home", "search", "playback", "settings"}, {}
        )
        groups = review["groups"]
        unreviewed.update(groups.get("unreviewed", ()))
        row["api_review"] = {
            "groups": groups,
            "status": review["status"],
            "candidate_counts": Counter(
                feature
                for gap in review["candidates"]
                for feature in gap["possible_features"]
            ),
            "unmapped": len(review["unmapped"]),
        }
        review_counts[review["status"]] += 1
    android = args.android_api_jar or (
        installed_android() if args.local_references else None
    )
    try:
        declarations = LocalDeclarations(
            rows,
            coordinates,
            android,
            cache,
            args.jobs,
            android_index=args.android_api_index,
        )
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        parser.error(f"Invalid declaration reference: {error}")
    report = {
        "feature_requirements": feature_requirements(
            rows,
            declarations,
            owner_decision,
            metadata_reference,
            android_cases=android_cases,
        ),
        "schema_version": 1,
        "replayed_packages": sum(
            row.get("transport") == "fixture_replay" for row in rows
        ),
        "scanned_at": datetime.now(timezone.utc).isoformat(),
        "probe_sha256": probe_digest,
        "android_reference_sha256": sha256(args.android_reference)
        if args.android_reference
        else None,
        "android_api_index_sha256": sha256(args.android_api_index)
        if args.android_api_index
        else None,
        "android_api_jar_sha256": sha256(android) if android else None,
        "dependency_reference_sha256": {
            coordinate: sha256(path) for coordinate, path in coordinates
        },
        "catalog_repositories": len(
            {
                listing["catalog_repo"]
                for row in rows
                for listing in row["catalog_listings"]
                if listing["scope_exclusion"] is None
            }
        ),
        "excluded_from_scope": excluded,
        "live_matrix": live,
        "android_playback_parity": parity,
        "api_review_counts": review_counts,
        "unreviewed": sorted(unreviewed),
        "serial_retries": len(retry),
        "download_failures_before_probe": sum(
            row["status"] != "downloaded" for row in archive_rows
        ),
        "summary": summarize(rows, declarations if android else None),
        "dependency_preflight": summarize_preflight(rows, references),
        "packages": rows,
    }
    write_report(args.output, json.dumps(report, indent=2) + "\n")
    if args.write_api_report:
        from evidence.coverage import markdown

        write_report(args.write_api_report, markdown(report))
    if args.write_live_matrix:
        cases = report["feature_requirements"]["suggested_live_matrix"]
        write_report(args.write_live_matrix, json.dumps(cases, indent=2) + "\n")
        print(f"Generated {len(cases)} auto-sample cases", file=sys.stderr)

    def emit(document):
        print(json.dumps(document, indent=2))

    emit(
        {
            key: value
            for key, value in report["summary"].items()
            if key.endswith("verdicts")
            or key
            in (
                "scanned_packages",
                "offline_checks_reused",
                "ios_media_evidence",
                "native_playback_statuses",
                "playback_triage_counts",
            )
        }
    )
    requirements = report["feature_requirements"]
    coverage = requirements["probe_coverage"]
    emit(
        {
            "api_review_counts": report["api_review_counts"],
            "unreviewed": len(unreviewed),
            "feature_requirements": requirements["features"],
            "registered_providers": coverage["registered_providers"],
            "live_sample_requests": len(requirements["live_sample_requests"]),
            "lookup_counts": coverage["lookup_counts"],
            "native_package_statuses": coverage["native_package_statuses"],
        }
    )
    preflight = report["dependency_preflight"]
    gaps = preflight["gaps_ranked"]
    emit(
        {
            "dependency_preflight": {
                key: value
                for key, value in preflight.items()
                if key not in ("gaps_ranked", "literal_requirements")
            },
            "distinct_dependency_gaps": len(gaps),
        }
    )
    observed = [
        {key: gap[key] for key in ("symbol", "packages", "observed", "observations")}
        for gap in gaps
        if gap["observed"]
    ]
    if observed:
        emit({"observed_dependency_gaps": observed})
    if live:
        features = {
            feature: Counter(attempt["features"][feature] for attempt in live)
            for feature in ("settings", "home", "search", "playback")
        }
        emit({"live_playback": features["playback"], "live_features": features})
    catalog_failures = False
    if parity:
        emit({"android_playback_parity": Counter(case["result"] for case in parity)})
        catalog_counts = {
            feature: Counter(
                case["catalog_parity"][feature]["result"] for case in parity
            )
            for feature in ("home", "search")
        }
        emit({"android_catalog_parity": catalog_counts})
        catalog_failures = any(
            counts["ios_failed"] or counts["ios_unverified"]
            for counts in catalog_counts.values()
        )
    incomplete_preflight = args.preflight_only and review_counts["INCOMPLETE"] != 0
    if (
        args.strict_preflight
        and not live_cases
        and (unreviewed or review_counts["REVIEW"] or review_counts["INCOMPLETE"])
    ):
        raise SystemExit("Review the API candidates or incomplete checks in the audit.")
    if (
        incomplete_preflight
        or catalog_failures
        or any(attempt["result"] != "passed" for attempt in live)
        or any(case["result"] != "passed" for case in parity)
    ):
        raise SystemExit(1)
    return report


if __name__ == "__main__":
    main()
