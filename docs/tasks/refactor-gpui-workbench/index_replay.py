"""Compare file-level Stage and Unstage using independent disposable repositories."""

import csv
import hashlib
import io
import os
import re
import subprocess
import time
from functools import partial

from history_replay import atlas_state
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, workbench_crop,
)
from workspace_selection_replay import catalog_digests, seed_catalog

CHECKLIST = "docs/checklist.txt"
NOTE = "notes.txt"
README = "README.md"
PATHS = (README, CHECKLIST, NOTE)
HEAD_BLOBS = {README: "82532fc", CHECKLIST: "a7200c2"}
WORKTREE_BLOBS = {README: "c4333e1", CHECKLIST: "f5cbbfc", NOTE: "32cdaa6"}


def git(repo, *args):
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    return subprocess.check_output(
        ["git", "--no-optional-locks", "-C", repo, *args], env=env,
    ).decode("utf-8")


def words(image, bounds):
    rows = csv.DictReader(io.StringIO(ocr_text(image, table=True)), delimiter="\t",
                          quoting=csv.QUOTE_NONE)
    return [
        (row["text"], bounds[0] + (int(row["left"]) + int(row["width"]) / 2) / 3,
         bounds[1] + (int(row["top"]) + int(row["height"]) / 2) / 3)
        for row in rows if row["text"]
    ]


def index_entries(repo):
    records = git(repo, "ls-files", "--stage", "-z").strip("\0").split("\0")
    return {record.split("\t", 1)[1]: record.split()[1] for record in records}


def worktree_contents(repo):
    return {path: hashlib.sha256((repo / path).read_bytes()).hexdigest() for path in PATHS}


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=client_scale(handle))
    before = atlas_state(atlas)
    contents = worktree_contents(atlas)
    beacon = atlas.with_name("Beacon")

    def wait(name, check):
        deadline = time.monotonic() + 12
        while True:
            frame = capture(handle)
            value = check(frame)
            if value:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name))
                return value
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name + "-failure"))
                raise RuntimeError(f"{name}: expected the repository state and controls to settle")
            time.sleep(0.25)

    click()
    wait("menu", lambda frame: "gpui replay" in ocr_text(menu_region(frame, baseline, mac_width, rows=2)))
    press("g")
    press("enter")
    wait("beacon", lambda frame: "beacon ready" in ocr_text(crop(frame, (235, 104, 640, 215))))
    click("atlas")
    wait("atlas", lambda frame: "review bilin" in ocr_text(crop(frame, (235, 104, 640, 215))))
    click((75, 135))
    move("history-toolbar")

    files = (232, 114, 575, 720)

    def within(frame, bounds):
        panel = crop(frame, bounds)
        # Convert to logical pixels so row coordinates also work at Retina and high DPI.
        panel = panel.resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
        return words(panel, bounds)

    def groups(frame):
        names = {}
        for word, x, y in sorted(within(frame, files), key=lambda word: word[2]):
            if x <= 303 and word in ("staged", "unstaged"):
                names.setdefault(word, round(y))
        return names

    def row(path, staged, *, icon=False, shift=False):
        def locate(frame):
            sections = groups(frame)
            if not {"staged", "unstaged"} <= sections.keys():
                return None
            top = sections["staged" if staged else "unstaged"] + 14
            bottom = top + 110 if staged else sections["staged"] - 12
            return next(((round(x), round(y)) for word, x, y in within(frame, (267, top, 450, bottom))
                         if word == path.lower()), None)
        x, y = wait("target-" + ("staged-" if staged else "unstaged-") + path.rsplit("/", 1)[-1], locate)
        click((256 if icon else x, y), shift=shift)
        move("history-toolbar")

    def header(staged, *, all_files):
        def locate(frame):
            y = groups(frame).get("staged" if staged else "unstaged")
            if y is None:
                return None
            x0, x1 = 340, 575
            band = crop(frame, (x0, y - 3, x1, y + 4)).resize((x1 - x0, 7)).convert("RGB")
            xs = [i % band.width for i, (red, green, blue) in enumerate(band.get_flattened_data())
                  if red < 40 and 110 < green < 155 and blue > 210]
            if not xs:
                return None
            x = (min(xs) + max(xs)) // 2 if all_files else max(xs) + 20
            return (x0 + x, y)
        click(wait("target-header", locate))
        move("history-toolbar")

    def check_state(name, staged):
        def check(frame):
            current = git(atlas, "diff", "--cached", "--name-only", "-z").strip("\0").split("\0")
            if set(filter(None, current)) != set(staged):
                return None
            sections = groups(frame)
            if not {"staged", "unstaged"} <= sections.keys():
                return None
            for label, expected in (("staged", len(staged)), ("unstaged", len(PATHS) - len(staged))):
                y = sections[label]
                text = ocr_text(crop(frame, (232, y - 11, 365, y + 11)), mode=7)
                if f"{label}({expected})" not in text.replace(" ", ""):
                    return None
            return True
        wait(name, check)
        entries = index_entries(atlas)
        for path in PATHS:
            expected = (WORKTREE_BLOBS if path in staged else HEAD_BLOBS).get(path, "")
            actual = entries.get(path, "")
            assert actual.startswith(expected) if expected else not actual, (name, path, actual)
        expected_status = []
        for path in PATHS:
            code = ("A " if path == NOTE else "M ") if path in staged else ("??" if path == NOTE else " M")
            expected_status.append(f"{code} {path}")
        status = git(atlas, "status", "--porcelain=v1", "-z", "--untracked-files=all").strip("\0").split("\0")
        assert sorted(status) == sorted(expected_status), (name, status)
        assert git(atlas, "rev-parse", "HEAD").strip() == before["head"]
        assert git(atlas, "rev-parse", "--abbrev-ref", "HEAD").strip() == before["branch"]
        assert worktree_contents(atlas) == contents and not git(beacon, "status", "--porcelain=v1")
        result[name] = {"index_entries": entries, "status": status, "worktree_files": contents}

    check_state("initial", (README,))
    row(README, True, icon=True)
    check_state("row-unstage", ())
    row(CHECKLIST, False)
    row(NOTE, False, shift=True)
    header(False, all_files=False)
    check_state("stage-selected", (CHECKLIST, NOTE))
    row(README, False, icon=True)
    check_state("row-stage", PATHS)
    row(CHECKLIST, True)
    row(NOTE, True, shift=True)
    header(True, all_files=False)
    check_state("unstage-selected", (README,))
    header(False, all_files=True)
    check_state("stage-all", PATHS)
    header(True, all_files=True)
    check_state("unstage-all", ())
    row(README, False, icon=True)
    check_state("restored", (README,))
    assert atlas_state(atlas) == before
    click("footer")

    def log(frame):
        text = ocr_text(crop(frame, (235, 222, 935, 587)))
        edits = re.findall(r"\batlas\s+(stage|unstage)\s+succeeded\b", text)
        expected = ["stage", "unstage", "stage", "unstage", "stage", "stage", "unstage"]
        if "operation history" in text and edits == expected:
            return text

    result["operation_history"] = wait("operation-history", log)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    directory = output / "index-edit"
    directory.mkdir()
    original = seed_catalog(database, output.parent / "tauri-index-repos")
    preview = seed_catalog(backup, output.parent / "gpui-index-repos")
    before = catalog_digests(preview)
    result = {}
    for app, command, catalog in (
        ("tauri", [baseline.resolve()], original),
        ("gpui", [candidate.resolve(), preview], preview),
    ):
        result[app] = {}
        interaction = partial(replay, atlas=catalog.parent / "Atlas", result=result[app])
        try:
            _, outcome = capture(command, directory / f"{app}.png", interaction)
            result[app].update(outcome)
            if "error" not in outcome and "operation_history" not in result[app]:
                raise RuntimeError("Replay ended before verifying the restored state and operation history")
        except Exception as error:
            result[app]["error"] = f"{type(error).__name__}: {error}"
        save(result)
    result["preview_catalog_unchanged"] = before == catalog_digests(preview)
    save(result)
    if not result["preview_catalog_unchanged"]:
        raise RuntimeError("Preview modified the supplied workspace catalog")
    for app in ("tauri", "gpui"):
        if "error" in result[app]:
            raise RuntimeError(f"{app} index edit: {result[app]['error']}")
    for step, expected in result["tauri"].items():
        if step != "operation_history" and result["gpui"].get(step) != expected:
            raise RuntimeError(f"{step}: the release and preview produced different repository states")
