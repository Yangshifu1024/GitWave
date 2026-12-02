"""Measure the shared 10,000-commit History and 1 MiB Changes fixture on X11."""

import argparse
import hashlib
import importlib
import json
import os
import platform
import re
import sqlite3
import statistics
import subprocess
import tempfile
import threading
import time
from contextlib import closing
from pathlib import Path

from PIL import ImageGrab

from benchmark_linux_startup import process_tree_pss_kib
from history_replay import atlas_state
from workspace_menu_replay import controls, ocr_text


COMMIT_COUNT = 10_000
DIFF_LINES = 8192
AUTHOR = "GitWave Benchmark <benchmark@example.invalid>"
TIMESTAMP = 1709251200
CLIENT_SIZE = (1200, 800)
MARKER_WINDOW_SECONDS = 2
WHEEL_STEPS = 12
WHEEL_INTERVAL_MS = 35
DESKTOP = importlib.import_module("capture-startup")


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
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    subprocess.run(["git", "init", "-q", "-b", "main", "--object-format=sha1", repo], env=env, check=True)
    git = ["git", "-C", repo]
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
    subprocess.run([*git, "reset", "-q", "--hard", "main"], env=env, check=True)
    (repo / "report.txt").write_bytes(large_text(changed=True))


def seed(catalog, repo):
    with closing(sqlite3.connect(catalog.as_uri() + "?mode=rw", uri=True)) as db, db:
        db.execute("BEGIN IMMEDIATE")
        if any(db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
               for table in ("workspaces", "repos")):
            raise RuntimeError("The benchmark needs a newly created empty catalog")
        db.execute(
            "INSERT INTO workspaces (id,name,last_active_repo_id,created_at,updated_at,settings_json)"
            " VALUES ('benchmark','GitWave Benchmark','workload',1,1,?)",
            (json.dumps({"prompt_templates": {}}),),
        )
        db.execute(
            "INSERT INTO repos (id,workspace_id,path,nickname,added_at,position)"
            " VALUES ('workload','benchmark',?,'Workload',1,0)",
            (str(repo),),
        )


def grab(bounds, region):
    x, y, _, _ = bounds
    x1, y1, x2, y2 = region
    return ImageGrab.grab((x + x1, y + y1, x + x2, y + y2))


def observe(bounds, region, action, duration):
    """Collect distinct pixels before and after input without running OCR during sampling."""
    frames = []
    errors = []
    ready = threading.Event()
    stop = threading.Event()

    def collect():
        try:
            previous = None
            while not stop.is_set():
                image = grab(bounds, region)
                now = time.monotonic()
                pixels = image.tobytes()
                if pixels != previous:
                    previous = pixels
                    frames.append((now, pixels, image))
                ready.set()
                stop.wait(.003)
        except Exception as error:
            errors.append(error)
            ready.set()

    camera = threading.Thread(target=collect)
    camera.start()
    try:
        if not ready.wait(5):
            raise TimeoutError("Could not capture the pre-input frame")
        if errors:
            raise errors[0]
        start = time.monotonic()
        action()
        time.sleep(duration)
    finally:
        stop.set()
        camera.join()
    if errors:
        raise errors[0]
    return start, frames


def ready_marker(bounds, region, action, pattern):
    start, frames = observe(bounds, region, action, MARKER_WINDOW_SECONDS)
    last = frames[-1]
    observed = ocr_text(last[2], mode=6)
    if not re.search(pattern, observed):
        raise RuntimeError(f"Expected {pattern} at {region}, saw {observed!r}")
    if last[1] == frames[0][1]:
        raise RuntimeError(f"Readiness marker was already present before input: {pattern}")
    return round((next(stamp for stamp, pixels, _ in frames if pixels == last[1]) - start) * 1000, 1)


def prepare_click(handle, bounds, point):
    x, y, _, _ = bounds
    subprocess.run(["xdotool", "mousemove", str(x + point[0]), str(y + point[1])], check=True)
    if subprocess.check_output(["xdotool", "getactivewindow"], text=True).strip() != str(handle):
        raise RuntimeError("The replay window lost focus")
    return lambda: subprocess.run(["xdotool", "click", "1"], check=True)


def replay(handle, pid, _target, capture, app):
    width, height = capture(handle).size
    if (width, height) != CLIENT_SIZE:
        left, top, right, bottom = DESKTOP.linux_window_bounds(handle)
        geometry = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", handle], text=True)
        outer_width = int(re.search(r"^WIDTH=(\d+)$", geometry, re.M).group(1))
        outer_height = int(re.search(r"^HEIGHT=(\d+)$", geometry, re.M).group(1))
        subprocess.run(["xdotool", "windowsize", "--sync", handle,
                        str(outer_width + CLIENT_SIZE[0] - (right - left)),
                        str(outer_height + CLIENT_SIZE[1] - (bottom - top))], check=True)
        time.sleep(.25)
    bounds = DESKTOP.linux_window_bounds(handle)
    if (bounds[2] - bounds[0], bounds[3] - bounds[1]) != CLIENT_SIZE:
        raise RuntimeError(f"Unexpected benchmark viewport: {bounds}")

    click, press, _ = controls(handle, pid, app == "tauri")
    click()
    time.sleep(.3)
    press("g")
    history_ms = ready_marker(bounds, (265, 111, 480, 175),
                              lambda: press("enter"), r"checkpoint\s+10000")
    select_ms = ready_marker(bounds, (240, 408, 800, 497),
                             prepare_click(handle, bounds, (374, 128)), r"checkpoint\s+10000")
    pss_history, history_processes = process_tree_pss_kib(pid)

    x, y, _, _ = bounds
    subprocess.run(["xdotool", "mousemove", str(x + 515), str(y + 246)], check=True)
    start, scroll = observe(
        bounds, (265, 166, 480, 272),
        lambda: subprocess.run(["xdotool", "click", "--repeat", str(WHEEL_STEPS),
                                "--delay", str(WHEEL_INTERVAL_MS), "5"], check=True),
        .30,
    )
    changes = [round((stamp - start) * 1000, 1) for stamp, _, _ in scroll[1:] if stamp >= start]
    if len(changes) < 2 or scroll[0][1] == scroll[-1][1]:
        raise RuntimeError("The History wheel replay did not scroll the graph")

    prepare_click(handle, bounds, (65, 135))()
    time.sleep(.5)
    diff_ms = ready_marker(bounds, (704, 202, 995, 264),
                           prepare_click(handle, bounds, (306, 165)), r"b{10}")
    pss_diff, diff_processes = process_tree_pss_kib(pid)
    return {
        "history_first_rows_ms": history_ms,
        "history_first_selection_ms": select_ms,
        "diff_first_hunk_ms": diff_ms,
        "history_pss_kib": pss_history,
        "diff_pss_kib": pss_diff,
        "history_processes": history_processes,
        "diff_processes": diff_processes,
        "scroll_pixel_change_ms": changes,
    }


def run_sample(app, command, template, profiles, reuse_mesa_shader_cache):
    with tempfile.TemporaryDirectory(prefix=f"{app}-", dir=profiles) as temp:
        profile = Path(temp)
        for key in ("CACHE", "CONFIG", "DATA", "STATE"):
            os.environ[f"XDG_{key}_HOME"] = str(profile / key.lower())
        if reuse_mesa_shader_cache:
            shader_cache = profiles / f"{app}-mesa-shaders"
            shader_cache.mkdir(exist_ok=True)
            os.environ["MESA_SHADER_CACHE_DIR"] = str(shader_cache)
        catalog = profile / "data/GitWave/state.db"
        catalog.parent.mkdir(parents=True)
        with closing(sqlite3.connect(template.as_uri() + "?mode=ro", uri=True)) as source:
            with closing(sqlite3.connect(catalog)) as target:
                source.backup(target)

        if app == "gpui":
            command = [*command, catalog]
        _, result = DESKTOP.capture(command, profile / "startup.png",
                                    lambda *args: replay(*args, app))
        if "error" in result:
            raise RuntimeError(f"{app}: {result['error']}")
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--pairs", type=int, default=8)
    parser.add_argument("--merge-history", action="store_true",
                        help="Put a two-parent merge at the head of the 10,000-commit fixture")
    parser.add_argument("--reuse-mesa-shader-cache", action="store_true",
                        help="Keep a separate Mesa shader cache per binary after warmup")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.pairs < 1 or not os.environ.get("DISPLAY"):
        parser.error("An X11 display and at least one pair are required")
    commands = {"tauri": [args.baseline.resolve()], "gpui": [args.candidate.resolve()]}
    with tempfile.TemporaryDirectory(prefix="gitwave-workload-") as scratch:
        root = Path(scratch)
        repo = root / "repo"
        create(repo, merge_history=args.merge_history)
        original = atlas_state(repo)
        for key in ("CACHE", "CONFIG", "DATA", "STATE"):
            os.environ[f"XDG_{key}_HOME"] = str(root / key.lower())
        DESKTOP.capture(commands["tauri"], root / "empty.png")
        catalog = root / "data/GitWave/state.db"
        seed(catalog, repo)

        for app, command in commands.items():
            run_sample(app, command, catalog, root, args.reuse_mesa_shader_cache)
        results = {app: [] for app in commands}
        for pair in range(args.pairs):
            order = commands if pair % 2 == 0 else reversed(commands)
            for app in order:
                results[app].append(run_sample(app, commands[app], catalog, root,
                                               args.reuse_mesa_shader_cache))
        if original != atlas_state(repo):
            raise RuntimeError("An application changed the shared Git fixture")
        binaries = {}
        for app, (path,) in commands.items():
            with path.open("rb") as executable:
                binaries[app] = hashlib.file_digest(executable, "sha256").hexdigest()
        cache_policy = "inherited" if os.environ.get("MESA_SHADER_CACHE_DIR") else "fresh_xdg"
        if args.reuse_mesa_shader_cache:
            cache_policy = "reused_per_binary"
        report = {
            "system": platform.platform(), "pairs": args.pairs,
            "warmups_per_app": 1, "viewport": CLIENT_SIZE,
            "mesa_shader_cache": cache_policy,
            "history_shape": "merge_at_head" if args.merge_history else "linear",
            "executables_sha256": binaries,
            "fixture": {key: value for key, value in original.items() if key != "untracked_note"},
            "diff_file_bytes": (repo / "report.txt").stat().st_size,
            "wheel_steps": WHEEL_STEPS, "wheel_interval_ms": WHEEL_INTERVAL_MS,
            "medians": {
                app: {key: statistics.median(row[key] for row in rows)
                      for key in rows[0] if key != "scroll_pixel_change_ms"}
                for app, rows in results.items()
            }, "samples": results,
        }
        args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
