"""Publish screen results and aggregate run metrics."""

import json
import re
from collections import Counter
from pathlib import Path
from tempfile import NamedTemporaryFile
from time import perf_counter

from screening.probe import HTTP_METRIC_KEYS, number_fields, prefix_pairs
from screening.replay import REPLAY_POLICY


def summary(provider):
    for attempt in (provider, provider.get("home_retry")):
        if not attempt:
            continue
        streams = attempt["streams"]
        index = streams.get("media_prefix_index")
        if index is not None:
            return (
                provider["name"],
                "home_retry" if attempt is not provider else "primary",
                f"source {index + 1}",
                dict(prefix_pairs(streams))[index],
            )
    streams = provider["streams"]
    return provider["name"], streams["status"], streams.get("first_source_prefix")


def publish(path, rows, hosts=(), *, resolve_only=False, replay=False, batch=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    report: dict[str, object] = {"packages": sorted(rows, key=lambda x: x["sha256"])}
    if hosts:
        report["network_policy"] = {"mode": "exact_allowlist", "hosts": hosts}
    telemetry = live_phase_totals(rows)
    if telemetry:
        report["live_phases"] = telemetry
    if resolve_only:
        report["mode"] = "source_resolution"
        if replay:
            report["network_policy"] = REPLAY_POLICY
        if batch is not None:
            report["batch"] = batch
    with NamedTemporaryFile("w", dir=path.parent, delete=False) as file:
        json.dump(report, file, indent=2)
    Path(file.name).replace(path)


def live_phase_totals(rows):
    totals = {}

    def add(phase, report):
        numbers = number_fields(
            report, ("phase_elapsed_ms", "prefix_elapsed_ms", "prefix_candidates")
        )
        http = number_fields(report.get("http_metrics"), HTTP_METRIC_KEYS)
        if numbers or http:
            totals.setdefault(phase, Counter()).update({"observed_phases": 1})
            totals[phase].update(numbers | http)

    for row in rows:
        if row.get("platform") != "headless_https":
            continue
        for phase in ("discover", "settings"):
            add(phase, row.get(phase, {}))
        for provider in row["providers"]:
            for attempt in (provider, provider.get("home_retry", {})):
                for phase in ("home", "search", "details", "streams"):
                    add(phase, attempt.get(phase, {}))
    return {phase: dict(counts) for phase, counts in sorted(totals.items())}


def batch_summary(rows, total, started):
    issues = {
        name: Counter()
        for name in ("runtime_diagnostics", "external_or_sample", "needs_review")
    }

    def record(phase, status, stage_result):
        detail = status
        failures = [
            code
            for code in stage_result.get("https", {})
            if re.fullmatch(r"[45][0-9]{2}", code)
        ]
        placeholder = "placeholder" in (
            stage_result.get("input"),
            stage_result.get("query_source"),
        )
        # An actual linkage failure takes precedence over incidental HTTP outcomes.
        if (
            status == "linkage_error"
            and (symbol := stage_result.get("symbol"))
            and (not failures or not placeholder)
        ):
            kind = "runtime_diagnostics"
            detail = "linkage_error " + symbol
        elif failures:
            kind = "external_or_sample"
            detail = "HTTP " + "/".join(sorted(failures))
        elif status == "transport_blocked" and stage_result.get("probe_cutoff") in (
            "request_limit",
            "browser_content_limit",
        ):
            kind = "external_or_sample"
            detail = stage_result["probe_cutoff"]
        elif status == "transport_blocked" and stage_result.get("https", {}).get(
            "transport deadline"
        ):
            kind = "external_or_sample"
            detail = "transport deadline"
        elif status == "transport_blocked" and stage_result.get("https", {}).get(
            "HTTPS policy"
        ):
            kind = "external_or_sample"
            detail = "outside test scope"
        elif status in (
            "runtime_error",
            "probe exited",
            "linkage_error",
        ) or status.startswith("invalid package"):
            kind = "needs_review"
        else:
            kind = "external_or_sample"
        issues[kind][f"{phase}:{detail}"] += 1

    for row in rows:
        if row.get("blocked"):
            discovery = row.get("discover", {})
            if row["blocked"] == "discovery_incomplete" and discovery.get("status"):
                record("discover", discovery["status"], discovery)
            else:
                record("package", row["blocked"], {})
        else:
            for provider in row["providers"]:
                result = provider["resolution"]
                if result["status"] != "resolved":
                    record(result["phase"], result["status"], provider[result["phase"]])
    reused = sum(row.get("evidence") == "reused_replay" for row in rows)
    return {
        "selected": total,
        "finished": len(rows),
        "ran": len(rows) - reused,
        "reused": reused,
        "elapsed_ms": round((perf_counter() - started) * 1000),
        "triage": {
            kind: dict(sorted(counts.items())) for kind, counts in issues.items()
        },
    }
