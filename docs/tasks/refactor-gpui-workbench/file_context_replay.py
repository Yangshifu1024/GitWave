"""Compare the per-file Changes menu and .gitignore writes in isolated repositories."""

import time
from functools import partial

from history_replay import atlas_state
from index_replay import CHECKLIST, NOTE, git, index_entries, words, worktree_contents
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, workbench_crop,
)
from workspace_selection_replay import run_isolated

GRAPH = (235, 104, 650, 215)
FILES = (233, 113, 573, 364)
DIALOG = (360, 238, 844, 596)


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width,
                   scale=client_scale(handle))
    before = atlas_state(atlas)
    index = index_entries(atlas)
    contents = worktree_contents(atlas)
    checklist = atlas / CHECKLIST
    gitignore = atlas / ".gitignore"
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
                raise RuntimeError(f"{name}: expected the context action to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def locate(frame, bounds, label, *, prefix=False):
        panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
        for word, x, y in words(panel, bounds):
            if (prefix and word.startswith(label)) or word == label:
                return round(x), round(y)

    def context(path, action, name):
        point = wait(name + "-target", lambda frame: locate(frame, (272, 145, 448, 255), path))
        click(point, right=True)
        x, y = point
        bounds = (x, y + 10, min(x + 260, 1170), y + 175)
        target = wait(name + "-menu", lambda frame: locate(frame, bounds, action, prefix=True)
                      if "discard changes" in text(frame, bounds) else None)
        click(target)
        move("history-toolbar")

    def modal(name, *phrases):
        return wait(name, lambda frame: frame
                    if all(phrase in text(frame, DIALOG) for phrase in phrases) else None)

    def measures():
        assert git(atlas, "rev-parse", "HEAD").strip() == before["head"]
        assert index_entries(atlas) == index
        assert git(beacon, "rev-parse", "HEAD") == beacon_head
        assert not git(beacon, "status", "--porcelain=v1")
        return {
            "head": before["head"], "index": index, "files": worktree_contents(atlas),
            "status": git(atlas, "status", "--porcelain=v1"), "gitignore": gitignore.read_bytes().decode("utf-8"),
        }

    click()
    wait("workspaces", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, mac_width, rows=2)))
    press("g")
    press("enter")
    wait("beacon", lambda frame: "beacon ready" in text(frame, GRAPH))
    click("atlas")
    wait("atlas", lambda frame: "review bilin" in text(frame, GRAPH))
    click((75, 135))
    context(NOTE, ".gitignore", "ignore")
    modal("ignore-choices", "add to .gitignore", "extension", "cancel")
    press("enter")
    modal("ignore-root-enter", "add to .gitignore", "extension", "cancel")
    press("escape")
    wait("ignore-cancelled", lambda frame: "notes.txt" in text(frame, FILES))
    assert not gitignore.exists()
    assert atlas_state(atlas) == before

    context(NOTE, ".gitignore", "ignore-again")
    frame = modal("ignore-extension-available", "add to .gitignore", "extension", "cancel")
    extension = locate(frame, DIALOG, "extension")
    cancel = locate(frame, DIALOG, "cancel")
    assert extension and cancel, "could not locate the extension choice and confirmation"
    click(extension)
    click((680, cancel[1]))
    wait("extension-ignored", lambda frame: "notes.txt" not in text(frame, FILES)
         and ".gitignore" in text(frame, FILES) and "add to .gitignore" not in text(frame, DIALOG))
    result["ignored"] = measures()
    assert result["ignored"]["gitignore"] == "*.txt\n"
    assert result["ignored"]["files"] == contents
    assert git(atlas, "check-ignore", "--", NOTE).strip() == NOTE

    context(CHECKLIST, "discard", "tracked")
    frame = modal("tracked-confirmation", "last staged", "cancel")
    press("enter")
    modal("discard-root-enter", "last staged", "cancel")
    assert worktree_contents(atlas) == contents
    cancel = locate(frame, DIALOG, "cancel")
    assert cancel
    click((680, cancel[1]))
    wait("tracked-restored", lambda frame: CHECKLIST not in text(frame, FILES)
         and ".gitignore" in text(frame, FILES) and "last staged" not in text(frame, DIALOG))
    result["restored"] = measures()
    # Read re-created bytes, with the fixture's checkout attributes from the actual repository.
    assert git(atlas, "hash-object", checklist) == git(atlas, "rev-parse", ":" + CHECKLIST)
    for path in ("README.md", NOTE):
        assert result["restored"]["files"][path] == contents[path]
    assert result["restored"]["gitignore"] == "*.txt\n"
    assert result["restored"]["status"].splitlines() == ["M  README.md", "?? .gitignore"]
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario="file-context", replay=replay, completed="restored")
    if result["tauri"] != result["gpui"]:
        raise RuntimeError("The release and preview produced different file context results")
