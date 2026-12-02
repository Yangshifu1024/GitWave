"""Check that desktop replay receives the same Git history and working tree."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from fixture import create


class ReplayFixtureTest(unittest.TestCase):
    def test_fixture_contract(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            config = root / "config/git"
            config.mkdir(parents=True)
            (config / "ignore").write_text("notes.txt\n", encoding="utf-8")
            hooks = {"GIT_DIR": str(root / "invalid"), "GIT_CONFIG_COUNT": "1",
                     "GIT_CONFIG_KEY_0": "init.defaultObjectFormat", "GIT_CONFIG_VALUE_0": "sha256",
                     "XDG_CONFIG_HOME": str(config.parent)}
            normal = root / "normal"
            with patch.dict(os.environ, hooks):
                self.assertEqual(create(normal), {
                    "Atlas": "b59c34ff50588753c15fc75a31ed9d8594069fff",
                    "Beacon": "a14dadada2a66ff7d0e44f796e96bf0c6a9f004f",
                })

            env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
            env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(normal / ".empty-git-config"),
                       XDG_CONFIG_HOME=str(config.parent))

            def git(repo, *args):
                return subprocess.check_output(["git", "-C", repo, *args], env=env).decode("utf-8")

            atlas, beacon = normal / "Atlas", normal / "Beacon"
            self.assertEqual(git(atlas, "rev-list", "--count", "HEAD").strip(), "315")
            self.assertEqual(git(atlas, "rev-parse", "review-base^2"), git(atlas, "rev-parse", "feature/localize"))
            self.assertEqual(git(atlas, "status", "--porcelain=v1"), "M  README.md\n M docs/checklist.txt\n?? notes.txt\n")
            self.assertEqual(git(atlas, "diff", "--", "docs/checklist.txt").count("\n@@ "), 2)
            self.assertEqual(git(atlas, "show", "HEAD:docs/greeting.txt"), "Hello · 您好\n")
            self.assertEqual(git(beacon, "status", "--porcelain=v1"), "")
            self.assertEqual(git(beacon, "show", "HEAD:status.txt"), "ready\n")

            marker = normal / "marker.txt"
            marker.write_text("keep", encoding="utf-8")
            with self.assertRaises(FileExistsError):
                create(normal)
            self.assertEqual(marker.read_text(encoding="utf-8"), "keep")
            self.assertEqual(git(atlas, "rev-parse", "HEAD").strip(),
                             "b59c34ff50588753c15fc75a31ed9d8594069fff")

            conflict = root / "conflict"
            self.assertEqual(create(conflict, merge_conflict=True)["Atlas"],
                             "c91032b2ae76b27ca19e56e2438b3de40133f24a")
            self.assertTrue((conflict / "Atlas/.git/MERGE_HEAD").is_file())
            entries = git(conflict / "Atlas", "ls-files", "--unmerged").splitlines()
            self.assertEqual([row.split()[2] for row in entries], ["1", "2", "3"])


if __name__ == "__main__":
    unittest.main()
