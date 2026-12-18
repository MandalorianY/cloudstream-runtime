"""Generate checked-in bindings so Cargo and Swift builds share one ordered SDK."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import argparse
import hashlib
import json
import re
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
ADAPTER = ROOT / "Adapters/Cloudstream"


SDK_URL = (
    "https://raw.githubusercontent.com/MandalorianY/cloudstream-runtime/"
    "3e344372bc365eee3d8b9589fd914ade8909f806/Resources/Cloudstream"
)


def check_files(
    folder, entries, *, fetch=False, base_url=SDK_URL, suffix=".dex", fetch_target="sdk-fetch"
):
    """Verify local artifacts, downloading only missing or corrupt bytes on request."""
    names = [entry["name"] for entry in entries]
    if not names or len(set(names)) != len(names) or any(
        not re.fullmatch(r"[a-z0-9-]+", n) for n in names
    ):
        raise ValueError("Invalid SDK inventory")
    if {p.stem for p in folder.glob(f"*{suffix}")} - set(names):
        raise ValueError("Unexpected SDK library inventory")

    missing = []
    for item in entries:
        path = folder / (item["name"] + suffix)
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink: {path.name}")
        if path.is_file():
            with path.open("rb") as source:
                if hashlib.file_digest(source, "sha256").hexdigest() == item["sha256"]:
                    continue
            problem = "SDK digest mismatch"
        else:
            problem = "Missing SDK binary"
        if not fetch:
            raise ValueError(
                f"{problem}: {path.name}. Run 'make {fetch_target}' to download verified binaries."
            )
        missing.append((path, item["sha256"]))

    if not missing:
        return
    folder.mkdir(parents=True, exist_ok=True)

    def download(artifact):
        path, digest = artifact
        print(f"Downloading {path.name}", flush=True)
        max_bytes = 16 * 1024 * 1024
        with urllib.request.urlopen(f"{base_url}/{path.name}", timeout=60) as response:
            data = response.read(max_bytes + 1)
        if len(data) > max_bytes:
            raise ValueError(f"Download exceeds size limit: {path.name}")
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"Downloaded SDK digest mismatch: {path.name}")
        with tempfile.TemporaryDirectory(dir=folder) as temp:
            staged = Path(temp) / path.name
            staged.write_bytes(data)
            staged.replace(path)

    with ThreadPoolExecutor(max_workers=4) as executor:
        for _ in executor.map(download, missing):
            pass


def inventory(*, fetch=False):
    entries = json.loads((ADAPTER / "SDK/inventory.json").read_text())
    folder = ROOT / "Resources/Cloudstream"
    check_files(folder, entries, fetch=fetch)
    return entries, folder


def verify(write=False):
    entries, folder = inventory()
    names = [entry["name"] for entry in entries]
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
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fetch", action="store_true", help="Download missing or invalid SDK binaries")
    mode.add_argument("--check", action="store_true", help="Verify SDK bytes, bindings and notices offline")
    args = parser.parse_args()
    try:
        if args.fetch:
            inventory(fetch=True)
            print("SDK binaries verified.")
        else:
            verify(write=not args.check)
            if args.check:
                print("SDK binaries, bindings and notices verified.")
    except (ValueError, OSError) as error:
        raise SystemExit(str(error)) from None
