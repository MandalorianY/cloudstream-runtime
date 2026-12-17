#!/usr/bin/env python3
"""Opt-in public HTTPS checks for published packages. No simulator or native playback."""

import argparse
import json
import os
import platform
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path
from tempfile import NamedTemporaryFile
from time import perf_counter
from zipfile import BadZipFile

import compatibility_scan as scan
from headless_http import ALLOW_HOSTS_ENV, exact_host

HERE = Path(__file__).resolve().parent
REPLAY_POLICY = {"mode": "fixture_replay", "network_fallback": False}
MEDIA_PREFIXES = {
    "ISO BMFF",
    "MPEG-TS",
    "Ogg",
    "Matroska/WebM",
    "HLS playlist; MPEG-TS segment",
    "HLS playlist; ISO BMFF segment",
}


CHECKPOINT_INTERVAL_SECONDS = 1.0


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
    if "source_prefix_indices" not in stage_result:
        return list(enumerate(prefixes))
    indices = stage_result["source_prefix_indices"]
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
            data.get("transport")
            != ("fixture_replay" if replay_dir else "headless_https")
            or not scan.valid_probes(data)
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
    name = "home" if from_home else "search"
    if phases[name]["status"] == "output_observed":
        name = (
            "details" if phases["details"]["status"] != "output_observed" else "streams"
        )
    stage_result = phases[name]
    status = stage_result["status"]
    if status == "links_only":
        status = "partial" if stage_result.get("partial") else "resolved"
    count = phases["streams"].get("output_count", 0)
    if target_episode is not None and name == "streams":
        if (
            not episode_matches(phases["details"], target_episode)
            or stage_result.get("input") != "episode"
        ):
            name, status, count = "details", "episode_not_found", 0
        elif status == "resolved" and any(
            phases[p].get("partial") for p in ("search", "details")
        ):
            status = "partial"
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


def unique_object(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("duplicate query key")
    return result


def valid_targets(queries, selected):
    def nonempty(text):
        return (
            isinstance(text, str)
            and bool(text.strip())
            and len(text.encode(errors="surrogatepass")) <= 65536
            and not re.search(r"[\ud800-\udfff]", text)
        )

    def valid_sample(sample):
        if sample is None or nonempty(sample):
            return True
        if (
            not isinstance(sample, dict)
            or sample.keys() != {"targetTitle", "targetEpisode"}
            or not nonempty(sample["targetTitle"])
        ):
            return False
        episode = sample["targetEpisode"]
        return (
            isinstance(episode, dict)
            and episode.keys() <= {"season", "number", "variant"}
            and all(
                type(episode.get(k)) is int and 0 <= episode[k] < 2**63
                for k in ("season", "number")
            )
            and episode.get("variant") in (None, "Subbed", "Dubbed")
        )

    return (
        isinstance(queries, dict)
        and queries.keys() == selected.keys()
        and all(
            isinstance(providers, dict)
            and providers
            and all(
                nonempty(name) and valid_sample(sample)
                for name, sample in providers.items()
            )
            for providers in queries.values()
        )
    )


def content_key(value):
    return sha256(
        json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def replay_config(args):
    inventory = HERE.parents[1] / "Adapters/Cloudstream/SDK/inventory.json"
    sdk = Path(os.environ.get("CLOUDSTREAM_SDK_DIR", "Resources/Cloudstream"))
    try:
        entries = scan.read_json(inventory)
        if not entries or any(
            scan.sha256(sdk / (entry["name"] + ".dex")) != entry["sha256"]
            for entry in entries
        ):
            return None
        return content_key(
            {
                "schema": 1,
                "network_policy": REPLAY_POLICY,
                "inputs": [
                    scan.sha256(path)
                    for path in (
                        args.probe,
                        inventory,
                        Path(__file__),
                        Path(scan.__file__),
                        HERE / "headless_http.py",
                    )
                ],
                "host": [platform.system(), platform.machine(), sys.version],
                "jobs": args.jobs,
                "timeout": args.timeout,
            }
        )
    except (OSError, KeyError, TypeError, ValueError):
        return None


def replay_key(config, row, targets, replay_dir):
    if config is None:
        return None
    try:
        fixture = scan.sha256(replay_dir / (row["sha256"] + ".json"))
    except OSError:
        return None
    return content_key([config, row, targets, fixture])


def complete_proof(row, targets):
    if (
        not isinstance(row, dict)
        or "blocked" in row
        or row.get("platform") != "headless_replay"
    ):
        return False
    try:
        stamp = datetime.fromisoformat(row["observed_at"])
        providers = row["providers"]
        expected = {scan.sanitize(name): title for name, title in targets.items()}
        if (
            stamp.utcoffset() is None
            or len(expected) != len(targets)
            or len(providers) != len(targets)
            or {p["name"] for p in providers} != expected.keys()
            or len({p["index"] for p in providers}) != len(providers)
            or row["discover"]["status"] != "output_observed"
            or row["discover"].get("partial")
        ):
            return False
        for provider in providers:
            target = expected[provider["name"]]
            title = target["targetTitle"] if isinstance(target, dict) else target
            entry = "home" if title is None else "search"
            other = "search" if entry == "home" else "home"
            result = provider["resolution"]
            count = result["source_count"]
            streams = provider["streams"]
            if (
                provider["native_playback"] != "not_tested"
                or result["status"] != "resolved"
                or result["phase"] != "streams"
                or result["input"] != ("home" if entry == "home" else "title")
                or result["media_prefix"] != "not_sampled"
                or result["decoded"] != "not_tested"
                or type(count) is not int
                or count < 1
                or streams["output_count"] != count
                or streams["input"] not in ("standalone", "episode")
                or provider[entry]["status"] != "output_observed"
                or provider[other]["status"] != "not_requested"
                or provider["details"]["status"] != "output_observed"
                or not provider["details"].get("title")
                or streams["status"] != "links_only"
                or any(
                    provider[phase].get("partial")
                    for phase in (entry, "details", "streams")
                )
            ):
                return False
            if title is not None and (
                provider["search"].get("query_source") != "provided"
                or provider["search"].get("title_matched") is not True
                or provider["details"]["title"].lower() != scan.sanitize(title).lower()
            ):
                return False
            if isinstance(target, dict) and (
                streams["input"] != "episode"
                or result.get("target_episode") != target["targetEpisode"]
                or not episode_matches(provider["details"], target["targetEpisode"])
            ):
                return False
        return True
    except (AttributeError, ValueError, TypeError, KeyError):
        return False


def proof_fingerprint(row):
    return content_key(
        {k: v for k, v in row.items() if k not in ("evidence", "proof_fingerprint")}
    )


def previous_proofs(path):
    report = json.loads(path.read_text(), object_pairs_hook=unique_object)
    if (
        report.get("mode") != "source_resolution"
        or report.get("network_policy") != REPLAY_POLICY
        or not isinstance(report["packages"], list)
    ):
        raise ValueError("not a fixture replay report")
    return unique_object([(row["sha256"], row) for row in report["packages"]])


def reusable(row, previous, proof_key, targets, args, catalog):
    if (
        not proof_key
        or previous.get("proof_key") != proof_key
        or previous.get("sha256") != row["sha256"]
        or previous.get("package") != row["name"]
        or previous.get("version") != row["version"]
        or previous.get("proof_fingerprint") != proof_fingerprint(previous)
        or not complete_proof(previous, targets)
    ):
        return False
    try:
        archive = scan.archive_for(row, args.snapshot, catalog)
        plugin = scan.manifest_plugin_class(archive)
        return row.get("plugin_class", plugin) == plugin
    except (OSError, ValueError, BadZipFile, TypeError, KeyError):
        return False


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
        help="With --resolve-only, use only local <sha256>.json responses",
    )
    parser.add_argument(
        "--resume-from",
        type=Path,
        help="Reuse complete matching proof rows from a prior local fixture replay",
    )
    select = parser.add_mutually_exclusive_group(required=True)
    select.add_argument(
        "--digest", action="append", help="Unique published SHA-256 prefix, repeatable"
    )
    select.add_argument(
        "--digest-file",
        type=Path,
        help="With --resolve-only, one full SHA-256 per line",
    )
    select.add_argument(
        "--all", action="store_true", help="Contact providers in every audited package"
    )
    parser.add_argument(
        "--retry-home",
        action="store_true",
        help="Retry once without saved titles when Home has items but playback lacks input",
    )
    parser.add_argument(
        "--queries",
        type=Path,
        help="JSON: {sha256: {provider: known_title}}; in --resolve-only use null for explicit Home",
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
    if args.digest_file:
        if not args.resolve_only:
            parser.error("--digest-file requires --resolve-only")
        try:
            args.digest = [
                line.strip()
                for line in args.digest_file.read_text().splitlines()
                if line.strip()
            ]
        except (OSError, ValueError):
            parser.error("could not read digest file")
    if args.resume_from and (not args.resolve_only or not args.replay_dir):
        parser.error("--resume-from requires --resolve-only with local fixture replay")
    if args.resolve_only:
        if args.all or args.retry_home or not args.digest or not args.queries:
            parser.error(
                "--resolve-only requires explicit --digest or --digest-file and --queries; no implicit Home retry"
            )
        if not all(re.fullmatch(r"[a-f0-9]{64}", digest) for digest in args.digest):
            parser.error("--resolve-only requires complete lowercase SHA-256 digests")
        if bool(args.allow_host) == bool(args.replay_dir):
            parser.error(
                "--resolve-only requires exactly one of --allow-host or --replay-dir"
            )
    elif not args.audit or args.replay_dir:
        parser.error(
            "legacy screen requires --audit; --replay-dir requires --resolve-only"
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
    if not args.resolve_only and isinstance(queries, dict) and any(
        isinstance(sample, dict)
        for providers in queries.values() if isinstance(providers, dict)
        for sample in providers.values()
    ):
        parser.error("episode cases require --resolve-only")
    selected = {row["sha256"]: row for row in packages} if args.all else {}
    for prefix in args.digest or []:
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

    saved_count = 0
    saved_at = None

    def save(*, force=False):
        nonlocal saved_count, saved_at
        if saved_count == len(rows) or (
            not force and saved_at is not None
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
            key = keys.get(row["sha256"])
            if key and complete_proof(report, queries[row["sha256"]]):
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
        not row["providers"]
        or any(p["resolution"]["status"] != "resolved" for p in row["providers"])
        for row in rows
    ):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
