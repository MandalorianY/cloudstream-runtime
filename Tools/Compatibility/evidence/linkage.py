"""Classify probe evidence and guest-linkage failures without performing I/O."""

import re
from typing import TypeGuard

from catalog.artifacts import sanitize

PHASES = ("discover", "home", "search")


BLOCKERS = (
    ("class", re.compile(r"NoClassDefFoundError[; ]+\s*(?P<owner>L[\w/$]+;)")),
    (
        "method",
        re.compile(
            r"(?:NoSuchMethodError|method has no code)[:; ]+"
            r"(?P<owner>L[\w/$]+;|[\w$.]+)(?:->|[.])(?P<member>[\w$<>]+)"
            r"(?P<signature>\([^\s)]*\)\[*(?:[VZBCSIJFD]|L[\w/$]+;))"
        ),
    ),
    ("class", re.compile(r"NoClassDefFoundError:\s*(?P<owner>L[\w/$]+;)")),
    ("class", re.compile(r"class not found: (?P<owner>L[^ ;\n]+;)")),
    (
        "method",
        re.compile(
            r"no (?:virtual |static )?method (?P<member>[^ ]+) (?P<signature>[^ ]+) found \(on (?P<owner>L[^ ;\n]+;)"
        ),
    ),
    (
        "method",
        re.compile(
            r"Compose platform method (?P<owner>L[\w/$]+;)\.(?P<member>[\w$<>]+)"
            r"(?P<signature>\([^\s)]*\)\[*(?:[VZBCSIJFD]|L[\w/$]+;))"
        ),
    ),
    ("field", re.compile(r"no field (?P<member>[^ ]+) in (?P<owner>[^ ;\n]+)")),
    (
        "field",
        re.compile(
            r"no static field (?P<member>[^ ]+) (?P<signature>[^ ]+) in (?P<owner>L[^ ;\n]+;)"
        ),
    ),
    (
        "opcode",
        re.compile(
            r"(?:unsupported opcode|unimplemented opcode)[: ]+(?P<member>[^\s,;]+)",
            re.I,
        ),
    ),
)


PRIMITIVE_ARRAY_CAST = re.compile(
    r"\b(?P<element>boolean|byte|char|short|int|long|float|double)(?P<dimensions>(?:\[\])+)"
    r" cannot be cast to (?P<target>\[+Ljava/lang/Object;)",
)


PRIMITIVE_DESCRIPTORS: dict[str, str] = dict(
    zip("boolean byte char short int long float double".split(), "ZBCSIJFD")
)


def metadata_reference(symbol):
    return symbol.startswith(
        ("Ldalvik/annotation/", "Lorg/jetbrains/annotations/")
    ) or symbol in {
        "Lkotlin/Metadata;",
        "Lkotlin/coroutines/jvm/internal/DebugMetadata;",
        "Lkotlin/jvm/internal/SourceDebugExtension;",
    }


def owner_decision(owner, plugin_class):
    namespace = plugin_class.rpartition(".")[0]
    if owner.startswith(("Lcom/lagradost/cloudstream3/", "Lcom/lagradost/api/")):
        return "Cloudstream SDK"
    if owner.startswith("Lkotlinx/coroutines/"):
        return "Kotlin coroutines"
    if owner.startswith("Lkotlinx/serialization/"):
        return "Kotlin serialization"
    if owner.startswith("Lkotlin/"):
        return "Kotlin standard library"
    if owner.startswith(("Landroid/", "Landroidx/", "Ldalvik/", "Lorg/json/")):
        return "Android compatibility"
    if owner.startswith(("Ljava/", "Ljavax/")):
        return "Java compatibility"
    if namespace and owner.startswith("L" + namespace.replace(".", "/") + "/"):
        return "Extension package"
    return "Dependency"


def extract_gap(phase, plugin_class):
    message = phase.get("error", "")
    conditional = bool(phase["http_attempts"] or phase["browser_content_attempts"])
    cast = PRIMITIVE_ARRAY_CAST.search(message)
    if cast and len(cast["dimensions"]) // 2 > cast["target"].count("["):
        source = (
            "[" * (len(cast["dimensions"]) // 2)
            + PRIMITIVE_DESCRIPTORS[cast["element"]]
        )
        return {
            "phase": phase["phase"],
            "kind": "array_assignability",
            "owner": "DEX VM",
            "symbol": f"{source} -> {cast['target']}",
            "after_stubbed_io": conditional,
        }
    for kind, pattern in BLOCKERS:
        match = pattern.search(message)
        if match is None:
            continue
        parts = match.groupdict()
        owner = parts.get("owner", "")
        if owner and not owner.endswith(";"):
            owner = (
                owner + ";"
                if owner.startswith("L") and "/" in owner
                else "L" + owner.replace(".", "/") + ";"
            )
        member = parts.get("member", "")
        signature = parts.get("signature", "")
        if kind == "field" and signature:
            signature = ":" + signature
        symbol = (
            f"{owner}->{member}{signature}" if owner and member else owner or member
        )
        return {
            "phase": phase["phase"],
            "kind": kind,
            "symbol": symbol,
            "owner": owner_decision(owner, plugin_class) if owner else "DEX VM",
            "after_stubbed_io": conditional,
        }
    return None


def deadline_interrupted(phase):
    return "runtime cancelled or execution deadline exceeded" in phase.get(
        "error", ""
    ).lower() and not (phase["http_attempts"] or phase["browser_content_attempts"])


def retryable(result):
    return (
        result.get("probe_error") == "offline probe deadline exceeded"
        or any(deadline_interrupted(phase) for phase in result["phases"])
        or deadline_interrupted(result.get("settings") or {})
    )


def verdict(phases, gaps):
    if not phases:
        return "probe_unavailable"
    discovery = phases[0]
    discovery_io = bool(
        discovery["http_attempts"] or discovery["browser_content_attempts"]
    )
    if deadline_interrupted(discovery):
        return "probe_unavailable"
    if "error" in discovery:
        if discovery_io:
            return "discovery_requires_live_inputs"
        if discovery["error"].casefold() == "plugin registered no providers":
            return "no_providers_registered"
        if gaps and gaps[0]["phase"] == "discover":
            return "offline_activation_linkage_gap"
        return "offline_activation_failed"
    if not discovery.get("output_count"):
        return (
            "discovery_requires_live_inputs"
            if discovery_io
            else "no_providers_registered"
        )
    if any(not gap["after_stubbed_io"] for gap in gaps):
        return "catalog_route_linkage_gap"
    if any(deadline_interrupted(phase) for phase in phases):
        return "probe_unavailable"
    return "ready_for_live_test"


def valid_probes(row):
    def nonnegative_integer(value):
        return type(value) is int and value >= 0

    def phase_list(checks) -> TypeGuard[list[dict]]:
        return isinstance(checks, list) and all(
            isinstance(phase, dict)
            and all(
                nonnegative_integer(phase.get(key, 0))
                for key in ("output_count", "http_attempts", "browser_content_attempts")
            )
            for phase in checks
        )

    phases = row.get("phases") if isinstance(row, dict) else None
    if not phase_list(phases) or not phases or phases[0].get("phase") != "discover":
        return False
    count = phases[0].get("output_count", 0)
    if "providers" not in row:
        # Older probe, never infer provider coverage from it.
        return tuple(p.get("phase") for p in phases) == (
            PHASES if count else PHASES[:1]
        )
    providers = row["providers"]
    if (
        not isinstance(providers, list)
        or count != len(providers)
        or not all(
            isinstance(p, dict) and type(p.get("index")) is int and p["index"] == index
            for index, p in enumerate(providers)
        )
    ):
        return False
    playback = row.get("playback_probes")
    if not phase_list(playback):
        return False
    for checks, names in (
        (phases[1:], ("home", "search")),
        (playback, ("details", "streams")),
    ):
        if len(checks) != count * len(names) or not all(
            type(check.get("provider_index")) is int
            and check["provider_index"] == position // len(names)
            and check.get("phase") == names[position % len(names)]
            for position, check in enumerate(checks)
        ):
            return False
    return True


def reusable_phases(row):
    return (
        row.get("transport") != "fixture_replay"
        and valid_probes(row)
        and not row.get("probe_error")
        and not retryable(row)
    )


def probe_gap(phase, plugin, message):
    gap = extract_gap({**phase, "error": message}, plugin)
    symbols = phase.get("lookups", {}).get("symbols", [])
    if not gap and (
        native := re.search(r"native method (\S+) (\S+) has no JNI bridge", message)
    ):
        suffix = "->" + native[1] + native[2]
        matches = [symbol for symbol in symbols if symbol.endswith(suffix)]
        if len(matches) == 1:
            gap = {
                "kind": "native_method",
                "phase": phase["phase"],
                "symbol": matches[0],
                "owner": owner_decision(matches[0].split("->")[0], plugin),
                "after_stubbed_io": bool(
                    phase["http_attempts"] or phase["browser_content_attempts"]
                ),
            }
    if not gap:
        return None
    if gap["kind"] == "field" and ":" not in gap["symbol"]:
        matches = [
            symbol for symbol in symbols if symbol.startswith(gap["symbol"] + ":")
        ]
        if len(matches) == 1:
            gap["symbol"] = matches[0]
    if "provider_index" in phase:
        gap["provider_index"] = phase["provider_index"]
    if phase.get("activation_failed") and phase["phase"] != "settings":
        gap["phase"] = "discover"
    return gap


def collect_probe_gaps(phase, plugin):
    if not phase.get("phase"):
        return []
    hints = phase.setdefault("linkage_hints", [])
    error = phase.get("error", "").split("; recent methods:", 1)[0]
    if error:
        phase["error"] = sanitize(error)
    direct = probe_gap(phase, plugin, error) if error else None
    for diagnostic in phase.pop("diagnostic_candidates", []):
        hint = probe_gap(phase, plugin, diagnostic)
        if hint and hint != direct and hint not in hints:
            hints.append(hint)
    if direct:
        if phase.get("input") == "placeholder" and not phase.get("activation_failed"):
            if direct not in hints:
                hints.append(direct)
        else:
            return [{"origin": "offline", **direct}]
    return []
