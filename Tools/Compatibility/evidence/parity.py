"""Match exact Android playback cases with observed iOS evidence."""

import re

from catalog.artifacts import read_json

from evidence.observations import (
    CATALOG_STATES,
    PARITY_MEDIA,
    native_playback_assessment,
    observation_time,
    playback_record,
    protected_rendering,
    title_key,
)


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
    measured_catalog_states = set(CATALOG_STATES) - {"unverified"}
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
            if is_primary and record.get("home_status") in measured_catalog_states:
                home_observations.append(record)
            if (
                is_primary
                and same_query
                and record.get("search_status") in measured_catalog_states
            ):
                search_observations.append(record)
            if not playback_record(record):
                continue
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
