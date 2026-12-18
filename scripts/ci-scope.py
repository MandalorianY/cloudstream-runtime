"""Only skip native checks when the entire Git change is plain documentation."""

import json
import os
import re
import subprocess
from pathlib import Path

TOP_LEVEL_DOCS = {
    b"CHANGELOG.md",
    b"CODE_OF_CONDUCT.md",
    b"CONTRIBUTING.md",
    b"README.md",
    b"SECURITY.md",
}


def docs_only(event_name, event, head):
    if event_name == "pull_request":
        base = event["pull_request"]["base"]["sha"]
    elif event_name == "push":
        base = event.get("before", "")
    else:
        return False

    # Compare against the revision actually checked out. Disable rename detection
    # so a move from code to docs cannot hide the removed code path.
    if not all(re.fullmatch(r"[a-f0-9]{40}", sha) for sha in (base, head)):
        return False
    result = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", base, head, "--"],
        capture_output=True,
        check=False,
    )
    paths = result.stdout.split(b"\0")[:-1]
    return (
        result.returncode == 0
        and bool(paths)
        and all(
            path in TOP_LEVEL_DOCS
            or (
                path.startswith((b"docs/", b".github/ISSUE_TEMPLATE/"))
                and path.endswith(b".md")
            )
            or path == b".github/pull_request_template.md"
            for path in paths
        )
    )


if __name__ == "__main__":
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    only_docs = docs_only(
        os.environ["GITHUB_EVENT_NAME"], event, os.environ["GITHUB_SHA"]
    )
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as out:
        print(f"docs-only={str(only_docs).lower()}", file=out)
