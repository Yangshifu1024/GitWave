"""Create the disposable 10,000-commit GitWave History and Diff fixture."""

import argparse
import os
import subprocess
import tempfile
from pathlib import Path


COMMIT_COUNT = 10_000
DIFF_LINES = 8192
AUTHOR = "GitWave Benchmark <benchmark@example.invalid>"
TIMESTAMP = 1709251200


def blob(stream, data):
    stream.write(f"data {len(data)}\n".encode())
    stream.write(data + b"\n")


def large_text(changed=False):
    return b"".join(
        f"{line:08d} {('b' if changed and line % 64 == 0 else 'a') * 118}\n".encode()
        for line in range(DIFF_LINES)
    )


def create(repo, *, merge_history=False):
    repo.mkdir()
    with tempfile.TemporaryDirectory(prefix="gitwave-fixture-config-") as temporary:
        env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
        config = Path(temporary) / "empty-config"
        config.touch()
        env.update(GIT_CONFIG_GLOBAL=str(config), GIT_CONFIG_NOSYSTEM="1", GIT_ATTR_NOSYSTEM="1")
        subprocess.run(
            ["git", "init", "-q", "-b", "main", "--object-format=sha1", "--template=", repo],
            env=env, check=True,
        )
        git = ["git", "-C", repo]
        subprocess.run([*git, "config", "--local", "core.autocrlf", "false"], env=env, check=True)
        with subprocess.Popen([*git, "fast-import", "--quiet"], env=env, stdin=subprocess.PIPE) as proc:
            with proc.stdin as stream:
                for index in range(1, COMMIT_COUNT + 1):
                    side_parent = merge_history and index == COMMIT_COUNT - 1
                    branch = "side" if side_parent else "main"
                    stream.write(f"commit refs/heads/{branch}\n".encode())
                    if merge_history and index in (COMMIT_COUNT - 3, COMMIT_COUNT - 1):
                        stream.write(f"mark :{index}\n".encode())
                    stream.write(f"committer {AUTHOR} {TIMESTAMP + index} +0000\n".encode())
                    blob(stream, f"benchmark checkpoint {index:05d}\n".encode())
                    if side_parent:
                        stream.write(f"from :{COMMIT_COUNT - 3}\n".encode())
                    if merge_history and index == COMMIT_COUNT:
                        stream.write(f"merge :{COMMIT_COUNT - 1}\n".encode())
                    if index == 1:
                        stream.write(b"M 100644 inline notes.txt\n")
                        blob(stream, b"Benchmark fixture note\n")
                        stream.write(b"M 100644 inline report.txt\n")
                        blob(stream, large_text())
                    stream.write(b"M 100644 inline sequence.txt\n")
                    blob(stream, f"checkpoint {index:05d}\n".encode())
                    stream.write(b"\n")
            if proc.wait() != 0:
                raise subprocess.CalledProcessError(proc.returncode, proc.args)
        subprocess.run(
            [*git, "-c", f"core.attributesFile={config}", "reset", "-q", "--hard", "main"],
            env=env, check=True,
        )
    (repo / "report.txt").write_bytes(large_text(changed=True))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path, help="Path to a new directory")
    parser.add_argument("--merge-history", action="store_true",
                        help="Put a two-parent merge at the head of the fixture")
    args = parser.parse_args()
    create(args.repository, merge_history=args.merge_history)


if __name__ == "__main__":
    main()
