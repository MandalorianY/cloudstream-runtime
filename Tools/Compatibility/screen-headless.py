#!/usr/bin/env python3
"""Opt-in public HTTPS checks for published packages. No simulator or native playback."""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import compatibility_scan as scan
import subprocess
import sys
from tempfile import NamedTemporaryFile
from zipfile import BadZipFile

HERE = Path(__file__).resolve().parent
MEDIA_PREFIXES = {"ISO BMFF", "MPEG-TS", "Ogg", "Matroska/WebM",
                  "HLS playlist; MPEG-TS segment", "HLS playlist; ISO BMFF segment"}


def stage(check, plugin):
    result = {k: check[k] for k in ("input", "query_source", "title_matched", "https",
                                   "output_count", "first_source_prefix", "source_prefixes",
                                   "episode", "season", "episodes", "has_standalone_data", "browser_ops") if k in check}
    if check.get("title"):
        result["title"] = scan.sanitize(check["title"])
    error = check.get("error", "")
    partial = bool(check.get("output_count") and (check.get("browser_content_attempts") or check.get("http_attempts")))
    if partial:
        result["partial"] = True
    if check.get("browser_content_attempts") and not partial:
        status = "browser_required"
    elif check.get("http_attempts") and not partial:
        status = "transport_blocked"
    elif error:
        gap = scan.probe_gap(check, plugin, error)
        if gap:
            result["symbol"] = scan.sanitize(gap["symbol"])
            status = "linkage_error"
        elif "deadline" in error:
            status = "deadline"
        else:
            status = "runtime_error"
    elif check.get("status"):
        status = check["status"]
    elif not check.get("output_count"):
        status = "empty"
    elif check["phase"] == "streams":
        status = "links_only" if check.get("input") in ("standalone", "episode") else "unverified"
    elif check["phase"] == "search" and not check.get("title_matched"):
        status = "title_unmatched"
    else:
        status = "output_observed"
    if status == "links_only":
        for index, prefix in enumerate(check.get("source_prefixes", [])):
            if isinstance(prefix, str) and prefix.startswith("guest session required; "):
                result.setdefault("guest_session_indices", []).append(index)
            if prefix in MEDIA_PREFIXES and "media_prefix_index" not in result:
                result["media_prefix_index"] = index
        if result.get("guest_session_indices") and len(result["guest_session_indices"]) == check["output_count"]:
            status = "guest_session_required"
    result["status"] = status
    return result


def inspect(row, args, catalog, queries):
    digest = row["sha256"]
    report = dict(sha256=digest, package=row["name"], version=row["version"], providers=[],
                  observed_at=datetime.now(timezone.utc).isoformat(), platform="headless_https")
    try:
        archive = scan.archive_for(row, args.snapshot, catalog)
        # Android inventory rows omit plugin_class. Use the same verified
        # package and bounded manifest reader as the full compatibility audit.
        plugin = scan.manifest_plugin_class(archive)
        if row.get("plugin_class", plugin) != plugin:
            raise ValueError("plugin class mismatch")
        command = [args.probe, "--compatibility-headless", sys.executable, HERE / "headless_http.py",
                   archive, "L" + plugin.replace(".", "/") + ";", digest]
        env = {k: v for k, v in os.environ.items() if not k.startswith("CLOUDSTREAM_PROBE_")}
        env["CLOUDSTREAM_SCREEN_QUERIES"] = json.dumps(queries.get(digest, {}))
        proc = subprocess.run(command, env=env, capture_output=True, timeout=args.timeout)
        if proc.returncode:
            report["blocked"] = "probe exited"
            return report
        data = json.loads(proc.stdout)
        if data.get("transport") != "headless_https" or not scan.valid_probes(data):
            raise ValueError("incomplete phase sequence")
        report["discover"] = stage(data["phases"][0], plugin)
        report["settings"] = stage(data["settings"], plugin)
        phases = data["phases"][1:] + data["playback_probes"]
        for provider in data["providers"]:
            details = {p["phase"]: stage(p, plugin) for p in phases if p["provider_index"] == provider["index"]}
            report["providers"].append(dict(name=scan.sanitize(provider["name"]), index=provider["index"],
                                            native_playback="not_tested", **details))
    except subprocess.TimeoutExpired:
        report["blocked"] = "package timeout"
    except (OSError, ValueError, BadZipFile, TypeError, KeyError) as error:
        report["blocked"] = "invalid package, catalog, or probe data: " + type(error).__name__
    return report


def screen_package(row, args, catalog, queries):
    primary = inspect(row, args, catalog, queries)
    if not args.retry_home or not queries.get(row["sha256"]):
        return primary
    # Keep a known-title failure separate from a different Home sample.
    candidates = [p for p in primary["providers"]
                  if p["search"].get("query_source") == "provided"
                  and p["home"].get("output_count", 0) > 0
                  and p["streams"]["status"] == "blocked_missing_input"]
    if candidates:
        retry = inspect(row, args, catalog, {})
        for p in candidates:
            alternate = next((q for q in retry["providers"]
                              if (p["index"], p["name"]) == (q["index"], q["name"])), None)
            if alternate is None:
                p["home_retry_blocked"] = retry.get("blocked", "registration changed")
            else:
                p["home_retry"] = dict(alternate, observed_at=retry["observed_at"])
    return primary


def summary(provider):
    for attempt in (provider, provider.get("home_retry")):
        if not attempt:
            continue
        streams = attempt["streams"]
        index = streams.get("media_prefix_index")
        if index is not None:
            return (provider["name"], "home_retry" if attempt is not provider else "primary",
                    f"source {index + 1}", streams["source_prefixes"][index])
    streams = provider["streams"]
    return provider["name"], streams["status"], streams.get("first_source_prefix")


def publish(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile("w", dir=path.parent, delete=False) as file:
        json.dump({"packages": sorted(rows, key=lambda x: x["sha256"])}, file, indent=2)
    Path(file.name).replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("snapshot", "audit", "probe", "output"):
        parser.add_argument("--" + key, type=Path, required=True)
    select = parser.add_mutually_exclusive_group(required=True)
    select.add_argument("--digest", action="append", help="Unique published SHA-256 prefix, repeatable")
    select.add_argument("--all", action="store_true", help="Contact providers in every audited package")
    parser.add_argument("--retry-home", action="store_true",
                        help="Retry once without saved titles when Home has items but playback lacks input")
    parser.add_argument("--queries", type=Path, help="Optional JSON: {sha256: {provider: known_title}}")
    parser.add_argument("--jobs", type=int, choices=range(1, 7), default=3)
    parser.add_argument("--timeout", type=int, default=150)
    args = parser.parse_args()
    packages = scan.read_json(args.audit)["packages"]
    catalog = scan.read_json(args.snapshot / "catalog-index.json")
    queries = scan.read_json(args.queries) if args.queries else {}
    selected = {row["sha256"]: row for row in packages} if args.all else {}
    for prefix in args.digest or []:
        matches = [row for row in packages if row["sha256"].startswith(prefix)]
        if len(matches) != 1:
            parser.error("each digest must identify one package")
        selected[matches[0]["sha256"]] = matches[0]
    rows = []
    with ThreadPoolExecutor(args.jobs) as pool:
        jobs = [pool.submit(screen_package, row, args, catalog, queries) for row in selected.values()]
        for job in as_completed(jobs):
            row = job.result()
            rows.append(row)
            publish(args.output, rows)
            print(f"{len(rows)}/{len(jobs)}", row["sha256"][:12], row.get("blocked") or
                  [summary(p)
                   for p in row["providers"]] or row["discover"]["status"], flush=True)


if __name__ == "__main__":
    main()
