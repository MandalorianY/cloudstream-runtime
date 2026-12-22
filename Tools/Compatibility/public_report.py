"""Publish allowlisted offline evidence, never the guest's raw scan."""

import argparse
import json
import re
import sys
from collections import defaultdict
from hashlib import sha256
from pathlib import Path

from catalog.artifacts import read_json
from catalog.public import REPOSITORIES, verified
from reporting import review as api

READY = "ready_for_live_test"
ERROR = "probe_unavailable"
VERDICTS = {
    READY,
    ERROR,
    "discovery_requires_live_inputs",
    "no_providers_registered",
    "offline_activation_linkage_gap",
    "offline_activation_failed",
    "catalog_route_linkage_gap",
}
PHASES = ("discover", "settings", "home", "search", "details", "streams")
BOUNDARIES = {"HTTP required", "browser required", "external_input_required"}
SUCCESS = {"opened", "output"}
STATES = (
    BOUNDARIES
    | SUCCESS
    | {
        "unverified",
        "placeholder",
        "failed",
        "unsupported",
        "blocked_missing_input",
        "not_advertised",
        "empty",
        "not_run",
    }
)
HEX = re.compile(r"[0-9a-f]{64}")


def safe_symbol(value):
    # Limit public output to VM identifiers and descriptors, not exception text.
    if re.fullmatch(r"[\w$./;()\[<>:-]{1,512}", value) and "//" not in value:
        return value
    return "redacted-" + sha256(value.encode()).hexdigest()[:16]


def review(observation):
    """Match exact descriptors before redaction; never publish raw guest text."""
    return {
        group: sorted({safe_symbol(symbol) for symbol in items})
        for group, items in api.classify(observation).items()
    }


def validate(name, row):
    if not re.fullmatch(r"[\w .+-]{1,128}", name) or type(row["version"]) is not int:
        raise ValueError("Invalid catalog identity")
    if row["verdict"] not in VERDICTS or not HEX.fullmatch(row["sha256"]):
        raise ValueError("Invalid package result")
    if not all(HEX.fullmatch(p) for p in row["providers"]):
        raise ValueError("Invalid provider fingerprint")
    if not isinstance(row["providers"], list):
        raise TypeError("Invalid providers")
    for field in ("direct_candidates", "feature_candidates"):
        candidates = row.get(field, [])
        if not isinstance(candidates, list) or any(
            safe_symbol(s) != s for s in candidates
        ):
            raise ValueError("Invalid static candidates")
    for field in ("phases", "missing"):
        if not isinstance(row[field], list):
            raise TypeError("Invalid phase list")
        for index, phase, value in row[field]:
            if index is not None and (type(index) is not int or index < 0):
                raise ValueError("Invalid provider index")
            valid = (
                value in STATES if field == "phases" else safe_symbol(value) == value
            )
            if phase not in PHASES or not valid:
                raise ValueError("Invalid phase evidence")


def inventory(folder, observations):
    expected = verified(folder)
    by_hash = {row["sha256"]: row for row in observations}
    if set(by_hash) != expected or len(observations) != len(expected):
        raise ValueError("Incomplete scan")
    catalog = read_json(folder / "catalog-index.json")
    result = {}
    for download in read_json(folder / "download-index.json"):
        obs = by_hash[download["sha256"]]
        for item in catalog[download["url"]]:
            name = item["internalName"]
            if name in result:
                raise ValueError("Duplicate extension identity")
            row = {k: obs[k] for k in ("sha256", "verdict", "providers", "phases")}
            row["version"] = item["version"]
            row["review"] = review(obs)
            for field in ("direct_candidates", "feature_candidates"):
                row[field] = sorted({safe_symbol(symbol) for symbol in obs[field]})
            row["missing"] = [
                [i, phase, safe_symbol(s)] for i, phase, s in obs["missing"]
            ]
            validate(name, row)
            result[name] = row
    return result


def regressions(old, new):
    if old["verdict"] == READY and new["verdict"] != READY:
        yield "lost readiness"
    if new["providers"][: len(old["providers"])] != old["providers"]:
        yield "provider lost, renamed or reordered"
    current = {(i, phase): state for i, phase, state in new["phases"]}
    for index, phase, before in old["phases"]:
        after = current.get((index, phase), "absent")
        if before == after or (before in BOUNDARIES and after in SUCCESS):
            continue
        if before in SUCCESS | BOUNDARIES or (
            before == "empty" and after not in SUCCESS
        ):
            label = phase if index is None else f"provider {index} {phase}"
            yield f"{label}: {before} → {after}"
    # Older reports have no static baseline. Capture it on the first upgraded run.
    if "direct_candidates" in old:
        for symbol in sorted(
            set(new["direct_candidates"]) - set(old["direct_candidates"])
        ):
            yield f"new direct API reference needs review: {symbol}"
    if "feature_candidates" in old:
        for key in sorted(
            set(new["feature_candidates"]) - set(old["feature_candidates"])
        ):
            yield f"new feature dependency needs review: {key}"
    for gap in new["missing"]:
        if gap not in old["missing"]:
            yield f"new linkage failure in {gap[1]}: {gap[2]}"


def report(catalog, current, previous):
    if previous is not None:
        if (
            previous["schema"] != 1
            or previous["catalog"] != catalog
            or not previous["extensions"]
        ):
            raise ValueError("Unusable baseline")
        prior = previous["extensions"]
        for name, row in prior.items():
            validate(name, row)
    else:
        prior = {}
    changes = defaultdict(list)
    updates = {}
    affected = defaultdict(set)
    problems = {}
    reviewed = defaultdict(set)
    rows = []
    for name, row in sorted(current.items()):
        old = prior.get(name)
        version = str(row["version"])
        if previous is None:
            change = "initial"
        elif not old:
            change = "new"
        elif (old["sha256"], old["version"]) != (row["sha256"], row["version"]):
            change = "updated"
            updates[name] = {key: old[key] for key in ("version", "sha256")}
            version = (
                f"{old['version']} → {version}"
                if old["version"] != row["version"]
                else f"{version} (new bytes)"
            )
        else:
            change = "unchanged"
        changes[change].append(name)
        issues = (
            list(regressions(old, row))
            if old
            else [
                f"linkage failure in {phase}: {symbol}"
                for _, phase, symbol in row["missing"]
            ]
        )
        for group, symbols in row.get("review", {}).items():
            reviewed[group].update(symbols)
            if group == "unreviewed":
                issues.extend(f"unreviewed reference: {s}" for s in symbols)
        if row["verdict"] == ERROR:
            issues.append("probe unavailable")
        if issues:
            problems[name] = issues
        for _, _, symbol in row["missing"]:
            affected[symbol].add(name)
        states = [
            ", ".join(sorted({s for _, k, s in row["phases"] if k == phase})) or "—"
            for phase in PHASES
        ]
        rows.append(
            " | ".join(
                [
                    f"`{name}`",
                    version,
                    change,
                    row["verdict"],
                    str(len(row["providers"])),
                    str(len(row.get("direct_candidates", []))),
                    *states,
                ]
            )
        )
    removed = sorted(prior.keys() - current.keys())
    changes["removed"] = removed
    grouped = {
        s: sorted(names)
        for s, names in sorted(affected.items(), key=lambda p: (-len(p[1]), p[0]))
    }
    unique = {row["sha256"]: row for row in current.values()}
    providers = sum(len(row["providers"]) for row in unique.values())
    lines = [
        f"## {catalog} · offline compatibility",
        "",
        (
            f"{len(current)} extensions · {len(unique)} packages · {providers} registered providers · {sum(r['verdict'] == READY for r in current.values())} ready for live tests · "
            f"{len(problems)} with regressions or probe errors"
        ),
        "",
        "First scan: establishing a baseline."
        if previous is None
        else f"{len(changes['new'])} new · {len(changes['updated'])} updated · {len(removed)} removed",
        "",
    ]
    if removed:
        lines += ["Removed upstream: " + ", ".join(f"`{n}`" for n in removed), ""]
    if problems:
        lines += ["### Regressions and probe errors", ""]
        lines += [
            f"- `{name}`: `{reason}`"
            for name, reasons in problems.items()
            for reason in reasons
        ]
    unreviewed = sorted(reviewed.pop("unreviewed", ()))
    lines += [
        "",
        "### Static review",
        "",
        (
            f"{len(unreviewed)} unreviewed references or feature changes. "
            "Classification is not an implementation or proof of playback."
        ),
        "",
    ]
    lines += [
        f"- {group} ({len(items)}): {api.ACTIONS[group]}"
        for group, items in sorted(reviewed.items())
    ]
    lines += ["", "### Observed missing APIs", ""]
    lines += [
        f"- `{s}` ({len(names)}): " + ", ".join(f"`{n}`" for n in names)
        for s, names in grouped.items()
    ] or ["None observed before external I/O."]
    lines += [
        "",
        "### Extensions",
        "",
        "States combine all providers. Direct candidates are static risks, not observed failures. No live playback was tested.",
        "",
        "Extension | Version | Change | Verdict | Providers | Direct candidates | "
        + " | ".join(PHASES),
        " | ".join(["---"] * (6 + len(PHASES))),
        *rows,
    ]
    return {
        "schema": 1,
        "catalog": catalog,
        "extensions": current,
        "changes": dict(changes),
        "previous_versions": updates,
        "missing_apis": grouped,
        "unreviewed": unreviewed,
        "failures": problems,
    }, "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("catalog", choices=REPOSITORIES)
    parser.add_argument("work", type=Path)
    parser.add_argument("--baseline", type=Path)
    args = parser.parse_args()
    root = args.work
    current = inventory(root / "snapshot", read_json(root / "observations.json"))
    previous = read_json(args.baseline) if args.baseline else None
    data, markdown = report(args.catalog, current, previous)
    out = root / "public"
    out.mkdir()
    (out / "report.json").write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")
    (out / "report.md").write_text(markdown)
    if data["failures"]:
        sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    except Exception:  # noqa: BLE001 - prevent guest-controlled diagnostics in public logs
        sys.exit("Invalid or incomplete public compatibility evidence")
