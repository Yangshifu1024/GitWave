"""Exercise the release and preview against the same four disposable Git repositories."""

import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from functools import partial
from pathlib import Path

from PIL import ImageStat

from history_replay import atlas_state, navigate as navigate_history
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, menu_text, ocr_text, workbench_crop,
)


def seed_catalog(database, root, *, merge_conflict=False, workspace_settings=None):
    git_env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
    git_env.update(
        GIT_CONFIG_NOSYSTEM="1",
        GIT_CONFIG_GLOBAL=os.devnull,
        GIT_AUTHOR_DATE="2024-03-01T12:00:00Z",
        GIT_COMMITTER_DATE="2024-03-01T12:00:00Z",
    )
    # The caller has just created this empty database in the disposable account.
    # Open only an existing database, and recheck emptiness within the write transaction.
    with closing(sqlite3.connect(database.as_uri() + "?mode=rw", uri=True)) as db, db:
        db.execute("BEGIN IMMEDIATE")
        if any(db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
               for table in ("workspaces", "repos")):
            raise RuntimeError("The selection fixture requires the newly created empty catalog")
        # The shared fixture atomically claims a new directory.
        command = ["node", Path(__file__).with_name("fixture.mjs"), root]
        if merge_conflict:
            command.append("--merge-conflict")
        subprocess.run(command, check=True, env=git_env)
        for index, (workspace, names) in enumerate(
            (("GPUI Replay", ("Atlas", "Beacon")), ("Observatory", ("Aurora", "Comet")))
        ):
            settings = {"prompt_templates": {}}
            if index == 0 and workspace_settings:
                settings.update(workspace_settings)
            db.execute(
                "INSERT INTO workspaces (id,name,last_active_repo_id,created_at,updated_at,settings_json) "
                "VALUES (?,?,?,?,?,?)",
                (workspace, workspace, names[-1], 2 - index, 2 - index,
                 json.dumps(settings)),
            )
            for position, name in enumerate(names):
                path = root / name
                if workspace == "Observatory":
                    subprocess.run(
                        ["git", "init", "--quiet", "--initial-branch=main", path],
                        check=True, env=git_env,
                    )
                    (path / "status.txt").write_text(name + "\n", encoding="utf-8")
                    subprocess.run(["git", "-C", path, "add", "status.txt"], check=True, env=git_env)
                    subprocess.run(
                        ["git", "-C", path, "-c", "user.name=GitWave Replay",
                         "-c", "user.email=replay@example.invalid", "-c", "commit.gpgsign=false",
                         "commit", "--quiet", "-m", f"{name} ready"],
                        check=True, env=git_env,
                    )
                db.execute(
                    "INSERT INTO repos (id,workspace_id,path,nickname,added_at,position) "
                    "VALUES (?,?,?,?,?,?)", (name, workspace, str(path), name, position + 1, position),
                )
    copy = root / "selection-preview.db"
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
        with closing(sqlite3.connect(copy)) as destination:
            db.backup(destination)
    return copy


def portion(left, top, right, bottom):
    def crop(image):
        w, h = image.size
        return image.crop((int(left * w), int(top * h), int(right * w), int(bottom * h)))
    return crop


def mac_ax_attribute(element, name):
    import ApplicationServices as ax

    error, value = ax.AXUIElementCopyAttributeValue(element, name, None)
    return value if error == 0 else None


def mac_window_nodes(app):
    window = mac_ax_attribute(app, "AXFocusedWindow")
    pending = [window] if window is not None else []
    while pending:
        element = pending.pop()
        yield element
        pending.extend(mac_ax_attribute(element, "AXChildren") or [])


def mac_focus(pid, control=None):
    import ApplicationServices as ax

    app = ax.AXUIElementCreateApplication(pid)
    info = {}
    if control:
        # Walking the content view activates the GPUI accessibility tree.
        # Query the actual control as well as AppKit's app-level focused element.
        deadline = time.monotonic() + 3
        while True:
            matches = []
            count = 0
            for node in mac_window_nodes(app):
                count += 1
                role = mac_ax_attribute(node, "AXRole")
                if role not in ("AXButton", "AXGroup"):
                    continue
                name = mac_ax_attribute(node, "AXTitle") or mac_ax_attribute(node, "AXDescription")
                if name == control:
                    focused = mac_ax_attribute(node, "AXFocused")
                    matches.append({"role": str(role), "focused": None if focused is None else bool(focused)})
            if matches or time.monotonic() >= deadline:
                break
            time.sleep(0.2)
        info.update(control=control, matches=matches, node_count=count)
    element = mac_ax_attribute(app, "AXFocusedUIElement")
    if element is not None:
        info.update({key: str(value) for key in ("AXRole", "AXTitle", "AXDescription")
                     if (value := mac_ax_attribute(element, key))})
    return info


def press_mac_footer(pid):
    press_mac_button(pid, "Operation history")


def press_mac_button(pid, label):
    import ApplicationServices as ax

    app = ax.AXUIElementCreateApplication(pid)
    from Foundation import NSDate, NSRunLoop
    deadline = time.monotonic() + 5
    counts = []
    while True:
        buttons = []
        count = 0
        for element in mac_window_nodes(app):
            count += 1
            if mac_ax_attribute(element, "AXRole") == "AXButton":
                labels = [mac_ax_attribute(element, name) for name in ("AXTitle", "AXDescription")]
                buttons.extend(str(value) for value in labels if value)
                if label in labels:
                    if ax.AXUIElementPerformAction(element, "AXPress") == 0:
                        return
                    raise RuntimeError(f"The {label} button rejected AXPress")
        counts.append(count)
        if time.monotonic() >= deadline:
            raise RuntimeError(f"{label} missing from AX tree: nodes={counts}, buttons={buttons}")
        # GPUI returns a placeholder tree for the first accessibility request
        # and publishes the controls on a later frame.
        NSRunLoop.currentRunLoop().runUntilDate_(NSDate.dateWithTimeIntervalSinceNow_(0.2))


def switch_workspaces(handle, pid, target, capture, seen):
    baseline = target.stem == "tauri"
    click, press, move = controls(handle, pid, baseline)

    def wait_for(name, samples, frame_matches=None, forbidden=(), one_of=(), accept_text=None):
        deadline = time.monotonic() + 22
        while True:
            frame = capture(handle)
            try:
                observed = [" ".join(menu_text(region(frame))["text"].split()) for region, _ in samples]
            except Exception:
                frame.save(target.with_name(f"{target.stem}-{name}-failure.png"))
                raise
            if all(
                all(word in actual for word in expected)
                for (_, expected), actual in zip(samples, observed)
            ) and (not one_of or any(word in observed[0] for word in one_of)) and not any(
                word in actual for word in forbidden for actual in observed
            ) and (
                frame_matches is None or frame_matches(frame)
            ) and (accept_text is None or accept_text(observed)):
                break
            if time.monotonic() >= deadline:
                frame.save(target.with_name(f"{target.stem}-{name}-failure.png"))
                raise RuntimeError(f"{name}: expected {[s[1] for s in samples]}, saw {observed}")
            time.sleep(0.3)
        frame.save(target.with_name(f"{target.stem}-{name}.png"))
        seen[name] = observed
        return frame

    # Keep black window shadows outside OCR's grayscale range on macOS.
    mac_width = mac_window_width(handle)
    scale = client_scale(handle)
    if sys.platform == "win32":
        import win32gui
        _, _, client_width, _ = win32gui.GetClientRect(handle)

    def toolbar(frame):
        if mac_width:
            return menu_region(frame, baseline, mac_width, toolbar=True)
        if baseline:
            left = 287 if sys.platform == "linux" else 280
            bounds = (left + 24, 5, left + 120, 33)
        else:
            # The File menu precedes the selector on Linux and Windows.
            bounds = (32, 5, 160, 33)
        return frame.crop(tuple(round(v * scale) for v in bounds))

    def popup(frame):
        return menu_region(frame, baseline, mac_width, rows=2)

    history = portion(0.16, 0.10, 0.98, 0.38)
    wait_for("unselected", [(portion(0.30, 0.35, 0.91, 0.7), ("select a workspace",))])
    for name, letter, workspace, commit in (
        ("replay", "g", "gpui replay", "beacon ready"),
        ("observatory", "o", "observatory", "comet ready"),
        ("return", "g", "gpui replay", "beacon ready"),
    ):
        try:
            click()
            # Both names in the popup distinguish it from the closed trigger.
            wait_for(name + "-menu", [(popup, ("gpui replay", "observatory"))])
            press(letter)
            press("enter")
        except Exception:
            capture(handle).save(target.with_name(f"{target.stem}-{name}-input-failure.png"))
            raise
        if (sys.platform == "win32" and baseline and workspace == "observatory"
                and client_width / scale <= 1028):
            # In the 1028px release window the adjacent Files icon overlaps the
            # final letter. Verify the unobscured glyphs, full popup label above,
            # and independent commit subject rather than guessing the last glyph.
            def visible_name(frame):
                return frame.crop(tuple(round(v * scale) for v in (306, 11, 371, 32)))

            wait_for(name, [(visible_name, ("observator",)), (history, (commit,))])
        else:
            wait_for(name, [(toolbar, (workspace,)), (history, (commit,))])
    content_crop = partial(workbench_crop, baseline=baseline, mac_width=mac_width, scale=scale)

    def health_panel(frame):
        return content_crop(frame, (10, 194, 215, 330))

    try:
        click("health")
        expanded = wait_for("health-open", [(health_panel, (
            "unpushed", "no upstream", "conflict residue", "none", "dirty files",
            "stale branches", "30 days", "large files", "mb", "branches / tags",
        ))])
        panel = health_panel(expanded)
        factor = panel.width / 205
        rows = (
            ("unpushed", 4, "no upstream"), ("residue", 26, "none"), ("dirty", 48, "0"),
            ("stale", 70, "none (30 days)"), ("large", 92, "none (>1 mb)"),
            ("refs", 114, "1/0"),
        )
        for name, top, expected in rows:
            # Read each value in its own row. A zero in another metric cannot
            # satisfy the dirty count, nor can another row supply "none".
            numeric = name in ("dirty", "refs")
            bounds = (142 if numeric else 100, top, 203, top + 22)
            cell = panel.crop(tuple(round(v * factor) for v in bounds))
            value = ocr_text(cell, 13 if name == "dirty" else 7, "0123456789/" if numeric else None)
            seen["health-" + name] = value
            if value.replace(" ", "") != expected.replace(" ", ""):
                raise RuntimeError(f"{name}: expected {expected!r}, saw {value!r}")
        press("space")
        wait_for("health-closed", [(health_panel, ()), (history, ("beacon ready",))],
                 forbidden=("no upstream", "dirty files", "stale branches"))
    except Exception as error:
        # The footer can still be exercised independently with the sidebar open.
        seen["health-error"] = f"{type(error).__name__}: {error}"
        capture(handle).save(target.with_name(f"{target.stem}-health-failure.png"))
    modal = portion(0.14, 0.40, 0.86, 0.57)
    opened = [(modal, ("operation history", "no operations in this session"))]
    closed = [(modal, ()), (history, ("beacon ready",))]
    # The commit row remains readable behind the preview overlay. Independently
    # sample the idle inspector background outside the dialog to confirm dismissal.
    background = portion(0.86, 0.64, 0.89, 0.67)

    def shade(frame):
        return ImageStat.Stat(background(frame).convert("L")).median[0]

    idle_shade = shade(capture(handle))

    def dismissed(frame):
        return abs(shade(frame) - idle_shade) <= 2

    def dimmed(frame):
        return shade(frame) < idle_shade - 20

    shades = {"idle": idle_shade}
    seen["log-background"] = shades

    def log_state(name, is_open):
        frame = wait_for(name, opened, dimmed) if is_open else wait_for(
            name, closed, dismissed, forbidden=("operation history", "no operations")
        )
        shades[name] = shade(frame)

    try:
        click("footer")
        entry = "mouse"
        if sys.platform == "darwin":
            time.sleep(0.8)
            if dismissed(capture(handle)):
                # Preserve the mouse result separately. AXPress targets the same
                # visible button and allows the keyboard scenario to proceed.
                capture(handle).save(target.with_name(f"{target.stem}-log-mouse-missed.png"))
                press_mac_footer(pid)
                entry = "AXPress after mouse"
        seen["log-entry"] = entry
        log_state("log-open", True)
        press("enter")
        # The unchanged-state check must outlast the exit animation.
        time.sleep(0.6)
        log_state("log-root-enter", True)
        if sys.platform == "darwin":
            seen["log-focus"] = {"before-tab": mac_focus(pid, "Operation history")}
        press("tab")
        if sys.platform == "darwin":
            capture(handle).save(target.with_name(f"{target.stem}-log-after-tab.png"))
            seen["log-focus"]["after-tab"] = mac_focus(pid, "Close")
        press("enter")
        if sys.platform == "darwin":
            seen["log-focus"]["after-enter"] = mac_focus(pid, "Operation history")
        log_state("log-close-enter", False)
        press("space")
        log_state("log-reopen", True)
        press("escape")
        log_state("log-escape", False)
        press("space")
        log_state("log-after-escape-reopen", True)
        press("escape")
        log_state("log-final", False)
    except Exception:
        capture(handle).save(target.with_name(f"{target.stem}-log-failure.png"))
        if sys.platform == "darwin":
            # Distinguish an unrouted Tab from a window ignoring keyboard input.
            # Preserve the original failure even if this diagnostic succeeds.
            try:
                press("escape")
                time.sleep(0.7)
                frame = capture(handle)
                frame.save(target.with_name(f"{target.stem}-log-escape-after-failure.png"))
                seen["log-escape-after-failure"] = {
                    "background": shade(frame), "focus": mac_focus(pid),
                    "center": menu_text(modal(frame))["text"],
                }
            except Exception as probe_error:
                seen["log-escape-after-failure"] = {"error": str(probe_error)}
        raise

    navigate_history(click, press, move, wait_for, content_crop, seen)
    if entry != "mouse":
        raise RuntimeError("Operation history required an accessibility action after the mouse click")
    if "health-error" in seen:
        raise RuntimeError(seen["health-error"])
    return seen


def catalog_digests(path):
    # The logical snapshot includes committed WAL pages, even before a checkpoint.
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        logical = "\n".join(db.iterdump()).encode("utf-8")
    return {"main_file": hashlib.sha256(path.read_bytes()).hexdigest(),
            "visible_contents": hashlib.sha256(logical).hexdigest()}


def run_isolated(baseline, candidate, database, backup, output, capture, save, *,
                 scenario, replay, completed="operation_history", merge_conflict=False,
                 workspace_settings=None):
    directory = output / scenario
    directory.mkdir()
    original = seed_catalog(database, output.parent / f"tauri-{scenario}-repos",
                            merge_conflict=merge_conflict, workspace_settings=workspace_settings)
    preview = seed_catalog(backup, output.parent / f"gpui-{scenario}-repos",
                           merge_conflict=merge_conflict, workspace_settings=workspace_settings)
    before = catalog_digests(preview)
    result = {}
    for app, command, catalog in (
        ("tauri", [baseline.resolve()], original),
        ("gpui", [candidate.resolve(), preview], preview),
    ):
        result[app] = {}
        interaction = partial(replay, atlas=catalog.parent / "Atlas", result=result[app])
        try:
            _, outcome = capture(command, directory / f"{app}.png", interaction)
            result[app].update(outcome)
            if "error" not in outcome and completed not in result[app]:
                raise RuntimeError(f"Replay ended before verifying {completed}")
        except Exception as error:
            result[app]["error"] = f"{type(error).__name__}: {error}"
        save(result)
    result["preview_catalog_unchanged"] = before == catalog_digests(preview)
    save(result)
    if not result["preview_catalog_unchanged"]:
        raise RuntimeError("Preview modified the supplied workspace catalog")
    errors = [f"{app} {scenario}: {result[app]['error']}"
              for app in ("tauri", "gpui") if "error" in result[app]]
    if errors:
        raise RuntimeError("\n".join(errors))
    return result

def run(baseline, candidate, database, output, capture, save):
    directory = output / "selection"
    directory.mkdir(exist_ok=False)
    copy = seed_catalog(database, output.parent / "workspace-selection-repos")
    before = catalog_digests(copy)
    atlas = copy.parent / "Atlas"
    original_atlas = atlas_state(atlas)
    if original_atlas["count"] != 315:
        raise RuntimeError("The Atlas fixture must cross the 300-commit page boundary")
    result = {"atlas_digests": {"before": original_atlas}}
    save(result)
    for app, command in (("tauri", [baseline.resolve()]), ("gpui", [candidate.resolve(), copy])):
        result[app] = {}
        if app == "gpui" and "atlas-error" in result["tauri"]:
            result[app]["atlas-precondition"] = "Baseline did not preserve the reference Atlas snapshot"
        replay = partial(switch_workspaces, seen=result[app])
        try:
            _, outcome = capture(command, directory / f"{app}.png", replay)
            result[app].update(outcome)
            if "error" not in outcome and not {"log-final", "atlas-home"} <= result[app].keys():
                raise RuntimeError("Desktop replay ended before completing modal and History navigation")
        except Exception as error:
            result[app]["error"] = f"{type(error).__name__}: {error}"
        save(result)
        try:
            actual = atlas_state(atlas)
            result["atlas_digests"][app] = actual
            if actual != original_atlas:
                result[app]["atlas-error"] = "History replay changed Atlas"
        except (OSError, subprocess.SubprocessError) as error:
            result[app]["atlas-error"] = f"Could not verify Atlas after {app}: {error}"
        save(result)
    after = catalog_digests(copy)
    result["catalog_digests"] = {"before": before, "after": after}
    result["preview_catalog_unchanged"] = before == after
    save(result)
    if before != after:
        raise RuntimeError("Preview modified the supplied workspace catalog")
    errors = []
    for name in ("tauri", "gpui"):
        if "atlas-error" in result[name]:
            errors.append(f"{name}: {result[name]['atlas-error']}")
        if "error" in result[name]:
            errors.append(f"{name} selection: {result[name]['error']}")
    if errors:
        raise RuntimeError("\n".join(errors))
