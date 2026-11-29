"""Replay the repository's rule editor with disposable Atlas and Beacon copies."""

import time
from functools import partial

from history_replay import atlas_state
from index_replay import git, index_entries, words, worktree_contents
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, type_text,
    workbench_crop,
)
from workspace_selection_replay import run_isolated

GRAPH = (235, 104, 650, 215)
ENTRY = (402, 493, 575, 558)
DIALOG = (287, 158, 915, 666)
HEADING = (292, 173, 650, 255)
FILES = (233, 113, 572, 365)
SAMPLE = "# fixture ignore\n*.txt"


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)
    scale = client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=scale)
    before = atlas_state(atlas)
    index = index_entries(atlas)
    contents = worktree_contents(atlas)
    rules = atlas / ".gitignore"
    beacon = atlas.with_name("Beacon")
    beacon_head = git(beacon, "rev-parse", "HEAD")

    def wait(name, predicate):
        deadline = time.monotonic() + 15
        while True:
            frame = capture(handle)
            match = predicate(frame)
            if match:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name))
                return match
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name + "-failure"))
                raise RuntimeError(f"{name}: expected the .gitignore editor to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def locate(frame, bounds, label):
        panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
        return next(((round(x), round(y)) for word, x, y in words(panel, bounds)
                     if word == label), None)

    def cancel_button(frame):
        heading = locate(frame, HEADING, "edit")
        if heading:
            y = heading[1] + 416
            return locate(frame, (795, y - 18, 856, y + 18), "cancel")

    def modal(name, *phrases, without=()):
        def match(frame):
            screen = text(frame, DIALOG)
            if (all(phrase in screen for phrase in phrases if phrase != "cancel")
                    and ("cancel" not in phrases or cancel_button(frame))
                    and not any(phrase in screen for phrase in without)):
                return frame
        return wait(name, match)

    def notice(frame):
        left, _, right, bottom = frame.convert("L").point(
            lambda value: 255 if value > 144 else 0).getbbox()
        pixels = (right - left) / mac_width if mac_width else scale
        area = (left + round(6 * pixels), bottom - round(27 * pixels),
                left + round(310 * pixels), bottom - round(3 * pixels))
        return "gitignore saved" in " ".join(ocr_text(frame.crop(area), mode=7).split())

    click()
    wait("workspaces", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, mac_width, rows=2)))
    press("g")
    press("enter")
    wait("beacon", lambda frame: "beacon ready" in text(frame, GRAPH))
    click("atlas")
    wait("atlas", lambda frame: "review bilin" in text(frame, GRAPH))
    click((75, 135))

    def trigger(frame):
        if "edit .gitignore" in text(frame, ENTRY):
            return locate(frame, ENTRY, ".gitignore")
    editor = wait("editor-entry", trigger)
    click(editor)
    move("history-toolbar")
    modal("editor-open", "one pattern per line", "cancel")
    press("enter")
    modal("root-enter", "one pattern per line", "cancel")
    assert not rules.exists()
    click((410, 340))
    type_text("cancelled fixture rule", press)
    modal("draft", "cancelled fixture rule", "one pattern per line")
    press("escape")
    wait("cancelled", lambda frame: "commit type" in text(frame, (233, 515, 574, 617)))
    assert not rules.exists() and atlas_state(atlas) == before

    click(editor)
    modal("reopened", "one pattern per line", "cancel", without=("cancelled fixture rule",))
    click((410, 340))
    type_text("# fixture ignore", press)
    # The application must consume the first paste before the OS clipboard changes.
    modal("first-line", "fixture ignore", "cancel")
    press("enter")
    type_text("*.txt", press)
    frame = modal("unsaved", "fixture ignore", "cancel")
    assert not rules.exists()
    cancel = cancel_button(frame)
    assert cancel, "Could not locate the confirmation row"
    click((881, cancel[1]))
    wait("saved", notice)
    wait("files-refreshed", lambda frame: "notes.txt" not in text(frame, FILES)
         and ".gitignore" in text(frame, FILES) and "one pattern" not in text(frame, DIALOG))
    click(editor)
    modal("loaded", "fixture ignore", "cancel")
    press("escape")

    assert rules.read_bytes() == (SAMPLE + "\n").encode()
    assert worktree_contents(atlas) == contents
    assert index_entries(atlas) == index
    assert git(atlas, "rev-parse", "HEAD").strip() == before["head"]
    assert git(beacon, "rev-parse", "HEAD") == beacon_head
    assert not git(beacon, "status", "--porcelain=v1") and not (beacon / ".gitignore").exists()
    result["saved"] = {
        "gitignore": rules.read_bytes().decode(), "head": before["head"], "index": index,
        "status": git(atlas, "status", "--porcelain=v1"), "files": contents,
    }
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario="gitignore-editor", replay=replay, completed="saved")
    if result["tauri"] != result["gpui"]:
        raise RuntimeError("The release and preview produced different .gitignore editor results")
