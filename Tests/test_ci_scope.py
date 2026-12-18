"""Check which changes can bypass native CI with a real small Git repository."""

import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

scope = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/ci-scope.py"))
docs_only = scope["docs_only"]


class CIScopeTests(unittest.TestCase):
    def test_change_scope(self):
        with tempfile.TemporaryDirectory() as temporary:
            repo = Path(temporary)

            def git(*args):
                return subprocess.check_output(
                    [
                        "git",
                        "-C",
                        str(repo),
                        "-c",
                        "user.name=CI",
                        "-c",
                        "user.email=ci@example.invalid",
                        "-c",
                        "commit.gpgsign=false",
                        *args,
                    ],
                    text=True,
                ).strip()

            def commit():
                git("add", "--all")
                git("commit", "-qm", "test change")
                return git("rev-parse", "HEAD")

            git("init", "-q")
            (repo / "code.rs").write_text("fn main() {}\n")
            base = commit()
            (repo / "docs").mkdir()
            (repo / "docs/guide.md").write_text("# Guide\n")
            doc = commit()
            (repo / "code.rs").rename(repo / "docs/code.md")
            mixed = commit()

            run = subprocess.run

            def in_repo(*args, **kwargs):
                return run(*args, cwd=repo, **kwargs)

            pr = {"pull_request": {"base": {"sha": base}}}
            with patch.object(subprocess, "run", side_effect=in_repo):
                self.assertTrue(docs_only("pull_request", pr, doc))
                self.assertTrue(docs_only("push", {"before": base}, doc))
                self.assertFalse(docs_only("pull_request", pr, mixed))
                self.assertFalse(docs_only("push", {"before": doc}, mixed))
                self.assertFalse(docs_only("push", {"before": "0" * 40}, doc))
                self.assertFalse(docs_only("push", {"before": doc}, doc))
                self.assertFalse(docs_only("merge_group", {}, doc))
                self.assertFalse(docs_only("workflow_dispatch", {}, doc))


if __name__ == "__main__":
    unittest.main()
