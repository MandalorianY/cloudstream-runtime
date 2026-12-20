"""Inspect a package and run its offline or fixture-backed probe."""

import json
import re
import subprocess
from collections import Counter
from pathlib import Path
from zipfile import BadZipFile

from catalog.artifacts import (
    PACKAGE_LIMIT,
    manifest_plugin_class,
    sanitize,
    sha256,
    source_id,
)
from evidence.observations import (
    native_playback_assessment,
    observed_gap,
    playback_record,
    runtime_outcome,
)

from evidence.linkage import collect_probe_gaps, valid_probes, verdict


def run_package(
    meta,
    probe,
    snapshot,
    static,
    evidence,
    cached=None,
    preflight_only=False,
    replay_dir=None,
    *,
    public_observations=False,
):
    fingerprint = meta["sha256"]
    fixture = (
        replay_dir / (fingerprint + ".json")
        if replay_dir and re.fullmatch(r"[a-f0-9]{64}", fingerprint)
        else None
    )
    if fixture and not fixture.is_file():
        fixture = None
    path = snapshot / "packages" / Path(meta["file"]).name
    phases = []
    preflight = {}
    settings = {}
    provider_data = {}
    error = None
    plugin_class = ""
    reused = False
    try:
        if path.stat().st_size > PACKAGE_LIMIT:
            raise ValueError("package exceeds size limit")
        plugin_class = manifest_plugin_class(path)
        descriptor = "L" + plugin_class.replace(".", "/") + ";"
        if (
            cached
            and not fixture
            and cached.get("transport") != "fixture_replay"
            and sha256(path) == fingerprint
        ):
            phases = [] if preflight_only else cached["phases"]
            preflight = cached.get("dependency_preflight", {})
            settings = {} if preflight_only else cached.get("settings", {})
            if not preflight_only and "providers" in cached:
                provider_data = {
                    key: cached[key] for key in ("providers", "playback_probes")
                }
            reused = True
        else:
            mode = (
                "--compatibility-observations"
                if public_observations
                else "--compatibility-offline"
            )
            command = [probe, mode, path, descriptor, fingerprint]
            if preflight_only:
                command.append("--preflight-only")
            elif fixture:
                command.extend(["--replay", fixture])
            process = subprocess.run(
                command,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            if process.returncode:
                raise ValueError(
                    "probe exited without observations"
                    if not process.stderr
                    else process.stderr
                )
            output = json.loads(process.stdout)
            if (
                not isinstance(output, dict)
                or not isinstance(output.get("dependency_preflight"), dict)
                or (
                    not preflight_only
                    and not isinstance(output.get("settings", {}), dict)
                )
            ):
                raise ValueError("invalid offline probe report")
            if fixture and output.get("transport") != "fixture_replay":
                raise ValueError("probe did not acknowledge fixture replay")
            preflight = output["dependency_preflight"]
            if "error" in preflight:
                preflight["error"] = sanitize(preflight["error"])
            if not preflight_only:
                if not valid_probes(output):
                    raise ValueError("invalid or incomplete provider phase sequence")
                if "providers" in output:
                    provider_data = {
                        key: output[key] for key in ("providers", "playback_probes")
                    }
                    for provider in provider_data["providers"]:
                        provider["name"] = sanitize(provider["name"])
                phases = output["phases"]
                settings = output.get("settings", {})
    except subprocess.TimeoutExpired:
        error = "offline probe deadline exceeded"
    except (OSError, ValueError, BadZipFile, KeyError, TypeError) as exc:
        error = sanitize(str(exc))

    previous = static.get(fingerprint, {})
    gaps = [gap for phase in phases for gap in collect_probe_gaps(phase, plugin_class)]
    status = "not_run" if preflight_only else verdict(phases, gaps)
    for check in provider_data.get("playback_probes", []):
        gaps.extend(collect_probe_gaps(check, plugin_class))
    if settings:
        gaps.extend(collect_probe_gaps(settings, plugin_class))
    device_evidence = [record for record in evidence if record["platform"] != "bridge"]
    result = {
        "sha256": fingerprint,
        "name": meta["name"],
        "version": meta["version"],
        "source_repo": previous.get("source") or source_id(meta["url"]),
        "catalog_repo": meta["catalog_repo"],
        "url": meta["url"],
        "offline_verdict": status,
        **provider_data,
        "phases": phases,
        "gaps": gaps,
        "offline_reused": reused,
        "dependency_preflight": preflight,
        "plugin_class": plugin_class,
        "device_evidence": device_evidence,
    }
    if "catalog_listings" in meta:
        result["catalog_listings"] = meta["catalog_listings"]
    if fixture:
        result["transport"] = "fixture_replay"
        for gap in result["gaps"]:
            gap["origin"] = "fixture_replay"
    if error:
        result["probe_error"] = error
    if settings:
        result["settings"] = settings
    if previous:
        result["android_reference_linkage"] = previous.get("unresolved", {}).get(
            "prerelease", []
        )
    for record in evidence:
        origin = "bridge" if record["platform"] == "bridge" else "device"
        if origin == "device" and not record["platform"].startswith("ios"):
            continue
        if gap := observed_gap(record, plugin_class, origin):
            result["gaps"].append(gap)
        for feature in ("home", "search", "settings", "playback"):
            message = record.get(feature + "_error")
            if isinstance(message, str) and message:
                event = {
                    "phase": feature,
                    "outcome": "runtime_blocked",
                    "error": message,
                    "provider": record.get("provider"),
                }
                if gap := observed_gap(event, plugin_class, origin):
                    result["gaps"].append(gap)
    result["verdict"] = runtime_outcome(result)
    result["native_playback"] = native_playback_assessment(
        next((row for row in device_evidence if playback_record(row)), None)
    )
    return result


def scope_packages(entries, static, maintained_sources, require_current_android):
    def exclusion(row, reference):
        source = (reference or {}).get("source") or source_id(row["url"])
        if maintained_sources and source.lower() not in maintained_sources:
            return "outside_maintained_sources"
        if require_current_android:
            if str(row.get("catalog_status")) == "0":
                return "marked_down_in_catalog"
            if reference is None or "prerelease" not in reference.get("unresolved", {}):
                return "no_exact_current_android_reference"
            if any(
                gap[0] in ("CloudStream SDK", "Extension-local")
                for gap in reference["unresolved"]["prerelease"]
            ):
                return "unresolved_on_current_android"
        return None

    fields = (
        "catalog_repo",
        "url",
        "internalName",
        "name",
        "version",
        "catalog_status",
    )
    packages = {}
    for row in entries:
        packages.setdefault(row["sha256"], []).append(row)
    selected = []
    excluded = Counter()
    for fingerprint, listings in packages.items():
        # A mirror or disabled listing must not make identical eligible bytes unscannable.
        ordered = sorted(
            listings, key=lambda row: tuple(str(row.get(field)) for field in fields)
        )
        checked = [(row, exclusion(row, static.get(fingerprint))) for row in ordered]
        representative = next((row for row, reason in checked if reason is None), None)
        if representative is None:
            excluded[checked[0][1]] += 1
        else:
            selected.append(
                {
                    **representative,
                    "catalog_listings": [
                        {
                            **{field: row[field] for field in fields if field in row},
                            "scope_exclusion": reason,
                        }
                        for row, reason in checked
                    ],
                }
            )
    return selected, dict(excluded)
