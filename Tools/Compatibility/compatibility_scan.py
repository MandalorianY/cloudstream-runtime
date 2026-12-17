#!/usr/bin/env python3
"""Check DEX linkage, offline startup and optional native extension playback."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from hashlib import file_digest
import hashlib
import json
import math
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit
from zipfile import BadZipFile, ZipFile

ROOT = Path(__file__).resolve().parents[2]
PHASES = ("discover", "home", "search")
OBSERVED_OUTCOMES = {
    "settings_observed": "settings_observed_playback_unverified",
    "played": "playback_observed",
    "protected_rendered": "protected_rendering_observed",
    "audio_unverified": "video_observed_audio_unverified",
    "no_episodes": "title_details_blocked",
    "details_failed": "title_details_blocked",
    "catalog_empty": "catalog_query_empty_on_device",
    "catalog_observed": "catalog_observed_playback_unverified",
    "sample_missing": "catalog_title_missing_on_device",
    "streams_observed": "streams_observed_playback_unverified",
    "video_observed": "video_observed_playback_unverified",
    "audio_observed": "audio_observed_video_unverified",
    "audio_played": "audio_playback_observed",
    "video_played": "video_playback_observed",
    "media_decoded": "media_decoded_clock_unverified",
    "media_unverified": "native_media_unverified",
    "no_streams": "no_streams_on_device",
    "playback_failed": "playback_failed_on_device",
    "runtime_blocked": "activation_failed_on_device",
}
BLOCKERS = (
    ("class", re.compile(r"NoClassDefFoundError[; ]+\s*(?P<owner>L[\w/$]+;)")),
    (
        "method",
        re.compile(
            r"(?:NoSuchMethodError|method has no code)[:; ]+"
            r"(?P<owner>L[\w/$]+;|[\w$.]+)(?:->|[.])(?P<member>[\w$<>]+)"
            r"(?P<signature>\([^\s)]*\)\[*(?:[VZBCSIJFD]|L[\w/$]+;))"
        ),
    ),
    ("class", re.compile(r"NoClassDefFoundError:\s*(?P<owner>L[\w/$]+;)")),
    ("class", re.compile(r"class not found: (?P<owner>L[^ ;\n]+;)")),
    (
        "method",
        re.compile(
            r"no (?:virtual |static )?method (?P<member>[^ ]+) (?P<signature>[^ ]+) found \(on (?P<owner>L[^ ;\n]+;)"
        ),
    ),
    (
        "method",
        re.compile(
            r"Compose platform method (?P<owner>L[\w/$]+;)\.(?P<member>[\w$<>]+)"
            r"(?P<signature>\([^\s)]*\)\[*(?:[VZBCSIJFD]|L[\w/$]+;))"
        ),
    ),
    ("field", re.compile(r"no field (?P<member>[^ ]+) in (?P<owner>[^ ;\n]+)")),
    (
        "field",
        re.compile(
            r"no static field (?P<member>[^ ]+) (?P<signature>[^ ]+) in (?P<owner>L[^ ;\n]+;)"
        ),
    ),
    (
        "opcode",
        re.compile(
            r"(?:unsupported opcode|unimplemented opcode)[: ]+(?P<member>[^\s,;]+)",
            re.I,
        ),
    ),
)
PRIMITIVE_ARRAY_CAST = re.compile(
    r"\b(?P<element>boolean|byte|char|short|int|long|float|double)(?P<dimensions>(?:\[\])+)"
    r" cannot be cast to (?P<target>\[+Ljava/lang/Object;)",
)
PRIMITIVE_DESCRIPTORS: dict[str, str] = dict(
    zip("boolean byte char short int long float double".split(), "ZBCSIJFD")
)
URL = re.compile(r'(?i)https?://[^\s\]\)<>"\},]+')
TOKEN = re.compile(
    r"(?i)((?:api[_-]?key|token|password|secret|authorization)[=:]\s*)[^&\s\"\)\},]+"
)
DESCRIPTOR = re.compile(r"(?:[\w$]+\.)*[\w$]+")
PACKAGE_LIMIT = 64 * 1024 * 1024
CATALOG_STATES = ("passed", "failed", "unsupported", "unverified")


def valid_digest(case):
    if not re.fullmatch("[0-9a-f]{64}", case["sha256"]):
        raise ValueError("invalid digest")
    return case["sha256"]


def archive_for(case, snapshot, catalogs):
    digest = valid_digest(case)
    source = snapshot / "packages" / (digest + ".cs3")
    size = source.stat().st_size
    if size > PACKAGE_LIMIT or sha256(source) != digest:
        raise ValueError("package size or digest mismatch")
    entries = catalogs.get(case["url"], [])
    if not entries or any(
        (
            entry.get("fileSize") not in (None, size)
            or entry.get("fileHash") not in (None, "sha256-" + digest)
        )
        for entry in entries
    ):
        raise ValueError("catalog integrity mismatch")
    return source


def read_json(path):
    return json.loads(path.read_text())


def sha256(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def sanitize(message):
    return TOKEN.sub(
        r"\1[redacted]", URL.sub("[network URL]", " ".join(message.split()))
    )[:500]


def source_id(url):
    parsed = urlsplit(url)
    return "/".join(parsed.path.strip("/").split("/")[:2]).lower()


def owner_decision(owner, plugin_class):
    namespace = plugin_class.rpartition(".")[0]
    if owner.startswith(("Lcom/lagradost/cloudstream3/", "Lcom/lagradost/api/")):
        return "Cloudstream SDK"
    if owner.startswith("Lkotlinx/coroutines/"):
        return "Kotlin coroutines"
    if owner.startswith("Lkotlinx/serialization/"):
        return "Kotlin serialization"
    if owner.startswith("Lkotlin/"):
        return "Kotlin standard library"
    if owner.startswith(("Landroid/", "Landroidx/", "Ldalvik/", "Lorg/json/")):
        return "Android compatibility"
    if owner.startswith(("Ljava/", "Ljavax/")):
        return "Java compatibility"
    if namespace and owner.startswith("L" + namespace.replace(".", "/") + "/"):
        return "Extension package"
    return "Dependency"


def extract_gap(phase, plugin_class):
    message = phase.get("error", "")
    conditional = bool(phase["http_attempts"] or phase["browser_content_attempts"])
    cast = PRIMITIVE_ARRAY_CAST.search(message)
    if cast and len(cast["dimensions"]) // 2 > cast["target"].count("["):
        source = (
            "[" * (len(cast["dimensions"]) // 2)
            + PRIMITIVE_DESCRIPTORS[cast["element"]]
        )
        return {
            "phase": phase["phase"],
            "kind": "array_assignability",
            "owner": "DEX VM",
            "symbol": f"{source} -> {cast['target']}",
            "after_stubbed_io": conditional,
        }
    for kind, pattern in BLOCKERS:
        match = pattern.search(message)
        if match is None:
            continue
        parts = match.groupdict()
        owner = parts.get("owner", "")
        if owner and not owner.endswith(";"):
            owner = (
                owner + ";"
                if owner.startswith("L") and "/" in owner
                else "L" + owner.replace(".", "/") + ";"
            )
        member = parts.get("member", "")
        signature = parts.get("signature", "")
        if kind == "field" and signature:
            signature = ":" + signature
        symbol = (
            f"{owner}->{member}{signature}" if owner and member else owner or member
        )
        return {
            "phase": phase["phase"],
            "kind": kind,
            "symbol": symbol,
            "owner": owner_decision(owner, plugin_class) if owner else "DEX VM",
            "after_stubbed_io": conditional,
        }
    return None


def deadline_interrupted(phase):
    return "runtime cancelled or execution deadline exceeded" in phase.get(
        "error", ""
    ).lower() and not (phase["http_attempts"] or phase["browser_content_attempts"])


def retryable(result):
    return (
        result.get("probe_error") == "offline probe deadline exceeded"
        or any(deadline_interrupted(phase) for phase in result["phases"])
        or deadline_interrupted(result.get("settings") or {})
    )


def verdict(phases, gaps):
    if not phases:
        return "probe_unavailable"
    discovery = phases[0]
    discovery_io = bool(
        discovery["http_attempts"] or discovery["browser_content_attempts"]
    )
    if deadline_interrupted(discovery):
        return "probe_unavailable"
    if "error" in discovery:
        if discovery_io:
            return "discovery_requires_live_inputs"
        if discovery["error"].casefold() == "plugin registered no providers":
            return "no_providers_registered"
        if gaps and gaps[0]["phase"] == "discover":
            return "offline_activation_linkage_gap"
        return "offline_activation_failed"
    if not discovery.get("output_count"):
        return (
            "discovery_requires_live_inputs"
            if discovery_io
            else "no_providers_registered"
        )
    if any(not gap["after_stubbed_io"] for gap in gaps):
        return "catalog_route_linkage_gap"
    if any(deadline_interrupted(phase) for phase in phases):
        return "probe_unavailable"
    return "ready_for_live_test"


def protected_rendering(record):
    return bool(
        record
        and record.get("outcome") == "protected_rendered"
        and protected_signals(record)
    )


def protected_signals(record):
    """Encrypted output is observable on hardware, not through a decoded-frame tap."""
    if (
        not record
        or record.get("platform") != "ios_iphone"
        or record.get("phase") != "protected_rendering_observed"
    ):
        return False
    if record.get("preparation_error"):
        return False
    elapsed = record.get("protected_seconds")
    return (
        isinstance(elapsed, (int, float))
        and math.isfinite(elapsed)
        and elapsed >= 3
        and all(
            record.get(key) is True
            for key in (
                "video_display_ready",
                "protected_seek_completed",
                "protected_seek_advanced",
                "player_item_healthy",
            )
        )
        and all(
            type(record.get(key)) is int and record[key] > 0
            for key in (
                "stream_count",
                "submitted_content_keys",
                "audio_selection_count",
            )
        )
        and record.get("video_evidence") == "protected_display_ready"
        and record.get("audio_evidence") == "protected_audio_selection_present"
        and record.get("test_exit_code", 0) == 0
        and not record.get("failure_code")
        and all(
            record.get(key)
            for key in ("provider", "title", "version", "probe_run_id", "observed_at")
        )
    )


def native_report_evidence(path, default_platform="ios_iphone"):
    report = read_json(path)
    fingerprint = report.get("packageFingerprint", "")
    if not re.fullmatch(r"[a-f0-9]{64}", fingerprint):
        return None

    def count(field):
        try:
            return max(0, int(report[field]))
        except (KeyError, TypeError, ValueError):
            return None

    phase = report.get("phase")
    stream_count = count("streams")
    width, height = count("videoWidth"), count("videoHeight")
    audio = count("audioEvidenceCount")
    audio_frames = count("audioFrameCount")
    audio_state = report.get("audioEvidence")
    has_video = bool(width and height)
    display_ready = report.get("videoDisplayReady")
    video_playable = has_video and display_ready != "false"
    has_pcm = audio_state == "decoded_pcm" and bool(audio_frames)
    media_required = report.get("mediaRequired")
    advanced = report.get("playbackTimeAdvanced") == "true"
    protected = {}
    if phase == "protected_rendering_observed":
        try:
            elapsed = float(report["observedPlaybackSeconds"])
        except (KeyError, ValueError, TypeError, OverflowError):
            return None
        if not math.isfinite(elapsed) or not report.get("observedAt"):
            return None
        protected = {
            "protected_seconds": elapsed,
            "probe_run_id": report.get("probeRunID"),
            "player_item_healthy": report.get("playerItemFailed") == "false",
            "protected_seek_completed": report.get("protectedSeekCompleted") == "true",
            "protected_seek_advanced": report.get("protectedSeekClockAdvanced")
            == "true",
            "submitted_content_keys": count("submittedContentKeys"),
            "audio_selection_count": count("audioSelectionCount"),
            "audio_evidence": audio_state
            if audio_state == "protected_audio_selection_present"
            else None,
        }
        outcome = (
            "playback_failed"
            if report.get("playerItemFailed") == "true"
            else "media_unverified"
        )
    elif phase in ("media_observed", "playing", "video_frame") and stream_count:
        if report.get("playerItemFailed") == "true":
            outcome = "playback_failed"
        elif advanced and video_playable and has_pcm:
            outcome = "played"
        elif not advanced and (has_video or has_pcm):
            outcome = "media_decoded"
        elif has_pcm and advanced:
            outcome = "audio_played" if media_required == "audio" else "audio_observed"
        elif video_playable and advanced:
            outcome = (
                "video_played" if media_required == "video" else "audio_unverified"
            )
        else:
            outcome = "media_unverified"
    elif phase == "streams" and stream_count is not None:
        outcome = "streams_observed" if stream_count else "no_streams"
    elif phase in ("details_failed", "sample_missing", "playback_failed"):
        outcome = phase
    elif (phase == "search" and count("searchItems") == 0) or (
        phase == "home" and count("homeItems") == 0
    ):
        outcome = "catalog_empty"
    elif phase in ("settings", "settings_failed") and report.get("settingsStatus"):
        outcome = "settings_observed"
    elif any(
        report.get(field) in CATALOG_STATES for field in ("homeStatus", "searchStatus")
    ):
        outcome = "catalog_observed"
    else:
        return None
    record = {
        "sha256": fingerprint,
        "name": report.get("extension"),
        "version": count("installedVersion"),
        "platform": default_platform,
        "observed_at": report.get("observedAt")
        or datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).isoformat(),
        "title": report.get("title"),
        "provider": report.get("provider"),
        "outcome": outcome,
        "phase": phase,
        "playback_provider": report.get("playbackProvider"),
        "stream_count": stream_count,
        "frame_width": width,
        "frame_height": height,
        "video_evidence": "decoded_frame" if has_video else report.get("videoEvidence"),
        "audio_evidence": "decoded_pcm"
        if has_pcm
        else (
            audio_state
            if audio_state
            in ("no_pcm_observed", "unsupported", "not_attempted", "probe_failed")
            else None
        ),
        "audio_frame_count": audio_frames,
        "audio_evidence_count": audio,
        "audio_option_count": count("audioOptionCount"),
        "failure_code": sanitize(report["failureCode"])
        if isinstance(report.get("failureCode"), str)
        else None,
        "preparation_error": sanitize(report["preparationError"])
        if isinstance(report.get("preparationError"), str)
        else None,
        "waiting_reason": sanitize(report["waitingReason"])
        if isinstance(report.get("waitingReason"), str)
        else None,
        "playback_time_advanced": advanced,
        "stream_attempts": count("streamAttempts"),
        "observed_stream_attempt": count("observedStreamAttempt"),
        "first_stream_clock_advanced": (
            report["firstStreamClockAdvanced"] == "true"
            if "firstStreamClockAdvanced" in report
            else None
        ),
        "media_required": media_required,
        "stream_format": report.get("streamFormat"),
        "catalog_route": report.get("catalogRoute"),
        "catalog_query": report.get("catalogQuery"),
        "catalog_query_sha256": query_hash
        if isinstance(query_hash := report.get("catalogQuerySHA256"), str)
        and re.fullmatch(r"[a-f0-9]{64}", query_hash)
        else None,
        "settings_verified": report.get("settingsVerified") == "true",
        "settings_status": report.get("settingsStatus"),
        "settings_actions": count("settingsActions"),
        "home_status": report.get("homeStatus"),
        "search_status": report.get("searchStatus"),
        "settings_error": sanitize(report["settingsError"])
        if isinstance(report.get("settingsError"), str)
        else None,
        "playback_error": sanitize(report["preparationError"])
        if isinstance(report.get("preparationError"), str)
        else None,
        "home_error": sanitize(report["homeError"])
        if isinstance(report.get("homeError"), str)
        else None,
        "search_error": sanitize(report["searchError"])
        if isinstance(report.get("searchError"), str)
        else None,
        "home_items": count("homeItems"),
        "search_items": count("searchItems"),
        "sample_kind": report.get("sampleKind"),
        "episode_season": count("episodeSeason"),
        "episode_number": count("episodeNumber"),
        "episode_variant": report.get("episodeVariant"),
        "video_display_ready": None
        if display_ready is None
        else display_ready == "true",
        "source": str(path),
        **protected,
    }
    if protected and protected_signals(record):
        record.update(outcome="protected_rendered", playback_time_advanced=True)
    return record


def evidence_index(paths, iphone_reports=(), simulator_reports=()):
    by_digest = defaultdict(list)
    for path in paths:
        document = read_json(path)
        if document.get("schema_version") != 1:
            raise ValueError(f"{path}: unsupported evidence schema")
        for record in document["evidence"]:
            fingerprint = record.get("sha256", "")
            outcome = record.get("outcome")
            if (
                not re.fullmatch(r"[a-f0-9]{64}", fingerprint)
                or outcome not in OBSERVED_OUTCOMES
            ):
                continue
            if outcome == "protected_rendered" and not protected_rendering(record):
                continue
            if outcome == "played" and not all(
                (record.get("stream_count") or 0) > 0 and (record.get(field) or 0) > 0
                for field in ("frame_width", "frame_height")
            ):
                continue
            by_digest[fingerprint].append(record)
    for platform, reports in (
        ("ios_iphone", iphone_reports),
        ("ios_simulator", simulator_reports),
    ):
        for path in reports:
            record = native_report_evidence(path, platform)
            if record:
                by_digest[record["sha256"]].append(record)

    for records in by_digest.values():
        records.sort(key=observation_time, reverse=True)
    return by_digest


def observation_time(row):
    value = datetime.fromisoformat(row["observed_at"].replace("Z", "+00:00"))
    return value.replace(tzinfo=value.tzinfo or timezone.utc)


def playback_record(record):
    return record["platform"].startswith("ios") and record.get("phase") not in (
        "settings",
        "settings_failed",
        "preferences",
    )


def runtime_outcome(result):
    evidence = next(
        (item for item in result["device_evidence"] if playback_record(item)), None
    )
    if evidence is not None:
        outcome = evidence["outcome"]
        if outcome in ("played", "audio_played", "video_played"):
            status = native_playback_assessment(evidence)["status"]
            if status == "audio_video_observed":
                return "playback_observed"
            if status == "audio_observed":
                return (
                    "audio_playback_observed"
                    if outcome == "audio_played"
                    else "audio_observed_video_unverified"
                )
            if status == "video_observed":
                return (
                    "video_playback_observed"
                    if outcome == "video_played"
                    else "video_observed_audio_unverified"
                )
            return "native_media_unverified"
        return OBSERVED_OUTCOMES[outcome]
    return result["offline_verdict"]


def native_playback_assessment(record):
    if record is None:
        return {"status": "unverified", "video": "unverified", "audio": "unverified"}
    if protected_rendering(record):
        return {
            "status": "protected_rendering_observed",
            "video": "protected_display_ready",
            "audio": "protected_audio_selection_present",
            "platform": record["platform"],
            "provider": record["provider"],
            "title": record["title"],
            "observed_at": record["observed_at"],
        }
    video = record.get("video_evidence") == "decoded_frame" or bool(
        record.get("frame_width") and record.get("frame_height")
    )
    audio = (
        record.get("audio_evidence") == "decoded_pcm"
        and (record.get("audio_frame_count") or 0) > 0
    )
    outcome = record["outcome"]
    advanced = record.get("playback_time_advanced") is True
    video_pass = video and record.get("video_display_ready") is not False
    if outcome in (
        "playback_failed",
        "no_streams",
        "no_episodes",
        "details_failed",
        "runtime_blocked",
        "catalog_empty",
        "sample_missing",
    ):
        status = "sample_failed"
    elif advanced and (record.get("stream_count") or 0) > 0 and video_pass and audio:
        status = "audio_video_observed"
    elif advanced and (record.get("stream_count") or 0) > 0 and audio:
        status = "audio_observed"
    elif advanced and (record.get("stream_count") or 0) > 0 and video_pass:
        status = "video_observed"
    else:
        status = "unverified"
    return {
        "status": status,
        "video": "decoded" if video else record.get("video_evidence") or "unverified",
        "audio": "decoded_pcm"
        if audio
        else (
            record.get("audio_evidence")
            if record.get("audio_evidence")
            in ("no_pcm_observed", "unsupported", "probe_failed")
            else "unverified"
        ),
        "platform": record["platform"],
        "title": record.get("title"),
        "provider": record.get("provider"),
        "observed_at": record.get("observed_at"),
    }


PARITY_MEDIA = {
    "both": {"audio_video_observed"},
    "video": {"video_observed", "audio_video_observed"},
    "audio": {"audio_observed", "audio_video_observed"},
}


def android_playback_cases(path):
    cases = read_json(path)
    if not isinstance(cases, list) or not cases:
        raise ValueError("Android playback requires a nonempty array of observed cases")
    for case in cases:
        required = (
            "sha256",
            "extension",
            "title",
            "android_version",
            "observed_at",
            "media",
        )
        if not isinstance(case, dict) or not all(
            isinstance(case.get(key), str) and case[key].strip() for key in required
        ):
            raise ValueError(
                "Android case requires a package hash, extension, title, version, time and media"
            )
        status = case.get("result", "passed")
        if (
            not re.fullmatch(r"[a-f0-9]{64}", case["sha256"])
            or case["media"] not in PARITY_MEDIA
            or "episode" not in case
            or status not in ("passed", "failed", "unverified")
        ):
            raise ValueError(
                "Android case requires a valid package hash, media, episode and result"
            )
        if any(
            case.get(field, "unverified") not in CATALOG_STATES
            for field in ("home_status", "search_status")
        ):
            raise ValueError("Invalid Android Home or Search result")
        if status == "passed" and case.get("playback_time_advanced") is not True:
            raise ValueError(
                "Android playback must advance before it can establish parity"
            )
        if case["episode"] is not None and (
            not isinstance(case["episode"], dict)
            or not all(
                type(case["episode"].get(key)) is int and case["episode"][key] >= 0
                for key in ("season", "number")
            )
        ):
            raise ValueError(
                "Android case episode must be null or specify nonnegative season and number"
            )
        if case["episode"] is not None and case["episode"].get("variant") not in (
            None,
            "Subbed",
            "Dubbed",
        ):
            raise ValueError("Android case episode variant must be Subbed or Dubbed")
        observation_time(case)
    return cases


def title_key(title):
    return " ".join((title or "").casefold().split())


def catalog_parity(android, ios):
    results = {}
    for feature in ("home", "search"):
        key = feature + "_status"
        baseline = android.get(key, "unverified")
        observed = (ios or {}).get(key) or "unverified"
        if baseline == "passed":
            result = (
                "passed"
                if observed == "passed"
                else "ios_unverified"
                if observed == "unverified"
                else "ios_failed"
            )
        elif baseline == "failed":
            result = "both_failed" if observed == "failed" else "android_failed"
        elif baseline == "unsupported":
            result = "android_unsupported"
        else:
            result = "android_unverified"
        results[feature] = {"android": baseline, "ios": observed, "result": result}
    return results


def matching_protected_render(record, case):
    return (
        protected_rendering(record)
        and record.get("version") == case.get("version")
        and record.get("provider") == case.get("provider")
        and case["media"] != "audio"
    )


def playback_parity(cases, packages, phone_fallback=None):
    by_digest = {row["sha256"]: row for row in packages}
    results = []
    for case in cases:
        package = by_digest.get(case["sha256"])
        episode = case["episode"]
        matching = []
        home_observations = []
        search_observations = []
        fallback = (phone_fallback or {}).get(case["sha256"], [])
        phone_matches = []
        primary = package["device_evidence"] if package else []
        for index, record in enumerate([*primary, *fallback]):
            is_primary = index < len(primary)
            if not record["platform"].startswith("ios") or (
                case.get("provider") and record.get("provider") != case["provider"]
            ):
                continue
            if observation_time(record) < observation_time(case):
                continue
            same_query = title_key(record.get("catalog_query")) == title_key(
                case.get("query", case["title"])
            )
            if is_primary and record.get("home_status") in CATALOG_STATES:
                home_observations.append(record)
            if (
                is_primary
                and same_query
                and record.get("search_status") in CATALOG_STATES
            ):
                search_observations.append(record)
            same_title = title_key(record.get("title")) == title_key(case["title"])
            if record["outcome"] == "catalog_empty":
                same_sample = same_query
            elif record["outcome"] in ("details_failed", "sample_missing"):
                same_sample = same_title
            elif episode is None:
                same_sample = same_title and record.get("sample_kind") == "standalone"
            else:
                same_sample = (
                    same_title
                    and record.get("sample_kind") == "episode"
                    and record.get("episode_season") == episode["season"]
                    and record.get("episode_number") == episode["number"]
                    and (
                        episode.get("variant") is None
                        or record.get("episode_variant") == episode["variant"]
                    )
                )
            if same_sample:
                if record["platform"] == "ios_iphone":
                    phone_matches.append(record)
                if is_primary:
                    matching.append(record)
        observed = max(matching, key=observation_time, default=None)
        # A simulator cannot replace a hardware-protected rendering test.
        # Keep the newer simulator result visible, and never hide a later phone failure.
        phone = max(phone_matches, key=observation_time, default=None)
        simulator = None
        if (
            observed
            and matching_protected_render(phone, case)
            and observed["platform"] == "ios_simulator"
            and observed["outcome"] == "playback_failed"
        ):
            simulator = native_playback_assessment(observed)
            observed = phone
        assessment: dict[str, object] = dict(native_playback_assessment(observed))
        if simulator:
            assessment["simulator"] = simulator
        if not package:
            result = "package_outside_scan"
        elif case.get("result") == "failed":
            result = "android_playback_failed"
        elif case.get("result") == "unverified":
            result = "android_evidence_incomplete"
        elif matching_protected_render(observed, case):
            result = "protected_rendering_observed"
        elif (
            observed is not None
            and assessment["status"] in PARITY_MEDIA[case["media"]]
            and observed.get("test_exit_code", 0) != 0
        ):
            result = "ios_verification_failed"
        elif assessment["status"] in PARITY_MEDIA[case["media"]]:
            result = "passed"
        elif (
            assessment["status"] == "sample_failed"
            or observed
            and observed.get("test_exit_code", 0) != 0
        ):
            result = "ios_playback_failed"
        else:
            result = "ios_evidence_incomplete"
        home = max(home_observations, key=observation_time, default={})
        search = max(search_observations, key=observation_time, default={})
        catalog = {
            "home_status": home.get("home_status"),
            "search_status": search.get("search_status"),
        }
        results.append(
            {
                "android": case,
                "ios": assessment,
                "result": result,
                "catalog_parity": catalog_parity(case, catalog),
            }
        )
    return results


def playback_gap(evidence, plugin_class):
    observed = next((row for row in evidence if playback_record(row)), None)
    return observed_gap(observed, plugin_class, "device") if observed else None


def observed_gap(observed, plugin_class, origin):
    if observed["outcome"] != "runtime_blocked" or not observed.get("error"):
        return None
    gap = extract_gap(
        {
            "phase": observed["phase"],
            "error": sanitize(observed["error"]),
            "http_attempts": 0,
            "browser_content_attempts": 0,
        },
        plugin_class,
    )
    if gap:
        gap["origin"] = origin
        if observed.get("provider"):
            gap["provider"] = observed["provider"]
        if isinstance(observed.get("detail"), str):
            gap["detail"] = sanitize(observed["detail"])
    return gap


def valid_probes(row):
    phases = row.get("phases") or []
    if not phases or phases[0].get("phase") != "discover":
        return False
    count = phases[0].get("output_count", 0)
    if "providers" not in row:
        # Older probe, never infer provider coverage from it.
        return tuple(p.get("phase") for p in phases) == (
            PHASES if count else PHASES[:1]
        )
    providers = row["providers"]
    if count != len(providers) or [p.get("index") for p in providers] != list(
        range(count)
    ):
        return False
    for checks, names in (
        (phases[1:], ("home", "search")),
        (row["playback_probes"], ("details", "streams")),
    ):
        expected = [(i, name) for i in range(count) for name in names]
        if [(p.get("provider_index"), p.get("phase")) for p in checks] != expected:
            return False
    return True


def reusable_phases(row):
    return (
        row.get("transport") != "fixture_replay"
        and valid_probes(row)
        and not row.get("probe_error")
        and not retryable(row)
    )


def probe_gap(phase, plugin, message):
    gap = extract_gap({**phase, "error": message}, plugin)
    symbols = phase.get("lookups", {}).get("symbols", [])
    if not gap and (
        native := re.search(r"native method (\S+) (\S+) has no JNI bridge", message)
    ):
        suffix = "->" + native[1] + native[2]
        matches = [symbol for symbol in symbols if symbol.endswith(suffix)]
        if len(matches) == 1:
            gap = {
                "kind": "native_method",
                "phase": phase["phase"],
                "symbol": matches[0],
                "owner": owner_decision(matches[0].split("->")[0], plugin),
                "after_stubbed_io": bool(
                    phase["http_attempts"] or phase["browser_content_attempts"]
                ),
            }
    if not gap:
        return None
    if gap["kind"] == "field" and ":" not in gap["symbol"]:
        matches = [
            symbol for symbol in symbols if symbol.startswith(gap["symbol"] + ":")
        ]
        if len(matches) == 1:
            gap["symbol"] = matches[0]
    if "provider_index" in phase:
        gap["provider_index"] = phase["provider_index"]
    if phase.get("activation_failed") and phase["phase"] != "settings":
        gap["phase"] = "discover"
    return gap


def collect_probe_gaps(phase, plugin):
    if not phase.get("phase"):
        return []
    hints = phase.setdefault("linkage_hints", [])
    error = phase.get("error", "").split("; recent methods:", 1)[0]
    if error:
        phase["error"] = sanitize(error)
    direct = probe_gap(phase, plugin, error) if error else None
    for diagnostic in phase.pop("diagnostic_candidates", []):
        hint = probe_gap(phase, plugin, diagnostic)
        if hint and hint != direct and hint not in hints:
            hints.append(hint)
    if direct:
        if phase.get("input") == "placeholder" and not phase.get("activation_failed"):
            if direct not in hints:
                hints.append(direct)
        else:
            return [{"origin": "offline", **direct}]
    return []


def manifest_plugin_class(path):
    with ZipFile(path) as archive:
        description = archive.getinfo("manifest.json")
        if description.file_size > 1_000_000:
            raise ValueError("oversized plugin manifest")
        manifest = json.loads(archive.read(description))
    declared_class = (
        manifest.get("pluginClassName") if isinstance(manifest, dict) else None
    )
    if not isinstance(declared_class, str) or not DESCRIPTOR.fullmatch(declared_class):
        raise ValueError("invalid plugin class")
    return declared_class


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


def direct_calls(preflight):
    """Direct package instructions, not declarations or late-bound interface dispatch."""
    return [
        gap
        for gap in preflight.get("gaps", [])
        if gap["scope"] == "package"
        and gap.get("instruction_references", 0) > 0
        and gap["kind"] not in ("interface_method", "reflective_class")
        and not metadata_reference(gap["symbol"])
    ]


def preflight_error(preflight):
    if "error" in preflight or not isinstance(preflight.get("gaps"), list):
        return preflight.get("error") or "missing preflight"
    if (
        preflight.get("package_decode_errors") != 0
        or preflight.get("shared_decode_errors") != 0
    ):
        return "incomplete instruction decoding"
    return None


def cipher_requirements(preflight):
    if "cipher_requirements" in preflight:
        return preflight["cipher_requirements"]
    return sorted(
        {
            v["value"]
            for v in preflight.get("literal_requirements", [])
            if v["selector"] == "cipher"
        }
    )


def feature_risks(gaps, features):
    """Keep transitive, interface and reflective references distinct from direct calls."""
    groups = {}
    for gap in gaps:
        if not gap.get("instruction_references") or metadata_reference(gap["symbol"]):
            continue
        for feature in features.intersection(gap.get("possible_features", [])):
            scope = gap["scope"]
            if gap["kind"] in (
                "interface_method",
                "reflective_class",
                "receiver_method",
                "native_method",
            ):
                scope += ":" + gap["kind"]
            groups.setdefault(feature, {}).setdefault(scope, set()).add(gap["symbol"])
    return {
        f: {s: sorted(symbols) for s, symbols in sorted(scopes.items())}
        for f, scopes in sorted(groups.items())
    }


def feature_coverage(reviews):
    """Count each package once per feature and once per symbol, even across scopes."""
    coverage = {}
    for row in reviews:
        for feature in row["features"]:
            summary = coverage.setdefault(
                feature,
                dict(
                    packages=0,
                    incomplete=0,
                    flagged=0,
                    by_scope=Counter(),
                    symbols=Counter(),
                ),
            )
            summary["packages"] += 1
            if row["status"] == "INCOMPLETE":
                summary["incomplete"] += 1
                continue
            groups = row["feature_risks"].get(feature, {})
            if groups:
                summary["flagged"] += 1
                summary["by_scope"].update(groups.keys())
                summary["symbols"].update(
                    {s for values in groups.values() for s in values}
                )
    for summary in coverage.values():
        summary["symbols"] = dict(
            sorted(summary["symbols"].items(), key=lambda item: (-item[1], item[0]))
        )
    return coverage


def preflight_review(row, features, previous):
    current = row["dependency_preflight"]
    error = row.get("probe_error") or preflight_error(current)
    calls = direct_calls(current) if isinstance(current.get("gaps"), list) else []
    candidates = [
        g for g in calls if features.intersection(g.get("possible_features", []))
    ]
    candidates.sort(
        key=lambda g: (
            "playback" not in g["possible_features"],
            -g["instruction_references"],
            g["symbol"],
        )
    )
    result = {key: row[key] for key in ("name", "version", "sha256")}
    result.update(
        features=sorted(features),
        candidates=candidates,
        feature_risks={} if error else feature_risks(current["gaps"], features),
        receiver_dispatch=current.get("receiver_dispatch"),
        settings_receiver_dispatch=current.get("settings_receiver_dispatch"),
        object_casts=current.get("object_casts", []),
        listener_accepts=current.get("listener_accepts", {}),
        cipher_requirements=cipher_requirements(current),
        unmapped=[g["symbol"] for g in calls if not g.get("possible_features")],
        status="INCOMPLETE" if error else "REVIEW" if candidates else "NO_DIRECT_FLAGS",
    )
    if error:
        result["error"] = error
    elif not preflight_error(previous):
        remaining = {g["symbol"] for g in current["gaps"]}
        result["no_longer_flagged"] = sorted(
            {g["symbol"] for g in direct_calls(previous)} - remaining
        )
    return result


def cached_instructions(path, probe_digest, package_digest):
    """Cache only successful decoding, never the feature decision or playback verdict."""
    try:
        content = path.read_bytes()
        checksum, data = content.split(b"\n", 1)
        if hashlib.sha256(data).hexdigest().encode() != checksum:
            return None
        record = json.loads(data)
        if (
            record["probe"] == probe_digest
            and record["package"] == package_digest
            and "object_casts" in record["instructions"]
            and not preflight_error(record["instructions"])
        ):
            return record["instructions"]
    except (OSError, ValueError, KeyError, TypeError):
        pass
    return None


def save_instructions(path, probe_digest, package_digest, preflight):
    # Keep only what preflight_review reads. Publish atomically across concurrent runs.
    instructions = {
        key: preflight[key]
        for key in ("package_decode_errors", "shared_decode_errors", "gaps")
    }
    for key in ("receiver_dispatch", "settings_receiver_dispatch"):
        if key in preflight:
            instructions[key] = preflight[key]
    instructions["object_casts"] = preflight.get("object_casts", [])
    if preflight.get("listener_accepts"):
        instructions["listener_accepts"] = preflight["listener_accepts"]
    if requirements := cipher_requirements(preflight):
        instructions["cipher_requirements"] = requirements
    data = json.dumps(
        dict(probe=probe_digest, package=package_digest, instructions=instructions),
        separators=(",", ":"),
    ).encode()
    with TemporaryDirectory(dir=path.parent) as directory:
        temp = Path(directory) / "instructions"
        temp.write_bytes(hashlib.sha256(data).hexdigest().encode() + b"\n" + data)
        temp.replace(path)


def before_live(
    entries,
    cases,
    snapshot,
    probe,
    jobs,
    output,
    strict,
    *,
    all_features=False,
    cache=None,
    refresh=False,
):
    """Run once per digest before Xcode. A static candidate is never playback evidence."""
    features = defaultdict(set)
    for case in cases:
        requested = features[case["sha256"]]
        requested.update(
            ("discover", "playback", "search" if case.get("query") else "home")
        )
        if all_features:
            requested.update(("settings", "search", "home"))
        elif case.get("open_settings") or case.get("settings_plan"):
            requested.add("settings")
    packages = {p["sha256"]: p for p in entries if p["sha256"] in features}
    if packages.keys() != features.keys():
        raise ValueError("Selected package absent from preflight inputs")

    def check(meta):
        key = meta["sha256"]
        path = (
            cache / (key + ".json")
            if cache and re.fullmatch("[0-9a-f]{64}", key)
            else None
        )
        reused = False
        if meta.get("integrity_error"):
            row = dict(
                meta, probe_error=meta["integrity_error"], dependency_preflight={}
            )
        elif path and not refresh and (prior := cached_instructions(path, digest, key)):
            # Only the quick screen supplies a cache, after archive_for verified
            # the bytes, size and catalog hash on this invocation.
            row = dict(meta, dependency_preflight=prior)
            reused = True
        else:
            row = run_package(meta, binary, snapshot, {}, [], preflight_only=True)
            if (
                path
                and not row.get("probe_error")
                and not preflight_error(row["dependency_preflight"])
            ):
                save_instructions(path, digest, key, row["dependency_preflight"])
        return preflight_review(
            row, features[key], meta.get("dependency_preflight", {})
        ), reused

    print(
        f"Checking direct API calls in {len(packages)} packages before playback…",
        flush=True,
    )
    with TemporaryDirectory(prefix="playback-preflight-") as directory:
        binary = Path(directory) / "runtime-probe"
        shutil.copy2(probe, binary)
        digest = sha256(binary)
        if cache:
            cache.mkdir(parents=True, exist_ok=True)
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            results = list(pool.map(check, packages.values()))
    reviews = [row for row, _ in results]
    reused = sum(hit for _, hit in results)
    counts = Counter(row["status"] for row in reviews)
    symbols = Counter()
    for row in reviews:
        symbols.update({g["symbol"] for g in row["candidates"]})
        if row["status"] != "NO_DIRECT_FLAGS" and (
            len(reviews) <= 24 or row.get("error")
        ):
            playback = sum(
                "playback" in gap["possible_features"] for gap in row["candidates"]
            )
            detail = row.get("error") or (
                f"{len(row['candidates'])} candidates ({playback} playback); "
                f"first: {row['candidates'][0]['symbol']}"
            )
            print(f"{row['status']} {row['name']} v{row['version']}: {detail}")
    listeners = sum(bool(row["listener_accepts"].get("count")) for row in reviews)
    if listeners:
        print(
            f"{listeners} packages call ServerSocket.accept; verify guest playback lifetime separately."
        )
    output.parent.mkdir(parents=True, exist_ok=True)
    coverage = feature_coverage(reviews)
    # Direct call counts exclude interface, receiver and shared library risks.
    # The strict gate and the feature table must agree across all scopes.
    flagged_packages = sum(bool(row["feature_risks"]) for row in reviews)
    indirect_only = sum(
        bool(row["feature_risks"]) and not row["candidates"] for row in reviews
    )
    report = dict(
        listener_packages=listeners,
        probe_sha256=digest,
        counts=counts,
        packages=reviews,
        reused_decodes=reused,
        feature_coverage=coverage,
        flagged_packages=flagged_packages,
        indirect_only_packages=indirect_only,
        candidates_by_package_count=dict(
            sorted(symbols.items(), key=lambda pair: (-pair[1], pair[0]))
        ),
    )
    write_report(output, json.dumps(report, indent=2) + "\n")
    unmapped = sum(len(row["unmapped"]) for row in reviews)
    for name, summary in sorted(coverage.items()):
        print(
            f"Static {name}: {summary['flagged']}/{summary['packages']} packages flagged across all scopes, "
            f"{len(summary['symbols'])} distinct symbols, {summary['incomplete']} incomplete",
            flush=True,
        )
    print(
        f"All scopes: {flagged_packages}/{len(reviews)} flagged packages ({indirect_only} indirect only)"
    )
    print(
        f"Static only: direct {dict(counts)}, {reused} decodes reused, {len(symbols)} candidate APIs, "
        f"{unmapped} unmapped package references → {output}",
        flush=True,
    )
    if strict and (flagged_packages or symbols or counts["INCOMPLETE"]):
        raise SystemExit(
            "Stopped before native tests: review the API candidates or incomplete checks."
        )
    return report


def summarize_preflight(results, references):
    grouped = {}
    artifacts = defaultdict(set)
    literals = defaultdict(set)
    coverage = Counter()
    scanned = 0
    for row in results:
        preflight = row["dependency_preflight"]
        if "gaps" not in preflight:
            continue
        scanned += 1
        for field in (
            "package_methods_checked",
            "package_decode_errors",
            "shared_methods_checked",
            "shared_decode_errors",
        ):
            coverage[field] += preflight.get(field, 0)
        coverage["dynamic_lookup_sites"] += sum(
            site["count"] for site in preflight.get("dynamic_lookup_sites", [])
        )
        for requirement in preflight.get("literal_requirements", []):
            literals[requirement["selector"], requirement["value"]].add(row["sha256"])
        observed = defaultdict(list)
        for gap in row["gaps"]:
            if not gap["after_stubbed_io"]:
                observed[gap["kind"], gap["symbol"]].append(gap)
        for gap in preflight["gaps"]:
            key = (gap["kind"], gap["symbol"])
            owner = owner_decision(
                gap["symbol"].partition("->")[0], row["plugin_class"]
            )
            if gap["kind"] in (
                "opcode",
                "bytecode_decode",
                "array_assignability",
                "object_assignability",
            ):
                owner = "DEX VM"
            group = grouped.setdefault(
                (owner, *key),
                {
                    "packages": 0,
                    "direct": 0,
                    "observed": 0,
                    "repositories": set(),
                    "examples": [],
                    "observations": [],
                    "instruction_references": 0,
                    "site_examples": [],
                    "candidate_artifacts": references.candidates(gap["symbol"]),
                },
            )
            group["packages"] += 1
            group["direct"] += gap["scope"] == "package"
            group["instruction_references"] += gap.get("instruction_references", 0)
            if gap.get("sites") and len(group["site_examples"]) < 3:
                group["site_examples"].append(
                    {"package": row["name"], **gap["sites"][0]}
                )
            observed_kind = (
                "method" if gap["kind"] == "interface_method" else gap["kind"]
            )
            if matching := observed.get((observed_kind, gap["symbol"])):
                group["observed"] += 1
                for event in matching:
                    group["observations"].append(
                        {
                            "package": row["name"],
                            "version": row["version"],
                            "sha256": row["sha256"],
                            "phase": event["phase"],
                            "origin": event["origin"],
                            "detail": event.get("detail"),
                        }
                    )
            group["repositories"].add(row["source_repo"])
            if len(group["examples"]) < 3:
                group["examples"].append(f"{row['name']} v{row['version']}")
            if gap["kind"] != "interface_method" and not metadata_reference(
                gap["symbol"]
            ):
                for candidate in group["candidate_artifacts"]:
                    artifacts[candidate].add(row["sha256"])
    ranked = [
        {
            "owner": owner,
            "kind": kind,
            "symbol": symbol,
            **group,
            "metadata": metadata_reference(symbol),
            "repositories": sorted(group["repositories"]),
        }
        for (owner, kind, symbol), group in grouped.items()
    ]
    ranked.sort(
        key=lambda row: (
            -row["observed"],
            row["metadata"] or row["kind"] == "interface_method",
            not row["instruction_references"],
            -len(row["repositories"]),
            -row["direct"],
            -row["packages"],
            row["symbol"],
        )
    )
    requirements = [
        {"selector": selector, "value": value, "packages": len(packages)}
        for (selector, value), packages in sorted(literals.items())
    ]
    return {
        "packages_checked": scanned,
        "packages_without_preflight": len(results) - scanned,
        **coverage,
        "gaps_ranked": ranked,
        "literal_requirements": requirements,
        "candidate_artifacts": dict(
            sorted(
                ((k, len(v)) for k, v in artifacts.items()),
                key=lambda entry: (-entry[1], entry[0]),
            )
        ),
    }


def metadata_reference(symbol):
    return symbol.startswith(
        ("Ldalvik/annotation/", "Lorg/jetbrains/annotations/")
    ) or symbol in {
        "Lkotlin/Metadata;",
        "Lkotlin/coroutines/jvm/internal/DebugMetadata;",
        "Lkotlin/jvm/internal/SourceDebugExtension;",
    }


class AndroidApi:
    """Find the highest public Android declaration of a referenced method."""

    def __init__(self, jar):
        self.jar = jar
        self.classes = {}

    def methods(self, name):
        if name not in self.classes:
            try:
                output = subprocess.run(
                    ["javap", "-classpath", self.jar, "-public", "-s", name],
                    capture_output=True,
                    text=True,
                    timeout=5,
                    check=True,
                ).stdout
            except (OSError, subprocess.SubprocessError):
                self.classes[name] = (None, set())
                return self.classes[name]
            parent = None
            methods = set()
            previous = ""
            for line in output.splitlines():
                line = line.strip()
                declaration = re.match(r".*\bclass [\w.$]+ extends ([\w.$]+)", line)
                if declaration:
                    parent = declaration.group(1)
                if line.startswith("descriptor: (") and "(" in previous:
                    member = previous.split("(", 1)[0].split()[-1]
                    methods.add(member + line.removeprefix("descriptor: "))
                previous = line
            self.classes[name] = (parent, methods)
        return self.classes[name]

    def canonical(self, symbol):
        if not symbol.startswith("Landroid/") or "->" not in symbol:
            return symbol
        owner, method = symbol.split("->", 1)
        if method.startswith("<"):
            return symbol
        parent = owner[1:-1].replace("/", ".")
        highest = parent
        seen = set()
        while parent and parent.startswith("android.") and parent not in seen:
            seen.add(parent)
            ancestor, methods = self.methods(parent)
            if method in methods:
                highest = parent
            parent = ancestor
        return "L" + highest.replace(".", "/") + ";->" + method


# Each hint identifies the next observable transition. Capability failures and
# missing verification evidence can occur at the same stage for different reasons.
TRIAGE_HINTS = {
    "missing_runtime_symbol": "Reproduce the exact guest symbol and compare its declaration with the Android SDK or dependency.",
    "external_input_required": "Replay a known sample through the real HTTP or browser path before diagnosing link extraction.",
    "provider_not_registered": "Check package settings and whether the extension registers a streaming provider on Android.",
    "offline_probe_inconclusive": "Retry the exact package in isolation and inspect probe diagnostics.",
    "guest_route_error": "Inspect the guest exception with the same provider configuration on Android and iOS.",
    "native_sample_required": "Run a known movie, episode, or audio station through extraction and the native player.",
    "catalog_sample_unavailable": "Compare search or Home for the same provider and title on Android and iOS.",
    "details_unavailable": "Inspect the title-load exception and compare the payload and response with Android.",
    "no_stream_callbacks": "Trace the provider and extractor callbacks for the same title before testing transport or codecs.",
    "native_media_required": "Open a resolved link in the native player and capture video, PCM, and clock evidence.",
    "native_transport_error": "Inspect player request status, required headers, and expiry for the selected stream.",
    "native_player_error": "Inspect the native error code and replay the selected stream to isolate transport, format, or decode.",
    "playback_clock_stalled": "Inspect the player's waiting reason and segment delivery before attributing the stall to audio.",
    "video_frame_missing": "Inspect the selected video rendition, decoder, and display path.",
    "audio_capture_unavailable": "Repeat with a working native PCM capture path before diagnosing the audio stream.",
    "audio_pcm_missing": "Inspect the selected audio track and codec, then test PCM output for the same stream on Android and iOS.",
    "media_evidence_incomplete": "Capture the missing native samples and display state for the selected stream.",
    "live_test_failed": "Read the test log and rerun the exact sample before marking playback as passed.",
}


def native_triage(observed):
    if protected_rendering(observed):
        return None
    assessment = native_playback_assessment(observed)
    required = observed.get("media_required") or "both"
    outcome = observed["outcome"]
    if outcome in ("catalog_empty", "sample_missing"):
        return "catalog_sample_unavailable", observed.get("phase") or "search"
    if outcome in ("no_episodes", "details_failed"):
        return "details_unavailable", "details"
    if outcome == "runtime_blocked":
        return "guest_route_error", observed.get("phase") or "discover"
    if outcome == "no_streams":
        return "no_stream_callbacks", "streams"
    code = observed.get("failure_code") or ""
    if outcome == "playback_failed" or code:
        return (
            "native_transport_error"
            if "NSURLErrorDomain:" in code
            else "native_player_error"
        ), "player"
    if outcome == "streams_observed":
        return "native_media_required", "player"
    if outcome == "catalog_observed":
        return "native_sample_required", "streams"
    if not observed.get("playback_time_advanced"):
        return "playback_clock_stalled", "player"
    if required != "audio" and (
        assessment["video"] != "decoded" or observed.get("video_display_ready") is False
    ):
        return "video_frame_missing", "video"
    if required != "video" and assessment["audio"] != "decoded_pcm":
        if observed.get("audio_evidence") in ("unsupported", "probe_failed"):
            return "audio_capture_unavailable", "audio"
        if observed.get("audio_evidence") == "no_pcm_observed":
            return "audio_pcm_missing", "audio"
        return "media_evidence_incomplete", "audio"
    if required != "audio" and observed.get("video_display_ready") is not True:
        return "media_evidence_incomplete", "video"
    if observed.get("test_exit_code", 0) != 0:
        return "live_test_failed", "player"
    return None


def playback_triage(row):
    issues = [
        {
            "reason": "missing_runtime_symbol",
            "stage": gap["phase"],
            "evidence": gap["origin"],
            "symbol": gap.get("canonical_symbol", gap["symbol"]),
        }
        for gap in row["gaps"]
        if gap["phase"] != "settings" and not gap["after_stubbed_io"]
    ]
    seen_samples = set()
    for observed in row["device_evidence"]:
        if not playback_record(observed):
            continue
        sample = tuple(
            observed.get(key)
            for key in (
                "platform",
                "provider",
                "title",
                "episode_season",
                "episode_number",
                "catalog_route",
                "catalog_query",
                "media_required",
            )
        )
        if sample in seen_samples:
            continue
        seen_samples.add(sample)
        if (diagnosis := native_triage(observed)) is None:
            continue
        reason, stage = diagnosis
        issues.append(
            {
                "reason": reason,
                "stage": stage,
                "evidence": "device",
                "title": observed.get("title"),
                "provider": observed.get("provider"),
                "failure_code": observed.get("failure_code"),
                "waiting_reason": observed.get("waiting_reason"),
                "audio_options": observed.get("audio_option_count"),
            }
        )
    if issues or seen_samples:
        return issues

    status = row["offline_verdict"]
    if status == "no_providers_registered":
        return [
            {
                "reason": "provider_not_registered",
                "stage": "discover",
                "evidence": "offline",
            }
        ]
    if status == "probe_unavailable":
        return [
            {
                "reason": "offline_probe_inconclusive",
                "stage": "offline_probe",
                "evidence": "inconclusive",
            }
        ]
    boundary = None
    for phase in row["phases"]:
        if phase["http_attempts"] or phase["browser_content_attempts"]:
            boundary = boundary or phase
        elif phase.get("error"):
            return [
                {
                    "reason": "guest_route_error",
                    "stage": phase["phase"],
                    "evidence": "offline",
                    "error": phase["error"],
                }
            ]
    if boundary:
        transport = "browser" if boundary["browser_content_attempts"] else "http"
        return [
            {
                "reason": "external_input_required",
                "stage": boundary["phase"],
                "evidence": "offline_boundary",
                "transport": transport,
            }
        ]
    return [
        {
            "reason": "native_sample_required",
            "stage": "streams",
            "evidence": "unverified",
        }
    ]


def summarize_triage(results):
    groups = defaultdict(
        lambda: {"packages": set(), "repositories": set(), "examples": []}
    )
    counts = defaultdict(set)
    for row in results:
        row["playback_triage"] = playback_triage(row)
        for issue in row["playback_triage"]:
            key = (
                issue["reason"],
                issue["stage"],
                issue["evidence"],
                issue.get("symbol"),
            )
            group = groups[key]
            digest = row["sha256"]
            if digest not in group["packages"] and len(group["examples"]) < 3:
                group["examples"].append(
                    {"package": row["name"], "sha256": digest, **issue}
                )
            group["packages"].add(digest)
            group["repositories"].add(row["source_repo"])
            counts[issue["reason"]].add(digest)
    ranked = [
        {
            "reason": reason,
            "stage": stage,
            "evidence": evidence,
            "symbol": symbol,
            "packages": len(group["packages"]),
            "repositories": len(group["repositories"]),
            "next_check": TRIAGE_HINTS[reason],
            "examples": group["examples"],
        }
        for (reason, stage, evidence, symbol), group in groups.items()
    ]
    evidence_order = {
        "device": 0,
        "bridge": 1,
        "offline": 2,
        "offline_boundary": 3,
        "inconclusive": 4,
        "unverified": 5,
    }
    ranked.sort(
        key=lambda group: (
            evidence_order[group["evidence"]],
            -group["repositories"],
            -group["packages"],
            group["stage"],
            group["reason"],
            group["symbol"] or "",
        )
    )
    return {reason: len(digests) for reason, digests in sorted(counts.items())}, ranked


def summarize(results, android_api=None):
    counters = Counter(row["offline_verdict"] for row in results)
    grouped = defaultdict(
        lambda: {
            "packages": set(),
            "repos": set(),
            "phases": set(),
            "unconditional": set(),
            "device": set(),
            "bridge": set(),
            "actionable_repos": set(),
        }
    )
    comparisons = Counter()
    media = {field: Counter() for field in ("video", "audio", "clock")}
    playback = Counter()
    for row in results:
        for gap in row["gaps"]:
            symbol = gap["symbol"]
            if (
                android_api is not None
                and gap["kind"] == "method"
                and gap["owner"] == "Android compatibility"
            ):
                canonical = android_api.canonical(symbol)
                if canonical != symbol:
                    gap["canonical_symbol"] = canonical
                    symbol = canonical
            key = (gap["owner"], gap["kind"], symbol)
            group = grouped[key]
            group["packages"].add(row["sha256"])
            group["repos"].add(row["source_repo"])
            group["phases"].add(gap["phase"])
            if gap["origin"] == "device":
                group["device"].add(row["sha256"])
                group["actionable_repos"].add(row["source_repo"])
            elif gap["origin"] == "bridge":
                group["bridge"].add(row["sha256"])
                group["actionable_repos"].add(row["source_repo"])
            elif not gap["after_stubbed_io"]:
                group["unconditional"].add(row["sha256"])
                group["actionable_repos"].add(row["source_repo"])
        observed = next((e for e in row["device_evidence"] if playback_record(e)), None)
        if observed:
            comparisons[(observed["outcome"], row["offline_verdict"])] += 1
        playback[native_playback_assessment(observed)["status"]] += 1
        observed = observed or {}
        decoded_frame = bool(
            observed.get("frame_width") and observed.get("frame_height")
        )
        clock = (
            observed.get("playback_time_advanced")
            if observed.get("phase")
            in (
                "media_observed",
                "playing",
                "video_frame",
            )
            else None
        )
        media["video"][
            "decoded_frame"
            if decoded_frame
            else observed.get("video_evidence") or "unverified"
        ] += 1
        media["audio"][observed.get("audio_evidence") or "unverified"] += 1
        media["clock"][
            {True: "advanced", False: "not_observed", None: "unverified"}[clock]
        ] += 1
    gaps = [
        {
            "owner": owner,
            "kind": kind,
            "symbol": symbol,
            "repos": sorted(group["repos"]),
            "packages": len(group["packages"]),
            "before_stubbed_io": len(group["unconditional"]),
            "device_confirmed": len(group["device"]),
            "bridge_confirmed": len(group["bridge"]),
            "actionable_repos": sorted(group["actionable_repos"]),
            "phases": sorted(group["phases"]),
        }
        for (owner, kind, symbol), group in grouped.items()
    ]
    gaps.sort(
        key=lambda row: (-len(row["actionable_repos"]), -row["packages"], row["symbol"])
    )
    triage_counts, triage_ranked = summarize_triage(results)
    return {
        "scanned_packages": len(results),
        "offline_checks_reused": sum(
            bool(row.get("offline_reused")) for row in results
        ),
        "source_repositories": len({row["source_repo"] for row in results}),
        "offline_verdicts": dict(sorted(counters.items())),
        "evidence_adjusted_verdicts": dict(
            sorted(Counter(row["verdict"] for row in results).items())
        ),
        "native_playback_statuses": dict(sorted(playback.items())),
        "offline_settings_statuses": dict(
            sorted(
                Counter(
                    row["settings"]["status"] for row in results if "settings" in row
                ).items()
            )
        ),
        "ios_media_evidence": {
            field: dict(sorted(counts.items())) for field, counts in media.items()
        },
        "gaps_by_repository_count": gaps,
        "playback_triage_counts": triage_counts,
        "playback_triage_ranked": triage_ranked,
        "ios_observation_comparison": [
            {"device_outcome": state, "offline_verdict": predicted, "packages": count}
            for (state, predicted), count in sorted(comparisons.items())
        ],
    }


def scope_packages(entries, static, maintained_sources, require_current_android):
    selected = []
    excluded = Counter()
    for row in entries:
        reference = static.get(row["sha256"])
        source = (reference or {}).get("source") or source_id(row["url"])
        if maintained_sources and source.lower() not in maintained_sources:
            excluded["outside_maintained_sources"] += 1
        elif require_current_android and str(row.get("catalog_status")) == "0":
            excluded["marked_down_in_catalog"] += 1
        elif require_current_android and (
            reference is None or "prerelease" not in reference.get("unresolved", {})
        ):
            excluded["no_exact_current_android_reference"] += 1
        elif require_current_android and any(
            gap[0] in ("CloudStream SDK", "Extension-local")
            for gap in reference["unresolved"]["prerelease"]
        ):
            excluded["unresolved_on_current_android"] += 1
        else:
            selected.append(row)
    return selected, dict(excluded)


def live_result(case, report, native, exit_code):
    actual = report.get("packageFingerprint")
    if actual and actual != case["sha256"]:
        return "package_changed"
    if native is None:
        return "no_observation"
    playback = native_playback_assessment(native)
    if playback["status"] == "sample_failed":
        return "sample_failed"
    if (
        case.get("title") and title_key(native["title"]) != title_key(case["title"])
    ) or (case.get("provider") and native["provider"] != case["provider"]):
        return "sample_mismatch"
    if (
        native.get("playback_provider")
        and native["playback_provider"] != native["provider"]
    ):
        return "playback_provider_mismatch"
    if episode := case.get("episode"):
        if (native["episode_season"], native["episode_number"]) != (
            episode["season"],
            episode["number"],
        ) or (
            episode.get("variant") is not None
            and native.get("episode_variant") != episode["variant"]
        ):
            return "sample_mismatch"
    media = case.get("media", "both")
    if (
        playback["status"] not in PARITY_MEDIA[media]
        or native["phase"] != "media_observed"
        or report.get("playerItemFailed") != "false"
        or (
            media != "audio"
            and (
                native["video_display_ready"] is not True
                or report.get("videoEvidence") != "decoded_frame"
            )
        )
    ):
        return "media_unverified"
    return "passed" if exit_code == 0 else "test_failed"


def required_feature_failure(case, features):
    if case.get("open_settings") and features["settings"] not in ("opened", "passed"):
        return (
            "settings_failed"
            if features["settings"] == "failed"
            else "settings_unverified"
        )
    if "settings_plan" in case and features["settings"] != "passed":
        return (
            "settings_failed"
            if features["settings"] == "failed"
            else "settings_unverified"
        )
    for feature in ("home", "search"):
        expected = case.get(feature + "_status")
        required = expected == "passed" or (
            case.get("auto_sample") and features[feature] != "unsupported"
        )
        if required and features[feature] != "passed":
            return feature + "_" + features[feature]
    return None


def write_report(destination, contents):
    destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=destination.parent) as directory:
        temporary = Path(directory) / "report"
        temporary.write_text(contents)
        temporary.replace(destination)


def main(
    live_evidence=None, *, build_root=None, argv=None, public_observations=False,
    api_report=None, live_report=None,
):
    from extension_dependency_references import DependencyReferences, reference_argument
    from extension_feature_requirements import feature_requirements
    from extension_local_references import LocalDeclarations, installed_android

    parser = argparse.ArgumentParser(description=__doc__)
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
        write_api_report=api_report, write_live_matrix=live_report,
        live_matrix=None, device=None, derived_data=None,
        skip_live_build=False, strict_preflight=False, cases_only=False,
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
            "--derived-data", type=Path, default=(build_root or ROOT) / "Build/DerivedData"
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
    if args.android_api_jar is not None and (
        not args.android_api_jar.is_file() or shutil.which("javap") is None
    ):
        parser.error("--android-api-jar requires an existing jar and javap")
    if args.require_current_android and not args.android_reference:
        parser.error("--require-current-android requires --android-reference")
    evidence = evidence_index(args.evidence, args.iphone_report, args.simulator_report)
    entries = {}
    for row in archive_rows:
        if row["status"] == "downloaded":
            origin = catalogs[row["url"]][0]
            entries.setdefault(
                row["sha256"], {**origin, **row, "catalog_status": origin.get("status")}
            )
    selected, excluded = scope_packages(
        entries.values(),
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
    for row in rows:
        review = preflight_review(
            row, {"discover", "home", "search", "playback", "settings"}, {}
        )
        row["api_review"] = {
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
    declarations = LocalDeclarations(rows, coordinates, android, cache, args.jobs)
    report = {
        "feature_requirements": feature_requirements(
            rows, declarations, owner_decision, metadata_reference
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
        "android_api_jar_sha256": sha256(args.android_api_jar)
        if args.android_api_jar
        else None,
        "dependency_reference_sha256": {
            coordinate: sha256(path) for coordinate, path in coordinates
        },
        "catalog_repositories": len({row["catalog_repo"] for row in rows}),
        "excluded_from_scope": excluded,
        "live_matrix": live,
        "android_playback_parity": parity,
        "api_review_counts": review_counts,
        "serial_retries": len(retry),
        "download_failures_before_probe": sum(
            row["status"] != "downloaded" for row in archive_rows
        ),
        "summary": summarize(
            rows, AndroidApi(args.android_api_jar) if args.android_api_jar else None
        ),
        "dependency_preflight": summarize_preflight(rows, references),
        "packages": rows,
    }
    write_report(args.output, json.dumps(report, indent=2) + "\n")
    if args.write_api_report:
        from extension_probe_coverage import markdown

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
            "feature_requirements": requirements["features"],
            "registered_providers": coverage["registered_providers"],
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
        and (review_counts["REVIEW"] or review_counts["INCOMPLETE"])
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
