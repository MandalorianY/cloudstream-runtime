#!/usr/bin/env python3
"""Rebuild pinned SDK dependency DEX files from SHA-verified Gradle artifacts.

Requires the dependencies already present in the Gradle cache and Android D8
versions from libraries.json. Does not fetch mutable release assets or change the approved dependency set.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

from android_sdk import sdk_root

root = Path(__file__).resolve().parent.parent
gradle = Path(os.getenv("GRADLE_USER_HOME") or Path.home() / ".gradle")
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--cache", type=Path, default=gradle / "caches/modules-2/files-2.1")
parser.add_argument("--d8", type=Path, help="Override the compiler for all libraries")
mode = parser.add_mutually_exclusive_group()
mode.add_argument(
    "--check", action="store_true", help="Compare rebuilt bytes without writing outputs"
)
mode.add_argument(
    "--locked", action="store_true", help="Build without updating the approved inventory"
)
parser.add_argument("--output", type=Path, default=root / "Resources/Cloudstream")
parser.add_argument(
    "--native-kotlin-inventory",
    type=Path,
    help="Verify exclusions against runtime-probe --stdlib-native-classes",
)
args = parser.parse_args()
manifest = json.loads((root / "Adapters/Cloudstream/SDK/libraries.json").read_text())
versions = {
    library.get("d8Version", manifest["d8Version"]) for library in manifest["libraries"]
}
sdk = sdk_root(*(f"build-tools/{version}/d8" for version in versions))
native_kotlin_classes = (
    set(args.native_kotlin_inventory.read_text().splitlines())
    if args.native_kotlin_inventory
    else None
)
if not args.check:
    args.output.mkdir(parents=True, exist_ok=True)
outputs = {}
services = {}
with tempfile.TemporaryDirectory(prefix="cloudstream-sdk-") as temporary:
    temporary = Path(temporary)
    for library in manifest["libraries"]:
        inputs = []
        selected = temporary / (library["name"] + ".jar")
        for item in library["inputs"]:
            matches = list(
                (args.cache / item["group"] / item["artifact"] / item["version"]).glob(
                    "*/" + item["file"]
                )
            )
            source = next(
                (
                    p
                    for p in matches
                    if hashlib.sha256(p.read_bytes()).hexdigest() == item["sha256"]
                ),
                None,
            )
            if source is None:
                raise SystemExit(
                    f"Missing verified artifact: {item['group']}:{item['artifact']}:{item['version']}"
                )
            with zipfile.ZipFile(source) as jar:
                if "META-INF/NOTICE" in jar.namelist():
                    notice = (
                        root
                        / "Adapters/Cloudstream/SDK/Licenses"
                        / (item["artifact"] + "-NOTICE.txt")
                    )
                    if not notice.is_file() or notice.read_bytes() != jar.read(
                        "META-INF/NOTICE"
                    ):
                        raise SystemExit(
                            f"Review upstream NOTICE for {item['file']} before converting"
                        )
                for name in jar.namelist():
                    if name.startswith("META-INF/services/") and not name.endswith("/"):
                        service = (
                            "L"
                            + name.removeprefix("META-INF/services/").replace(".", "/")
                            + ";"
                        )
                        services[service] = [
                            "L" + line.split("#")[0].strip().replace(".", "/") + ";"
                            for line in jar.read(name).decode().splitlines()
                            if line.split("#")[0].strip()
                        ]
                if "classes" in item:
                    with zipfile.ZipFile(selected, "a") as output:
                        for name in item["classes"]:
                            output.writestr(name, jar.read(name))
                elif "excludeClasses" in item:
                    excluded = set(item["excludeClasses"])
                    entries = set(jar.namelist())
                    unknown = excluded - entries
                    if unknown:
                        raise SystemExit(
                            f"Unknown class exclusions in {item['file']}: {', '.join(sorted(unknown))}"
                        )
                    if (
                        native_kotlin_classes is not None
                        and item["artifact"] == "kotlin-stdlib"
                    ):
                        upstream_owned = set(item["preserveUpstreamClasses"])
                        expected = (entries & native_kotlin_classes) - upstream_owned
                        if excluded != expected:
                            raise SystemExit(
                                f"Refresh {item['file']} class exclusions: {json.dumps(sorted(expected), indent=2)}"
                            )
                    filtered = temporary / item["file"]
                    with zipfile.ZipFile(filtered, "w") as output:
                        for entry in jar.infolist():
                            if entry.filename not in excluded:
                                output.writestr(entry, jar.read(entry))
                    inputs.append(str(filtered))
                else:
                    inputs.append(str(source))
        if selected.exists():
            inputs.append(str(selected))
        destination = temporary / library["name"]
        destination.mkdir()
        version = library.get("d8Version", manifest["d8Version"])
        compiler = args.d8 or sdk / "build-tools" / version / "d8"
        if not compiler.is_file():
            raise SystemExit(
                f"Install Android Build Tools {version}: missing {compiler}"
            )
        subprocess.run(
            [
                str(compiler),
                "--release",
                "--min-api",
                str(manifest["minAPI"]),
                "--output",
                str(destination),
                *inputs,
            ],
            check=True,
        )
        dex = destination / "classes.dex"
        if (destination / "classes2.dex").exists():
            raise SystemExit(
                "Unexpected multi-DEX output; update the host library contract explicitly."
            )
        output = args.output / (library["name"] + ".dex")
        if args.check:
            if not output.is_file() or output.read_bytes() != dex.read_bytes():
                raise SystemExit(
                    f"Rebuilt bytes differ: {output.name} (compiler: {compiler})"
                )
        else:
            shutil.copyfile(dex, output)
        outputs[library["name"]] = hashlib.sha256(dex.read_bytes()).hexdigest()
service_file = root / "Adapters/Cloudstream/service-providers.json"
inventory = root / "Adapters/Cloudstream/SDK/inventory.json"
entries = json.loads(inventory.read_text())
if {item["name"] for item in entries} != set(outputs) | {"cloudstream"}:
    raise SystemExit(
        "Update the ordered SDK inventory before adding/removing libraries"
    )
for entry in entries:
    if entry["name"] in outputs:
        entry["sha256"] = outputs[entry["name"]]
if args.check or args.locked:
    if entries != json.loads(inventory.read_text()) or services != json.loads(
        service_file.read_text()
    ):
        raise SystemExit(
            "Rebuilt SDK metadata differs from the checked-in inventory or services"
        )
    print(f"Verified {len(outputs)} SDK dependency DEX files and service mappings")
else:
    service_file.write_text(json.dumps(services, indent=2) + "\n")
    inventory.write_text(json.dumps(entries, indent=2) + "\n")
