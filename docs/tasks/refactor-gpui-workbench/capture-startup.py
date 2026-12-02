"""Capture each desktop's first window using the release-created empty Workspace database."""

import argparse
import json
import locale
import os
import platform
import re
import sqlite3
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path

from PIL import Image, ImageGrab


def windows_for_pid(pid):
    if sys.platform == "darwin":
        import Quartz

        visible = Quartz.CGWindowListCopyWindowInfo(
            Quartz.kCGWindowListOptionOnScreenOnly, 0
        )
        for window in visible:
            bounds = window["kCGWindowBounds"]
            if (
                window["kCGWindowOwnerPID"] == pid
                and window["kCGWindowLayer"] == 0
                and bounds["Width"] >= 640
                and bounds["Height"] >= 400
            ):
                yield int(window["kCGWindowNumber"])
    elif sys.platform == "linux":
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
            capture_output=True,
            text=True,
            check=False,
        )
        for handle in result.stdout.splitlines():
            if subprocess.check_output(
                ["xdotool", "getwindowname", handle], text=True
            ).startswith("GitWave"):
                yield handle
    else:
        import win32gui
        import win32process

        windows = []

        def visit(hwnd, _):
            if (
                win32gui.IsWindowVisible(hwnd)
                and win32process.GetWindowThreadProcessId(hwnd)[1] == pid
            ):
                x, y, right, bottom = win32gui.GetClientRect(hwnd)
                if right - x >= 640 and bottom - y >= 400:
                    windows.append(hwnd)
            return True

        win32gui.EnumWindows(visit, None)
        yield from windows


def windows_client_image(handle):
    import ctypes
    from ctypes import wintypes

    import win32gui
    import win32ui

    _, _, width, height = win32gui.GetClientRect(handle)
    dc = win32gui.GetDC(handle)
    source = win32ui.CreateDCFromHandle(dc)
    memory = source.CreateCompatibleDC()
    bitmap = win32ui.CreateBitmap()
    try:
        bitmap.CreateCompatibleBitmap(source, width, height)
        previous = memory.SelectObject(bitmap)
        # Ask the compositor to draw the client including accelerated child surfaces.
        printed = ctypes.windll.user32.PrintWindow(
            wintypes.HWND(handle), wintypes.HDC(memory.GetSafeHdc()), 3
        )
        memory.SelectObject(previous)
        if printed:
            image = Image.frombytes(
                "RGB", (width, height), bitmap.GetBitmapBits(True), "raw", "BGRX"
            )
            if painted(image):
                return image
    finally:
        memory.DeleteDC()
        win32gui.ReleaseDC(handle, dc)
        win32gui.DeleteObject(bitmap.GetHandle())
    image = ImageGrab.grab(window=handle).convert("RGB")
    if painted(image):
        return image
    # Some GPU windows compose only on the visible desktop. Only take a crop
    # when this foreground client occupies the whole sampled rectangle.
    if win32gui.GetForegroundWindow() != handle:
        win32gui.BringWindowToTop(handle)
        win32gui.SetForegroundWindow(handle)
        time.sleep(0.25)
    if win32gui.GetForegroundWindow() != handle:
        return image
    x, y = win32gui.ClientToScreen(handle, (0, 0))
    for dx in (1, width // 2, width - 2):
        for dy in (1, height // 2, height - 2):
            point_window = win32gui.WindowFromPoint((x + dx, y + dy))
            if win32gui.GetAncestor(point_window, 2) != handle:
                return image
    return ImageGrab.grab((x, y, x + width, y + height), all_screens=True).convert(
        "RGB"
    )


def painted(image):
    w, h = image.size
    middle = image.crop((w // 12, h // 8, w * 11 // 12, h * 7 // 8))
    return middle.getcolors(16) is None


def window_image(handle):
    if sys.platform == "win32":
        return windows_client_image(handle)
    if sys.platform != "linux":
        return ImageGrab.grab(window=handle).convert("RGB")
    # X11 compositors can return a black backing pixmap for a GPU surface.
    active = subprocess.run(["xdotool", "getactivewindow"], capture_output=True, text=True)
    if active.stdout.strip() != str(handle):
        subprocess.run(["xdotool", "windowactivate", "--sync", handle], check=True, timeout=5)
    return ImageGrab.grab(linux_window_bounds(handle)).convert("RGB")


def linux_window_bounds(handle):
    geometry = subprocess.check_output(
        ["xwininfo", "-id", handle], text=True, env={**os.environ, "LC_ALL": "C"}
    )

    def field(label):
        return int(re.search(rf"{label}:\s*(-?\d+)", geometry).group(1))

    from workspace_menu_replay import linux_client_insets

    x, y = field("Absolute upper-left X"), field("Absolute upper-left Y")
    left, right, top, bottom = linux_client_insets(handle)
    return (x + left, y + top, x + field("Width") - right, y + field("Height") - bottom)


def capture(command, target, interaction=None):
    proc = subprocess.Popen(command)
    last_error = None
    frames = 0
    try:
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                raise RuntimeError(
                    f"{command[0].name} exited with code {proc.returncode}"
                )
            try:
                for handle in windows_for_pid(proc.pid):
                    # A window can be replaced while the renderer starts.
                    time.sleep(1)
                    image = window_image(handle)
                    frames += 1
                    if painted(image):
                        image.save(target)
                        counts = None
                        if interaction:
                            # Keep independent evidence from the other app if UI input fails.
                            try:
                                counts = interaction(handle, proc.pid, target, window_image)
                            except Exception as error:
                                counts = {"error": f"{type(error).__name__}: {error}"}
                        return list(image.size), counts
                    image.save(target.with_name(f"{target.stem}-last-unpainted.png"))
            except (OSError, subprocess.SubprocessError) as error:
                last_error = error
            time.sleep(0.25)
        raise TimeoutError(
            f"No painted application window found for {command[0].name} ({frames} captured frames)"
        ) from last_error
    finally:
        if proc.poll() is None:
            if sys.platform == "win32":
                subprocess.run(
                    ["taskkill", "/PID", str(proc.pid), "/T", "/F"], check=False
                )
            else:
                proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--workspace-menu", action="store_true")
    fixture = parser.add_mutually_exclusive_group()
    fixture.add_argument("--workspace-selection", action="store_true",
                         help="Replay the selection and History UI in disposable repositories")
    fixture.add_argument("--index-edit", action="store_true",
                         help="Compare staged files using independent disposable repositories")
    fixture.add_argument("--commit-composer", action="store_true",
                         help="Compare drafting and committing in disposable repositories")
    fixture.add_argument("--partial-stage", action="store_true",
                         help="Compare hunk and line staging in disposable repositories")
    fixture.add_argument("--file-context", action="store_true",
                         help="Compare individual file actions in disposable repositories")
    fixture.add_argument("--gitignore-editor", action="store_true",
                         help="Compare editing ignore rules in disposable repositories")
    fixture.add_argument("--merge-conflict", action="store_true",
                         help="Compare resolving and aborting a merge in disposable repositories")
    fixture.add_argument("--finish-merge", action="store_true",
                         help="Compare completing a merge commit in disposable repositories")
    fixture.add_argument("--conflict-ai", action="store_true",
                         help="Compare conflict prompt review and explanation against a loopback provider")
    fixture.add_argument("--fetch-auth", action="store_true",
                         help="Compare Fetch credential cancellation and retry against a loopback remote")
    fixture.add_argument("--pull", action="store_true",
                         help="Compare Pull confirmation and integration against disposable remotes")
    fixture.add_argument("--push", action="store_true",
                         help="Compare Push confirmation, tags, and Force Push against disposable remotes")
    fixture.add_argument("--stash-save", action="store_true",
                         help="Compare saving staged, unstaged, and untracked work in disposable repositories")
    fixture.add_argument("--stash-detail", action="store_true",
                         help="Compare inspecting tracked, untracked, and large stash diffs")
    fixture.add_argument("--stash-actions", action="store_true",
                         help="Compare applying and deleting selected stash entries")
    fixture.add_argument("--commit-rewrite", action="store_true",
                         help="Compare History Cherry-pick and More actions Revert")
    args = parser.parse_args()
    args.output = args.output.resolve()
    uses_fixture = (args.workspace_selection or args.index_edit or args.commit_composer
                    or args.partial_stage or args.file_context or args.gitignore_editor
                    or args.merge_conflict or args.finish_merge or args.conflict_ai or args.fetch_auth
                    or args.pull or args.push or args.stash_save or args.stash_detail
                    or args.stash_actions or args.commit_rewrite)
    if uses_fixture and sys.platform == "linux":
        with tempfile.TemporaryDirectory(prefix="gitwave-selection-profile-") as temp:
            for kind in ("DATA", "CONFIG", "CACHE", "STATE"):
                os.environ[f"XDG_{kind}_HOME"] = str(Path(temp) / kind.lower())
            return capture_profiles(args, parser)
    if uses_fixture:
        runner_temp = os.environ.get("RUNNER_TEMP")
        hosted = os.environ.get("GITWAVE_REPLAY_RUNNER_KIND") == "github-hosted"
        if not (os.environ.get("GITHUB_ACTIONS") == "true" and hosted and runner_temp
                and args.output.resolve().is_relative_to(Path(runner_temp).resolve())):
            parser.error("Populated desktop replay requires a disposable GitHub-hosted macOS or Windows runner")
        from replay_display import prepare
        prepare()
    capture_profiles(args, parser)


def capture_profiles(args, parser):
    menu = None
    if args.workspace_menu:
        from workspace_menu_replay import replay
        menu = replay
    if sys.platform == "darwin":
        data_dir = Path.home() / "Library" / "Application Support"
    elif sys.platform == "win32":
        import ctypes

        ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
        data_dir = Path(os.environ["APPDATA"])
    elif sys.platform == "linux":
        data_dir = Path(
            os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share")
        )
    else:
        parser.error("Unsupported desktop platform")
    database = data_dir / "GitWave" / "state.db"
    if database.exists():
        parser.error(
            "The first-launch scenario requires a fresh test account with no GitWave state.db"
        )
    args.output.mkdir(parents=True, exist_ok=False)
    info = {
        "system": platform.platform(),
        "locale": locale.getlocale(),
        "baseline": "v0.12.2",
        "candidate": os.environ.get("GITHUB_SHA"),
    }
    report = args.output / "environment.json"

    def save():
        report.write_text(json.dumps(info, indent=2), encoding="utf-8")

    phase = "tauri"
    try:
        info["tauri_pixels"], info["tauri_menu"] = capture(
            [args.baseline.resolve()], args.output / "tauri.png", menu
        )
        save()
        phase = "database backup"
        backup = args.output.parent / "preview-first-launch.db"
        with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
            if db.execute("SELECT count(*) FROM workspaces").fetchone()[0] != 0:
                raise RuntimeError("Baseline created a nonempty Workspace")
            with backup.open("xb"):
                pass
            with closing(sqlite3.connect(backup)) as destination:
                db.backup(destination)
        phase = "gpui"
        info["gpui_pixels"], info["gpui_menu"] = capture(
            [args.candidate.resolve(), backup], args.output / "gpui.png", menu
        )
        if args.workspace_selection:
            from workspace_selection_replay import run
            phase = "workspace selection"

            def save_selection(result):
                info["selection"] = result
                save()

            run(args.baseline, args.candidate, database, args.output, capture, save_selection)
        if args.index_edit:
            from index_replay import run
            phase = "index edit"

            def save_index_edit(result):
                info["index_edit"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_index_edit)
        if args.commit_composer:
            from composer_replay import run
            phase = "commit composer"

            def save_composer(result):
                info["commit_composer"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_composer)
        if args.partial_stage:
            from partial_stage_replay import run
            phase = "partial stage"

            def save_partial(result):
                info["partial_stage"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_partial)
        if args.file_context:
            from file_context_replay import run
            phase = "file context"

            def save_context(result):
                info["file_context"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_context)
        if args.gitignore_editor:
            from gitignore_editor_replay import run
            phase = "gitignore editor"

            def save_gitignore(result):
                info["gitignore_editor"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_gitignore)
        if args.merge_conflict or args.finish_merge:
            from merge_conflict_replay import run
            phase = "finish merge" if args.finish_merge else "merge conflict"
            result_key = "finish_merge" if args.finish_merge else "merge_conflict"

            def save_conflict(result):
                info[result_key] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_conflict,
                finish_merge=args.finish_merge)
        if args.conflict_ai:
            from conflict_ai_replay import run
            phase = "conflict AI"

            def save_conflict_ai(result):
                info["conflict_ai"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_conflict_ai)
        if args.fetch_auth:
            from fetch_auth_replay import run
            phase = "fetch auth"

            def save_fetch_auth(result):
                info["fetch_auth"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_fetch_auth)
        if args.pull:
            from pull_replay import run
            phase = "pull"

            def save_pull(result):
                info["pull"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_pull)
        if args.push:
            from push_replay import run
            phase = "push"

            def save_push(result):
                info["push"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_push)
        if args.stash_save:
            from stash_save_replay import run
            phase = "stash save"

            def save_stash(result):
                info["stash_save"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_stash)
        if args.stash_detail:
            from stash_detail_replay import run
            phase = "stash detail"

            def save_stash_detail(result):
                info["stash_detail"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_stash_detail)
        if args.stash_actions:
            from stash_actions_replay import run
            phase = "stash actions"

            def save_stash_actions(result):
                info["stash_actions"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_stash_actions)
        if args.commit_rewrite:
            from commit_rewrite_replay import run
            phase = "commit rewrite"

            def save_rewrite(result):
                info["commit_rewrite"] = result
                save()

            run(args.baseline, args.candidate, database, backup, args.output, capture, save_rewrite)
    except Exception as error:
        info["failure"] = {"phase": phase, "error": f"{type(error).__name__}: {error}"}
        raise
    finally:
        save()
    for name in ("tauri_menu", "gpui_menu"):
        if info[name] and "error" in info[name]:
            raise RuntimeError(f"{name}: {info[name]['error']}")


if __name__ == "__main__":
    main()
