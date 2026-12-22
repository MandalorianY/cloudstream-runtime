"""Prepare and cache static guest instruction and feature checks."""

import hashlib
import json
import re
import shutil
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory

from catalog.artifacts import sha256, write_report

from evidence.linkage import metadata_reference
from reporting.review import candidate_keys, classify
from scanner.package import run_package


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
        groups=classify(candidate_keys(calls)),
        feature_risks={} if error else feature_risks(current["gaps"], features),
        receiver_dispatch=current.get("receiver_dispatch"),
        settings_receiver_dispatch=current.get("settings_receiver_dispatch"),
        platform_advisories=current.get("platform_advisories", []),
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
    for key in ("receiver_dispatch", "settings_receiver_dispatch", "platform_advisories"):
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
        unreviewed=sorted(
            {key for row in reviews for key in row["groups"].get("unreviewed", ())}
        ),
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
        f"{unmapped} unmapped package references, {len(report['unreviewed'])} unreviewed → {output}",
        flush=True,
    )
    if strict and (
        flagged_packages or symbols or report["unreviewed"] or counts["INCOMPLETE"]
    ):
        raise SystemExit(
            "Stopped before native tests: review the API candidates or incomplete checks."
        )
    return report
