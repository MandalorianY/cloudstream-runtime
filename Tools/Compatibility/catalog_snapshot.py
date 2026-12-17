"""Build scanner inputs without trusting server filenames or editing archives."""

from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from http.client import HTTPException
from io import BytesIO
import json
from pathlib import Path
import ssl
from threading import Lock
from urllib.parse import urljoin
from zipfile import ZipFile

from compatibility_scan import PACKAGE_LIMIT, sanitize
from headless_http import LIMIT, PublicHTTPS, destination


def fetch(url, limit):
    for _ in range(5):
        host, path = destination(url)
        conn = PublicHTTPS(host, timeout=15, context=ssl.create_default_context())
        try:
            conn.request(
                "GET",
                path,
                headers={
                    "Accept-Encoding": "identity",
                    "User-Agent": "Cloudstream-Compatibility/1.0",
                },
            )
            response = conn.getresponse()
            if response.status in (301, 302, 303, 307, 308) and response.getheader(
                "Location"
            ):
                url = urljoin(url, response.getheader("Location"))
                continue
            if response.status != 200:
                raise ValueError(f"HTTP {response.status}")
            if response.getheader("Content-Encoding", "identity").lower() != "identity":
                raise ValueError("unexpected content encoding")
            data = response.read(limit + 1)
            if not data or len(data) > limit:
                raise ValueError("empty or oversized response")
            return data
        finally:
            conn.close()
    raise ValueError("redirect limit exceeded")


def catalog(url, pool):
    manifest = json.loads(fetch(url, LIMIT))
    lists = manifest.get("pluginLists") if isinstance(manifest, dict) else None
    if (
        not isinstance(lists, list)
        or not 1 <= len(lists) <= 16
        or manifest.get("manifestVersion") != 1
    ):
        raise ValueError("expected a v1 repository with 1–16 pluginLists")
    entries = {}
    seen = set()
    for data in pool.map(lambda link: fetch(link, LIMIT), lists):
        plugins = json.loads(data)
        if not isinstance(plugins, list) or len(plugins) + len(seen) > 4096:
            raise ValueError("invalid or oversized catalog")
        for item in plugins:
            if not isinstance(item, dict):
                raise ValueError("invalid catalog entry")
            address = item.get("url")
            destination(address)
            identity = item.get("internalName")
            size = item.get("fileSize")
            if size is not None and (
                type(size) is not int or not 0 < size <= PACKAGE_LIMIT
            ):
                raise ValueError("invalid catalog size")
            if not isinstance(identity, str) or not identity or identity in seen:
                raise ValueError("missing or duplicate internalName")
            seen.add(identity)
            entries.setdefault(address, []).append(
                {
                    "url": address,
                    "catalog_repo": url,
                    "name": sanitize(str(item.get("name") or identity)),
                    "internalName": identity,
                    "version": item.get("version", 0),
                    "status": item.get("status"),
                    "fileSize": item.get("fileSize"),
                    "fileHash": item.get("fileHash"),
                }
            )
    if not entries:
        raise ValueError("empty catalog")
    return entries


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def snapshot(folder, jobs, *, package=None, repo=None):
    packages = folder / "packages"
    packages.mkdir(parents=True)
    lock = Lock()
    remaining = 1024**3

    def save(url):
        nonlocal remaining
        try:
            body = local if package else fetch(url, PACKAGE_LIMIT)
            digest = sha256(body).hexdigest()
            for item in entries[url]:
                if item.get("fileSize") not in (None, len(body)) or item.get(
                    "fileHash"
                ) not in (None, "sha256-" + digest):
                    raise ValueError("catalog size or SHA-256 mismatch")
            filename = digest + ".cs3"
            with lock:
                if not (packages / filename).exists():
                    if len(body) > remaining:
                        raise ValueError("snapshot exceeds 1 GiB")
                    remaining -= len(body)
                    (packages / filename).write_bytes(body)
            return dict(url=url, status="downloaded", sha256=digest, file=filename)
        except (ValueError, HTTPException, OSError) as exc:
            return dict(url=url, status="failed", error=sanitize(str(exc)))

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        if package:
            with Path(package).open("rb") as stream:
                local = stream.read(PACKAGE_LIMIT + 1)
            if not local or len(local) > PACKAGE_LIMIT:
                raise ValueError("empty or oversized package")
            with ZipFile(BytesIO(local)) as archive:
                if archive.getinfo("manifest.json").file_size > 1_000_000:
                    raise ValueError("oversized manifest")
                meta = json.loads(archive.read("manifest.json"))
            if not isinstance(meta, dict):
                raise ValueError("invalid package manifest")
            url = "local://snapshot/" + sha256(local).hexdigest()
            entries = {
                url: [
                    dict(
                        name=sanitize(str(meta.get("name") or Path(package).stem)),
                        version=meta.get("version"),
                        catalog_repo="local",
                        url=url,
                    )
                ]
            }
        else:
            entries = catalog(repo, pool)
        results = list(pool.map(save, entries))
    write_json(folder / "catalog-index.json", entries)
    write_json(folder / "download-index.json", results)
    return results
