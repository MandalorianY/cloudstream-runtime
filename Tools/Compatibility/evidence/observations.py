"""Read saved native observations and assess what they demonstrate."""

import math
import re
from collections import defaultdict
from datetime import datetime, timezone

from catalog.artifacts import read_json, sanitize
from evidence.linkage import extract_gap

CATALOG_STATES = ("passed", "failed", "unsupported", "unverified")


PARITY_MEDIA = {
    "both": {"audio_video_observed"},
    "video": {"video_observed", "audio_video_observed"},
    "audio": {"audio_observed", "audio_video_observed"},
}


def title_key(title):
    return " ".join((title or "").casefold().split())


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
    actual_provider = record.get("playback_provider")
    return (
        record["platform"].startswith("ios")
        and record.get("phase") not in ("settings", "settings_failed", "preferences")
        and record.get("outcome") != "catalog_observed"
        and (not actual_provider or actual_provider == record.get("provider"))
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
    if any(
        item["platform"].startswith("ios") and item["outcome"] == "catalog_observed"
        for item in result["device_evidence"]
    ):
        return OBSERVED_OUTCOMES["catalog_observed"]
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
