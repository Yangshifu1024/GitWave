"""Compare History Cherry-pick and More actions Revert in disposable repositories."""

import time
from functools import partial

from index_replay import git, words
from merge_conflict_replay import blue, colored_button, red
from workspace_menu_replay import (
    client_scale,
    controls,
    mac_window_width,
    menu_region,
    ocr_text,
    status_region,
    workbench_crop,
)
from workspace_selection_replay import run_isolated

CEDAR = "cedar-fixture.txt"
WILLOW = "willow-fixture.txt"
CEDAR_BYTES = b"Cedar fixture\n"
WILLOW_BYTES = b"Willow fixture\n"


def configure_fixture(atlas):
    git(atlas, "reset", "--hard", "HEAD")
    git(atlas, "clean", "-fd")
    git(atlas, "config", "user.name", "GitWave Rewriter")
    git(atlas, "config", "user.email", "rewriter@example.invalid")

    git(atlas, "switch", "-c", "temporal/cedar")
    (atlas / CEDAR).write_bytes(CEDAR_BYTES)
    git(atlas, "add", CEDAR)
    git(atlas, "-c", "user.name=Incoming Author", "-c", "user.email=incoming@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "-m", "Add cedar fixture")
    pick = git(atlas, "rev-parse", "HEAD").strip()

    git(atlas, "switch", "main")
    (atlas / WILLOW).write_bytes(WILLOW_BYTES)
    git(atlas, "add", WILLOW)
    git(atlas, "-c", "commit.gpgsign=false", "commit", "-m", "Add willow fixture")
    revert = git(atlas, "rev-parse", "HEAD").strip()
    assert not git(atlas, "status", "--porcelain=v1", "-uall")
    return pick, revert


def repository_state(repo):
    return (
        git(repo, "for-each-ref", "--format=%(refname) %(objectname)"),
        git(repo, "ls-files", "--stage", "-z"),
        git(repo, "status", "--porcelain=v1", "-z", "-uall"),
    )


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    pick_source, revert_source = configure_fixture(atlas)
    original = repository_state(atlas)
    beacon = atlas.with_name("Beacon")
    original_beacon = repository_state(beacon), (beacon / "status.txt").read_bytes()
    click, press, _ = controls(handle, pid, baseline)
    mac_width, scale = mac_window_width(handle), client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=scale)

    def viewport(frame):
        if mac_width is None:
            return round(frame.width / scale), round(frame.height / scale)
        left, top, right, bottom = frame.convert("L").point(
            lambda intensity: 255 if intensity > 144 else 0
        ).getbbox()
        scale_to_mac = (right - left) / mac_width
        return round(mac_width), round((bottom - top) / scale_to_mac) - (0 if baseline else 28)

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
                raise RuntimeError(f"{stage}: expected the Git state and action controls to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def point(stage, label, bounds):
        def locate(frame):
            x0, y0, x1, y1 = (area := bounds(frame))
            logical = crop(frame, area).resize((x1 - x0, y1 - y0))
            matches = [(round(x), round(y)) for word, x, y in words(logical, area)
                       if label in word]
            return matches[0] if matches else None
        return wait(stage, locate)

    def history(frame):
        width, height = viewport(frame)
        return 234, 81, min(width - 8, 950), min(round(height * 0.58), 375)

    def dialog(frame):
        width, height = viewport(frame)
        return max(0, width // 2 - 250), height // 2 - 140, min(width, width // 2 + 250), height // 2 + 140

    def expect_dialog(stage, action, subject):
        def visible(frame):
            content = text(frame, dialog(frame))
            return action in content and subject in content and "working copy must be clean" in content
        wait(stage, visible)

    def footer(frame):
        return ocr_text(status_region(frame, mac_width=mac_width, scale=scale))

    def monitor_cancellation(stage, *, dialog_open):
        until = time.monotonic() + 1.0

        def settled(frame):
            visible = "working copy must be clean" in text(frame, dialog(frame))
            if (visible != dialog_open or repository_state(atlas) != original
                    or "cherry-picked" in footer(frame)):
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-failure"))
                raise RuntimeError(f"{stage}: Enter or Escape unexpectedly applied the Cherry-pick")
            return time.monotonic() >= until
        wait(stage, settled)

    def finish(stage, color, notice, previous_head):
        def primary(frame):
            width, height = viewport(frame)
            button = colored_button(
                frame, crop, (width // 2 + 70, height // 2, width // 2 + 200, height // 2 + 130), color
            )
            if button and (notice in footer(frame)
                           or git(atlas, "rev-parse", "HEAD").strip() != previous_head):
                raise RuntimeError(f"{stage}: the operation already ran before confirmation")
            return button

        click(wait(f"{stage}-confirm-button", primary))
        wait(f"{stage}-status", lambda frame: notice in footer(frame)
             and "working copy must be clean" not in text(frame, dialog(frame)))

    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, mac_width, rows=2)
    ))
    press("g")
    press("enter")
    wait("beacon", lambda frame: "beacon ready" in text(frame, history(frame)))
    click("atlas")
    wait("atlas", lambda frame: "willow fixture" in text(frame, history(frame))
         and "cedar fixture" in text(frame, history(frame)))

    def open_pick(stage):
        x, y = point(f"{stage}-row", "cedar", history)
        click((x, y), right=True)
        click(point(f"{stage}-menu", "cherry", lambda frame: (
            max(225, x - 8), max(64, y - 360),
            min(viewport(frame)[0] - 1, x + 250), min(viewport(frame)[1] - 35, y + 410)
        )))
        expect_dialog(f"{stage}-confirmation", "cherry-pick", "cedar fixture")

    open_pick("cherry-pick")
    press("enter")
    monitor_cancellation("cherry-pick-initial-enter", dialog_open=True)
    press("escape")
    wait("cherry-pick-dismissing",
         lambda frame: "working copy must be clean" not in text(frame, dialog(frame)))
    monitor_cancellation("cherry-pick-cancelled", dialog_open=False)
    assert not (atlas / CEDAR).exists() and (atlas / WILLOW).read_bytes() == WILLOW_BYTES
    result["cancel_preserved_git_state"] = True

    open_pick("cherry-pick-reopened")
    finish("cherry-pick", blue, "cherry-picked", revert_source)
    picked = git(atlas, "rev-parse", "HEAD").strip()
    assert picked != pick_source and git(atlas, "rev-parse", "HEAD^").strip() == revert_source
    assert git(atlas, "show", "-s", "--format=%an <%ae>").strip() == "Incoming Author <incoming@example.invalid>"
    assert f"(cherry picked from commit {pick_source})" in git(atlas, "show", "-s", "--format=%B")
    assert (atlas / CEDAR).read_bytes() == CEDAR_BYTES
    assert (atlas / WILLOW).read_bytes() == WILLOW_BYTES

    click(point("revert-row", "willow", history))
    def header(frame):
        width, height = viewport(frame)
        return max(235, width - 400), height // 3, width - 8, height - 150
    more = point("revert-more-actions", "actions", header)
    click(more)
    click(point("revert-menu", "revert", lambda frame: (
        max(235, more[0] - 200), more[1] + 6,
        viewport(frame)[0] - 1, min(viewport(frame)[1] - 40, more[1] + 185)
    )))
    expect_dialog("revert-confirmation", "revert", "willow fixture")
    finish("revert", red, "reverted", picked)

    reverted = git(atlas, "rev-parse", "HEAD").strip()
    assert git(atlas, "rev-parse", "HEAD^").strip() == picked
    assert git(atlas, "show", "-s", "--format=%an <%ae>").strip() == "GitWave Rewriter <rewriter@example.invalid>"
    assert f"This reverts commit {revert_source}." in git(atlas, "show", "-s", "--format=%B")
    assert (atlas / CEDAR).read_bytes() == CEDAR_BYTES and not (atlas / WILLOW).exists()
    assert git(atlas, "symbolic-ref", "HEAD").strip() == "refs/heads/main"
    assert not git(atlas, "status", "--porcelain=v1", "-uall")
    def other_refs(value):
        return [line for line in value.splitlines() if not line.startswith("refs/heads/main ")]
    assert other_refs(repository_state(atlas)[0]) == other_refs(original[0])
    assert not any((atlas / ".git" / name).exists() for name in (
        "CHERRY_PICK_HEAD", "REVERT_HEAD", "MERGE_MSG",
    ))
    assert (repository_state(beacon), (beacon / "status.txt").read_bytes()) == original_beacon
    result["source_commits"] = {"cherry_pick": pick_source, "revert": revert_source}
    result["parent_chain"] = [revert_source, picked, reverted]
    result["final_tree"] = git(atlas, "rev-parse", "HEAD^{tree}").strip()
    assert git(atlas, "rev-parse", f"{pick_source}^{{tree}}").strip() == result["final_tree"]
    assert git(atlas, "write-tree").strip() == result["final_tree"]
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    result = run_isolated(
        baseline, candidate, database, backup, output, capture, save,
        scenario="commit-rewrite", replay=replay, completed="final_tree",
    )
    if result["tauri"]["final_tree"] != result["gpui"]["final_tree"]:
        raise RuntimeError("Revert and Cherry-pick produced different final trees")
