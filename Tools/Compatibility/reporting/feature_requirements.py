"""Per-package feature evidence and deduplicated shared compatibility work."""

from collections import Counter, defaultdict

from evidence.coverage import observations, offline_statuses, probe_coverage

FEATURES = ("discover", "home", "search", "playback", "settings")


def feature_for(phase):
    if phase in FEATURES:
        return phase
    if phase in ("activation", "registration", "install"):
        return "discover"
    if phase in (
        "details",
        "details_failed",
        "load",
        "loadLinks",
        "streams",
        "links",
        "links_observed",
        "playback_failed",
        "playing",
        "media_observed",
        "video_frame",
        "extract",
    ):
        return "playback"
    if phase in ("preferences", "settings_failed"):
        return "settings"
    return "unknown"


def route(gap, references, metadata):
    symbol = gap["symbol"]
    kind = gap["kind"]
    if kind == "native_method":
        return "native_required", symbol, ()
    if metadata(symbol) or gap.get("instruction_references") == 0:
        return "reference_only", symbol, ()
    if kind not in ("method", "interface_method", "class", "reflective_class", "field"):
        return "vm_review", symbol, ()
    ancestors = tuple(gap.get("package_ancestors", ()))
    matches = references.lookup(symbol, ancestors)
    owners = {owner for owner, _ in matches}
    coordinates = tuple(sorted({key for _, key in matches}))
    if len(owners) > 1:
        return "ambiguous", symbol, coordinates
    if not owners:
        return "unresolved", symbol, ()
    owner = owners.pop()
    canonical = owner + symbol[len(symbol.partition("->")[0]) :]
    if owner.startswith(("Landroid/", "Ljava/", "Ljavax/", "Ldalvik/")) or any(
        key.startswith("android:sdk:") for key in coordinates
    ):
        return "shared_platform", canonical, coordinates
    return "library_candidate", canonical, coordinates


def verification_cases(rows, groups, android_cases):
    """Cover static feature targets without assuming every provider offers Home."""
    samples = {}
    for case in android_cases:
        if case.get("result", "passed") != "passed" or not case.get("provider"):
            continue
        query = case.get("query") or case["title"]
        if isinstance(query, str) and query.strip():
            samples.setdefault(
                (case["sha256"], case["provider"]),
                {
                    "query": query,
                    "title": case["title"],
                    "episode": case["episode"],
                    "media": case["media"],
                },
            )

    targets = defaultdict(set)
    for index, group in enumerate(groups):
        for feature, origins in group["features"].items():
            if feature in ("home", "search", "playback", "settings"):
                for digest in origins.get("static", ()):
                    targets[digest].add((feature, index))

    requests = []
    pairs = defaultdict(set)
    candidates = defaultdict(list)
    for row in sorted(rows, key=lambda r: r["sha256"]):
        digest = row["sha256"]
        if row.get("offline_verdict") != "ready_for_live_test" or not targets.get(
            digest
        ):
            continue
        providers = row.get("providers") or []
        names = Counter(p["name"] for p in providers)
        for provider in providers or [{}]:
            name = provider.get("name")
            home = provider.get("supports_home", not providers)
            search = provider.get("supports_search", True)
            applicable = {
                pair
                for pair in targets[digest]
                if (pair[0] != "home" or home) and (pair[0] != "search" or search)
            }
            if not applicable:
                continue
            case = {"sha256": digest, "extension": row["name"]}
            if providers:
                if not name or names[name] != 1:
                    requests.append(
                        {
                            **case,
                            "provider_index": provider.get("index"),
                            "reason": "ambiguous_provider",
                        }
                    )
                    continue
                case["provider"] = name
            if home:
                case["auto_sample"] = True
            elif search and (sample := samples.get((digest, name))):
                case.update(sample)
            else:
                requests.append(
                    {**case, "reason": "query_required" if search else "no_catalog"}
                )
                continue
            case["automatic_playback"] = True
            if any(feature == "settings" for feature, _ in applicable):
                case["open_settings"] = True
            pairs[digest].update(applicable)
            candidates[digest].append(case)
    cases = []
    remaining = set().union(*pairs.values())
    while remaining:
        digest = min(pairs, key=lambda key: (-len(remaining & pairs[key]), key))
        cases.extend(candidates[digest])
        remaining.difference_update(pairs.pop(digest))
    return cases, requests


def feature_requirements(
    rows, references, owner_decision, metadata, *, android_cases=()
):
    groups = {}
    counts = {
        name: Counter(
            packages_with_static_paths=0,
            observed_targets=0,
            static_only_targets=0,
            device_targets=0,
        )
        for name in FEATURES
    }
    coverage = {name: Counter() for name in FEATURES}
    routes = defaultdict(set)
    libraries = defaultdict(
        lambda: {
            "packages": set(),
            "targets": set(),
            "observed": set(),
            "features": set(),
        }
    )
    for row in rows:
        digest = row["sha256"]
        preflight = row["dependency_preflight"]
        statuses = offline_statuses(row)
        for name in FEATURES:
            coverage[name][statuses.get(name, "not_run")] += 1
            if preflight.get("reachable_methods", {}).get(name):
                counts[name]["packages_with_static_paths"] += 1
        static = defaultdict(list)
        for gap in preflight.get("gaps", []):
            static[gap["symbol"]].append(gap)
        events = defaultdict(list)
        for gap in row["gaps"]:
            events[gap["symbol"]].append(gap)
        for check in observations(row):
            for hint in check.get("linkage_hints", ()):
                origin = (
                    "exploratory"
                    if check.get("input") == "placeholder"
                    else "diagnostic"
                )
                events[hint["symbol"]].append({**hint, "origin": origin})
        for symbol in sorted(static.keys() | events.keys()):
            # Observations can exist even if no instruction was decoded for that symbol.
            for gap in static.get(symbol) or [events[symbol][0]]:
                owner = owner_decision(symbol.partition("->")[0], row["plugin_class"])
                if events[symbol] and gap.get("instruction_references") == 0:
                    gap = {**gap, "instruction_references": None}
                action, canonical, candidates = route(gap, references, metadata)
                if symbol in static:
                    routes[owner, gap["kind"], symbol].add(action)
                if action == "library_candidate":
                    for coordinate in candidates:
                        item = libraries[coordinate]
                        item["packages"].add(digest)
                        item["targets"].add(canonical)
                        item["features"].update(gap.get("possible_features", []))
                        for event in events[symbol]:
                            if (
                                event["origin"] in ("device", "offline", "bridge")
                                and not event["after_stubbed_io"]
                            ):
                                item["observed"].add(canonical)
                                item["features"].add(feature_for(event["phase"]))
                key = action, canonical
                group = groups.setdefault(
                    key,
                    {
                        "route": action,
                        "symbol": canonical,
                        "references": set(),
                        "artifacts": set(),
                        "packages": set(),
                        "features": defaultdict(lambda: defaultdict(set)),
                        "evidence": [],
                    },
                )
                group["packages"].add(digest)
                group["references"].add(symbol)
                group["artifacts"].update(candidates)
                for name in gap.get("possible_features", []):
                    group["features"][name]["static"].add(digest)
                for event in events[symbol]:
                    name = feature_for(event["phase"])
                    origin = (
                        "after_stubbed_io"
                        if event["after_stubbed_io"]
                        else event["origin"]
                    )
                    group["features"][name][origin].add(digest)
                    providers = row.get("providers", [])
                    index = event.get("provider_index")
                    provider = (
                        providers[index]["name"]
                        if isinstance(index, int) and 0 <= index < len(providers)
                        else event.get("provider")
                    )
                    example = {
                        "sha256": digest,
                        "extension": row.get("name"),
                        "provider": provider,
                        "stage": event["phase"],
                        "feature": name,
                        "source": origin,
                        "symbol": symbol,
                    }
                    if example not in group["evidence"]:
                        group["evidence"].append(example)

    by_owner = defaultdict(Counter)
    for (owner, _, _), actions in routes.items():
        if len(actions) > 1:
            actions.discard("reference_only")
        by_owner[owner][next(iter(actions)) if len(actions) == 1 else "mixed"] += 1

    ranked = []
    for group in groups.values():
        features = {}
        for name, origins in sorted(group["features"].items()):
            observed = set().union(
                *(origins.get(k, set()) for k in ("device", "bridge", "offline"))
            )
            possible = origins.get("static", set()) - observed
            features[name] = {key: len(value) for key, value in sorted(origins.items())}
            if name in counts:
                counts[name]["observed_targets"] += bool(observed)
                conditional = bool(
                    set(origins) & {"exploratory", "diagnostic", "after_stubbed_io"}
                )
                counts[name]["static_only_targets"] += (
                    bool(possible) and not observed and not conditional
                )
                counts[name]["device_targets"] += bool(origins.get("device"))
                counts[name]["conditional_targets"] += conditional and not observed
        ranked.append(
            {
                **group,
                "features": features,
                "packages": len(group["packages"]),
                "references": sorted(group["references"]),
                "artifacts": sorted(group["artifacts"]),
            }
        )

    def priority(item):
        evidence = list(item["features"].values())
        return (
            -sum(v.get("device", 0) for v in evidence),
            -sum(v.get("offline", 0) + v.get("bridge", 0) for v in evidence),
            -sum(v.get("static", 0) for v in evidence),
            -item["packages"],
            item["symbol"],
            item["route"],
        )

    ranked.sort(key=priority)
    artifacts = [
        {
            "coordinate": key,
            "packages": len(item["packages"]),
            "targets": len(item["targets"]),
            "observed_targets": len(item["observed"]),
            "features": sorted(item["features"]),
        }
        for key, item in libraries.items()
    ]
    artifacts.sort(
        key=lambda item: (
            -item["observed_targets"],
            -item["packages"],
            item["coordinate"],
        )
    )
    cases, requests = verification_cases(rows, groups.values(), android_cases)
    return {
        "features": {
            name: {**counts[name], "offline": dict(coverage[name])} for name in FEATURES
        },
        "probe_coverage": probe_coverage(rows, feature_for),
        "routes_by_original_owner": {
            owner: dict(sorted(values.items()))
            for owner, values in sorted(by_owner.items())
        },
        "library_candidates": artifacts,
        "reference_sha256": {
            key: sorted(values) for key, values in sorted(references.used.items())
        },
        "skipped_artifacts": sorted(references.skipped),
        "suggested_live_matrix": cases,
        "live_sample_requests": requests,
        "targets": ranked,
    }
