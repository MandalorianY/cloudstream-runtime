"""Portable offline regression cases and a standalone, script-free report."""

from collections import defaultdict
from html import escape
import sys

from compatibility_scan import ROOT, read_json
from catalog_snapshot import write_json


def phases(row):
    items = row["phases"] + row.get("playback_probes", [])
    if row.get("settings", {}).get("phase"):
        items.append(row["settings"])
    return {(p.get("provider_index"), p["phase"]): p for p in items}


def state(phase):
    if not phase:
        return "unverified"
    if phase.get("input") == "placeholder":
        return "placeholder"
    if phase.get("activation_failed"):
        return "failed"
    if phase.get("browser_content_attempts"):
        return "browser required"
    if phase.get("http_attempts"):
        return "HTTP required"
    if "error" in phase:
        return "failed"
    if phase.get("status"):
        return phase["status"]
    if "output_count" in phase:
        return "output" if phase["output_count"] else "empty"
    return "unverified"


def failures(row):
    return [
        g for g in row["gaps"] if g["origin"] == "offline" and not g["after_stubbed_io"]
    ]


def cases(report):
    """No guest source, responses, URLs or package bytes go into a case."""
    tests = []
    for row in report["packages"]:
        required = []
        for (index, name), phase in phases(row).items():
            if state(phase) in (
                "output",
                "opened",
                "HTTP required",
                "browser required",
            ):
                required.append(
                    dict(provider_index=index, phase=name, expect=state(phase))
                )
        for gap in failures(row):
            required.append(
                dict(
                    provider_index=gap.get("provider_index"),
                    phase=gap["phase"],
                    expect="no linkage error",
                    symbol=gap["symbol"],
                )
            )
        tests.append(
            dict(
                sha256=row["sha256"],
                checks=required,
                providers=[p["name"] for p in row.get("providers", [])],
                expect_registration=row["offline_verdict"] == "ready_for_live_test",
            )
        )
    return {"schema": 1, "cases": tests}


def compare(previous, current, repair=False):
    """Baseline mode ignores old failures; repair mode requires them resolved."""
    by_hash = {row["sha256"]: row for row in current["packages"]}
    issues = []
    for case in previous["cases"]:
        digest = case["sha256"]
        row = by_hash.get(digest)
        if not row:
            issues.append(f"{digest}: package absent or changed; cannot compare")
            continue
        if (case["expect_registration"] or repair) and row[
            "offline_verdict"
        ] != "ready_for_live_test":
            issues.append(f"{digest}: no longer ready for live testing")
        if [p["name"] for p in row.get("providers", [])][
            : len(case["providers"])
        ] != case["providers"]:
            issues.append(f"{digest}: provider removed, reordered or renamed")
        observed = phases(row)
        old = set()
        for check in case["checks"]:
            key = check["provider_index"], check["phase"]
            actual = state(observed.get(key))
            if "symbol" in check:
                old.add((*key, check["symbol"]))
                if not repair:
                    continue
                if actual in ("output", "empty", "opened"):
                    continue
            elif actual == check["expect"] or (
                check["expect"].endswith(" required") and actual in ("output", "opened")
            ):
                continue
            issues.append(
                f"{digest} {key}: expected {check['expect']} {check.get('symbol', '')}, saw {actual}"
            )
        for gap in failures(row):
            marker = (gap.get("provider_index"), gap["phase"], gap["symbol"])
            if repair or marker not in old:
                issues.append(f"{digest}: linkage failure {marker}")
    return issues


def priorities(report):
    ranked = []
    for target in report["feature_requirements"]["targets"]:
        if target["route"] == "reference_only":
            continue
        observed = {
            e["sha256"]
            for e in target["evidence"]
            if e["source"] in ("device", "bridge", "offline")
        }
        ranked.append(
            dict(
                symbol=target["symbol"],
                route=target["route"],
                observed=len(observed),
                candidates=target["packages"],
            )
        )
    return sorted(ranked, key=lambda x: (-x["observed"], -x["candidates"], x["symbol"]))


def table(headers, rows):
    def record(values):
        return (
            "<tr>"
            + "".join(
                f'<td data-label="{escape(label)}">{escape(str(value))}</td>'
                for label, value in zip(headers, values, strict=True)
            )
            + "</tr>"
        )

    return (
        "<div><table><thead><tr>"
        + "".join(f'<th scope="col">{escape(h)}</th>' for h in headers)
        + "</tr></thead><tbody>"
        + "".join(record(row) for row in rows)
        + "</tbody></table></div>"
    )


def dashboard(folder, report, issues, downloads, *, generate_cases=True):
    sys.path.insert(0, str(ROOT / "Tests"))
    from Conformance.Runner import matrix

    manifest = read_json(ROOT / "Tests/Conformance/platforms.json")
    risks = matrix.extension_gaps(report, matrix.declarations(manifest))
    ranked = priorities(report)
    write_json(folder / "priorities.json", ranked)
    write_json(folder / "platform-risks.json", risks)
    write_json(folder / "regressions.json", issues)
    if generate_cases:
        write_json(folder / "cases.json", cases(report))
    blocked = defaultdict(set)
    for risk in risks:
        for host in risk["platforms"]:
            blocked[risk["sha256"], risk["provider_index"], host].add(
                risk["phase"] + ": " + risk["capability"]
            )
    providers = []
    platform_rows = []
    for row in report["packages"]:
        observations = phases(row)
        for provider in row.get("providers") or [{"index": None, "name": "—"}]:
            i = provider["index"]
            features = [
                state(observations.get((i, key)))
                for key in ("home", "search", "details", "streams")
            ]
            platforms = [
                ", ".join(
                    sorted(
                        blocked[row["sha256"], i, h] | blocked[row["sha256"], None, h]
                    )
                )
                or "—"
                for h in manifest["platforms"]
            ]
            platform_rows.append([row["name"], provider["name"], *platforms])
            providers.append(
                [
                    row["name"],
                    row["version"],
                    provider["name"],
                    row["offline_verdict"].replace("_", " "),
                    *features,
                    state(row.get("settings")),
                ]
            )
    html = """<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Extension compatibility</title><style>
body{font:15px/1.5 system-ui;background:#f5f7fa;color:#17233b;margin:4%}
div{overflow:auto}table{border-collapse:collapse;background:white;width:100%}
th,td{text-align:left;padding:.7rem;border-bottom:1px solid #dce3ed;overflow-wrap:anywhere;min-width:5rem}
th{background:#173449;color:white}
td:first-child,th:first-child{position:sticky;left:0;background:#e7edf1;color:#173449;font-weight:600}
td:first-child{max-width:16rem}td:nth-child(4){max-width:13rem}
h1{letter-spacing:-.04em}p{max-width:85ch}a{padding:.45rem 0;display:inline-block}
@media(max-width:760px){
body{font-size:14px;overflow-wrap:anywhere}table,tbody,tr{display:block}
thead{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}
td,td:first-child,td:nth-child(4){position:static;display:grid;grid-template-columns:37% minmax(0,1fr);
gap:1rem;max-width:none;padding:.55rem .75rem}td::before{content:attr(data-label);font-weight:600}
tr+tr{border-top:6px solid #f5f7fa}}tr:hover{background:#eef6fa}h2{margin-top:2rem}a{color:#006452}
</style><h1>Extension compatibility</h1>"""
    html += f"<p>{escape(report['scanned_at'][:16].replace('T', ' '))} UTC · Probe {escape(report['probe_sha256'][:12])}</p>"
    html += f"<p>Packages: {len(report['packages'])} · Download failures: {len(downloads)} · Regression issues: {len(issues)}</p>"
    html += '<a href="scan.json">Full observations</a> · <a href="api.md">API details</a> · <a href="live.json">Live cases</a>'
    html += "<p>Offline probes only. Output may use placeholder inputs. Settings are package-wide. Platform columns show potential blockers, not device results. — means no observed gap, not verified support.</p>"
    html += table(
        [
            "Extension",
            "Version",
            "Provider",
            "Offline verdict",
            "Home",
            "Search",
            "Details",
            "Streams",
            "Settings",
        ],
        providers,
    )
    html += "<h2>Platform risks</h2>"
    html += table(
        [
            "Extension",
            "Provider",
            *[p["label"] for p in manifest["platforms"].values()],
        ],
        platform_rows,
    )
    errors = [
        f"{row['name']}: {row['probe_error']}"
        for row in report["packages"]
        if row.get("probe_error")
    ]
    if issues or downloads or errors:
        html += "<h2>Needs attention</h2>" + table(
            ["Issue"], [[x] for x in issues + downloads + errors]
        )
    html += "<h2>API priorities</h2><p>Distinct packages with direct evidence first. Candidates are not confirmed failures. Top 100 · <a href='priorities.json'>All targets</a></p>"
    if ranked:
        html += table(
            ["Symbol", "Route", "Observed", "Candidates"],
            [list(x.values()) for x in ranked[:100]],
        )
    else:
        html += "<p>No actionable API targets identified by this probe.</p>"
    (folder / "index.html").write_text(html + "</html>")
