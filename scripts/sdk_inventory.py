"""Generate checked-in bindings so Cargo and Swift builds share one ordered SDK."""

from pathlib import Path
import hashlib
import json
import re

ROOT = Path(__file__).resolve().parents[1]
ADAPTER = ROOT / "Adapters/Cloudstream"


def verify(write=False):
    entries = json.loads((ADAPTER / "SDK/inventory.json").read_text())
    folder = ROOT / "Resources/Cloudstream"
    names = [entry["name"] for entry in entries]
    if (
        not names
        or len(set(names)) != len(names)
        or set(names) != {p.stem for p in folder.glob("*.dex")}
    ):
        raise ValueError("Unexpected SDK library inventory")
    for item in entries:
        name = item["name"]
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise ValueError("Invalid SDK name")
        if (
            hashlib.sha256((folder / (name + ".dex")).read_bytes()).hexdigest()
            != item["sha256"]
        ):
            raise ValueError("SDK digest mismatch: " + name)
    header = "// Generated from SDK/inventory.json by scripts/sdk_inventory.py.\n"
    rust = header + "pub const SDK_HASHES: &[&str] = &[\n"
    rust += "".join(f'    "{item["sha256"]}",\n' for item in entries) + "];\n"
    rust += "#[cfg(test)]\npub const BUNDLED_SDK: &[&[u8]] = &[\n"
    rust += (
        "".join(
            f"    include_bytes!({json.dumps('../../../Resources/Cloudstream/' + n + '.dex')}),\n"
            for n in names
        )
        + "];\n"
    )
    swift = "/" + header + "enum CS3Libraries {\n\tstatic let names = [\n"
    swift += ",\n".join(f'\t\t"{n}"' for n in names) + "\n\t]\n}\n"
    for path, content in [
        (ADAPTER / "src/bundled_sdk.rs", rust),
        (ROOT / "Hosts/Apple/Cloudstream/Contracts/CS3Libraries.swift", swift),
    ]:
        if write:
            path.write_text(content)
        elif path.read_text() != content:
            raise ValueError("Stale SDK binding; run python3 scripts/sdk_inventory.py")
    notices = json.loads((ADAPTER / "SDK/notices.json").read_text())
    files = sorted((ADAPTER / "SDK/Licenses").glob("*.txt")) + sorted(
        folder.glob("*-LICENSE.txt")
    )
    actual = {
        p.relative_to(ROOT).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in files
    }
    if actual != notices:
        raise ValueError(
            "SDK notices changed; review upstream licenses and SDK/notices.json"
        )
    return sorted([*folder.glob("*.dex"), *files])


if __name__ == "__main__":
    verify(write=True)
