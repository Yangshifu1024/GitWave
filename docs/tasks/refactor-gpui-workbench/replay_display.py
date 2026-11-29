"""Choose a supported desktop mode for the one-use hosted interaction runner."""

import sys
import time


def fits(width, height):
    # GitWave's default 1200x800 client needs room for system chrome too.
    return width >= 1280 and height >= 900


def macos():
    import Quartz as q

    display = q.CGMainDisplayID()
    current = q.CGDisplayCopyDisplayMode(display)
    def dimensions(mode):
        return q.CGDisplayModeGetWidth(mode), q.CGDisplayModeGetHeight(mode)

    print("Initial logical display", dimensions(current), flush=True)
    if fits(*dimensions(current)):
        return
    modes = sorted(q.CGDisplayCopyAllDisplayModes(display, None), key=dimensions)
    for mode in modes:
        if fits(*dimensions(mode)) and q.CGDisplaySetDisplayMode(display, mode, None) == 0:
            time.sleep(1)
            print("Selected logical display", dimensions(q.CGDisplayCopyDisplayMode(display)), flush=True)
            return
    print("Available display modes", sorted(set(map(dimensions, modes))), flush=True)


def windows():
    import pywintypes
    import win32api
    import win32con

    current = win32api.EnumDisplaySettings(None, win32con.ENUM_CURRENT_SETTINGS)
    print("Initial display", current.PelsWidth, current.PelsHeight, flush=True)
    if fits(current.PelsWidth, current.PelsHeight):
        return
    modes = []
    index = 0
    while True:
        try:
            mode = win32api.EnumDisplaySettings(None, index)
        except pywintypes.error:
            break
        if fits(mode.PelsWidth, mode.PelsHeight) and mode.BitsPerPel == current.BitsPerPel:
            modes.append(mode)
        index += 1
    for mode in sorted(modes, key=lambda m: (m.PelsWidth, m.PelsHeight)):
        if win32api.ChangeDisplaySettings(mode, 0) == win32con.DISP_CHANGE_SUCCESSFUL:
            time.sleep(1)
            print("Selected display", mode.PelsWidth, mode.PelsHeight, flush=True)
            return
    print("Driver has no larger display mode", flush=True)


if __name__ == "__main__":
    import os
    if os.environ.get("GITWAVE_REPLAY_RUNNER_KIND") != "github-hosted":
        raise SystemExit("Display setup is only used on a disposable hosted runner")
    if sys.platform == "darwin":
        macos()
    elif sys.platform == "win32":
        windows()
