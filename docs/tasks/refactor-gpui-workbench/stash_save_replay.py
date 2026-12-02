"""Compare saving tracked and untracked edits from the Stash action bar."""

import time
from functools import partial

from index_replay import git, words
from merge_conflict_replay import blue, colored_button
from workspace_menu_replay import (client_scale, controls, mac_window_width, menu_region,
                                   ocr_text, status_region, type_text, workbench_crop)
from workspace_selection_replay import run_isolated

DESCRIPTION = "save your local changes to a new stash"
HISTORY = (241, 75, 1199, 239)
DIALOG = (344, 213, 859, 605)
TOOLBAR = (690, 2, 1109, 41)
CHECKBOX = (409, 390, 833, 493)
SAVE = (532, 446, 841, 583)


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width, scale = mac_window_width(handle), client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=scale)
    beacon = atlas.with_name("Beacon")

    def worktree_state(repo):
        return (git(repo, "ls-files", "--stage", "-z"),
                git(repo, "status", "--porcelain=v1", "-z", "-uall"))

    def beacon_state():
        return (git(beacon, "symbolic-ref", "HEAD"),
                git(beacon, "for-each-ref", "--format=%(refname) %(objectname)"),
                worktree_state(beacon), (beacon / "status.txt").read_bytes())

    def stash_oids():
        return git(atlas, "stash", "list", "--format=%H").splitlines()

    original_state = worktree_state(atlas)
    initial_beacon = beacon_state()
    head = git(atlas, "rev-parse", "HEAD").strip()
    index_tree = git(atlas, "write-tree").strip()
    readme = (atlas / "README.md").read_text(encoding="utf-8")
    checklist = (atlas / "docs/checklist.txt").read_text(encoding="utf-8")
    notes = (atlas / "notes.txt").read_text(encoding="utf-8")

    def wait(stage, predicate):
        deadline = time.monotonic() + 18
        while True:
            frame = capture(handle)
            value = predicate(frame)
            if value:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}"))
                return value
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-failure"))
                raise RuntimeError(f"Stash did not reach {stage}")
            time.sleep(.25)

    def sample(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(stage, bounds, *phrases):
        def matches(frame):
            text = sample(frame, bounds)
            return text if all(phrase in text for phrase in phrases) else None
        return wait(stage, matches)

    def word(stage, bounds, label):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for token, x, y in words(panel, bounds)
                         if token == label), None)
        return wait(stage, locate)

    def checkbox(stage, selected):
        _, y = word(f"{stage}-label", CHECKBOX, "stage")

        def matches(frame):
            pixels = crop(frame, (379, y - 8, 410, y + 9)).convert("RGB").get_flattened_data()
            marked = sum(r < 70 and 90 < g < 195 and b > 195 for r, g, b in pixels) > 18
            return marked == selected
        wait(stage, matches)
        return (394, y)

    def message(stage, phrase):
        # The original Windows client can be 30 logical pixels taller.
        # The checkbox label stays just below the input in either app.
        _, y = word(f"{stage}-option", CHECKBOX, "stage")
        expect(stage, (388, y - 76, 752, y - 46), phrase)

    def submit(stage):
        click(wait(stage, lambda frame: colored_button(frame, crop, SAVE, blue)))

    def dismissed(frame):
        return (DESCRIPTION not in sample(frame, DIALOG) and "wording" in sample(frame, HISTORY)
                and not colored_button(frame, crop, SAVE, blue))

    def saved(stage, count):
        def matches(frame):
            footer = status_region(frame, mac_width=width, scale=scale)
            if footer is not None and "saved stash" in " ".join(ocr_text(footer).split()):
                return len(stash_oids()) == count
            return False
        wait(stage, matches)

    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", HISTORY, "beacon ready")
    click("atlas")
    expect("atlas", HISTORY, "review", "wording")
    toolbar = word("stash-control", TOOLBAR, "stash")
    click(toolbar)
    expect("stash-dialog", DIALOG, DESCRIPTION, "stage new files", "cancel")
    toggle = checkbox("initial-option", True)
    type_text("Draft fixture", press)
    message("draft", "draft fixture")
    click(toggle)
    checkbox("unchecked", False)
    press("escape")
    wait("dismissed", dismissed)
    assert stash_oids() == []
    assert worktree_state(atlas) == original_state
    assert (atlas / "README.md").read_text(encoding="utf-8") == readme
    assert (atlas / "docs/checklist.txt").read_text(encoding="utf-8") == checklist
    assert (atlas / "notes.txt").read_text(encoding="utf-8") == notes

    click(toolbar)
    expect("reopened", DIALOG, DESCRIPTION)
    message("retained-message", "draft fixture")
    checkbox("retained-option", False)
    press("select-all")
    type_text("Tracked fixture", press)
    message("tracked-message", "tracked fixture")
    press("enter")
    saved("saved-tracked", 1)
    assert git(atlas, "status", "--porcelain=v1", "-uall").splitlines() == ["?? notes.txt"]
    tracked, = stash_oids()
    assert len(git(atlas, "show", "-s", "--format=%P", tracked).split()) == 2
    assert git(atlas, "rev-parse", f"{tracked}^1", f"{tracked}^2^{{tree}}").splitlines() == [
        head, index_tree,
    ]
    assert "Tracked fixture" in git(atlas, "show", "-s", "--format=%s", tracked)
    assert git(atlas, "show", f"{tracked}^2:README.md") == readme
    assert git(atlas, "show", f"{tracked}:docs/checklist.txt") == checklist
    assert (atlas / "notes.txt").read_text(encoding="utf-8") == notes
    result.update(cancel_preserved_worktree=True, draft_and_option_retained=True, tracked=tracked)

    # Restore only the disposable fixture, retaining the first stash.
    git(atlas, "stash", "apply", "--index", tracked)
    assert worktree_state(atlas) == original_state
    click(toolbar)
    expect("open-again", DIALOG, DESCRIPTION)
    click(checkbox("retained-after-save", False))
    checkbox("includes-untracked", True)
    submit("save-with-untracked")
    saved("saved-all", 2)
    untracked, previous = stash_oids()
    assert previous == tracked and untracked != tracked
    assert len(git(atlas, "show", "-s", "--format=%P", untracked).split()) == 3
    assert git(atlas, "rev-parse", f"{untracked}^1", f"{untracked}^2^{{tree}}").splitlines() == [
        head, index_tree,
    ]
    assert "WIP" in git(atlas, "show", "-s", "--format=%s", untracked)
    assert git(atlas, "show", f"{untracked}^2:README.md") == readme
    assert git(atlas, "show", f"{untracked}:docs/checklist.txt") == checklist
    assert git(atlas, "show", f"{untracked}^3:notes.txt") == notes
    assert git(atlas, "status", "--porcelain=v1", "-uall") == ""
    assert not (atlas / "notes.txt").exists()
    assert git(atlas, "rev-parse", "HEAD").strip() == head
    assert beacon_state() == initial_beacon
    result.update(untracked=untracked, head_and_beacon_unchanged=True)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    return run_isolated(baseline, candidate, database, backup, output, capture, save,
                        scenario="stash-save", completed="head_and_beacon_unchanged", replay=replay)
