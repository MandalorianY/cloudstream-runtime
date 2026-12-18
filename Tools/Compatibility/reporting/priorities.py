"""Aggregate package and preflight evidence into actionable priorities."""

import re
import subprocess
from collections import Counter, defaultdict

from evidence.observations import (
    native_playback_assessment,
    playback_record,
    protected_rendering,
)
from evidence.linkage import metadata_reference, owner_decision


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
