"""Offline publication checks. Do not download or rewrite third-party artifacts."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import tomllib
from urllib.parse import urlsplit

import sdk_inventory

ROOT = Path(__file__).resolve().parents[1]
REQUIRED = {
    "Resources/Cloudstream/cloudstream.dex",
    "Resources/Cloudstream/nicehttp.dex",
}


def problems(distribution):
    sdk_inventory.verify()
    for name in (
        "LICENSE",
        "README.md",
        "CONTRIBUTING.md",
        "CODE_OF_CONDUCT.md",
        "SECURITY.md",
        "CHANGELOG.md",
        "docs/ARCHITECTURE.md",
        "docs/AUDIT.md",
        "docs/PORTING.md",
        "docs/READINESS.md",
        "docs/REFERENCE.md",
        "docs/RELEASING.md",
        "Vendor/dexvm/LICENSE",
        ".github/dependabot.yml",
        ".github/CODEOWNERS",
        ".github/pull_request_template.md",
        ".github/ISSUE_TEMPLATE/bug.yml",
        ".github/ISSUE_TEMPLATE/feature.yml",
        ".github/workflows/portable.yml",
        ".github/workflows/security.yml",
    ):
        path = ROOT / name
        if not path.is_file() or not path.read_text().strip():
            yield f"{name}: required repository file missing or empty"
    package = tomllib.loads((ROOT / "Bridge/Cargo.toml").read_text())["package"]
    if package["description"] != (ROOT / "README.md").read_text().split("\n\n")[1]:
        yield "README introduction and Cargo description differ"
    fixtures = ROOT / "Tests/Fixtures"
    approved = json.loads((fixtures / "packages.json").read_text())
    for name in approved:
        if not (fixtures / name).is_file():
            yield f"{name}: missing original fixture"
    for folder, directories, files in ROOT.walk():
        directories[:] = [
            name for name in directories if name not in {".git", "build", "target"}
        ]
        for name in files:
            if name.lower().endswith((".cs3", ".apk")):
                path = folder / name
                if (
                    folder != fixtures
                    or path.is_symlink()
                    or approved.get(name)
                    != hashlib.sha256(path.read_bytes()).hexdigest()
                ):
                    yield f"{path.relative_to(ROOT)}: unreviewed package; keep external inputs outside the checkout"
            if not name.endswith(".md"):
                continue
            doc = folder / name
            for target in re.findall(r"\]\(([^ )]+)\)", doc.read_text()):
                link = urlsplit(target)
                if link.scheme or not link.path:
                    continue
                path = (doc.parent / link.path).resolve()
                if not path.is_relative_to(ROOT) or not path.exists():
                    yield f"{doc.relative_to(ROOT)}: invalid repository link: {target}"
    for workflow in (ROOT / ".github/workflows").glob("*.y*ml"):
        for number, line in enumerate(workflow.read_text().splitlines(), 1):
            step = re.match(r"^\s*(?:-\s*)?uses:\s*([^\s#]+)", line)
            if (
                step
                and not step[1].startswith("./")
                and not re.fullmatch(r"[^@]+@[0-9a-f]{40}", step[1])
            ):
                yield f"{workflow.name}:{number}: pin the external action to a full commit SHA"
    register = json.loads((ROOT / "distribution.json").read_text())
    for missing in REQUIRED - register.keys():
        yield f"{missing}: absent from distribution register"
    for name, item in register.items():
        path = (ROOT / name).resolve()
        if not path.is_relative_to(ROOT) or not path.is_file():
            yield f"{name}: missing artifact"
            continue
        if hashlib.sha256(path.read_bytes()).hexdigest() != item["sha256"]:
            yield f"{name}: digest changed; repeat source review"
        if (
            item.get("instructions") != "Sources/README.md"
            or not (ROOT / "Sources/README.md").is_file()
        ):
            yield f"{name}: missing bundled build instructions"
        if distribution:
            url = urlsplit(item.get("source") or "")
            if (
                url.scheme != "https"
                or not url.hostname
                or not re.search(r"/[0-9a-f]{40}$", url.path)
            ):
                yield f"{name}: missing immutable source revision URL"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distribution", action="store_true")
    errors = list(problems(parser.parse_args().distribution))
    if errors:
        raise SystemExit("\n".join(errors))
    print("Repository checks passed.")
