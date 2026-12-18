"""Validate isolated replay samples and determine when to reuse an exact proof."""

import json
import os
import platform
import re
import sys
from datetime import datetime
from hashlib import sha256
from pathlib import Path
from zipfile import BadZipFile

from catalog import artifacts as scan

from screening.probe import HERE, episode_matches

REPLAY_POLICY = {"mode": "fixture_replay", "network_fallback": False}
# Bind the extracted implementation as well as the executable entry point.
REPLAY_SOURCE_FILES = (
    "screen-headless.py",
    "screening/probe.py",
    "screening/replay.py",
    "screening/reporting.py",
    "catalog/artifacts.py",
    "evidence/linkage.py",
    "headless_http.py",
)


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
                        *(HERE / name for name in REPLAY_SOURCE_FILES),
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
