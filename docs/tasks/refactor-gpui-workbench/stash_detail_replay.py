"""Compare opening and inspecting a stash without changing the repositories."""

import time
from functools import partial

from index_replay import git, words
from workspace_menu_replay import (client_scale, controls, mac_window_width, menu_region,
                                   ocr_text, workbench_crop)
from workspace_selection_replay import run_isolated

SIDEBAR = (0, 105, 232, 690)
HISTORY = (238, 78, 1197, 243)
FILES = (51, 72, 596, 677)
TITLE = "detail fixture"
# The sidebar can ellipsize the title after its first word in a narrow window.
# Match the fixture row independently of the section heading's focus ring.
SIDEBAR_TITLE = "on main: detail"


def replay(handle, pid, screenshot, capture, *, atlas, result):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width = mac_window_width(handle)
    scale = client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=scale)
    client_width = round(width or capture(handle).width / scale)
    # The dialog is centered, so its patch pane starts near the viewport midpoint.
    diff = (client_width // 2 - 8, 113, min(1147, client_width - 12), 680)
    beacon = atlas.with_name("Beacon")
    payload = "Expanded fixture payload\n" + ("x" * 254 + "\n") * 9200
    (atlas / "payload.txt").write_text(payload, encoding="utf-8", newline="\n")
    git(atlas, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "stash", "push", "-u", "-m", "Detail fixture")
    oid = git(atlas, "rev-parse", "refs/stash").strip()
    assert len(git(atlas, "show", "-s", "--format=%P", oid).split()) == 3
    assert git(atlas, "show", f"{oid}^3:payload.txt") == payload
    assert git(atlas, "status", "--porcelain=v1", "-uall") == ""

    def repo_state(repo):
        return (git(repo, "symbolic-ref", "HEAD"),
                git(repo, "for-each-ref", "--format=%(refname) %(objectname)"),
                git(repo, "stash", "list", "--format=%H%x00%gs"),
                git(repo, "ls-files", "--stage", "-z"),
                git(repo, "status", "--porcelain=v1", "-z", "-uall"))

    before_atlas = repo_state(atlas)
    before_beacon = repo_state(beacon)
    before_beacon_file = (beacon / "status.txt").read_bytes()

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
                raise RuntimeError(f"Stash detail did not reach {stage}")
            time.sleep(.25)

    def sample(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(stage, bounds, *phrases):
        observed = ""

        def matches(frame):
            nonlocal observed
            observed = sample(frame, bounds)
            return observed if all(phrase in observed for phrase in phrases) else None

        try:
            return wait(stage, matches)
        except RuntimeError as error:
            raise RuntimeError(f"{error}: expected {phrases!r}, saw {observed!r}") from error

    def word(stage, bounds, term):
        def locate(frame):
            panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for token, x, y in words(panel, bounds)
                         if term in token), None)
        return wait(stage, locate)

    def open_detail():
        click(word("view", SIDEBAR, "view"))
        expect("detail", FILES, TITLE, "readme.md", "checklist.txt", "notes.txt")

    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("initial-beacon", HISTORY, "beacon ready")
    click("atlas")
    expect("atlas", HISTORY, "review", "wording")
    expect("list", SIDEBAR, SIDEBAR_TITLE, "view")
    click(word("stash-heading", SIDEBAR, "stash"))
    wait("collapsed", lambda frame: "stash" in sample(frame, SIDEBAR)
         and SIDEBAR_TITLE not in sample(frame, SIDEBAR) and "view" not in sample(frame, SIDEBAR))
    press("enter")
    expect("expanded", SIDEBAR, SIDEBAR_TITLE, "view")
    open_detail()
    expect("default-diff", diff, "readme.md", "review staged changes")
    press("enter")
    expect("initial-enter", FILES, TITLE)
    click(word("untracked-file", FILES, "notes"))
    expect("untracked-diff", diff, "notes.txt", "untracked note")
    press("escape")
    wait("closed", lambda frame: "untracked note" not in sample(frame, diff)
         and "wording" in sample(frame, HISTORY))

    click(word("beacon-tab", (55, 40, 245, 77), "beacon"))
    expect("beacon", HISTORY, "beacon ready")

    def beacon_has_no_stash(frame):
        sidebar = sample(frame, SIDEBAR)
        return ("stash" in sidebar and SIDEBAR_TITLE not in sidebar and "view" not in sidebar
                and "beacon ready" in sample(frame, HISTORY))
    wait("beacon-no-entry", beacon_has_no_stash)
    click("atlas")
    expect("restored-atlas-list", SIDEBAR, SIDEBAR_TITLE, "view")
    open_detail()
    click(word("large-file", FILES, "payload"))
    expect("bounded-preview", diff, "exceeds the preview size limit", "larger preview")
    click(word("load-larger-preview", diff, "larger"))
    expect("expanded-preview", diff, "expanded fixture payload")

    assert repo_state(atlas) == before_atlas
    assert repo_state(beacon) == before_beacon
    assert not (atlas / "notes.txt").exists()
    assert not (atlas / "payload.txt").exists()
    assert (beacon / "status.txt").read_bytes() == before_beacon_file
    result.update(stash_oid=oid, keyboard_disclosure=True, initial_diff="README.md",
                  untracked_diff="notes.txt", enlarged_preview="payload.txt",
                  beacon_has_no_entry=True, repositories_unchanged=True)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    return run_isolated(baseline, candidate, database, backup, output, capture, save,
                        scenario="stash-detail", completed="repositories_unchanged", replay=replay)
