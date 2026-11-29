"""Compare applying and deleting stashes using two disposable repositories."""

import time
from functools import partial

from index_replay import git, words
from merge_conflict_replay import blue, colored_button, red
from workspace_menu_replay import (client_scale, controls, mac_window_width, menu_region,
                                   ocr_text, status_region, workbench_crop)
from workspace_selection_replay import run_isolated

SIDEBAR = (0, 104, 232, 690)
HISTORY = (238, 75, 1197, 241)
FILES = (51, 73, 596, 681)
DIALOG = (344, 218, 856, 606)
BODY_FILES = ("README.md", "docs/checklist.txt", "notes.txt")
DIRTY = "working copy has uncommitted changes"
DELETE = "delete stash"


def pop_button(frame, crop):
    apply = colored_button(frame, crop, (1078, 632, 1145, 740), blue)
    if apply is None:
        return None
    x, y = apply
    # The dialog moves vertically with the client height. Only inspect the
    # secondary button immediately to the left of the blue Apply button.
    panel = crop(frame, (x - 130, y - 16, x - 34, y + 16)).resize((96, 32))
    if "apply & delete" in " ".join(ocr_text(panel, mode=7).split()):
        return x - 82, y


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width, scale = mac_window_width(handle), client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=scale)
    beacon = atlas.with_name("Beacon")
    expected_files = {name: (atlas / name).read_text(encoding="utf-8") for name in BODY_FILES}
    expected_status = [" M README.md", " M docs/checklist.txt", "?? notes.txt"]
    head = git(atlas, "rev-parse", "HEAD").strip()
    git(atlas, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "stash", "push", "-u", "-m", "Action fixture")
    initial_stash = git(atlas, "rev-parse", "refs/stash").strip()
    (atlas / "sentinel.txt").write_text("Unselected stash fixture\n", encoding="utf-8")
    git(atlas, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "stash", "push", "-u", "-m", "Sentinel fixture")
    sentinel = git(atlas, "rev-parse", "refs/stash").strip()
    assert sentinel != initial_stash
    git(atlas, "stash", "drop", "stash@{1}")
    git(atlas, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "stash", "store", "-m", "Action fixture", initial_stash)

    def stash_ids():
        return git(atlas, "stash", "list", "--format=%H").splitlines()

    def worktree_status():
        return git(atlas, "status", "--porcelain=v1", "-uall").splitlines()

    def beacon_state():
        return (git(beacon, "symbolic-ref", "HEAD"),
                git(beacon, "for-each-ref", "--format=%(refname) %(objectname)"),
                git(beacon, "ls-files", "--stage", "-z"),
                git(beacon, "status", "--porcelain=v1", "-z", "-uall"),
                (beacon / "status.txt").read_bytes())

    before_beacon = beacon_state()
    assert not worktree_status()
    assert not (atlas / "notes.txt").exists()
    assert stash_ids() == [initial_stash, sentinel]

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
                raise RuntimeError(f"Stash actions did not reach {stage}")
            time.sleep(.25)

    def sample(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(stage, bounds, *phrases):
        def matches(frame):
            text = sample(frame, bounds)
            return text if all(phrase in text for phrase in phrases) else None
        return wait(stage, matches)

    def word(stage, bounds, term):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for token, x, y in words(panel, bounds)
                         if token == term), None)
        return wait(stage, locate)

    def footer(stage, phrase):
        def matches(frame):
            panel = status_region(frame, mac_width=width, scale=scale)
            return panel is not None and phrase in " ".join(ocr_text(panel).split())
        wait(stage, matches)

    def action(stage, bounds, color):
        click(wait(stage, lambda frame: colored_button(frame, crop, bounds, color)))

    def pop():
        click(wait("pop-in-detail", lambda frame: pop_button(frame, crop)))

    def open_detail(stage, name):
        click(word(f"{stage}-view", SIDEBAR, "view"))
        expect(stage, FILES, name, "checklist.txt", "notes.txt")

    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", HISTORY, "beacon ready")
    click("atlas")
    expect("atlas", HISTORY, "review", "wording")
    expect("stash-list", SIDEBAR, "stash", "view", "apply")
    click(word("sidebar-apply", (63, 180, 117, 645), "apply"))
    footer("stash-applied", "stash applied")
    assert stash_ids() == [initial_stash, sentinel]
    assert worktree_status() == expected_status
    assert all((atlas / name).read_text(encoding="utf-8") == body
               for name, body in expected_files.items())
    result["apply_kept_stash"] = True

    open_detail("open-applied-detail", "action fixture")
    pop()
    expect("dirty-confirmation", DIALOG, DIRTY, "3 uncommitted changes", "action fixture")
    press("enter")
    wait("dirty-cancelled", lambda frame: DIRTY not in sample(frame, DIALOG)
         and "action fixture" in sample(frame, FILES))
    assert worktree_status() == expected_status
    assert stash_ids() == [initial_stash, sentinel]
    result["dirty_enter_cancelled"] = True

    # Clear only the disposable fixture. Pop must leave its unrelated note alone.
    git(atlas, "reset", "--hard", "HEAD")
    git(atlas, "clean", "-fd")
    unrelated = atlas / "keep.txt"
    unrelated.write_text("Existing unrelated note\n", encoding="utf-8", newline="\n")
    pop()
    expect("dirty-one-file", DIALOG, DIRTY, "1 uncommitted change is present")
    action("continue-dirty-pop", (678, 430, 836, 542), blue)
    footer("stash-popped", "stash applied and deleted")
    assert stash_ids() == [sentinel]
    assert worktree_status() == [*expected_status[:2], "?? keep.txt", "?? notes.txt"]
    assert unrelated.read_text(encoding="utf-8") == "Existing unrelated note\n"
    assert all((atlas / name).read_text(encoding="utf-8") == body
               for name, body in expected_files.items())
    unrelated.unlink()
    result["dirty_continue_preserved_existing_file"] = True

    click(word("stash-toolbar", (695, 1, 908, 42), "stash"))
    expect("resave-dialog", DIALOG, "save your local changes", "stage new files")
    press("enter")
    footer("resaved", "saved stash")
    saved, retained = stash_ids()
    assert saved != initial_stash and retained == sentinel and not worktree_status()
    open_detail("delete-detail", "wip")
    delete_button = (775, 647, 975, 716)
    action("delete-trigger", delete_button, red)
    expect("delete-confirmation", DIALOG, DELETE, "3 files", "notes.txt")
    press("enter")
    wait("delete-cancelled", lambda frame: DELETE not in sample(frame, DIALOG)
         and "wip" in sample(frame, FILES))
    assert stash_ids() == [saved, sentinel]
    assert not worktree_status()
    result["delete_enter_cancelled"] = True

    action("delete-reopened", delete_button, red)
    expect("delete-reconfirmed", DIALOG, DELETE, "3 files")
    action("approve-delete", (693, 438, 839, 534), red)
    footer("stash-deleted", "stash deleted")
    assert stash_ids() == [sentinel] and not worktree_status()
    assert not (atlas / "notes.txt").exists()
    assert not (atlas / "sentinel.txt").exists()
    assert git(atlas, "rev-parse", "HEAD").strip() == head
    assert beacon_state() == before_beacon
    result.update(applied_oid=initial_stash, deleted_oid=saved,
                  unselected_stash_preserved=sentinel, worktrees_verified=True)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    return run_isolated(baseline, candidate, database, backup, output, capture, save,
                        scenario="stash-actions", completed="worktrees_verified", replay=replay)
