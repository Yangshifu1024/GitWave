"""Compare partial index writes and stale-preview recovery in disposable repositories."""

import time
from functools import partial

from history_replay import atlas_state
from index_replay import CHECKLIST, git, words, worktree_contents
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, workbench_crop,
)
from workspace_selection_replay import run_isolated

ENTRY = (580, 111, 1200, 179)
MODAL = (285, 176, 922, 636)
FILES = (233, 113, 460, 506)


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=client_scale(handle))
    before = atlas_state(atlas)
    beacon = atlas.with_name("Beacon")
    beacon_head = git(beacon, "rev-parse", "HEAD")
    tracked = atlas / CHECKLIST
    original = tracked.read_bytes()
    files = worktree_contents(atlas)
    result["states"] = {}

    def wait(name, check):
        deadline = time.monotonic() + 15
        while True:
            frame = capture(handle)
            match = check(frame)
            if match:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name))
                return match
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name + "-failure"))
                raise RuntimeError(f"{name}: expected partial staging controls and index to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def tokens(frame, bounds):
        panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
        return words(panel, bounds)

    def candidates(frame, bounds, label):
        return sorted(((round(x), round(y)) for word, x, y in tokens(frame, bounds)
                       if word.strip("'\"|") == label), key=lambda point: point[1])

    def locate(frame, bounds, label):
        return next(iter(candidates(frame, bounds, label)), None)

    def open_modal(action):
        def locate_entry(frame):
            if f"{action} selected changes" in text(frame, ENTRY):
                return locate(frame, ENTRY, action)
        click(wait(action + "-entry", locate_entry))
        move("history-toolbar")

    def modal_frame(name, *phrases, without=()):
        def match(frame):
            content = text(frame, MODAL)
            if all(phrase in content for phrase in phrases) and not any(
                    phrase in content for phrase in without):
                return frame
        return wait(name, match)

    def button(frame, label):
        point = locate(frame, MODAL, label)
        assert point, (label, tokens(frame, MODAL))
        click(point)

    def index_lines():
        return git(atlas, "show", f":{CHECKLIST}").splitlines()

    def check_state(name, first, last, *, contents=files):
        def matches_index(frame):
            rows = index_lines()
            if rows[0] == f"item 1: {first}" and rows[-1] == f"item 24: {last}":
                return frame
        wait(name, matches_index)
        snapshot = atlas_state(atlas)
        for key in ("head", "branch", "count", "refs"):
            assert snapshot[key] == before[key], (name, key, snapshot)
        assert worktree_contents(atlas) == contents, name
        result["states"][name] = snapshot

    click()
    wait("menu", lambda frame: "gpui replay" in ocr_text(menu_region(frame, baseline, mac_width, rows=2)))
    press("g")
    press("enter")
    wait("beacon", lambda frame: "beacon ready" in text(frame, (235, 104, 650, 215)))
    click("atlas")
    wait("atlas", lambda frame: "review bilin" in text(frame, (235, 104, 650, 215)))
    click((75, 135))
    click(wait("unstaged-target", lambda frame: locate(frame, (267, 140, 452, 219), CHECKLIST)))
    open_modal("stage")
    frame = modal_frame("partial-open", "apply whole hunk", "item 24: ready")
    button(frame, "whole")
    check_state("stage-first-hunk", "ready", "pending")
    frame = modal_frame("second-hunk", "item 24: ready", without=("item 1: ready", "loading"))
    # Click both changed labels in a hunk, using the rightmost word on each row.
    ready = candidates(frame, (303, 230, 560, 570), "ready")
    assert len(ready) == 1, ready
    x, y = ready[0]
    click((x, y - 16))
    click((x, y))
    frame = modal_frame("two-lines-selected", "apply selected lines (2)")
    button(frame, "lines")
    check_state("stage-second-hunk", "ready", "ready")
    modal_frame("stage-closed", without=("apply whole hunk",))

    def staged_checklist(frame):
        section = locate(frame, FILES, "staged")
        if section:
            top = section[1] + 14
            return locate(frame, (267, top, 460, top + 110), CHECKLIST)
    click(wait("staged-target", staged_checklist))
    open_modal("unstage")
    frame = modal_frame("unstage-open", "apply whole hunk", "item 24: ready")
    button(frame, "whole")
    check_state("unstage-first-hunk", "pending", "ready")
    frame = modal_frame("unstage-second-hunk", "item 24: ready", without=("item 1: ready", "loading"))
    button(frame, "whole")
    check_state("unstage-last-hunk", "pending", "pending")
    modal_frame("unstage-closed", without=("apply whole hunk",))
    assert atlas_state(atlas) == before

    click(wait("unstaged-target-again", lambda frame: locate(frame, (267, 140, 452, 219), CHECKLIST)))
    open_modal("stage")
    frame = modal_frame("stale-preview", "item 24: ready", "apply whole hunk")
    external = original.replace(b"item 2: pending", b"item 2: externally edited", 1)
    assert external != original
    try:
        tracked.write_bytes(external)
        updated = worktree_contents(atlas)
        button(frame, "whole")
        frame = modal_frame("rejected-stale-preview", "refresh the preview", "retry")
        check_state("unchanged-index", "pending", "pending", contents=updated)
        assert index_lines()[1] == "item 2: pending"
        button(frame, "retry")
        frame = modal_frame("retried-preview", "externally edited", without=("retry", "loading"))
        button(frame, "whole")
        check_state("applied-fresh-preview", "ready", "pending", contents=updated)
        assert index_lines()[1] == "item 2: externally edited"
        assert git(beacon, "rev-parse", "HEAD") == beacon_head
        assert not git(beacon, "status", "--porcelain=v1")
        result["retry"] = True
    finally:
        tracked.write_bytes(original)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario="partial-stage", replay=replay, completed="retry")
    if result["tauri"]["states"] != result["gpui"]["states"]:
        raise RuntimeError("The release and preview produced different partial index states")
