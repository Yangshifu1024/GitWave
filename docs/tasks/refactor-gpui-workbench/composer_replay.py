"""Replay a failed submit and a retry in independent Atlas and Beacon fixtures."""

import re
import time
from functools import partial

from history_replay import atlas_state
from index_replay import git, index_entries, words, worktree_contents
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, type_text, workbench_crop,
)
from workspace_selection_replay import run_isolated

SUBJECT = "Draft for Atlas"
BODY = "Body kept"
BEACON_DRAFT = "Draft for Beacon"


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=client_scale(handle))
    git(atlas, "config", "--local", "user.name", "GitWave Fixture")
    git(atlas, "config", "--local", "user.email", "fixture@example.invalid")
    before = atlas_state(atlas)
    other_refs = [ref for ref in git(atlas, "show-ref").splitlines() if not ref.endswith(" refs/heads/main")]
    expected_index = index_entries(atlas)
    files = worktree_contents(atlas)
    beacon = atlas.with_name("Beacon")
    beacon_head = git(beacon, "rev-parse", "HEAD").strip()

    def wait(name, check):
        deadline = time.monotonic() + 15
        while True:
            frame = capture(handle)
            value = check(frame)
            if value:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name))
                return value
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(screenshot.stem + "-" + name + "-failure"))
                raise RuntimeError(f"{name}: expected the editor state to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def exposes(bounds, *want):
        def check(frame):
            content = text(frame, bounds)
            return all(word in content for word in want)
        return check

    def locate_word(bounds, label):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for word, x, y in words(panel, bounds) if word == label), None)
        return locate

    def enter_changes(name):
        click((75, 135))
        move("history-toolbar")
        return wait(name, locate_word((239, 510, 569, 740), "message"))

    editor = (239, 540, 569, 752)
    modal = (353, 270, 849, 555)
    graph = (240, 104, 663, 205)
    click()
    wait("menu", lambda frame: "gpui replay" in ocr_text(menu_region(frame, baseline, mac_width, rows=2)))
    press("g")
    press("enter")
    wait("beacon", exposes(graph, "beacon ready"))
    click("atlas")
    wait("atlas", exposes(graph, "review bilin"))
    input_point = enter_changes("atlas-empty")
    click(input_point)
    type_text(SUBJECT, press)
    wait("atlas-subject", exposes(editor, SUBJECT.lower()))
    press("enter")
    press("enter")
    type_text(BODY, press)
    wait("atlas-draft", exposes(editor, SUBJECT.lower(), BODY.lower()))

    click((97, 55))
    wait("beacon-selected", lambda frame: "beacon ready" in text(frame, graph)
         or "unstaged (0)" in text(frame, (235, 112, 405, 180)))
    beacon_input = enter_changes("beacon-empty")
    click(beacon_input)
    type_text(BEACON_DRAFT, press)
    wait("beacon-draft", exposes(editor, BEACON_DRAFT.lower()))
    press("submit")
    assert git(beacon, "rev-parse", "HEAD").strip() == beacon_head
    assert not git(beacon, "status", "--porcelain").strip()

    click("atlas")
    wait("atlas-restored", lambda frame: SUBJECT.lower() in text(frame, editor)
         and BEACON_DRAFT.lower() not in text(frame, editor))
    # Hold a fixture-only ref lock to trigger a write failure without moving HEAD.
    lock = atlas / ".git/refs/heads/main.lock"
    lock.touch(exist_ok=False)
    try:
        click(input_point)
        press("submit")
        wait("commit-error", exposes(modal, "error", "lock"))
        assert atlas_state(atlas) == before and worktree_contents(atlas) == files
        press("escape")
        wait("draft-after-error", lambda frame: exposes(editor, SUBJECT.lower(), BODY.lower())(frame)
             and "error" not in text(frame, modal))
    finally:
        lock.unlink(missing_ok=True)

    click(input_point)
    press("submit-shift")
    wait("after-commit", exposes(editor, "view commit in history", "commit message"))
    after = atlas_state(atlas)
    assert after["head"] != before["head"] and after["count"] == before["count"] + 1
    assert after["branch"] == before["branch"]
    assert [ref for ref in git(atlas, "show-ref").splitlines() if not ref.endswith(" refs/heads/main")] == other_refs
    assert git(atlas, "rev-parse", "HEAD^").strip() == before["head"]
    message = git(atlas, "show", "-s", "--format=%B", "HEAD").strip()
    assert message == f"{SUBJECT}\n\n{BODY}"
    assert git(atlas, "show", "--format=", "--name-only", "HEAD").strip() == "README.md"
    assert git(atlas, "rev-parse", "HEAD:README.md").strip() == expected_index["README.md"]
    author = git(atlas, "show", "-s", "--format=%an <%ae>", "HEAD").strip()
    assert author == "GitWave Fixture <fixture@example.invalid>"
    assert index_entries(atlas) == expected_index and worktree_contents(atlas) == files
    remaining = git(atlas, "status", "--porcelain=v1", "-z", "--untracked-files=all").strip("\0")
    assert remaining.split("\0") == [" M docs/checklist.txt", "?? notes.txt"]
    assert git(beacon, "rev-parse", "HEAD").strip() == beacon_head
    assert not git(beacon, "status", "--porcelain").strip()
    result["git"] = {"tree": git(atlas, "rev-parse", "HEAD^{tree}").strip(), "message": message,
                     "initial_head": before["head"], "commits": after["count"],
                     "index_entries": expected_index, "remaining": remaining.split("\0"),
                     "worktree_files": files, "beacon_head": beacon_head,
                     "author": author, "other_refs": other_refs}
    result["created_head"] = after["head"]

    click(wait("view-button", locate_word(editor, "view")))
    details = (235, 395, 1135, 750)
    wait("view-history", lambda frame: exposes(graph, SUBJECT.lower(), "review bilin")(frame)
         and exposes(details, SUBJECT.lower(), "readme.md")(frame))
    click("footer")

    def history(frame):
        line = text(frame, (268, 246, 939, 574))
        records = re.findall(r"\b(atlas|beacon) commit (succeeded|failed)\b", line)
        if ("operation history" in line and line.count("commit") == 2
                and records == [("atlas", "succeeded"), ("atlas", "failed")]):
            return line
    result["operation_history"] = wait("operation-history", history)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario="commit-composer", replay=replay)
    if result["tauri"]["git"] != result["gpui"]["git"]:
        raise RuntimeError("The release and preview produced different commit trees or remaining changes")
