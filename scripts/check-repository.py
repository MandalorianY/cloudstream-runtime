"""Offline publication checks. Do not download or rewrite third-party artifacts."""

import argparse
import hashlib
import json
import re
import subprocess
import tomllib
from pathlib import Path
from urllib.parse import urlsplit

import fixture_inventory
import sdk_inventory

ROOT = Path(__file__).resolve().parents[1]
REQUIRED = {
    "Resources/Cloudstream/cloudstream.dex",
    "Resources/Cloudstream/nicehttp.dex",
}


COMPILED_SUFFIXES = (
    ".a",
    ".aar",
    ".aab",
    ".apk",
    ".class",
    ".cs3",
    ".dex",
    ".dll",
    ".dylib",
    ".exe",
    ".jar",
    ".lib",
    ".o",
    ".obj",
    ".so",
)


def tracked_compiled_files():
    # Standalone exports have no Git index. Check tracked files in real checkouts.
    if not (ROOT / ".git").exists():
        return []
    paths = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT, text=True)
    return [
        path for path in paths.split("\0") if path.lower().endswith(COMPILED_SUFFIXES)
    ]


def action_pin_problems(root):
    workflows = (root / ".github/workflows").glob("*.y*ml")
    actions = (root / ".github/actions").rglob("action.y*ml")
    for path in (*workflows, *actions):
        for number, line in enumerate(path.read_text().splitlines(), 1):
            step = re.match(r"^\s*(?:-\s*)?uses:\s*([^\s#]+)", line)
            if (
                step
                and not step[1].startswith("./")
                and not re.fullmatch(r"[^@]+@[0-9a-f]{40}", step[1])
            ):
                yield (
                    f"{path.relative_to(root)}:{number}: "
                    "pin the external action to a full commit SHA"
                )


def problems(distribution):
    tracked = tracked_compiled_files()
    if tracked:
        yield from (
            f"{path}: compiled artifact must not be tracked" for path in tracked
        )
        return
    sdk_inventory.verify()
    approved = fixture_inventory.verify()
    yield from documentation_problems(approved)
    yield from action_pin_problems(ROOT)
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


def documentation_problems(approved=None):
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
    fixtures = ROOT / "Tests/Fixtures"
    package = tomllib.loads((ROOT / "Bridge/Cargo.toml").read_text())["package"]
    if (
        package["description"]
        != (ROOT / "README.md").read_text().partition("\n\n")[2].partition("\n\n")[0]
    ):
        yield "README introduction and Cargo description differ"
    for folder, directories, files in ROOT.walk():
        directories[:] = [
            name for name in directories if name not in {".git", "build", "target"}
        ]
        for name in files:
            if approved is not None and name.lower().endswith((".cs3", ".apk")):
                path = folder / name
                if folder != fixtures or path.is_symlink() or name not in approved:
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--distribution", action="store_true")
    mode.add_argument("--docs-only", action="store_true")
    args = parser.parse_args()
    errors = list(
        documentation_problems() if args.docs_only else problems(args.distribution)
    )
    if errors:
        raise SystemExit("\n".join(errors))
    print("Repository checks passed.")
