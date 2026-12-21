"""Measure probe coverage without treating lookups, network cutoffs or links as playback."""

from collections import Counter, defaultdict
from datetime import UTC, datetime
from hashlib import sha256

from evidence.observations import (
    CATALOG_STATES,
    native_playback_assessment,
    observation_time,
    title_key,
)
from evidence.phases import external_input, output_status

NATIVE_FEATURES = ("home", "search", "settings", "playback")
UNDATED = datetime.min.replace(tzinfo=UTC)


def observations(row):
    yield from row["phases"]
    if row.get("settings", {}).get("phase"):
        yield row["settings"]
    yield from row.get("playback_probes", ())


def stage_status(check):
    if external_input(check):
        return "external_input_required"
    if check.get("error") == "plugin registered no providers":
        return "no_providers"
    if check.get("activation_failed"):
        return "activation_failed"
    if check.get("status"):
        return check["status"]
    if check.get("error"):
        return "error"
    return output_status(check)


def offline_statuses(row):
    # Package counts must not depend on which registered provider was last.
    results = defaultdict(set)
    for check in row["phases"]:
        results[check["phase"]].add(stage_status(check))
    results["settings"].add(row.get("settings", {}).get("status", "not_run"))
    for check in row.get("playback_probes", ()):
        if check["phase"] == "streams":
            results["playback"].add(
                "placeholder_only"
                if check.get("input") == "placeholder"
                else stage_status(check)
            )
    return {
        key: next(iter(values)) if len(values) == 1 else "mixed_providers"
        for key, values in results.items()
    }


def native_samples(record, names):
    """Keep package settings separate from provider and playback observations."""
    platform = record.get("platform")
    if platform not in ("ios_iphone", "ios_simulator"):
        return
    observed = observation_time(record) if record.get("observed_at") else UNDATED
    settings = record.get("settings_status")
    if isinstance(settings, str) and settings and settings != "unverified":
        yield "settings", (None, platform), observed, settings

    provider = record.get("provider")
    if (
        not isinstance(provider, str)
        or not provider
        or (names and names[provider] != 1)
    ):
        return
    query = record.get("catalog_query_sha256")
    if not isinstance(query, str) or not query:
        legacy = record.get("catalog_query")
        query = (
            sha256(legacy.encode("utf-8", "surrogatepass")).hexdigest()
            if isinstance(legacy, str) and legacy
            else None
        )
    scope = provider, platform
    for feature in ("home", "search"):
        status = record.get(feature + "_status")
        if status in CATALOG_STATES and status != "unverified":
            # Unknown queries cannot replace another Search observation.
            key = scope + (query,) if feature == "search" else scope
            yield (
                feature,
                key,
                UNDATED if feature == "search" and not query else observed,
                status,
            )

    if (
        not isinstance(title := record.get("title"), str)
        or not title.strip()
        or record.get("outcome")
        in (
            None,
            "catalog_observed",
            "catalog_empty",
            "settings_observed",
            "sample_missing",
        )
        or record.get("playback_provider") not in (None, provider)
    ):
        return
    route = record.get("catalog_route")
    key = scope + (
        route,
        query if route == "search" else None,
        title_key(title),
        record.get("sample_kind"),
        record.get("episode_season"),
        record.get("episode_number"),
        record.get("episode_variant"),
        record.get("media_required") or "both",
    )
    status = native_playback_assessment(record)["status"]
    # Hardware-protected receipts already verify the provider and device separately.
    if status not in ("sample_failed", "protected_rendering_observed") and (
        record.get("playback_provider") != provider
        or record.get("test_exit_code", 0) != 0
    ):
        status = "unverified"
    yield (
        "playback",
        key,
        UNDATED if route == "search" and not query else observed,
        status,
    )


def native_statuses(row):
    """Use the latest receipt for the same scope, not the first for the package."""
    providers = row.get("providers", ())
    names = Counter(p["name"] for p in providers)
    latest = defaultdict(dict)
    for record in row.get("device_evidence", ()):
        for feature, key, observed, status in native_samples(record, names):
            previous, values = latest[feature].get(key, (UNDATED, set()))
            if observed >= previous:
                # Conflicting equally recent reports are mixed, never a pass.
                latest[feature][key] = (
                    observed,
                    {status} | (values if observed == previous else set()),
                )
    for feature in NATIVE_FEATURES:
        by_provider = defaultdict(set)
        for (provider, *_), (_, values) in latest[feature].items():
            by_provider[provider].update(values)
        for p in providers if feature != "settings" else ():
            if p.get("supports_" + feature) is not False:
                by_provider.setdefault(p["name"], {"unverified"})
        distinct = {frozenset(values) for values in by_provider.values()}
        states = set().union(*distinct)
        if len(states) <= 1:
            yield feature, next(iter(states), "unverified")
        else:
            yield (
                feature,
                "mixed_providers" if len(distinct) > 1 else "mixed_observations",
            )


def probe_coverage(rows, feature_for):
    stages = defaultdict(Counter)
    lookups = defaultdict(lambda: defaultdict(Counter))
    native = defaultdict(Counter)
    providers = 0
    truncated = 0
    for row in rows:
        providers += len(row.get("providers", ()))
        for feature, status in native_statuses(row):
            native[feature][status] += 1
        for obs in observations(row):
            stage = obs["phase"]
            mode = obs.get("input") or obs.get("query_source") or "default"
            if obs.get("status") == "unsupported":
                mode = "not_applicable"
            stages[stage, mode][stage_status(obs)] += 1
            if obs.get("activation_failed") and stage != "discover":
                continue
            trace = obs.get("lookups", {})
            truncated += bool(trace.get("truncated"))
            for symbol in trace.get("symbols", ()):
                lookups[feature_for(stage)][symbol][stage + ":" + mode] += 1
    return {
        "registered_providers": providers,
        "truncated_traces": truncated,
        "stages": [
            {"stage": stage, "input": mode, "counts": dict(sorted(values.items()))}
            for (stage, mode), values in sorted(stages.items())
        ],
        "native_package_statuses": {
            key: dict(sorted(values.items())) for key, values in sorted(native.items())
        },
        "lookup_counts": {
            key: len(entries) for key, entries in sorted(lookups.items())
        },
        "lookups": {
            feature: {
                symbol: dict(sorted(counts.items()))
                for symbol, counts in sorted(entries.items())
            }
            for feature, entries in sorted(lookups.items())
        },
    }


def markdown(report):
    """Human-sized evidence index. Full per-package observations stay in the JSON report."""
    requirements = report["feature_requirements"]
    coverage = requirements["probe_coverage"]
    names = ("discover", "home", "search", "playback", "settings")
    blockers = sum(
        any(
            set(counts) & {"offline", "bridge", "device"}
            for counts in target["features"].values()
        )
        for target in requirements["targets"]
    )

    def code(text):
        return (
            "`" + " ".join(str(text).split()).replace("`", "'").replace("|", "¦") + "`"
        )

    lines = [
        "# Extension API evidence",
        "",
        f"{len(report['packages'])} packages · {coverage['registered_providers']} registered providers · "
        f"{report['dependency_preflight']['packages_without_preflight']} missing preflights · "
        f"{blockers} distinct blockers across features",
        "",
        "A lookup means the VM encountered a method or field reference, not that it failed. "
        "Blockers are distinct missing targets reported before external I/O or in supplied runtime evidence. "
        "Conditional findings come from caught exceptions, child tasks, placeholder playback inputs or stubbed I/O. "
        "Static paths alone do not prove an API is necessary. A zero is not a pass.",
        "",
        "Feature | Distinct lookups | Blockers | Conditional only | Static only",
        "---|---:|---:|---:|---:",
    ]
    for name in names:
        stats = requirements["features"][name]
        lines.append(
            f"{name} | {coverage['lookup_counts'].get(name, 0)} | {stats['observed_targets']} | "
            f"{stats.get('conditional_targets', 0)} | {stats['static_only_targets']}"
        )
    if requests := requirements.get("live_sample_requests"):
        lines.extend(
            [
                "",
                "## Providers needing a sample",
                "",
                "These static candidates are not runnable automatic cases. Provide a known query for a search-only provider or resolve its identity.",
                "",
                "Package | Provider | Reason | SHA-256",
                "---|---|---|---",
            ]
        )
        for request in requests:
            provider = (
                request.get("provider") or f"index {request.get('provider_index')}"
            )
            lines.append(
                f"{code(request['extension'])} | {code(provider)} | {code(request['reason'])} | {code(request['sha256'])}"
            )
    lines.extend(
        [
            "",
            "## Native samples",
            "",
            "Native playback needs advancing time and decoded media. Opening settings does not verify persistence.",
            "",
            "Catalog provider | Sample | Home | Search | Receipt outcome | Playback provider | Settings",
            "---|---|---|---|---|---|---",
        ]
    )
    samples = 0
    for row in report["packages"]:
        for sample in row.get("device_evidence", ()):
            if not sample["platform"].startswith("ios"):
                continue
            samples += 1
            fields = (
                sample.get("provider"),
                sample.get("title"),
                sample.get("home_status"),
                sample.get("search_status"),
                sample.get("outcome"),
                sample.get("playback_provider"),
                sample.get("settings_status"),
            )
            lines.append(" | ".join(code(value or "unverified") for value in fields))
    if not samples:
        lines.append("No native evidence | — | — | — | — | — | —")
    lines.extend(
        ["", "## Probe coverage", "", "Stage | Input | Results", "---|---|---"]
    )
    for stage in coverage["stages"]:
        counts = ", ".join(f"{n} {label}" for label, n in stage["counts"].items())
        lines.append(f"{stage['stage']} | {stage['input']} | {counts}")
    for name in names:
        lines.extend(
            [
                "",
                f"## {name.title()}",
                "",
                "Evidence | Missing API | Package count | Example | Resolution",
                "---|---|---:|---|---",
            ]
        )
        found = False
        for target in requirements["targets"]:
            feature = target["features"].get(name, {})
            if not any(key != "static" for key in feature):
                continue
            found = True
            for key, n in feature.items():
                if key == "static":
                    continue
                example = next(
                    e
                    for e in target["evidence"]
                    if e["source"] == key and e["feature"] == name
                )
                label = example["provider"] or example["extension"]
                if name == "playback":
                    label = f"{label} ({example['stage']})"
                lines.append(
                    f"{key} | {code(target['symbol'])} | {n} | {code(label)} | {target['route']}"
                )
        if not found:
            lines.append("No runtime linkage evidence | — | — | — | —")
    return "\n".join(lines) + "\n"
