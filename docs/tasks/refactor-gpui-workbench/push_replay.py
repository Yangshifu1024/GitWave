"""Compare Push confirmation, tip tags, and Force Push on isolated remotes."""

import sys
import time
from functools import partial

from index_replay import git, words
from merge_conflict_replay import blue, colored_button
from pull_replay import add_remote, branch_tip, commit_files
from workspace_menu_replay import (client_scale, controls, mac_window_width, menu_region,
                                   ocr_text, workbench_crop)
from workspace_selection_replay import press_mac_footer, run_isolated

HISTORY = (245, 82, 1188, 245)
DIALOG = (348, 208, 854, 592)
TOOLBAR = (900, 2, 1198, 40)
CONFIRM = (524, 493, 835, 587)
DESCRIPTION = "push your local changes to remote repository"
TIP_TAG = "v-fixture-tip"


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline, footer_x=162)
    width = mac_window_width(handle)
    scale = client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=scale)
    beacon = atlas.with_name("Beacon")
    origin = atlas.with_name("origin.git")

    def repo_state(repo):
        return (git(repo, "for-each-ref", "--format=%(refname) %(objectname)"),
                git(repo, "symbolic-ref", "HEAD"), git(repo, "ls-files", "--stage", "-z"),
                git(repo, "status", "--porcelain=v1", "-z"), (repo / "status.txt").read_bytes())

    def remote_refs():
        heads = git(origin, "for-each-ref", "--format=%(refname)", "refs/heads").splitlines()
        assert heads == ["refs/heads/main"], heads
        return (branch_tip(origin, "refs/heads/main"), git(origin, "tag", "--list").splitlines())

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
                raise RuntimeError(f"Push did not reach {stage}")
            time.sleep(.25)

    def sample(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(stage, bounds, *phrases):
        def matches(frame):
            text = sample(frame, bounds)
            return text if all(phrase in text for phrase in phrases) else None
        return wait(stage, matches)

    def pushed(stage, expected_refs):
        def matches(frame):
            if width:
                box = frame.convert("L").point(lambda value: 255 if value > 144 else 0).getbbox()
                if not box:
                    return False
                left, _, right, bottom = box
                factor = (right - left) / width
            else:
                left, bottom, factor = 0, frame.height, scale
            footer = frame.crop((left, bottom - round(40 * factor),
                                 left + round(495 * factor), bottom))
            return ("pushed to origin" in " ".join(ocr_text(footer).split())
                    and remote_refs() == expected_refs)
        wait(stage, matches)

    def word(stage, bounds, text):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for token, x, y in words(panel, bounds)
                         if token == text), None)
        return wait(stage, locate)

    def checkbox_state(stage, centers, selected):
        def matches(frame):
            for center in centers:
                indicator = crop(frame, (389, center - 6, 404, center + 7)).convert("RGB")
                blue_pixels = sum(r < 70 and 90 < g < 185 and b > 205
                                  for r, g, b in indicator.get_flattened_data())
                if (blue_pixels > 16) != selected:
                    return None
            return True
        wait(stage, matches)

    def submit(stage):
        click(wait(stage, lambda frame: colored_button(frame, crop, CONFIRM, blue)))

    # Only the disposable replay Atlas starts with worktree changes.
    git(atlas, "reset", "--hard", "HEAD")
    git(atlas, "clean", "-fd")
    add_remote(atlas, "origin", origin)
    git(atlas, "branch", "--set-upstream-to=origin/main", "main")
    initial = branch_tip(atlas, "HEAD")
    tip = commit_files(atlas, {"publish.txt": "First synthetic change\n"}, "Publish synthetic change")
    git(atlas, "tag", TIP_TAG, tip)
    local_refs = git(atlas, "for-each-ref", "--format=%(refname) %(objectname)",
                     "refs/heads", "refs/tags")
    beacon_before = repo_state(beacon)
    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", HISTORY, "beacon ready")
    click("atlas")
    expect("atlas", HISTORY, "publish synthetic change")
    toolbar = word("push-control", TOOLBAR, "push")
    click(toolbar)
    expect("push-dialog", DIALOG, DESCRIPTION, "origin/main", TIP_TAG, "force push")
    tag_y = word("default-tag", (406, 411, 816, 512), "tags")[1]
    force_y = word("default-force", (406, 440, 816, 533), "force")[1]
    checkbox_state("default-options", (tag_y, force_y), False)
    press("enter")
    expect("initial-enter", DIALOG, DESCRIPTION)
    assert remote_refs() == (initial, [])
    press("escape")
    wait("dismissed", lambda frame: DESCRIPTION not in sample(frame, DIALOG)
         and "publish synthetic change" in sample(frame, HISTORY)
         and not colored_button(frame, crop, CONFIRM, blue))
    assert remote_refs() == (initial, [])

    click(toolbar)
    expect("reopened", DIALOG, DESCRIPTION, TIP_TAG)
    submit("default-confirm")
    pushed("branch-pushed", (tip, []))
    assert remote_refs() == (tip, [])
    assert branch_tip(atlas, "origin/main") == tip
    click(toolbar)
    expect("tag-dialog", DIALOG, DESCRIPTION, TIP_TAG)
    tag_y = word("tag-checkbox", (406, 411, 816, 512), "tags")[1]
    click((397, tag_y))
    checkbox_state("tag-selected", (tag_y,), True)
    submit("tag-confirm")
    wait("tag-pushed", lambda frame: remote_refs() == (tip, [TIP_TAG])
         and DESCRIPTION not in sample(frame, DIALOG))
    assert branch_tip(origin, f"refs/tags/{TIP_TAG}") == tip
    result.update(initial_head=initial, default_branch_tip=tip,
                  unchanged_until_confirmation=True, default_excludes_tags=True,
                  tag_sent_when_selected=True)

    # Replace the disposable remote tip from an independent writer to make
    # the two branches diverge without changing Atlas after it was opened.
    writer = atlas.with_name("origin-writer")
    git(atlas, "clone", "--quiet", "--branch", "main", origin.as_uri(), str(writer))
    git(writer, "reset", "--hard", initial)
    competing = commit_files(writer, {"remote.txt": "Synthetic remote change\n"},
                             "Competing synthetic change")
    git(writer, "push", "--quiet", "--force", "origin", "main")
    click(toolbar)
    expect("diverged-dialog", DIALOG, DESCRIPTION, "origin/main", "force push")
    submit("ordinary-confirm")
    expect("diverged-rejection", DIALOG, "error", "fast-forwarded")
    assert remote_refs() == (competing, [TIP_TAG])
    press("escape")
    wait("rejection-dismissed", lambda frame: "fast-forwarded" not in sample(frame, DIALOG)
         and "publish synthetic change" in sample(frame, HISTORY))
    click(toolbar)
    expect("force-dialog", DIALOG, DESCRIPTION, "force push")
    force_y = word("force-checkbox", (406, 440, 816, 533), "force")[1]
    checkbox_state("force-default-off", (force_y,), False)
    click((397, force_y))
    checkbox_state("force-selected", (force_y,), True)
    submit("force-confirm")
    pushed("force-pushed", (tip, [TIP_TAG]))
    assert remote_refs() == (tip, [TIP_TAG])
    assert branch_tip(origin, f"refs/tags/{TIP_TAG}") == tip
    assert branch_tip(atlas, "HEAD") == branch_tip(atlas, "origin/main") == tip
    assert git(atlas, "for-each-ref", "--format=%(refname) %(objectname)",
               "refs/heads", "refs/tags") == local_refs
    assert git(atlas, "status", "--porcelain=v1") == ""
    assert not (atlas / "remote.txt").exists()
    assert repo_state(beacon) == beacon_before
    result.update(competing_remote_tip=competing, force_result=tip, rejected_before_force=True,
                  worktree_and_beacon_unchanged=True)

    if sys.platform == "darwin":
        press_mac_footer(pid)
    else:
        click("footer")
    operation_history = expect("operation-history", (247, 221, 954, 584),
                               "atlas push succeeded", "atlas push failed")
    assert operation_history.count("atlas push succeeded") == 3
    assert operation_history.count("atlas push failed") == 1
    assert "push cancelled" not in operation_history
    result["operation_history"] = operation_history
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    return run_isolated(baseline, candidate, database, backup, output, capture, save,
                        scenario="push", replay=replay)
