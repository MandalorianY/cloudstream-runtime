"""Run one package against the headless probe and normalize phase results."""

import json
import os
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path
from zipfile import BadZipFile

from catalog import artifacts as scan
from headless_http import ALLOW_HOSTS_ENV
from evidence.linkage import probe_gap, valid_probes

HERE = Path(__file__).resolve().parents[1]


MEDIA_PREFIXES = {
    "ISO BMFF",
    "MPEG-TS",
    "Ogg",
    "Matroska/WebM",
    "HLS playlist; MPEG-TS segment",
    "HLS playlist; ISO BMFF segment",
}


HTTP_METRIC_KEYS = (
    "request_attempts",
    "worker_launches",
    "fast_policy_denials",
    "queue_wait_ms",
    "transport_ms",
)


def number_fields(data, keys):
    if not isinstance(data, dict):
        return {}
    return {
        key: data[key] for key in keys if type(data.get(key)) is int and data[key] >= 0
    }


def prefix_pairs(stage_result):
    prefixes = stage_result.get("source_prefixes", [])
    if not isinstance(prefixes, list) or not all(
        isinstance(prefix, str) for prefix in prefixes
    ):
        raise ValueError("invalid prefix list")
    if not prefixes and "source_prefix_indices" not in stage_result:
        return []
    indices = stage_result.get("source_prefix_indices", list(range(len(prefixes))))
    count = stage_result.get("output_count")
    if (
        not isinstance(indices, list)
        or len(indices) != len(prefixes)
        or type(count) is not int
        or any(type(index) is not int or not 0 <= index < count for index in indices)
        or len(set(indices)) != len(indices)
    ):
        raise ValueError("invalid original prefix indices")
    pairs = list(zip(indices, prefixes, strict=True))
    if "first_source_prefix" in stage_result and (
        0 not in indices or dict(pairs)[0] != stage_result["first_source_prefix"]
    ):
        raise ValueError("invalid first source prefix")
    return pairs


def stage(check, plugin):
    result = {
        k: check[k]
        for k in (
            "input",
            "query_source",
            "title_matched",
            "https",
            "output_count",
            "first_source_prefix",
            "source_prefixes",
            "source_prefix_indices",
            "episode",
            "season",
            "episodes",
            "has_standalone_data",
            "browser_ops",
        )
        if k in check
    }
    result.update(
        number_fields(
            check, ("phase_elapsed_ms", "prefix_elapsed_ms", "prefix_candidates")
        )
    )
    if "http_metrics" in check:
        result["http_metrics"] = number_fields(check["http_metrics"], HTTP_METRIC_KEYS)
    if check.get("probe_cutoff") in ("request_limit", "browser_content_limit"):
        result["probe_cutoff"] = check["probe_cutoff"]
    if check.get("title"):
        result["title"] = scan.sanitize(check["title"])
    if check.get("variant") in ("Subbed", "Dubbed"):
        result["variant"] = check["variant"]
    error = check.get("error", "")
    partial = check.get("partial") is True or bool(
        check.get("output_count")
        and (check.get("browser_content_attempts") or check.get("http_attempts"))
    )
    if partial:
        result["partial"] = True
    if check.get("browser_content_attempts") and not partial:
        status = "browser_required"
    elif check.get("http_attempts") and not partial:
        status = "transport_blocked"
    elif error:
        gap = probe_gap(check, plugin, error)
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
        status = (
            "links_only"
            if check.get("input") in ("standalone", "episode")
            else "unverified"
        )
    elif check["phase"] == "search" and not check.get("title_matched"):
        status = "title_unmatched"
    else:
        status = "output_observed"
    if status == "links_only":
        try:
            prefixes = prefix_pairs(result)
        except ValueError:
            for field in (
                "source_prefixes",
                "source_prefix_indices",
                "first_source_prefix",
            ):
                result.pop(field, None)
            prefixes = []
            status = "prefix_inconclusive"
        for index, prefix in prefixes:
            if prefix.startswith("guest session required; "):
                result.setdefault("guest_session_indices", []).append(index)
            if prefix in MEDIA_PREFIXES and "media_prefix_index" not in result:
                result["media_prefix_index"] = index
        if (
            result.get("guest_session_indices")
            and len(result["guest_session_indices"]) == check["output_count"]
        ):
            status = "guest_session_required"
    result["status"] = status
    return result


def inspect(row, args, catalog, queries):
    digest = row["sha256"]
    providers: list[dict] = []
    report: dict[str, object] = dict(
        sha256=digest,
        package=row["name"],
        version=row["version"],
        providers=providers,
        observed_at=datetime.now(timezone.utc).isoformat(),
        platform="headless_https",
    )
    resolve_only = getattr(args, "resolve_only", False)
    replay_dir = getattr(args, "replay_dir", None)
    if resolve_only:
        report["platform"] = "headless_replay" if replay_dir else "headless_https"
    try:
        archive = scan.archive_for(row, args.snapshot, catalog)
        # Android inventory rows omit plugin_class. Use the same verified
        # package and bounded manifest reader as the full compatibility audit.
        plugin = scan.manifest_plugin_class(archive)
        if row.get("plugin_class", plugin) != plugin:
            raise ValueError("plugin class mismatch")
        command = [args.probe]
        if replay_dir:
            command.append("--compatibility-offline")
        else:
            command.extend(
                ("--compatibility-headless", sys.executable, HERE / "headless_http.py")
            )
        command.extend((archive, "L" + plugin.replace(".", "/") + ";", digest))
        if replay_dir:
            command.extend(("--replay", replay_dir / (digest + ".json")))
        if resolve_only:
            command.append("--resolve-only")
        env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith("CLOUDSTREAM_PROBE_") and k != ALLOW_HOSTS_ENV
        }
        if args.allow_host:
            env[ALLOW_HOSTS_ENV] = json.dumps(args.allow_host)
        env["CLOUDSTREAM_SCREEN_QUERIES"] = json.dumps(queries.get(digest, {}))
        proc = subprocess.run(
            command, env=env, capture_output=True, timeout=args.timeout
        )
        if proc.returncode:
            report["blocked"] = "probe exited"
            return report
        data = json.loads(proc.stdout)
        if (
            not isinstance(data, dict)
            or data.get("transport")
            != ("fixture_replay" if replay_dir else "headless_https")
            or not valid_probes(data)
            or not isinstance(data.get("settings"), dict)
            or not isinstance(data.get("providers"), list)
            or any(not isinstance(provider.get("name"), str) for provider in data["providers"])
            or (resolve_only and data.get("resolve_only") is not True)
        ):
            raise ValueError("incomplete phase sequence")
        report["discover"] = stage(data["phases"][0], plugin)
        report["settings"] = stage(data["settings"], plugin)
        phases = data["phases"][1:] + data["playback_probes"]
        if resolve_only and data.get("targets_valid") is not True:
            report["blocked"] = (
                "provider_missing_or_ambiguous"
                if data["providers"]
                else "discovery_incomplete"
            )
            return report
        for provider in data["providers"]:
            name = provider["name"]
            if resolve_only and name not in queries[digest]:
                continue
            details = {
                p["phase"]: stage(p, plugin)
                for p in phases
                if p["provider_index"] == provider["index"]
            }
            if resolve_only:
                target = queries[digest][name]
                details["resolution"] = resolution(
                    details,
                    from_home=target is None,
                    target_episode=(
                        target["targetEpisode"] if isinstance(target, dict) else None
                    ),
                )
            providers.append(
                dict(
                    name=scan.sanitize(name),
                    index=provider["index"],
                    native_playback="not_tested",
                    **details,
                )
            )
    except subprocess.TimeoutExpired:
        report["blocked"] = "package timeout"
    except (OSError, ValueError, BadZipFile, TypeError, KeyError) as error:
        report["blocked"] = (
            "invalid package, catalog, or probe data: " + type(error).__name__
        )
    return report


def episode_matches(details, target):
    return (
        type(details.get("season")) is int
        and details["season"] == target["season"]
        and type(details.get("episode")) is int
        and details["episode"] == target["number"]
        and (
            target.get("variant") is None or details.get("variant") == target["variant"]
        )
    )


def resolution(phases, *, from_home, target_episode=None):
    entry = "home" if from_home else "search"
    name = entry
    if phases[name]["status"] == "output_observed":
        name = (
            "details" if phases["details"]["status"] != "output_observed" else "streams"
        )
    stage_result = phases[name]
    status = stage_result["status"]
    if status == "links_only":
        status = "resolved"
    count = phases["streams"].get("output_count", 0)
    if target_episode is not None and name == "streams":
        if (
            not episode_matches(phases["details"], target_episode)
            or stage_result.get("input") != "episode"
        ):
            name, status, count = "details", "episode_not_found", 0
    if status == "resolved":
        for phase in (entry, "details", "streams"):
            if phases[phase].get("partial"):
                name, status = phase, "partial"
                break
    result = {
        "phase": name,
        "status": status,
        "input": "home" if from_home else "title",
        "source_count": count,
        "media_prefix": "not_sampled",
        "decoded": "not_tested",
    }
    if target_episode is not None:
        result["target_episode"] = target_episode
    return result


def screen_package(row, args, catalog, queries):
    primary = inspect(row, args, catalog, queries)
    if not args.retry_home or not queries.get(row["sha256"]):
        return primary
    # Keep a known-title failure separate from a different Home sample.
    candidates = [
        p
        for p in primary["providers"]
        if p["search"].get("query_source") == "provided"
        and p["home"].get("output_count", 0) > 0
        and p["streams"]["status"] == "blocked_missing_input"
    ]
    if candidates:
        retry = inspect(row, args, catalog, {})
        for p in candidates:
            alternate = next(
                (
                    q
                    for q in retry["providers"]
                    if (p["index"], p["name"]) == (q["index"], q["name"])
                ),
                None,
            )
            if alternate is None:
                p["home_retry_blocked"] = retry.get("blocked", "registration changed")
            else:
                p["home_retry"] = dict(alternate, observed_at=retry["observed_at"])
    return primary
