"""Compare the Pull dialog, fast-forward and rebase with stash on two disposable workspaces."""

import sys
import time
from functools import partial

from index_replay import git, words
from merge_conflict_replay import blue, colored_button
from workspace_menu_replay import (client_scale, controls, mac_window_width, menu_region,
                                     ocr_text, workbench_crop)
from workspace_selection_replay import press_mac_footer, run_isolated

HISTORY = (245, 82, 1188, 245)
DIALOG = (344, 196, 859, 616)
TOOLBAR = (655, 2, 1198, 40)
DESCRIPTION = "pull remote branches and merge them into your local branch"
PULLED_FILE = "Synthetic upstream pull\n"
TOPIC_FILE = "Synthetic remote topic\n"
LOCAL_FILE = "Synthetic local commit\n"
UNTRACKED = "Retain me after pull\n"
SYNC_LINES = "\n".join(["Remote original", *(f"Unchanged line {i}" for i in range(12)), "Local original", ""])
REMOTE_LINES = SYNC_LINES.replace("Remote original", "Remote edit")
LOCAL_LINES = SYNC_LINES.replace("Local original", "Local edit")


def branch_tip(repo, branch):
    return git(repo, "rev-parse", branch).strip()


def add_remote(atlas, name, bare):
    git(atlas, "init", "--bare", "--initial-branch=main", str(bare))
    git(atlas, "remote", "add", name, bare.as_uri())
    git(atlas, "push", "--quiet", name, "main")


def commit_files(repo, files, subject):
    for name, body in files.items():
        (repo / name).write_text(body, encoding="utf-8", newline="\n")
    git(repo, "add", *files)
    git(repo, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", subject)
    return branch_tip(repo, "HEAD")


def advance(atlas, bare, branch, writer, files, subject):
    git(atlas, "clone", "--quiet", "--branch", branch, bare.as_uri(), str(writer))
    tip = commit_files(writer, files, subject)
    git(writer, "push", "--quiet", "origin", branch)
    return tip


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline, footer_x=168)
    width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=client_scale(handle))
    beacon = atlas.with_name("Beacon")
    origin = atlas.with_name("origin.git")
    backup = atlas.with_name("backup.git")

    def beacon_state():
        return (git(beacon, "for-each-ref", "--format=%(refname) %(objectname)"),
                git(beacon, "symbolic-ref", "HEAD"), git(beacon, "ls-files", "--stage", "-z"),
                git(beacon, "status", "--porcelain=v1", "-z"), (beacon / "status.txt").read_bytes())

    before_beacon = beacon_state()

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
                raise RuntimeError(f"Pull did not reach {stage}")
            time.sleep(.25)

    def expect(stage, bounds, *phrases):
        def match(frame):
            sampled = " ".join(ocr_text(crop(frame, bounds)).split())
            return sampled if all(phrase in sampled for phrase in phrases) else None
        return wait(stage, match)

    def word(stage, bounds, text, *, contains=False):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for token, x, y in words(panel, bounds)
                         if token == text or (contains and text in token)), None)
        return wait(stage, locate)

    def checkbox_state(stage, labels, selected):
        def matches(frame):
            for center in labels:
                indicator = crop(frame, (391, center - 5, 403, center + 6)).convert("RGB")
                blue_pixels = sum(r < 70 and 90 < g < 185 and b > 205
                                  for r, g, b in indicator.get_flattened_data())
                if (blue_pixels > 12) != selected:
                    return None
            return True
        wait(stage, matches)

    def confirm(stage):
        click(wait(stage, lambda frame: colored_button(frame, crop, (528, 523, 837, 609), blue)))

    def dismissed(frame):
        modal = " ".join(ocr_text(crop(frame, DIALOG)).split())
        history = ocr_text(crop(frame, HISTORY))
        return (DESCRIPTION not in modal and "review" in history and "wording" in history
                and not colored_button(frame, crop, (528, 523, 837, 609), blue))

    # Atlas is created by run_isolated. Clear only this disposable fixture's
    # built-in edits so the first scenario exercises a clean fast-forward.
    git(atlas, "reset", "--hard", "HEAD")
    git(atlas, "clean", "-fd")
    add_remote(atlas, "origin", origin)
    git(atlas, "branch", "--set-upstream-to=origin/main", "main")
    initial = branch_tip(atlas, "HEAD")
    assert branch_tip(atlas, "origin/main") == initial
    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", HISTORY, "beacon ready")
    click("atlas")
    expect("atlas", HISTORY, "review", "wording")

    origin_writer = atlas.with_name("origin-writer")
    upstream = advance(atlas, origin, "main", origin_writer,
                       {"remote-only.txt": PULLED_FILE, "sync-lines.txt": SYNC_LINES},
                       "Advance synthetic pull")
    add_remote(origin_writer, "backup", backup)
    git(origin_writer, "push", "--quiet", "backup", "main:refs/heads/feature/incoming")
    git(atlas, "remote", "add", "backup", backup.as_uri())
    git(atlas, "fetch", "--quiet", "backup")
    toolbar = word("pull-control", TOOLBAR, "pull")
    click(toolbar)
    expect("pull-dialog", DIALOG, DESCRIPTION, "origin/main", "into", "rebase", "stash")
    rebase_y = word("default-rebase", (410, 434, 811, 496), "rebase")[1]
    stash_y = word("default-stash", (410, 464, 813, 522), "stash")[1]
    checkbox_state("default-options", (rebase_y, stash_y), False)
    press("enter")
    expect("initial-enter", DIALOG, DESCRIPTION)
    assert branch_tip(atlas, "HEAD") == initial
    press("escape")
    wait("dismissed", dismissed)
    assert branch_tip(atlas, "HEAD") == branch_tip(atlas, "origin/main") == initial
    assert not (atlas / "remote-only.txt").exists()

    click(toolbar)
    expect("reopened", DIALOG, DESCRIPTION, "origin/main")
    confirm("fast-forward-confirm")
    expect("fast-forward-history", HISTORY, "advance synthetic pull")
    assert branch_tip(atlas, "HEAD") == branch_tip(atlas, "origin/main") == upstream
    assert (atlas / "remote-only.txt").read_text(encoding="utf-8") == PULLED_FILE
    assert git(atlas, "status", "--porcelain=v1") == ""
    result.update(fast_forward={"initial_head": initial, "upstream": upstream, "clean": True,
                                "unchanged_until_confirmation": True})

    local = commit_files(atlas, {"local-only.txt": LOCAL_FILE}, "Rebase local fixture")
    (atlas / "sync-lines.txt").write_text(LOCAL_LINES, encoding="utf-8", newline="\n")
    (atlas / "untracked-note.txt").write_text(UNTRACKED, encoding="utf-8", newline="\n")
    topic = advance(atlas, backup, "feature/incoming", atlas.with_name("backup-writer"),
                    {"topic-only.txt": TOPIC_FILE, "sync-lines.txt": REMOTE_LINES},
                    "Pull alternate upstream")
    assert branch_tip(atlas, "backup/feature/incoming") == upstream
    click(toolbar)
    expect("alternate-dialog", DIALOG, DESCRIPTION, "origin/main")
    remote_y = word("remote-field", (379, 300, 452, 358), "remote")[1]
    click((622, remote_y))
    click(word("remote-options", (458, remote_y + 14, 839, remote_y + 150), "backup"))
    expect("backup-selected", DIALOG, "backup/main")
    branch_y = word("branch-field", (379, 345, 453, 411), "branch")[1]
    click((625, branch_y))
    click(word("branch-options", (458, branch_y + 14, 839, branch_y + 160), "incoming", contains=True))
    expect("topic-selected", (455, branch_y - 15, 738, branch_y + 16), "backup", "incoming")
    rebase_y = word("rebase-checkbox", (410, 434, 811, 496), "rebase")[1]
    stash_y = word("stash-checkbox", (410, 464, 813, 522), "stash")[1]
    click((397, rebase_y))
    click((397, stash_y))
    checkbox_state("rebase-and-stash", (rebase_y, stash_y), True)
    confirm("rebase-confirm")
    expect("rebase-history", HISTORY, "pull alternate upstream")

    head = branch_tip(atlas, "HEAD")
    assert head != local and branch_tip(atlas, "HEAD^") == topic
    assert git(atlas, "show", "-s", "--format=%s", "HEAD").strip() == "Rebase local fixture"
    assert branch_tip(atlas, "origin/main") == upstream
    assert branch_tip(atlas, "backup/feature/incoming") == topic
    assert (atlas / "local-only.txt").read_text(encoding="utf-8") == LOCAL_FILE
    assert (atlas / "topic-only.txt").read_text(encoding="utf-8") == TOPIC_FILE
    assert (atlas / "untracked-note.txt").read_text(encoding="utf-8") == UNTRACKED
    assert git(atlas, "show", "HEAD:sync-lines.txt") == REMOTE_LINES
    assert (atlas / "sync-lines.txt").read_text(encoding="utf-8") == REMOTE_LINES.replace("Local original", "Local edit")
    assert git(atlas, "status", "--porcelain=v1").splitlines() == [" M sync-lines.txt", "?? untracked-note.txt"]
    assert git(atlas, "stash", "list") == ""
    assert beacon_state() == before_beacon
    result.update(alternate={"remote": "backup", "branch": "feature/incoming", "onto": topic,
                             "head": head, "tracked_and_untracked_restored": True, "stash_empty": True},
                  beacon_unchanged=True)

    if sys.platform == "darwin":
        press_mac_footer(pid)
    else:
        click("footer")
    operation_history = expect("operation-history", (247, 221, 954, 584), "atlas pull succeeded")
    assert operation_history.count("atlas pull succeeded") == 2
    assert "pull failed" not in operation_history and "pull cancelled" not in operation_history
    result["operation_history"] = operation_history
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    return run_isolated(baseline, candidate, database, backup, output, capture, save,
                        scenario="pull", replay=replay)
