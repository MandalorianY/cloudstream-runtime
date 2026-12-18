#!/usr/bin/env python3
"""Opt-in public HTTPS checks for published packages. No simulator or native playback."""

import argparse
import json
import re
import subprocess as subprocess
import sys
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from time import perf_counter

from catalog import artifacts as scan
from headless_http import ALLOW_HOSTS_ENV as ALLOW_HOSTS_ENV
from headless_http import exact_host as exact_host
from screening.probe import HERE as HERE
from screening.probe import HTTP_METRIC_KEYS as HTTP_METRIC_KEYS
from screening.probe import MEDIA_PREFIXES as MEDIA_PREFIXES
from screening.probe import episode_matches as episode_matches
from screening.probe import inspect as inspect
from screening.probe import number_fields as number_fields
from screening.probe import prefix_pairs as prefix_pairs
from screening.probe import resolution as resolution
from screening.probe import screen_package as screen_package
from screening.probe import stage as stage
from screening.replay import REPLAY_POLICY as REPLAY_POLICY
from screening.replay import complete_proof as complete_proof
from screening.replay import content_key as content_key
from screening.replay import previous_proofs as previous_proofs
from screening.replay import proof_fingerprint as proof_fingerprint
from screening.replay import replay_config as replay_config
from screening.replay import replay_key as replay_key
from screening.replay import replay_key_for_digest
from screening.replay import reusable as reusable
from screening.replay import unique_object as unique_object
from screening.replay import valid_targets as valid_targets
from screening.reporting import batch_summary as batch_summary
from screening.reporting import live_phase_totals as live_phase_totals
from screening.reporting import publish as publish
from screening.reporting import summary as summary

CHECKPOINT_INTERVAL_SECONDS = 1.0


def main():
    started = perf_counter()
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("snapshot", "probe", "output"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument(
        "--audit", type=Path, help="Prefer the pinned snapshot index in --resolve-only"
    )
    parser.add_argument(
        "--resolve-only",
        action="store_true",
        help="Resolve explicit source samples without sampling or decoding media",
    )
    parser.add_argument(
        "--replay-dir",
        type=Path,
        help="Resolve mode: use only local <sha256>.json responses",
    )
    parser.add_argument(
        "--resume-from",
        type=Path,
        help="Reuse complete matching proof rows from a prior local fixture replay",
    )
    select = parser.add_mutually_exclusive_group()
    select.add_argument(
        "--digest",
        action="append",
        help="Media-prefix screen: select a unique SHA-256 prefix (repeatable)",
    )
    select.add_argument(
        "--all",
        action="store_true",
        help="Media-prefix screen: select every audited package",
    )
    parser.add_argument(
        "--retry-home",
        action="store_true",
        help="Retry once without saved titles when Home has items but playback lacks input",
    )
    parser.add_argument(
        "--queries",
        type=Path,
        help="Resolve mode selects exactly the full SHA-256 keys in this JSON; use null for Home",
    )
    parser.add_argument(
        "--allow-host",
        action="append",
        default=[],
        metavar="HOST",
        help="Permit only these exact public HTTPS hosts, including redirects and media (repeatable)",
    )
    parser.add_argument("--jobs", type=int, choices=range(1, 7), default=3)
    parser.add_argument("--timeout", type=int, default=150)
    args = parser.parse_args()
    try:
        args.allow_host = sorted({exact_host(host) for host in args.allow_host})
    except ValueError as error:
        parser.error(str(error))
    if args.resume_from and (not args.resolve_only or not args.replay_dir):
        parser.error("--resume-from requires --resolve-only with local fixture replay")
    if args.resolve_only:
        if args.all or args.digest or args.retry_home or not args.queries:
            parser.error(
                "--resolve-only selects packages from --queries only; no implicit Home retry"
            )
        if bool(args.allow_host) == bool(args.replay_dir):
            parser.error(
                "--resolve-only requires exactly one of --allow-host or --replay-dir"
            )
    elif not args.audit or args.replay_dir or not (args.digest or args.all):
        parser.error(
            "media-prefix screen requires --audit and --digest or --all; --replay-dir requires --resolve-only"
        )
    try:
        catalog = scan.read_json(args.snapshot / "catalog-index.json")
        if args.audit:
            packages = scan.read_json(args.audit)["packages"]
        else:
            packages = [
                catalog[row["url"]][0] | row
                for row in scan.read_json(args.snapshot / "download-index.json")
                if row["status"] == "downloaded"
            ]
        queries = (
            json.loads(args.queries.read_text(), object_pairs_hook=unique_object)
            if args.resolve_only
            else scan.read_json(args.queries)
            if args.queries
            else {}
        )
    except (OSError, KeyError, TypeError, ValueError):
        parser.error("invalid snapshot, audit, or query data")
    if (
        not args.resolve_only
        and isinstance(queries, dict)
        and any(
            isinstance(sample, dict)
            for providers in queries.values()
            if isinstance(providers, dict)
            for sample in providers.values()
        )
    ):
        parser.error("episode cases require --resolve-only")
    if args.resolve_only and (
        not isinstance(queries, dict)
        or not queries
        or not all(re.fullmatch(r"[a-f0-9]{64}", digest) for digest in queries)
    ):
        parser.error("--queries must contain complete lowercase SHA-256 keys")
    selected = {row["sha256"]: row for row in packages} if args.all else {}
    for prefix in queries if args.resolve_only else args.digest or []:
        matches = [row for row in packages if row["sha256"].startswith(prefix)]
        if len(matches) != 1:
            parser.error("each digest must identify one package")
        selected[matches[0]["sha256"]] = matches[0]
    if args.resolve_only and not valid_targets(queries, selected):
        parser.error(
            "each selected digest needs an exact provider with a title, an episode case, or null for Home"
        )
    if args.replay_dir and not all(
        (args.replay_dir / (digest + ".json")).is_file() for digest in selected
    ):
        parser.error(
            "each selected digest needs an offline fixture; no network fallback"
        )
    prior = {}
    if args.resume_from:
        if args.resume_from.resolve() == args.output.resolve():
            parser.error("--resume-from and --output must be different files")
        try:
            prior = previous_proofs(args.resume_from)
        except (AttributeError, OSError, TypeError, ValueError, KeyError):
            parser.error("invalid prior fixture replay report")
    config = replay_config(args) if args.replay_dir else None
    keys = (
        {
            digest: replay_key(config, row, queries[digest], args.replay_dir)
            for digest, row in selected.items()
        }
        if config
        else {}
    )
    rows = []
    pending = []
    for digest, row in selected.items():
        previous = prior.get(digest, {})
        if reusable(
            row, previous, keys.get(digest), queries.get(digest, {}), args, catalog
        ):
            rows.append({**previous, "evidence": "reused_replay"})
        else:
            pending.append(row)

    saved_count = None
    saved_at = None

    def save(*, force=False):
        nonlocal saved_count, saved_at
        if saved_count == len(rows) or (
            not force
            and saved_at is not None
            and perf_counter() - saved_at < CHECKPOINT_INTERVAL_SECONDS
        ):
            return
        publish(
            args.output,
            rows,
            args.allow_host,
            resolve_only=args.resolve_only,
            replay=bool(args.replay_dir),
            batch=batch_summary(rows, len(selected), started)
            if args.resolve_only
            else None,
        )
        saved_count = len(rows)
        saved_at = perf_counter()

    def run(row):
        start = perf_counter()
        report = screen_package(row, args, catalog, queries)
        if args.resolve_only:
            report["elapsed_ms"] = round((perf_counter() - start) * 1000)
            report["evidence"] = "run"
            digest = row["sha256"]
            key = keys.get(digest)
            if (
                key
                and key
                == replay_key_for_digest(
                    config, row, queries[digest], report.get("replay_sha256")
                )
                and complete_proof(report, queries[digest])
            ):
                report["proof_key"] = key
                report["proof_fingerprint"] = proof_fingerprint(report)
        return report

    if rows:
        save()
        print(f"{len(rows)}/{len(selected)} reused complete replay proofs", flush=True)
    try:
        with ThreadPoolExecutor(args.jobs) as pool:
            jobs = [pool.submit(run, row) for row in pending]
            for job in as_completed(jobs):
                row = job.result()
                rows.append(row)
                save()
                print(
                    f"{len(rows)}/{len(selected)}",
                    row["sha256"][:12],
                    row.get("blocked")
                    or [
                        (
                            p["name"],
                            p["resolution"]["status"],
                            p["resolution"]["source_count"],
                        )
                        if args.resolve_only
                        else summary(p)
                        for p in row["providers"]
                    ]
                    or row["discover"]["status"],
                    flush=True,
                )
    finally:
        save(force=True)
    if args.resolve_only and any(
        row.get("blocked")
        or not row["providers"]
        or any(p["resolution"]["status"] != "resolved" for p in row["providers"])
        for row in rows
    ):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
