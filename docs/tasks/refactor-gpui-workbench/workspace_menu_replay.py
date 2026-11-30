"""Replay the empty workspace selector in the visible release and preview windows."""

import io
import os
import re
import subprocess
import sys
import time
from functools import partial
from pathlib import Path

from PIL import ImageChops, ImageOps


def linux_client_insets(handle):
    """GTK frame extents include the shadow outside the app's content."""
    result = subprocess.run(
        ["xprop", "-id", handle, "_GTK_FRAME_EXTENTS"], capture_output=True, text=True,
    )
    values = re.search(r"=\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+)", result.stdout)
    return tuple(map(int, values.groups())) if values else (0, 0, 0, 0)


def controls(handle, pid, baseline, *, footer_x=100):
    # Positions inside the workbench, in logical pixels before the OS title bar.
    workbench_points = {
        "health": (65, 182), "atlas": (32, 55), "history": (355, 122),
        "history-toolbar": (600, 92),
    }

    def coordinates(target, default):
        return target if isinstance(target, tuple) else workbench_points.get(target, default)

    if sys.platform == "linux":
        def check_focus():
            active = subprocess.check_output(["xdotool", "getactivewindow"], text=True).strip()
            if active != str(handle):
                raise RuntimeError("The replay window lost keyboard focus")

        def point_at(target="workspace", *, activate, shift=False, right=False):
            x, y = coordinates(target, (345 if baseline else 65, 20))
            left, _, top, bottom = linux_client_insets(handle)
            x, y = x + left, y + top
            if target == "footer":
                geometry = subprocess.check_output(
                    ["xdotool", "getwindowgeometry", "--shell", handle], text=True
                )
                x, y = footer_x + left, int(re.search(r"^HEIGHT=(\d+)$", geometry, re.M)[1]) - bottom - 16
            subprocess.run(
                ["xdotool", "mousemove", "--window", handle, str(x), str(y)],
                check=True,
            )
            time.sleep(0.25)
            check_focus()
            if activate:
                if shift:
                    subprocess.run(["xdotool", "keydown", "Shift_L"], check=True)
                try:
                    subprocess.run(["xdotool", "click", "3" if right else "1"], check=True)
                finally:
                    if shift:
                        subprocess.run(["xdotool", "keyup", "Shift_L"], check=True)

        def press(key):
            name = {"enter": "Return", "escape": "Escape", "down": "Down", "g": "g", "o": "o",
                    "tab": "Tab", "space": "space", "home": "Home", "end": "End",
                    "pageup": "Prior", "pagedown": "Next", "paste": "Control_L+v",
                    "select-all": "Control_L+a",
                    "submit": "Control_L+Return", "submit-shift": "Control_L+Shift_L+Return"}[key]
            check_focus()
            subprocess.run(["xdotool", "key", name], check=True)

    elif sys.platform == "win32":
        import ctypes
        import win32api
        import win32con
        import win32gui

        def point_at(target="workspace", *, activate, shift=False, right=False):
            if activate and win32gui.GetForegroundWindow() != handle:
                win32gui.SetForegroundWindow(handle)
            scale = ctypes.windll.user32.GetDpiForWindow(handle) / 96
            x, y = coordinates(target, (345 if baseline else 65, 20))
            pos = (round(x * scale), round(y * scale))
            if target == "footer":
                pos = (round(footer_x * scale), win32gui.GetClientRect(handle)[3] - round(16 * scale))
            x, y = win32gui.ClientToScreen(handle, pos)
            def unobstructed():
                hit = win32gui.WindowFromPoint((x, y))
                return hit and win32gui.GetAncestor(hit, 2) == handle

            if target == "footer" and not unobstructed():
                # Minimum client height can exceed a hosted VM's work area.
                # Keep the client size and move only this disposable test window.
                left, top, _, _ = win32gui.GetWindowRect(handle)
                monitor = win32api.MonitorFromWindow(handle, win32con.MONITOR_DEFAULTTONEAREST)
                work = win32api.GetMonitorInfo(monitor)["Work"]
                win32gui.SetWindowPos(handle, 0, left, top + min(0, work[3] - 64 - y), 0, 0,
                                      win32con.SWP_NOSIZE | win32con.SWP_NOZORDER | win32con.SWP_NOACTIVATE)
                time.sleep(0.3)
                x, y = win32gui.ClientToScreen(handle, pos)
            if not unobstructed():
                raise RuntimeError(f"The target control at {(x, y)} is covered")
            win32api.SetCursorPos((x, y))
            if activate:
                if shift:
                    win32api.keybd_event(win32con.VK_SHIFT, 0, 0, 0)
                try:
                    down, up = ((win32con.MOUSEEVENTF_RIGHTDOWN, win32con.MOUSEEVENTF_RIGHTUP)
                                if right else (win32con.MOUSEEVENTF_LEFTDOWN, win32con.MOUSEEVENTF_LEFTUP))
                    win32api.mouse_event(down, 0, 0)
                    win32api.mouse_event(up, 0, 0)
                finally:
                    if shift:
                        win32api.keybd_event(win32con.VK_SHIFT, 0, win32con.KEYEVENTF_KEYUP, 0)

        def press(key):
            if win32gui.GetForegroundWindow() != handle:
                raise RuntimeError("Workspace menu lost its foreground window")
            code = {
                "enter": win32con.VK_RETURN,
                "escape": win32con.VK_ESCAPE,
                "down": win32con.VK_DOWN, "g": ord("G"), "o": ord("O"),
                "tab": win32con.VK_TAB, "space": win32con.VK_SPACE,
                "home": win32con.VK_HOME, "end": win32con.VK_END,
                "pageup": win32con.VK_PRIOR, "pagedown": win32con.VK_NEXT,
                "paste": ord("V"), "select-all": ord("A"),
                "submit": win32con.VK_RETURN, "submit-shift": win32con.VK_RETURN,
            }[key]
            flags = win32con.KEYEVENTF_EXTENDEDKEY if key in ("home", "end", "down", "pageup", "pagedown") else 0
            modifiers = {
                "paste": (win32con.VK_CONTROL,), "submit": (win32con.VK_CONTROL,),
                "select-all": (win32con.VK_CONTROL,),
                "submit-shift": (win32con.VK_CONTROL, win32con.VK_SHIFT),
            }.get(key, ())
            for modifier in modifiers:
                win32api.keybd_event(modifier, 0, 0, 0)
            try:
                win32api.keybd_event(code, 0, flags, 0)
                win32api.keybd_event(code, 0, flags | win32con.KEYEVENTF_KEYUP, 0)
            finally:
                for modifier in reversed(modifiers):
                    win32api.keybd_event(modifier, 0, win32con.KEYEVENTF_KEYUP, 0)

    else:
        import Quartz
        from AppKit import NSRunningApplication, NSApplicationActivateIgnoringOtherApps, NSWorkspace

        from Foundation import NSDate, NSRunLoop

        def pump(seconds):
            # NSRunningApplication's activity state updates between run loop turns.
            NSRunLoop.currentRunLoop().runUntilDate_(NSDate.dateWithTimeIntervalSinceNow_(seconds))

        def front_pid():
            app = NSWorkspace.sharedWorkspace().frontmostApplication()
            return app.processIdentifier() if app else None

        app = NSRunningApplication.runningApplicationWithProcessIdentifier_(pid)
        activated = app.activateWithOptions_(NSApplicationActivateIgnoringOtherApps)
        deadline = time.monotonic() + 3
        while front_pid() != pid and time.monotonic() < deadline:
            pump(0.1)
        pump(0.5)

        def input_diagnostics():
            return (f"target={pid}, front={front_pid()}, activated={activated}, "
                    f"post_event_access={Quartz.CGPreflightPostEventAccess()}")

        def visible_at(point):
            # A foreground click can also activate this window. Verify the actual
            # visible target at that point before posting it to the system stream.
            visible = Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionOnScreenOnly, 0)
            for entry in visible:
                bounds = entry["kCGWindowBounds"]
                if (entry["kCGWindowLayer"] == 0
                    and bounds["X"] <= point[0] < bounds["X"] + bounds["Width"]
                    and bounds["Y"] <= point[1] < bounds["Y"] + bounds["Height"]):
                    return entry["kCGWindowNumber"] == handle
            return False

        def point_at(target="workspace", *, activate, shift=False, right=False):
            entries = Quartz.CGWindowListCopyWindowInfo(
                Quartz.kCGWindowListOptionIncludingWindow, handle
            )
            bounds = entries[0]["kCGWindowBounds"]
            if target == "footer":
                point = (bounds["X"] + footer_x, bounds["Y"] + bounds["Height"] - 16)
            elif isinstance(target, tuple) or target in workbench_points:
                x, y = coordinates(target, (0, 0))
                point = (bounds["X"] + x, bounds["Y"] + y)
            else:
                point = (bounds["X"] + (120 if baseline else 130), bounds["Y"] + 18)
            if target == "footer":
                display = Quartz.CGDisplayBounds(Quartz.CGMainDisplayID())
                print(f"Footer point={point}, window={dict(bounds)}, display={display}", flush=True)
            if not visible_at(point):
                raise RuntimeError(f"Another window covers the target control: {input_diagnostics()}")
            Quartz.CGWarpMouseCursorPosition(point)
            source = Quartz.CGEventSourceCreate(Quartz.kCGEventSourceStateHIDSystemState)
            number = time.monotonic_ns() & 0x7fffffff
            event_types = [Quartz.kCGEventMouseMoved]
            button = Quartz.kCGMouseButtonRight if right else Quartz.kCGMouseButtonLeft
            if activate:
                event_types.extend((Quartz.kCGEventRightMouseDown, Quartz.kCGEventRightMouseUp)
                                   if right else (Quartz.kCGEventLeftMouseDown, Quartz.kCGEventLeftMouseUp))
            for event_type in event_types:
                event = Quartz.CGEventCreateMouseEvent(source, event_type, point, button)
                if event_type != Quartz.kCGEventMouseMoved:
                    Quartz.CGEventSetFlags(event, Quartz.kCGEventFlagMaskShift if shift else 0)
                    Quartz.CGEventSetIntegerValueField(event, Quartz.kCGMouseEventNumber, number)
                    Quartz.CGEventSetIntegerValueField(event, Quartz.kCGMouseEventClickState, 1)
                Quartz.CGEventPost(Quartz.kCGHIDEventTap, event)
                pump(0.3 if event_type == Quartz.kCGEventMouseMoved else 0.1)

        def press(key):
            pump(0.1)
            if front_pid() != pid:
                raise RuntimeError(f"Cannot type into the target window: {input_diagnostics()}")
            code = {"enter": 36, "escape": 53, "down": 125, "g": 5, "o": 31,
                    "tab": 48, "space": 49, "home": 115, "end": 119, "pageup": 116, "pagedown": 121,
                    "paste": 9, "select-all": 0, "submit": 36, "submit-shift": 36}[key]
            event_flags = Quartz.kCGEventFlagMaskCommand if key in ("paste", "select-all", "submit", "submit-shift") else 0
            if key == "submit-shift":
                event_flags |= Quartz.kCGEventFlagMaskShift
            for down in (True, False):
                event = Quartz.CGEventCreateKeyboardEvent(None, code, down)
                # A new null-source event can inherit unrelated host modifiers.
                flags = Quartz.CGEventGetFlags(event)
                if down and key in ("tab", "enter", "escape", "space"):
                    print(f"Quartz replay {key}: initial flags={flags:#x}", flush=True)
                Quartz.CGEventSetFlags(event, event_flags)
                Quartz.CGEventPost(Quartz.kCGHIDEventTap, event)
                pump(0.06)

    return partial(point_at, activate=True), press, partial(point_at, activate=False)


def type_text(value, press):
    # Only used in isolated replay profiles, with known fixture messages.
    if sys.platform == "linux":
        subprocess.run(["xdotool", "type", "--clearmodifiers", "--delay", "22", value], check=True)
        return
    if sys.platform == "win32":
        import win32clipboard
        win32clipboard.OpenClipboard()
        try:
            win32clipboard.EmptyClipboard()
            win32clipboard.SetClipboardText(value, win32clipboard.CF_UNICODETEXT)
        finally:
            win32clipboard.CloseClipboard()
    else:
        from AppKit import NSPasteboard, NSPasteboardTypeString
        board = NSPasteboard.generalPasteboard()
        board.clearContents()
        if not board.setString_forType_(value, NSPasteboardTypeString):
            raise RuntimeError("The replay could not set its fixture message")
    press("paste")


def mac_window_width(handle):
    if sys.platform != "darwin":
        return None
    import Quartz
    entries = Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionIncludingWindow, handle)
    return entries[0]["kCGWindowBounds"]["Width"]


def client_scale(handle):
    if sys.platform == "win32":
        import ctypes
        return ctypes.windll.user32.GetDpiForWindow(handle) / 96
    return 1


def workbench_crop(frame, bounds, *, baseline, mac_width, scale):
    x, y = 0, 0
    if mac_width:
        x, y, right, _ = frame.convert("L").point(lambda value: 255 if value > 144 else 0).getbbox()
        scale = (right - x) / mac_width
    return frame.crop(tuple(origin + round(value * scale)
                            for origin, value in zip((x, y, x, y), bounds)))


def status_region(frame, *, mac_width, scale):
    left, bottom = 0, frame.height
    if mac_width:
        box = frame.convert("L").point(lambda value: 255 if value > 144 else 0).getbbox()
        if not box:
            return None
        left, _, right, bottom = box
        scale = (right - left) / mac_width
    return frame.crop((left, bottom - round(40 * scale), left + round(495 * scale), bottom))


def menu_region(image, baseline, mac_window_width=None, toolbar=False, rows=1):
    # macOS captures include a black shadow margin. Excluding it also allows OCR
    # to recover light gray disabled text. Locate the actual window on every frame.
    if mac_window_width:
        bounds = image.convert("L").point(lambda level: 255 if level > 144 else 0).getbbox()
        if bounds:
            x, y, right, _ = bounds
            scale = (right - x) / mac_window_width
            left = 78
            top = 0
            offsets = ((left, top, left + 145, top + 37) if toolbar
                       else (left + 5, top + 44, left + 195, top + 119 + (rows - 1) * 38))
            return image.crop(tuple(round(origin + v * scale)
                                for origin, v in zip((x, y, x, y), offsets)))
    w, h = image.size
    if baseline and sys.platform != "darwin":
        return image.crop((w // 5, 0, w * 3 // 5, h // 4))
    return image.crop((0, 0, w * 2 // 5, h // 4))


def ocr_text(image, mode=11, whitelist=None, *, table=False):
    crop = image.convert("L")
    scale = 4 if whitelist else 3
    crop = ImageOps.autocontrast(crop.resize((crop.width * scale, crop.height * scale)))
    encoded = io.BytesIO()
    crop.save(encoded, format="PNG")
    command = ["tesseract", "stdin", "stdout", "-l", "eng", "--psm", str(mode)]
    if whitelist:
        command += ["-c", f"tessedit_char_whitelist={whitelist}"]
    if table:
        command.append("tsv")
    result = subprocess.run(
        command,
        input=encoded.getvalue(), capture_output=True, check=True, timeout=30,
        env={**os.environ, "OMP_THREAD_LIMIT": "1"},
    )
    return result.stdout.decode("utf-8").strip().lower()


def menu_text(image):
    words = ocr_text(image)
    empty_row = re.search(r"\bno\s+workspaces\b", words)
    heading = empty_row and "workspaces" in words[:empty_row.start()]
    return {"text": words.strip(), "empty_row": bool(empty_row), "heading": bool(heading)}


def distance(before, after):
    if before.size != after.size:
        raise RuntimeError("Window size changed during menu replay")
    # Restrict the comparison to the toolbar and menu area. Ignore minor changes
    # in text antialiasing and record the actual frame for separate visual review.
    width, height = before.size
    area = (0, 0, width * 2 // 3, height // 3)
    diff = ImageChops.difference(before.crop(area), after.crop(area)).convert("L")
    return sum(diff.histogram()[4:])


def replay(handle, pid, target: Path, capture):
    baseline = target.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    mac_width = mac_window_width(handle)

    def record(state, want_open):
        deadline = time.monotonic() + 10
        while True:
            time.sleep(0.3)
            frame = capture(handle)
            labels = menu_text(menu_region(frame, baseline, mac_width))
            if labels["empty_row"] == want_open and (not want_open or labels["heading"]):
                break
            if time.monotonic() >= deadline:
                break
        frame.save(target.with_name(f"{target.stem}-menu-{state}.png"))
        return frame, labels

    # Wait for the populated toolbar before sending the first click. The first
    # painted frame can precede event-handler installation in the stable app.
    deadline = time.monotonic() + 15
    while True:
        first = capture(handle)
        if "workspaces" in menu_text(menu_region(first, baseline, mac_width, toolbar=True))["text"]:
            break
        if time.monotonic() >= deadline:
            raise RuntimeError("Workspaces trigger not found on the initial toolbar")
        time.sleep(0.25)
    labels = {}
    click()
    opened, labels["mouse"] = record("mouse", True)
    if not labels["mouse"]["empty_row"]:
        # A compositor can consume the first click while activating the window.
        click()
        opened, labels["mouse"] = record("mouse", True)
    press("escape")
    closed, labels["dismissed"] = record("dismissed", False)
    press("enter")
    keyboard, labels["keyboard"] = record("keyboard", True)
    press("down")
    press("enter")
    disabled, labels["disabled"] = record("disabled", True)
    counts = {
        "mouse_open": distance(first, opened),
        "escape": distance(opened, closed),
        "enter_reopen": distance(closed, keyboard),
        "closed_vs_initial": distance(first, closed),
        "keyboard_vs_mouse": distance(opened, keyboard),
        "disabled_activation": distance(keyboard, disabled),
    }
    changed = min(counts[key] for key in ("mouse_open", "escape", "enter_reopen"))
    residual = max(counts[key] for key in ("closed_vs_initial", "keyboard_vs_mouse", "disabled_activation"))
    if changed < 800 or residual >= changed / 2:
        raise RuntimeError(f"Empty menu state transitions differ: {counts}")
    if labels["dismissed"]["empty_row"] or not all(
        labels[name]["heading"] and labels[name]["empty_row"] for name in ("mouse", "keyboard", "disabled")
    ):
        raise RuntimeError(f"Workspace menu labels differ: {labels}")
    return {"changed_pixels": counts, "labels": labels}
