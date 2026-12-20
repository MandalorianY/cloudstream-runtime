#!/usr/bin/env python3
"""Stage canonical host sources into a consumer's existing Xcode targets."""

import argparse
from apple_exports import sources
import json
from pathlib import Path
import re

RUNTIME = Path(__file__).resolve().parent.parent


def contents(sources, guarded_sources=(), condition=None):
    result = {}
    for source in [*sources, *guarded_sources]:
        guarded = source in guarded_sources
        source = source.resolve()
        if (
            not source.is_relative_to(RUNTIME)
            or not source.is_file()
            or source.suffix != ".swift"
        ):
            raise ValueError("Invalid runtime source: " + str(source))
        name = source.name
        if name in result:
            raise ValueError("Duplicate exported runtime source: " + name)
        body = source.read_text()
        if guarded:
            body = f"#if {condition}\n{body.rstrip()}\n#endif\n"
        result[name] = (
            "// Generated from Runtime/"
            + str(source.relative_to(RUNTIME))
            + "; edit the original.\n"
            + body
        )
    return result


def plan(destination, exported):
    destination = destination.resolve()
    if RUNTIME.is_relative_to(destination) or (
        destination.is_relative_to(RUNTIME)
        and not destination.is_relative_to(RUNTIME / "build")
    ):
        raise ValueError(
            "Export destination overlaps canonical runtime sources: " + str(destination)
        )
    if destination.exists() and not destination.is_dir():
        raise ValueError("Export destination is not a directory: " + str(destination))
    record = destination / ".runtime-sources.json"
    if record.is_symlink():
        raise ValueError("Runtime export record must not be a symlink")
    previous = json.loads(record.read_text()) if record.exists() else []
    if not isinstance(previous, list) or any(
        not isinstance(name, str)
        or Path(name).name != name
        or "/" in name
        or "\\" in name
        or not name.endswith(".swift")
        for name in previous
    ):
        raise ValueError("Invalid runtime export record: " + str(record))
    stale = set(previous) - set(exported)
    for name in set(exported) | stale:
        target = destination / name
        if target.is_symlink():
            raise ValueError(
                "Exported runtime source must not be a symlink: " + str(target)
            )
        if target.exists() and (
            not target.is_file() or not target.read_text().startswith("// Generated ")
        ):
            raise ValueError("Refusing to replace unmanaged source: " + str(target))
    return destination, exported, stale


def stage(prepared):
    destination, exported, stale = prepared
    destination.mkdir(parents=True, exist_ok=True)
    for name, content in exported.items():
        target = destination / name
        if not target.exists() or target.read_text() != content:
            target.write_text(content)
    for name in stale:
        (destination / name).unlink(missing_ok=True)
    (destination / ".runtime-sources.json").write_text(json.dumps(sorted(exported)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--subtitles",
        action="store_true",
        help="Export the optional subtitle synchronization binding",
    )
    parser.add_argument("--client-output", type=Path, required=True)
    parser.add_argument("--helper-output", type=Path)
    parser.add_argument("--host-bundle-id")
    parser.add_argument("--extension-point")
    parser.add_argument(
        "--in-process-only",
        action="store_true",
        help="Export client sources without an isolated iOS helper",
    )
    parser.add_argument("--adapter-manifest", type=Path, required=True)
    parser.add_argument(
        "--in-process-condition",
        help="Swift compilation condition for the optional in-process client",
    )
    args = parser.parse_args()
    client = args.client_output.resolve()
    media = (
        sorted((RUNTIME / "Hosts/Apple/Media").glob("*.swift"))
        if args.subtitles
        else []
    )
    helper_args = (args.helper_output, args.host_bundle_id, args.extension_point)
    if args.in_process_only:
        if any(
            value is not None for value in (*helper_args, args.in_process_condition)
        ):
            parser.error(
                "--in-process-only cannot be combined with helper arguments "
                "or --in-process-condition"
            )
        client_sources = sources("apple-in-process", args.adapter_manifest) + media
        stage(plan(client, contents(client_sources)))
        return
    if (
        args.helper_output is None
        or args.host_bundle_id is None
        or args.extension_point is None
    ):
        parser.error(
            "--helper-output, --host-bundle-id and --extension-point "
            "are required unless --in-process-only is set"
        )
    if not re.fullmatch(r"[A-Za-z0-9]+(?:[.-][A-Za-z0-9]+)*", args.host_bundle_id):
        parser.error("Invalid host bundle identifier")
    if (
        not args.extension_point
        or not args.extension_point.isprintable()
        or len(args.extension_point.encode("utf-8")) > 128
    ):
        parser.error("Invalid extension point name")
    if args.in_process_condition is not None and not re.fullmatch(
        r"[A-Za-z_][A-Za-z0-9_]*", args.in_process_condition
    ):
        parser.error("Invalid in-process compilation condition")
    helper = args.helper_output.resolve()
    if client.is_relative_to(helper) or helper.is_relative_to(client):
        parser.error("Client and helper destinations must not overlap")
    definition = json.loads(args.adapter_manifest.read_text())
    template = (RUNTIME / "Hosts/Apple/Execution/Isolated/Helper/Entry.swift.template").read_text()
    factory = definition["executionFactory"]
    if not isinstance(factory, str) or not factory.strip():
        parser.error("Missing adapter execution factory")
    replacements = {
        "HOST_BUNDLE_ID": json.dumps(args.host_bundle_id),
        "EXTENSION_POINT": json.dumps(args.extension_point, ensure_ascii=False),
        "EXECUTION_FACTORY": factory,
    }
    entry = "// Generated runtime helper composition.\n" + re.sub(
        r"@(HOST_BUNDLE_ID|EXTENSION_POINT|EXECUTION_FACTORY)@",
        lambda match: replacements[match.group(1)],
        template,
    )
    client_sources = sources("ios-isolated-client", args.adapter_manifest) + media
    in_process = []
    if args.in_process_condition:
        in_process = [
            p
            for p in sources("apple-in-process", args.adapter_manifest)
            if p not in client_sources
        ]
    client_contents = contents(
        client_sources, guarded_sources=in_process, condition=args.in_process_condition
    )
    helper_contents = contents(sources("ios-isolated-helper", args.adapter_manifest))
    if "ZZRuntimeEntry.swift" in helper_contents:
        parser.error("Adapter source collides with the generated helper entry")
    helper_contents["ZZRuntimeEntry.swift"] = entry
    # Resolve and validate both complete exports before touching either destination.
    client_plan = plan(client, client_contents)
    helper_plan = plan(helper, helper_contents)
    stage(client_plan)
    stage(helper_plan)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as error:
        raise SystemExit(str(error)) from error
