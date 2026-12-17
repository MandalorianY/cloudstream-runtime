"""Platform declarations are not measurements. Only host evidence verifies a cell."""

import json

STATES = {
    "unverified": "Implemented, unverified",
    "verified": "Verified",
    "missing": "Missing implementation",
    "limited": "Platform limitation",
    "not_applicable": "N/A",
    "failed": "Failed",
}


def declarations(manifest):
    rows = {}
    for key, profile in manifest["platforms"].items():
        cells = {}
        for state in ("implemented", "limited", "missing", "not_applicable"):
            for name in profile.get(state, []):
                if name in cells:
                    raise ValueError(f"{key}: duplicate capability {name}")
                available = state == "implemented"
                reason = (
                    "No platform observation" if available else profile[state][name]
                )
                if not reason.strip():
                    raise ValueError(f"{key}/{name}: missing reason")
                cells[name] = dict(
                    status="unverified" if available else state, reason=reason
                )
        if cells.keys() != manifest["capabilities"].keys():
            raise ValueError(f"{key}: incomplete or unknown capabilities")
        for name in profile.get("required", []):
            if name not in profile["implemented"]:
                raise ValueError(f"{key}/{name}: required capability not implemented")
        rows[key] = cells
    return rows


def observe(rows, platform, observations):
    for name, result in observations.items():
        cell = rows[platform][name]
        status = result["status"]
        if status not in ("passed", "failed") or not result["evidence"].strip():
            raise ValueError(
                f"{platform}/{name}: expected passed or failed with evidence"
            )
        if cell["status"] != "unverified":
            raise ValueError(
                f"{platform}/{name}: observation conflicts with declaration"
            )
        cell.update(
            status="verified" if status == "passed" else "failed",
            reason=result["evidence"],
        )


def missing_evidence(manifest, rows):
    return [
        f"{host}/{name}: required evidence missing"
        for host, profile in manifest["platforms"].items()
        for name in profile.get("required", [])
        if rows[host][name]["status"] == "unverified"
    ]


def regressions(previous, current):
    problems = []
    for host, cells in previous.items():
        for name, cell in cells.items():
            before = cell["status"]
            after = current.get(host, {}).get(name, {}).get("status", "removed")
            if (
                after == "removed"
                or (before == "verified" and after != "verified")
                or (before == "unverified" and after not in ("unverified", "verified"))
            ):
                problems.append(f"{host}/{name}: {before} → {after}")
    return problems


def extension_gaps(scan, rows):
    """Report observed boundaries, not guaranteed provider-wide requirements."""
    gaps = []
    for package in scan["packages"]:
        phases = package.get("phases", []) + package.get("playback_probes", [])
        if package.get("settings", {}).get("phase"):
            phases.append(package["settings"])
        for phase in phases:
            for counter, feature in (
                ("browser_content_attempts", "webview"),
                ("http_attempts", "http"),
            ):
                if not phase.get(counter):
                    continue
                blocked = [
                    key
                    for key, cells in rows.items()
                    if cells[feature]["status"] not in ("unverified", "verified")
                ]
                if blocked:
                    gaps.append(
                        dict(
                            extension=package["name"],
                            sha256=package["sha256"],
                            phase=phase["phase"],
                            provider_index=phase.get("provider_index"),
                            capability=feature,
                            platforms=blocked,
                        )
                    )
    return gaps


def markdown(report):
    manifest = report["manifest"]
    profiles = manifest["platforms"]
    rows = report["results"]
    lines = [
        "# Extension runtime capabilities",
        "",
        "Only **Verified** has passing host evidence in this run. Execution modes are host contracts; browser completion requires separate evidence.",
        "",
        "| Capability | " + " | ".join(p["label"] for p in profiles.values()) + " |",
        "| --- |" + " --- |" * len(profiles),
    ]
    for name, label in manifest["capabilities"].items():
        lines.append(
            f"| {label} | "
            + " | ".join(STATES[row[name]["status"]] for row in rows.values())
            + " |"
        )
    for host, profile in profiles.items():
        lines += ["", "## " + profile["label"], ""]
        if profile.get("required"):
            lines.append(
                "Required: "
                + ", ".join(
                    manifest["capabilities"][key] for key in profile["required"]
                )
                + "."
            )
        if profile.get("note"):
            lines.append(profile["note"] + "\n")
        for name, cell in rows[host].items():
            if cell["status"] != "unverified":
                lines.append(f"- {manifest['capabilities'][name]}: {cell['reason']}")
    lines += ["", "## Offline groups: " + report["scope"], ""]
    lines.extend(f"- {name}: {status}" for name, status in report["groups"].items())
    lines += ["", "## Extension risks", ""]
    if report["risks"] is None:
        lines.append("No compatibility scan supplied.")
    elif not report["risks"]:
        lines.append("No observed HTTP or browser gaps. Untested paths remain unknown.")
    else:
        lines.append(
            "Observed attempts only. Alternate sources or fallback paths may still work.\n"
        )
        for risk in report["risks"]:
            lines.append(
                f"- {risk['extension']} ({risk['sha256']}), provider index {risk['provider_index']}, "
                f"{risk['phase']}: {risk['capability']} — {', '.join(risk['platforms'])}"
            )
    if report["errors"]:
        lines += ["", "## Gate failures", ""] + ["- " + e for e in report["errors"]]
    return "\n".join(lines) + "\n"


def write(report, directory):
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    (directory / "report.md").write_text(markdown(report))
