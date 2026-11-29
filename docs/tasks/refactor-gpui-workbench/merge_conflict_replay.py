"""Compare the text conflict workbench on independent Atlas repositories."""

import time
from functools import partial

from index_replay import git
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, workbench_crop,
)
from workspace_selection_replay import run_isolated

BANNER = (0, 39, 1195, 82)
FILES = (4, 164, 252, 213)
SIDES = (257, 244, 1194, 318)
EDITOR = (263, 299, 1010, 440)
CONFIRMATION = (345, 235, 855, 599)
OURS = (268, 214, 335, 247)
THEIRS = (344, 214, 416, 247)


def colored_button(frame, crop, bounds, color):
    left, top, right, bottom = bounds
    crop = crop(frame, bounds).convert("RGB").resize((right - left, bottom - top))
    points = [(i % crop.width, i // crop.width)
              for i, pixel in enumerate(crop.getdata()) if color(*pixel)]
    if len(points) >= 120:
        return (left + round(sum(x for x, _ in points) / len(points)),
                top + round(sum(y for _, y in points) / len(points)))


def blue(r, g, b):
    return r < 50 and 100 < g < 166 and 215 < b


def red(r, g, b):
    return r > 200 and g < 105 and b < 105


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width,
                   scale=client_scale(handle))
    conflict = atlas / "conflict-demo.txt"
    note = atlas / "notes.txt"
    beacon = atlas.with_name("Beacon")

    def wait(label, predicate):
        deadline = time.monotonic() + 14
        while True:
            frame = capture(handle)
            match = predicate(frame)
            if match:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{label}"))
                return match
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{label}-failure"))
                raise RuntimeError(f"{label}: expected the merge conflict workbench to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(label, bounds, *present, absent=()):
        def match(frame):
            sample = text(frame, bounds)
            if all(phrase in sample for phrase in present) and all(p not in sample for p in absent):
                return frame
        return wait(label, match)

    def index():
        return git(atlas, "ls-files", "-z", "--stage")

    head = git(atlas, "rev-parse", "HEAD").strip()
    merge_head = atlas / ".git" / "MERGE_HEAD"
    incoming = merge_head.read_bytes()
    original = index()
    working = conflict.read_bytes()
    untracked = note.read_bytes()
    beacon_head = git(beacon, "rev-parse", "HEAD").strip()
    assert len(git(atlas, "ls-files", "--unmerged").splitlines()) == 3

    click()
    wait("workspaces", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", (241, 100, 630, 215), "beacon ready")
    click("atlas")
    frame = expect("merge-banner", BANNER, "merge in progress", "1 conflicted")
    resolve = colored_button(frame, crop, (800, 41, 1194, 80), blue)
    assert resolve, "Could not locate Resolve in the merge banner"
    click(resolve)
    expect("conflict-panel", FILES, "conflict-demo.txt")
    click((83, 185))
    expect("file-loaded", SIDES, "local line", "shared line", "incoming line")

    def use_side(label, bounds):
        def match(frame):
            area = crop(frame, bounds)
            sample = ocr_text(area.resize((area.width * 3, area.height * 3)), mode=7)
            return label in sample.replace(" ", "")
        wait(f"side-{label}", match)
        left, top, right, bottom = bounds
        click(((left + right) // 2, (top + bottom) // 2))

    use_side("ours", OURS)
    expect("use-ours", EDITOR, "local line", absent=("incoming line",))
    assert index() == original and conflict.read_bytes() == working
    press("escape")
    expect("discard-draft", CONFIRMATION, "discard unresolved edits")
    press("escape")
    expect("keep-editing", EDITOR, "local line", absent=("incoming line",))
    use_side("theirs", THEIRS)
    frame = expect("use-theirs", EDITOR, "incoming line", absent=("local line",))
    assert index() == original and conflict.read_bytes() == working

    mark = colored_button(frame, crop, (416, 214, 790, 249), blue)
    assert mark, "Could not locate Mark resolved in the conflict workspace"
    click(mark)
    frame = expect("resolved", BANNER, "all conflicts resolved")
    assert merge_head.read_bytes() == incoming
    assert git(atlas, "rev-parse", "HEAD").strip() == head
    assert not git(atlas, "ls-files", "--unmerged")
    assert git(atlas, "show", ":conflict-demo.txt") == "incoming line\n"
    assert conflict.read_bytes() == b"incoming line\n"
    resolved = index()

    abort = colored_button(frame, crop, (930, 41, 1194, 80), red)
    assert abort, "Could not locate Abort merge in the merge banner"
    click(abort)
    wait("aborted", lambda frame: not merge_head.exists()
         and not any(phrase in text(frame, BANNER)
                     for phrase in ("merge in progress", "all conflicts resolved"))
         and "history" in text(frame, (240, 79, 520, 151)))
    assert not merge_head.exists() and not git(atlas, "ls-files", "--unmerged")
    assert git(atlas, "rev-parse", "HEAD").strip() == head
    assert conflict.read_bytes() == b"local line\n"
    assert not git(atlas, "diff", "--cached", "--name-only", "HEAD")
    assert not git(atlas, "diff", "--name-only") and note.read_bytes() == untracked
    assert git(beacon, "rev-parse", "HEAD").strip() == beacon_head
    assert not git(beacon, "status", "--porcelain=v1")
    result["git"] = {"head": head, "original_index": original, "resolved_index": resolved,
                     "restored_index": index(), "beacon_head": beacon_head}
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario="merge-conflict", replay=replay, completed="git",
                          merge_conflict=True)
    if result["tauri"] != result["gpui"]:
        raise RuntimeError("The release and preview produced different merge conflict results")
