"""Compare Linux release binaries on an isolated X11 display.

Run inside the same X11/DBus session for both executables. Every sample
creates fresh application directories. The first launch per binary is a
warmup, so elapsed times reflect a cold process with warmed OS file caches.
"""

import argparse
import hashlib
import importlib
import json
import os
import platform
import statistics
import subprocess
import tempfile
import time
from collections import defaultdict
from pathlib import Path


WINDOW_POLL_SECONDS = 0.02


def process_tree_pss_kib(root_pid):
    children = defaultdict(list)
    rows = subprocess.check_output(["ps", "-eo", "pid=,ppid="], text=True)
    for row in rows.splitlines():
        pid, parent = map(int, row.split())
        children[parent].append(pid)

    pending = [root_pid]
    total, count = 0, 0
    while pending:
        pid = pending.pop()
        proc = Path("/proc") / str(pid)
        pending.extend(children[pid])
        try:
            for line in (proc / "smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
                    count += 1
                    break
        except (FileNotFoundError, ProcessLookupError):
            continue
    return total, count


def sample(command):
    desktop = importlib.import_module("capture-startup")
    with tempfile.TemporaryDirectory(prefix="gitwave-startup-benchmark-") as temp:
        profile = Path(temp)
        env = {
            **os.environ,
            **{f"XDG_{key}_HOME": str(profile / key.lower())
               for key in ("CACHE", "CONFIG", "DATA", "STATE")},
        }
        with (profile / "app.log").open("w+") as log:
            start = time.monotonic()
            with subprocess.Popen(command, env=env, stdout=log, stderr=log) as proc:
                try:
                    deadline = start + 30
                    while time.monotonic() < deadline and proc.poll() is None:
                        for handle in desktop.windows_for_pid(proc.pid):
                            try:
                                image = desktop.window_image(handle)
                            except subprocess.CalledProcessError:
                                # A splash window may vanish during a capture.
                                continue
                            if desktop.painted(image):
                                elapsed = (time.monotonic() - start) * 1000
                                time.sleep(2)
                                pss, count = process_tree_pss_kib(proc.pid)
                                if proc.poll() is not None or not count:
                                    raise RuntimeError(f"{command[0]} exited before the memory sample")
                                return {"first_painted_window_ms": round(elapsed, 1),
                                        "process_tree_pss_kib": pss,
                                        "sampled_processes": count}
                        time.sleep(WINDOW_POLL_SECONDS)
                    log.seek(0)
                    raise RuntimeError(f"No painted window from {command[0]}: {log.read()[-2000:]}")
                finally:
                    if proc.poll() is None:
                        proc.terminate()
                        try:
                            proc.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            proc.kill()
                            proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--pairs", type=int, default=8)
    parser.add_argument("--output", type=Path, required=True)
    options = parser.parse_args()
    if options.pairs < 2 or not os.environ.get("DISPLAY"):
        parser.error("An X11 display and at least two pairs are required")

    commands = {
        "tauri": [options.baseline.resolve()],
        "gpui": [options.candidate.resolve(), "--preview-profile"],
    }
    for command in commands.values():
        sample(command)
    results = {name: [] for name in commands}
    for index in range(options.pairs):
        names = list(commands)
        if index % 2:
            names.reverse()
        for name in names:
            results[name].append(sample(commands[name]))

    medians = {
        name: {key: statistics.median(row[key] for row in rows)
               for key in ("first_painted_window_ms", "process_tree_pss_kib")}
        for name, rows in results.items()
    }
    executables = {}
    for name, (path, *_) in commands.items():
        with path.open("rb") as binary:
            executables[name] = hashlib.file_digest(binary, "sha256").hexdigest()
    report = {"system": platform.platform(), "pairs": options.pairs,
              "warmups_per_app": 1, "idle_seconds_before_pss": 2,
              "window_poll_seconds": WINDOW_POLL_SECONDS, "medians": medians,
              "executable_sha256": executables, "samples": results}
    options.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
