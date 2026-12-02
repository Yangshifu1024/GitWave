"""Compare the text conflict workbench on independent Atlas repositories."""

import time
from functools import partial

from index_replay import git, words
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, type_text, workbench_crop,
)
from workspace_selection_replay import run_isolated

BANNER = (0, 39, 1195, 82)
FILES = (4, 164, 252, 213)
SIDES = (257, 244, 1194, 318)
EDITOR = (263, 299, 1010, 440)
CONFIRMATION = (345, 235, 855, 599)
OURS = (268, 214, 335, 247)
THEIRS = (344, 214, 416, 247)


def colored_button(frame, crop, bounds, color):
    left, top, right, bottom = bounds
    crop = crop(frame, bounds).convert("RGB").resize((right - left, bottom - top))
    points = [(i % crop.width, i // crop.width)
              for i, pixel in enumerate(crop.getdata()) if color(*pixel)]
    if len(points) >= 120:
        return (left + round(sum(x for x, _ in points) / len(points)),
                top + round(sum(y for _, y in points) / len(points)))


def blue(r, g, b):
    return r < 50 and 100 < g < 166 and 215 < b


def red(r, g, b):
    return r > 200 and g < 105 and b < 105


def replay(handle, pid, screenshot, capture, *, atlas, result, finish_merge=False):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width,
                   scale=client_scale(handle))
    conflict = atlas / "conflict-demo.txt"
    note = atlas / "notes.txt"
    beacon = atlas.with_name("Beacon")

    def wait(label, predicate):
        deadline = time.monotonic() + 14
        while True:
            frame = capture(handle)
            match = predicate(frame)
            if match:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{label}"))
                return match
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{label}-failure"))
                raise RuntimeError(f"{label}: expected the merge conflict workbench to settle")
            time.sleep(0.25)

    def text(frame, bounds):
        return " ".join(ocr_text(crop(frame, bounds)).split())

    def expect(label, bounds, *present, absent=()):
        def match(frame):
            sample = text(frame, bounds)
            if all(phrase in sample for phrase in present) and all(p not in sample for p in absent):
                return frame
        return wait(label, match)

    def index():
        return git(atlas, "ls-files", "-z", "--stage")

    head = git(atlas, "rev-parse", "HEAD").strip()
    merge_head = atlas / ".git" / "MERGE_HEAD"
    incoming = merge_head.read_bytes()
    if finish_merge:
        other_refs = git(atlas, "for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/tags")
        other_refs = [line for line in other_refs.splitlines() if not line.startswith("refs/heads/main ")]
    original = index()
    working = conflict.read_bytes()
    untracked = note.read_bytes()
    beacon_head = git(beacon, "rev-parse", "HEAD").strip()
    assert len(git(atlas, "ls-files", "--unmerged").splitlines()) == 3

    click()
    wait("workspaces", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", (241, 100, 630, 215), "beacon ready")
    click("atlas")
    frame = expect("merge-banner", BANNER, "merge in progress", "1 conflicted")
    resolve = colored_button(frame, crop, (800, 41, 1194, 80), blue)
    assert resolve, "Could not locate Resolve in the merge banner"
    click(resolve)
    expect("conflict-panel", FILES, "conflict-demo.txt")
    click((83, 185))
    expect("file-loaded", SIDES, "local line", "shared line", "incoming line")

    def use_side(label, bounds):
        def match(frame):
            area = crop(frame, bounds)
            sample = ocr_text(area.resize((area.width * 3, area.height * 3)), mode=7)
            return label in sample.replace(" ", "")
        wait(f"side-{label}", match)
        left, top, right, bottom = bounds
        click(((left + right) // 2, (top + bottom) // 2))

    use_side("ours", OURS)
    expect("use-ours", EDITOR, "local line", absent=("incoming line",))
    assert index() == original and conflict.read_bytes() == working
    press("escape")
    expect("discard-draft", CONFIRMATION, "discard unresolved edits")
    press("escape")
    expect("keep-editing", EDITOR, "local line", absent=("incoming line",))
    use_side("theirs", THEIRS)
    frame = expect("use-theirs", EDITOR, "incoming line", absent=("local line",))
    assert index() == original and conflict.read_bytes() == working

    mark = colored_button(frame, crop, (416, 214, 790, 249), blue)
    assert mark, "Could not locate Mark resolved in the conflict workspace"
    click(mark)
    frame = expect("resolved", BANNER, "all conflicts resolved")
    assert merge_head.read_bytes() == incoming
    assert git(atlas, "rev-parse", "HEAD").strip() == head
    assert not git(atlas, "ls-files", "--unmerged")
    assert git(atlas, "show", ":conflict-demo.txt") == "incoming line\n"
    assert conflict.read_bytes() == b"incoming line\n"
    resolved = index()

    if finish_merge:
        def locate(frame, bounds, label):
            area = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
            return next(((round(x), round(y)) for word, x, y in words(area, bounds)
                         if word.strip("'\"|") == label), None)

        git(atlas, "config", "--local", "user.name", "GitWave Fixture")
        git(atlas, "config", "--local", "user.email", "fixture@example.invalid")
        click((1173, 140))
        expect("closed", (230, 112, 725, 222), "history", "update local fixture")
        click((75, 175))
        composer = (239, 507, 624, 747)
        click(wait("merge-composer", lambda frame: locate(frame, composer, "message")))
        subject = "Merge Atlas fixture branch"
        type_text(subject, press)
        expect("merge-draft", composer, subject.lower())
        press("submit-shift")
        status = (236, 510, 633, 769)
        wait("merge-committed", lambda frame: not merge_head.exists()
             and "view commit in history" in text(frame, status))

        parents = git(atlas, "show", "-s", "--format=%P", "HEAD").split()
        message = git(atlas, "show", "-s", "--format=%B", "HEAD").strip()
        assert parents == [head, incoming.decode().strip()] and message == subject
        assert git(atlas, "show", "HEAD:conflict-demo.txt") == "incoming line\n"
        assert git(atlas, "symbolic-ref", "HEAD").strip() == "refs/heads/main"
        tree = git(atlas, "rev-parse", "HEAD^{tree}").strip()
        assert tree == git(atlas, "rev-parse", f"{parents[1]}^{{tree}}").strip()
        assert git(atlas, "status", "--porcelain=v1", "--untracked-files=all").splitlines() == ["?? notes.txt"]
        refs = git(atlas, "for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/tags")
        assert [line for line in refs.splitlines() if not line.startswith("refs/heads/main ")] == other_refs
        assert index() == resolved and conflict.read_bytes() == b"incoming line\n"

        previous_view = None

        def stable_view(frame):
            nonlocal previous_view
            banner = text(frame, BANNER)
            current = (locate(frame, status, "view") if "beacon" in banner
                       and "merge in progress" not in banner and "all conflicts resolved" not in banner else None)
            stable = current if current == previous_view else None
            previous_view = current
            return stable

        click(wait("view-merge-commit", stable_view))
        wait("new-merge-in-history", lambda frame: subject.lower() in text(frame, (231, 74, 655, 308))
             and subject.lower() in text(frame, (235, 395, 1105, 746)))
        result["git"] = {"parents": parents, "message": message,
                         "tree": tree,
                         "index": index(), "beacon_head": beacon_head}
    else:
        abort = colored_button(frame, crop, (930, 41, 1194, 80), red)
        assert abort, "Could not locate Abort merge in the merge banner"
        click(abort)
        wait("aborted", lambda frame: not merge_head.exists()
             and not any(phrase in text(frame, BANNER)
                         for phrase in ("merge in progress", "all conflicts resolved"))
             and "history" in text(frame, (240, 79, 520, 151)))
        assert git(atlas, "rev-parse", "HEAD").strip() == head
        assert conflict.read_bytes() == b"local line\n"
        result["git"] = {"head": head, "original_index": original, "resolved_index": resolved,
                         "restored_index": index(), "beacon_head": beacon_head}

    assert not merge_head.exists() and not git(atlas, "ls-files", "--unmerged")
    assert not git(atlas, "diff", "--cached", "--name-only", "HEAD")
    assert not git(atlas, "diff", "--name-only") and note.read_bytes() == untracked
    assert git(beacon, "rev-parse", "HEAD").strip() == beacon_head
    assert not git(beacon, "status", "--porcelain=v1")
    return result


def run(baseline, candidate, database, backup, output, capture, save, *, finish_merge=False):
    scenario = "finish-merge" if finish_merge else "merge-conflict"
    result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                          scenario=scenario, replay=partial(replay, finish_merge=finish_merge), completed="git",
                          merge_conflict=True)
    if result["tauri"] != result["gpui"]:
        raise RuntimeError("The release and preview produced different merge conflict results")
