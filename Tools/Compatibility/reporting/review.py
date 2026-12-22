"""Reviewed static references. These never grant VM support or suppress regressions."""

import csv
from collections import defaultdict
from functools import cache
from pathlib import Path

# Disposition and next verification step. No provider or namespace exemptions.
ACTIONS = {
    "animation": "UI: verify frame timing and cancellation in the settings renderer.",
    "audio-state": "Host: Android music state is unavailable; trace the caller's fallback.",
    "codecs": "Host: check native decode evidence, not Android codec enumeration.",
    "compose-state": "Adapter: check recomposition and effects outside the settings-only Compose VM.",
    "compose-ui": "Adapter: replay the non-settings path before expanding Compose rendering.",
    "dialogs": "Adapter: test dialog creation, selection and cancellation callbacks.",
    "dns": "Policy: resolution belongs to host transport; do not expose unrestricted guest DNS.",
    "documents": "Host: Android content URIs require a scoped file grant and persistence tests.",
    "drawing": "UI: verify layout, scrolling, accessibility and invalidation against rendered state.",
    "fragments": "Adapter: exercise nested navigation, back stack and lifecycle restoration.",
    "key-services": "Runtime: verify provider and identity requirements; never substitute key material.",
    "library-types": "Runtime: inspect invoked members and test value semantics before adding a type.",
    "media-data": "Runtime: check data-source and track contracts independently of player UI.",
    "messages": "Runtime: test queue order, thread affinity and cancellation before dispatch.",
    "native-subtitles": "Unsupported: guest JNI is not loaded; verify timed cues in the native subtitle path.",
    "network-state": "Host: require scoped connectivity observations and callback lifetime tests.",
    "notifications": "Host: Android notification channels and alerts are not delivered by the VM.",
    "player": "Unsupported: Android player lifecycle is not the native player. Test decoded media separately.",
    "process-control": "Policy: guest code cannot terminate the host process.",
    "proxy": "Runtime: test dynamic interface dispatch, boxing and exception propagation.",
    "sockets": "Policy: raw guest sockets and listeners are unavailable. Check host HTTP fallback.",
    "transport": "Host: check per-invocation HTTP ownership; never mutate a shared pool or system proxy.",
    "web-events": "Host: test navigation decisions, progress and dialog completion against the browser.",
    "web-layout": "Host: check browser search, rendering and scroll state on a running host.",
    "web-policy": "Policy: do not enable browser debugging or grant location from guest settings.",
    "widgets": "Adapter: verify settings interaction and callbacks on reopen.",
}


@cache
def inventory():
    symbols = {}
    features = set()
    with Path(__file__).with_name("reviewed.tsv").open(encoding="utf-8") as file:
        for row in csv.DictReader(file, delimiter="\t"):
            group, kind, symbol = row["group"], row["kind"], row["symbol"]
            if group not in ACTIONS or not symbol or symbol in symbols:
                raise ValueError(f"Invalid or duplicate review: {symbol}")
            symbols[symbol] = group
            if row["features"] != "-":
                for feature in row["features"].split(","):
                    features.add(f"{feature}:{kind}:{symbol}")
    return symbols, features


def candidate_keys(candidates):
    return {
        "direct_candidates": sorted({gap["symbol"] for gap in candidates}),
        "feature_candidates": sorted(
            {
                f"{feature}:{gap['kind']}:{gap['symbol']}"
                for gap in candidates
                for feature in gap.get("possible_features", [])
            }
        ),
    }


def classify(observation):
    symbols, features = inventory()
    groups = defaultdict(list)
    for symbol in observation["direct_candidates"]:
        groups[symbols.get(symbol, "unreviewed")].append(symbol)
    for key in set(observation["feature_candidates"]) - features:
        # A new use of a known API needs review even on first installation.
        if key.split(":", 2)[-1] in symbols:
            groups["unreviewed"].append(key)
    return {group: sorted(set(items)) for group, items in groups.items()}
