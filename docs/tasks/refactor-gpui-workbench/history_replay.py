"""Verify long History navigation against the shared 315-commit Atlas fixture."""

import hashlib
import os
import re
import subprocess


def navigate(click, press, move, wait_for, content_crop, seen):
    def graph(frame):
        return content_crop(frame, (235, 99, 1120, 390))

    def subjects(frame):
        return content_crop(frame, (245, 106, 650, 266))

    def details(frame):
        return content_crop(frame, (235, 394, 1080, 700))

    def shows_next_page(texts):
        numbers = [int(n) for n in re.findall(r"\batlas checkpoint (\d{3})\b", texts[0])]
        return any(a == b + 1 and 295 <= b < a <= 311 for a, b in zip(numbers, numbers[1:]))

    def focus_row():
        click("history")
        # Hovering over the row can cover adjacent subjects after the scroll.
        move("history-toolbar")

    # Windows WebView's font rasterization can make these lowercase g's
    # read as q. Require the complete subjects in the correct order.
    first = re.compile(r"\breview bilin[gq]ual wording\b")
    head = re.compile(r"\breview bilin[gq]ual wording\b.*\bmerge bilin[gq]ual [gq]reeting\b")
    click("atlas")
    wait_for("atlas-head", [(subjects, ())], accept_text=lambda texts: head.search(texts[0]))
    focus_row()
    press("pagedown")
    wait_for("atlas-page-down", [(subjects, ("atlas checkpoint",))],
             accept_text=lambda texts: not first.search(texts[0]) and shows_next_page(texts))
    press("pageup")
    wait_for("atlas-page-up", [(subjects, ())], accept_text=lambda texts: head.search(texts[0]))
    press("end")
    # End initially reaches the last loaded row. Once the next page has been
    # appended, a second End must expose both the root and the terminal count.
    wait_for("atlas-page-boundary", [(graph, ())], one_of=("atlas checkpoint 016", "initialize atlas"))
    # WebKit unmounts the previously focused row on the long jump. Click a
    # visible commit in both apps and check its details before the next key.
    focus_row()
    wait_for("atlas-boundary-selection", [(details, ("atlas checkpoint", "sequence.txt"))])
    press("end")
    footer = re.compile(r"\bend of history\W+(\d+) commits\b")
    wait_for("atlas-end", [(graph, ("initialize atlas",))],
             accept_text=lambda texts: not first.search(texts[0]) and footer.search(texts[0]))
    displayed_count = int(footer.search(seen["atlas-end"][0]).group(1))
    seen["atlas-footer-count"] = displayed_count
    focus_row()
    second_page = re.compile(r"\batlas checkpoint (00[2-9]|01[0-5])\b")
    wait_for("atlas-lower-selection", [(details, ("sequence.txt",))],
             accept_text=lambda texts: second_page.search(texts[0]))
    selected = second_page.search(seen["atlas-lower-selection"][0]).group()
    press("home")
    wait_for("atlas-home", [(subjects, ()),
                           (details, (selected, "sequence.txt"))],
             forbidden=("initialize atlas", "end of history"),
             accept_text=lambda texts: head.search(texts[0]))
    # Capture the remaining navigation even if a release miscounts the last page.
    if displayed_count != 315:
        raise RuntimeError(f"History footer displays {displayed_count} commits for a 315-commit fixture")


def atlas_state(path):
    # All commands are read-only, including status (no index refresh).
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")

    def git(*args):
        return subprocess.check_output(["git", "--no-optional-locks", "-C", path, *args], env=env)

    tracked = {
        "refs": git("show-ref", "--head"),
        "index_entries": git("ls-files", "--stage", "-z"),
        "unstaged_diff": git("diff", "--binary", "--no-ext-diff"),
        "worktree_status": git("status", "--porcelain=v1", "-z", "--untracked-files=all"),
        "untracked_note": (path / "notes.txt").read_bytes(),
    }
    return {"head": git("rev-parse", "HEAD").decode().strip(),
            "branch": git("rev-parse", "--abbrev-ref", "HEAD").decode().strip(),
            "count": int(git("rev-list", "--count", "HEAD")),
            **{key: hashlib.sha256(value).hexdigest() for key, value in tracked.items()}}
