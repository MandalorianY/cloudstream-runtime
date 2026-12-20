#!/usr/bin/env python3
"""Check runtime dependency direction and reject dependencies on a consuming app."""

import argparse
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent
PORTABLE_RUST = ("Core", "Adapters", "Bridge", "Libraries")


def check(root, generated_fixtures=()):
    root = root.resolve()
    errors = []
    declared_fixtures = {root / "Tests/Fixtures" / name for name in generated_fixtures}

    def report(path, number, message):
        errors.append(f"{path.relative_to(root)}:{number}: {message}")

    adapter_types = set()
    apple_adapter = root / "Hosts/Apple/Cloudstream"
    for path in apple_adapter.rglob("*.swift"):
        adapter_types.update(
            re.findall(
                r"\b(?:class|actor|struct|enum|protocol|typealias)\s+(\w+)",
                path.read_text(),
            )
        )
    adapter_types.discard("CodingKeys")
    for folder in [
        "Core",
        "Adapters",
        "Bridge",
        "Contracts",
        "Hosts",
        "Libraries",
        "Tools",
        "scripts",
        "Vendor/dexvm/src",
    ]:
        for path in (root / folder).rglob("*"):
            if path.resolve() == Path(__file__).resolve():
                continue
            if not path.is_file() or path.suffix not in [
                ".rs",
                ".swift",
                ".py",
                ".sh",
                ".template",
            ]:
                continue
            if any(
                part in ["target", "build", "__pycache__", ".git"]
                for part in path.relative_to(root).parts
            ):
                continue
            contents = path.read_text()
            for number, line in enumerate(contents.splitlines(), 1):
                if re.search(
                    r"CloudstreamTests/|Cloudstream/(Data|Domain|Resources|Config)|RuntimeHelper/Generated",
                    line,
                ):
                    report(path, number, "depends on a consuming application checkout")
                if (
                    number == 1
                    and path.suffix in (".swift", ".template")
                    and not path.is_relative_to(root / "Hosts/Apple")
                    and folder != "scripts"
                ):
                    report(path, number, "Swift exports belong under Hosts/Apple")
                modules = re.finditer(
                    r"\bimport\s+(?:(?:struct|class|enum|protocol|typealias|func|let|var)\s+)?(SwiftUI|UIKit|SwiftData|Observation)\b",
                    line,
                )
                # The OS extension monitor exposes registration changes through Observation.
                system_discovery = (
                    path == root / "Hosts/Apple/Execution/Isolated/Client/RuntimeHelperDiscovery.swift"
                )
                if path.suffix in [".swift", ".template"]:
                    for module in modules:
                        if module.group(1) != "Observation" or not system_discovery:
                            report(
                                path,
                                number,
                                "runtime exports must be detached from rendering and app persistence",
                            )
                words = set(re.findall(r"\b\w+\b", line))
                if (
                    folder == "Hosts"
                    and not path.is_relative_to(apple_adapter)
                    and (
                        words
                        & (
                            adapter_types
                            | {
                                "ExtensionError",
                                "InstalledExtension",
                                "ExtensionManifest",
                                "OnDeviceStreamingProvider",
                            }
                        )
                    )
                ):
                    report(
                        path,
                        number,
                        "generic host depends on an ecosystem or application model",
                    )
                if path.suffix == ".rs" and folder in (*PORTABLE_RUST, "Contracts"):
                    if re.search(
                        r"\btarget_(?:os|vendor|family)\s*=|\bcfg!?\s*\(\s*(?:windows|unix)\b",
                        line,
                    ):
                        report(
                            path,
                            number,
                            "platform selection belongs in a host binding, not the portable API",
                        )
                if path.suffix == ".rs" and not path.is_relative_to(
                    root / "Vendor/dexvm/src/vm/platform"
                ):
                    if re.search(
                        r'kind\s*=\s*"framework"|\b(?:CCCryptor|SecRandom|CFTimeZone|SecKey|CGImage|CTFont)\w*\s*\(',
                        line,
                    ):
                        report(
                            path,
                            number,
                            "native framework linkage belongs in the vendor platform backend",
                        )
                if (
                    path.is_relative_to(root / "Hosts/Apple")
                    and not path.is_relative_to(root / "Hosts/Apple/Execution/Isolated")
                    and not path.is_relative_to(apple_adapter / "Execution/Isolated")
                ):
                    if re.search(
                        r"\bimport\s+(XPC|Darwin|ExtensionFoundation)\b", line
                    ):
                        report(
                            path,
                            number,
                            "isolated helper dependency in shared Apple profile",
                        )
                if folder == "Core" and re.search(
                    r"cloudstream_adapter|com/lagradost/|\b[A-Z]\w*ProviderPlugin\b",
                    line,
                ):
                    report(
                        path, number, "execution core depends on an ecosystem adapter"
                    )
                if (
                    folder in ["Hosts", "Contracts", "Libraries"]
                    and not path.is_relative_to(apple_adapter)
                    and re.search(
                        r"\b(?:cs|er)_runtime_\w+|\bimport\s+(?:CloudstreamRuntime|ExtensionRuntime)\b",
                        line,
                    )
                ):
                    report(
                        path,
                        number,
                        "native ABI calls belong to the injected adapter handler",
                    )
                if re.search(
                    r"\b(register_global|global_native_entries|GLOBAL_NATIVES)\b", line
                ):
                    report(
                        path, number, "native registration must be owned by a context"
                    )
                if folder == "Vendor/dexvm/src" and re.search(
                    r"\b(manga|tachiyomi|mihon|keiyoushi)\b", line, re.IGNORECASE
                ):
                    report(
                        path,
                        number,
                        "removed ecosystem compatibility remains in interpreter sources",
                    )
            for match in re.finditer(
                r'include_(?:bytes|str)!\s*\(\s*"([^"]+)"', contents
            ):
                candidate = path.parent / match.group(1)
                resource = candidate.resolve()
                will_generate = (
                    resource in declared_fixtures
                    and not candidate.is_symlink()
                    and not resource.exists()
                )
                if not resource.is_relative_to(root) or (
                    not resource.is_file() and not will_generate
                ):
                    report(
                        path,
                        contents.count("\n", 0, match.start()) + 1,
                        "embedded resource is not self-contained",
                    )

    def dependencies(table):
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"]:
            yield from table.get(kind, {}).items()
        for target in table.get("target", {}).values():
            yield from dependencies(target)

    workspace_path = root / "Cargo.toml"
    if not workspace_path.is_file():
        report(workspace_path, 1, "missing runtime workspace manifest")
        return errors
    workspace = (
        tomllib.loads(workspace_path.read_text())
        .get("workspace", {})
        .get("dependencies", {})
    )

    for path in root.rglob("Cargo.toml"):
        if any(
            part in ["target", "build", ".git"] for part in path.relative_to(root).parts
        ):
            continue
        manifest = tomllib.loads(path.read_text())
        if path.relative_to(root).parts[0] in PORTABLE_RUST and manifest.get("target"):
            report(path, 1, "target-specific dependencies belong in a host binding")
        entries = list(dependencies(manifest))
        entries.extend(manifest.get("workspace", {}).get("dependencies", {}).items())
        for name, dependency in entries:
            base = path.parent
            if isinstance(dependency, dict) and dependency.get("workspace"):
                dependency = workspace.get(name, {})
                base = root
            if isinstance(dependency, dict) and "path" in dependency:
                target = (base / dependency["path"]).resolve()
                if not target.is_relative_to(root):
                    report(path, 1, f"{name} dependency escapes the runtime checkout")
                elif not (target / "Cargo.toml").is_file():
                    report(path, 1, f"{name} path dependency is missing its manifest")
                if path.is_relative_to(root / "Core") and (
                    target.is_relative_to(root / "Adapters")
                    or target.is_relative_to(root / "Bridge")
                ):
                    report(
                        path,
                        1,
                        "core must not depend on adapters or the ABI composition root",
                    )
                if path.is_relative_to(root / "Adapters") and target.is_relative_to(
                    root / "Bridge"
                ):
                    report(
                        path, 1, "adapters must not depend on the ABI composition root"
                    )
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--allow-unbuilt-fixtures",
        action="store_true",
        help="Permit missing, inventory-declared generated fixtures for a product source check",
    )
    args = parser.parse_args()
    fixtures = ()
    if args.allow_unbuilt_fixtures:
        from fixture_inventory import fixture_names

        try:
            fixtures = fixture_names()
        except (OSError, ValueError) as error:
            parser.exit(1, f"Could not read the generated fixture inventory: {error}\n")
    errors = check(ROOT, fixtures)
    if errors:
        sys.stderr.write("\n".join(errors) + "\n")
        return 1
    print(
        "Runtime boundaries passed: host contracts, execution core and ecosystem adapters are independent of the app and UI."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
