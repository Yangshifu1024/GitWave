"""Create disposable Git repositories for desktop migration replay."""

import argparse
import os
import re
import shutil
import subprocess
from pathlib import Path


def write(path, contents):
    path.write_bytes(contents.encode("utf-8"))


def data(value):
    # Git fast-import counts bytes, including each supplied final LF.
    return f"data {len(value.encode('utf-8'))}\n{value}\n"


def commit(mark, title, *, branch="main", parent=None, merge=None, files=None):
    time = 1704067200 + mark * 60
    entry = (f"commit refs/heads/{branch}\nmark :{mark}\n"
             f"committer GitWave Fixture <fixture@example.invalid> {time} +0000\n")
    entry += data(f"{title}\n")
    if parent:
        entry += f"from :{parent}\n"
    if merge:
        entry += f"merge :{merge}\n"
    for path, contents in (files or {}).items():
        entry += f"M 100644 inline {path}\n{data(contents)}"
    return f"{entry}\n"


def create(root, *, merge_conflict=False):
    root = Path(root).resolve()
    empty = root / ".empty-git-config"
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(empty), GIT_ATTR_NOSYSTEM="1")

    def git(repo, *args, stdin=None):
        return subprocess.run(
            ["git", *args], cwd=repo, env=env, input=stdin,
            stdout=subprocess.PIPE, check=True,
        ).stdout.decode("utf-8").strip()

    def init(name):
        repo = root / name
        repo.mkdir()
        git(repo, "init", "--quiet", "--initial-branch=main", "--object-format=sha1", "--template=")
        git(repo, "config", "core.autocrlf", "false")
        git(repo, "config", "core.attributesFile", empty)
        git(repo, "config", "core.excludesFile", empty)
        return repo

    def checkout(repo, entries):
        git(repo, "fast-import", "--quiet", "--done",
            stdin=("".join(entries) + "done\n").encode("utf-8"))
        git(repo, "reset", "--quiet", "--hard", "main")

    def atlas():
        repo = init("Atlas")
        checklist = "".join(f"item {i}: pending\n" for i in range(1, 25))
        history = [
            commit(1, "Initialize Atlas", files={"README.md": "# Atlas\n", "docs/checklist.txt": checklist}),
            *(commit(mark, f"Atlas checkpoint {mark:03d}", parent=mark - 1,
                     files={"sequence.txt": f"{mark}\n"}) for mark in range(2, 312)),
            commit(312, "Add bilingual greeting", branch="feature/localize", parent=311,
                   files={"docs/greeting.txt": "Hello · 你好\n"}),
            commit(313, "Describe Atlas", parent=311,
                   files={"README.md": "# Atlas\nHistory and changes\n"}),
            commit(314, "Merge bilingual greeting", parent=313, merge=312,
                   files={"docs/greeting.txt": "Hello · 你好\n"}),
            commit(315, "Review bilingual wording", parent=314,
                   files={"docs/greeting.txt": "Hello · 您好\n",
                          "README.md": "# Atlas\nReview history and changes\n"}),
        ]
        if merge_conflict:
            history.extend([
                commit(316, "Add conflict fixture", parent=315,
                       files={"conflict-demo.txt": "shared line\n"}),
                commit(317, "Update incoming fixture", branch="fixture-branch", parent=316,
                       files={"conflict-demo.txt": "incoming line\n"}),
                commit(318, "Update local fixture", parent=316,
                       files={"conflict-demo.txt": "local line\n"}),
            ])
        checkout(repo, history)
        git(repo, "tag", "review-base", "HEAD~1")
        if merge_conflict:
            write(repo / "notes.txt", "Untracked note\n")
            try:
                git(repo, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
                    "merge", "--no-edit", "fixture-branch")
            except subprocess.CalledProcessError as error:
                entries = git(repo, "ls-files", "--unmerged").splitlines()
                stages = [match[1] for line in entries
                          if (match := re.search(r" ([123])\tconflict-demo\.txt$", line))]
                if (error.returncode == 1 and (repo / ".git/MERGE_HEAD").is_file()
                        and stages == ["1", "2", "3"]):
                    return
                raise
            raise RuntimeError("Atlas fixture merged without a conflict")
        write(repo / "README.md", "# Atlas\nReview staged changes\n")
        git(repo, "add", "--", "README.md")
        write(repo / "docs/checklist.txt",
              checklist.replace("1: pending", "1: ready", 1).replace("24: pending", "24: ready"))
        write(repo / "notes.txt", "Untracked note\n")

    # Claim a new directory before writing. A repeated run leaves it intact.
    root.mkdir()
    try:
        write(empty, "")
        atlas()
        beacon = init("Beacon")
        checkout(beacon, [
            commit(1, "Initialize Beacon", files={"status.txt": "idle\n"}),
            commit(2, "Beacon ready", parent=1, files={"status.txt": "ready\n"}),
        ])
        return {name: git(root / name, "rev-parse", "HEAD") for name in ("Atlas", "Beacon")}
    except Exception:
        shutil.rmtree(root)
        raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--merge-conflict", action="store_true")
    options = parser.parse_args()
    for name, head in create(options.directory, merge_conflict=options.merge_conflict).items():
        print(name, head)
