"""Reproduce the locked SDK DEX from pinned upstream JARs, never from Git objects."""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import Request, urlopen

from android_sdk import sdk_root
from sdk_inventory import ADAPTER, ROOT, check_files

MAVEN = "https://repo.maven.apache.org/maven2"
JITPACK = "https://jitpack.io"
CLOUDSTREAM_ASSETS = (
    "https://api.github.com/repos/recloudstream/cloudstream/releases/assets"
)
CLOUDSTREAM_D8 = "37.0.0"
GITHUB_TOKEN_FILE = Path("/run/secrets/sdk_github_token")


def download(url, sha256, target, *, accept=None, token=None):
    if target.is_file() and not target.is_symlink():
        with target.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() == sha256:
                return
    headers = {"Accept": accept} if accept else {}
    request = Request(url, headers=headers)
    if token:
        # GitHub may redirect to its asset CDN. Never forward the bearer token.
        request.add_unredirected_header("Authorization", f"Bearer {token}")
    limit = 32 * 1024 * 1024
    with urlopen(request, timeout=60) as response:
        data = response.read(limit + 1)
    if len(data) > limit or hashlib.sha256(data).hexdigest() != sha256:
        raise ValueError(
            f"Upstream JAR checksum or size mismatch: {target.name} ({url})"
        )
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        staged = Path(temp) / target.name
        staged.write_bytes(data)
        staged.replace(target)


def artifact(item, cache):
    group, name, version, file = (
        item["group"],
        item["artifact"],
        item["version"],
        item["file"],
    )
    coordinates = f"{group.replace('.', '/')}/{name}/{version}/{file}"
    base = JITPACK if group == "com.github.Blatzar" else MAVEN
    local = cache / group / name / version / item["sha256"] / file
    return f"{base}/{coordinates}", item["sha256"], local


def build():
    definitions = ADAPTER / "SDK"
    entries = json.loads((definitions / "inventory.json").read_text())
    folder = ROOT / "Resources/Cloudstream"
    try:
        check_files(folder, entries)
        return
    except ValueError:
        pass

    # Don't replace paths or inventories rejected by the offline verifier.
    expected = {entry["name"] + ".dex" for entry in entries}
    for path in folder.glob("*.dex"):
        if path.is_symlink() or path.name not in expected or not path.is_file():
            raise ValueError(f"Unexpected SDK output: {path.name}")

    manifest = json.loads((definitions / "libraries.json").read_text())
    release = json.loads((definitions / "cloudstream-release.json").read_text())
    versions = {CLOUDSTREAM_D8} | {
        library.get("d8Version", manifest["d8Version"])
        for library in manifest["libraries"]
    }
    tools = [f"build-tools/{v}/d8" for v in sorted(versions)]
    sdk = sdk_root(*tools)
    missing = [v for v in tools if not (sdk / v).is_file()]
    if missing:
        raise ValueError(
            "Install Android SDK " + ", ".join(str(Path(v).parent) for v in missing)
        )

    inputs = ROOT / "build/sdk-inputs"
    cache = inputs / "maven"
    cloudstream = inputs / release["sha256"] / "classes.jar"
    jars = list(
        dict.fromkeys(
            artifact(item, cache)
            for library in manifest["libraries"]
            for item in library["inputs"]
        )
    )
    token = GITHUB_TOKEN_FILE.read_text().strip() if GITHUB_TOKEN_FILE.is_file() else None
    with ThreadPoolExecutor(max_workers=4) as executor:
        futures = [
            executor.submit(
                download,
                f"{CLOUDSTREAM_ASSETS}/{release['assetId']}",
                release["sha256"],
                cloudstream,
                accept="application/octet-stream",
                token=token,
            ),
            *(executor.submit(download, *jar) for jar in jars),
        ]
        for future in futures:
            future.result()

    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".sdk-", dir=folder) as temp:
        staged = Path(temp)
        core = staged / "core"
        core.mkdir()
        common = ["--release", "--min-api", str(manifest["minAPI"])]
        subprocess.run(
            [
                str(sdk / f"build-tools/{CLOUDSTREAM_D8}/d8"),
                *common,
                "--output",
                str(core),
                str(cloudstream),
            ],
            check=True,
        )
        if sorted(p.name for p in core.glob("*.dex")) != ["classes.dex"]:
            raise ValueError("Unexpected Cloudstream SDK DEX output")
        os.replace(core / "classes.dex", staged / "cloudstream.dex")
        subprocess.run(
            [
                sys.executable,
                str(ROOT / "scripts/build-sdk-libraries.py"),
                "--locked",
                "--cache",
                str(cache),
                "--output",
                str(staged),
            ],
            check=True,
        )
        check_files(staged, entries)
        for name in sorted(expected):
            os.replace(staged / name, folder / name)
