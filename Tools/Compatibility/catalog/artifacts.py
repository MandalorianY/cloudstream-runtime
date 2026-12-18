"""Read, verify and publish scanner artifacts; sanitize observations before export."""

import json
import re
from hashlib import file_digest
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[3]


URL = re.compile(r'(?i)https?://[^\s\]\)<>"\},]+')


TOKEN = re.compile(
    r"(?i)((?:api[_-]?key|token|password|secret|authorization)[=:]\s*)[^&\s\"\)\},]+"
)


PACKAGE_LIMIT = 64 * 1024 * 1024


DESCRIPTOR = re.compile(r"(?:[\w$]+\.)*[\w$]+")


def manifest_plugin_class(path):
    with ZipFile(path) as archive:
        description = archive.getinfo("manifest.json")
        if description.file_size > 1_000_000:
            raise ValueError("oversized plugin manifest")
        manifest = json.loads(archive.read(description))
    declared_class = (
        manifest.get("pluginClassName") if isinstance(manifest, dict) else None
    )
    if not isinstance(declared_class, str) or not DESCRIPTOR.fullmatch(declared_class):
        raise ValueError("invalid plugin class")
    return declared_class


def valid_digest(case):
    if not re.fullmatch("[0-9a-f]{64}", case["sha256"]):
        raise ValueError("invalid digest")
    return case["sha256"]


def archive_for(case, snapshot, catalogs):
    digest = valid_digest(case)
    source = snapshot / "packages" / (digest + ".cs3")
    size = source.stat().st_size
    if size > PACKAGE_LIMIT or sha256(source) != digest:
        raise ValueError("package size or digest mismatch")
    entries = catalogs.get(case["url"], [])
    if not entries or any(
        (
            entry.get("fileSize") not in (None, size)
            or entry.get("fileHash") not in (None, "sha256-" + digest)
        )
        for entry in entries
    ):
        raise ValueError("catalog integrity mismatch")
    return source


def read_json(path):
    return json.loads(path.read_text())


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def sha256(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def sanitize(message):
    return TOKEN.sub(
        r"\1[redacted]", URL.sub("[network URL]", " ".join(message.split()))
    )[:500]


def source_id(url):
    parsed = urlsplit(url)
    return "/".join(parsed.path.strip("/").split("/")[:2]).lower()


def write_report(destination, contents):
    destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=destination.parent) as directory:
        temporary = Path(directory) / "report"
        temporary.write_text(contents)
        temporary.replace(destination)
