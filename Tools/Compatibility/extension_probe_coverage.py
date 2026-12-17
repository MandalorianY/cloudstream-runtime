"""Measure probe coverage without treating lookups, network cutoffs or links as playback."""
from collections import Counter, defaultdict


def observations(row):
    yield from row["phases"]
    if row.get("settings", {}).get("phase"):
        yield row["settings"]
    yield from row.get("playback_probes", ())


def stage_status(check):
    if check.get("stopped_at_external_input") or check.get("http_attempts") or check.get("browser_content_attempts"):
        return "external_input_required"
    if check.get("error") == "plugin registered no providers":
        return "no_providers"
    if check.get("activation_failed"):
        return "activation_failed"
    if check.get("status"):
        return check["status"]
    if check.get("error"):
        return "error"
    if check.get("output_count"):
        return "links_only" if check["phase"] == "streams" else "output_observed"
    return "empty"


def offline_statuses(row):
    # Package counts must not depend on which registered provider was last.
    results = defaultdict(set)
    for check in row["phases"]:
        results[check["phase"]].add(stage_status(check))
    results["settings"].add(row.get("settings", {}).get("status", "not_run"))
    for check in row.get("playback_probes", ()):
        if check["phase"] == "streams":
            results["playback"].add("placeholder_only" if check["input"] == "placeholder" else stage_status(check))
    return {key: next(iter(values)) if len(values) == 1 else "mixed_providers" for key, values in results.items()}


def native_statuses(row):
    """Report each route independently. A passing Home fallback is not a successful Search."""
    evidence = [r for r in row.get("device_evidence", ()) if r["platform"].startswith("ios")]
    for feature in ("home", "search", "settings"):
        status = next((r[feature + "_status"] for r in evidence if r.get(feature + "_status")), "unverified")
        yield feature, status
    yield "playback", row.get("native_playback", {}).get("status", "unverified")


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
        "stages": [{"stage": stage, "input": mode, "counts": dict(sorted(values.items()))}
                   for (stage, mode), values in sorted(stages.items())],
        "native_package_statuses": {key: dict(sorted(values.items())) for key, values in sorted(native.items())},
        "lookup_counts": {key: len(entries) for key, entries in sorted(lookups.items())},
        "lookups": {feature: {symbol: dict(sorted(counts.items())) for symbol, counts in sorted(entries.items())}
                    for feature, entries in sorted(lookups.items())},
    }


def markdown(report):
    """Human-sized evidence index. Full per-package observations stay in the JSON report."""
    requirements = report["feature_requirements"]
    coverage = requirements["probe_coverage"]
    names = ("discover", "home", "search", "playback", "settings")
    blockers = sum(any(set(counts) & {"offline", "bridge", "device"} for counts in target["features"].values())
                   for target in requirements["targets"])

    def code(text):
        return "`" + " ".join(str(text).split()).replace("`", "'").replace("|", "¦") + "`"

    lines = ["# Extension API evidence", "",
             f'{len(report["packages"])} packages · {coverage["registered_providers"]} registered providers · '
             f'{report["dependency_preflight"]["packages_without_preflight"]} missing preflights · '
             f'{blockers} distinct blockers across features',
             "", "A lookup means the VM encountered a method or field reference, not that it failed. "
             "Blockers are distinct missing targets reported before external I/O or in supplied runtime evidence. "
             "Conditional findings come from caught exceptions, child tasks, placeholder playback inputs or stubbed I/O. "
             "Static paths alone do not prove an API is necessary. A zero is not a pass.",
             "", "Feature | Distinct lookups | Blockers | Conditional only | Static only",
             "---|---:|---:|---:|---:"]
    for name in names:
        stats = requirements["features"][name]
        lines.append(f'{name} | {coverage["lookup_counts"].get(name, 0)} | {stats["observed_targets"]} | '
                     f'{stats.get("conditional_targets", 0)} | {stats["static_only_targets"]}')
    lines.extend(["", "## Native samples", "",
                  "Native playback needs advancing time and decoded media. Opening settings does not verify persistence.",
                  "", "Provider | Sample | Home | Search | Playback | Settings", "---|---|---|---|---|---"])
    samples = 0
    for row in report["packages"]:
        for sample in row.get("device_evidence", ()):
            if not sample["platform"].startswith("ios"):
                continue
            samples += 1
            fields = (sample.get("provider"), sample.get("title"), sample.get("home_status"),
                      sample.get("search_status"), sample.get("outcome"), sample.get("settings_status"))
            lines.append(" | ".join(code(value or "unverified") for value in fields))
    if not samples:
        lines.append("No native evidence | — | — | — | — | —")
    lines.extend(["", "## Probe coverage", "", "Stage | Input | Results", "---|---|---"])
    for stage in coverage["stages"]:
        counts = ", ".join(f"{n} {label}" for label, n in stage["counts"].items())
        lines.append(f'{stage["stage"]} | {stage["input"]} | {counts}')
    for name in names:
        lines.extend(["", f"## {name.title()}", "",
                      "Evidence | Missing API | Package count | Example | Resolution", "---|---|---:|---|---"])
        found = False
        for target in requirements["targets"]:
            feature = target["features"].get(name, {})
            if not any(key != "static" for key in feature):
                continue
            found = True
            for key, n in feature.items():
                if key == "static":
                    continue
                example = next(e for e in target["evidence"] if e["source"] == key and e["feature"] == name)
                label = example["provider"] or example["extension"]
                if name == "playback":
                    label = f"{label} ({example['stage']})"
                lines.append(f'{key} | {code(target["symbol"])} | {n} | {code(label)} | {target["route"]}')
        if not found:
            lines.append("No runtime linkage evidence | — | — | — | —")
    return "\n".join(lines) + "\n"
