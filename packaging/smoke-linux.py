"""Exercise a packaged GitWave launcher on an isolated X11 display."""

import argparse
import os
import signal
import sqlite3
import subprocess
import tempfile
import time
from contextlib import closing, suppress
from pathlib import Path


def check_startup(launcher: Path, profile: Path) -> None:
    env = {
        **os.environ,
        "APPIMAGE_EXTRACT_AND_RUN": "1",
        "MESA_VK_WSI_DEBUG": "sw",
        "TMPDIR": str(profile),
    }
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    for part in ("DATA_HOME", "CONFIG_HOME", "CACHE_HOME", "STATE_HOME", "RUNTIME_DIR"):
        directory = profile / part.lower()
        directory.mkdir(mode=0o700)
        env[f"XDG_{part}"] = str(directory)
    data_home = Path(env["XDG_DATA_HOME"])
    database = data_home / "GitWave" / "state.db"
    window_class = r"^desktop\.gitwave\.work$"

    with subprocess.Popen([launcher], env=env, start_new_session=True) as app:
        try:
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                if app.poll() is not None:
                    raise RuntimeError(f"Packaged app exited during startup with status {app.returncode}")
                windows = subprocess.run(
                    [
                        "xdotool", "search", "--onlyvisible", "--class",
                        window_class,
                    ],
                    check=False,
                    capture_output=True,
                    text=True,
                    timeout=2,
                )
                if windows.returncode not in (0, 1) or windows.stderr:
                    raise RuntimeError(
                        f"xdotool failed to inspect the display: {windows.stderr.strip()}"
                    )
                if windows.returncode == 0 and windows.stdout.strip() and database.is_file():
                    break
                time.sleep(0.2)
            else:
                raise RuntimeError("Timed out waiting for the app window and its database")

            with closing(sqlite3.connect(f"{database.as_uri()}?mode=ro", uri=True)) as db:
                if db.execute("PRAGMA quick_check").fetchone() != ("ok",):
                    raise RuntimeError("The SQLite database failed its integrity check")
            if (data_home / "GitWave-GPUI-Preview").exists():
                raise RuntimeError("The packaged app touched the preview profile during startup")
        finally:
            with suppress(ProcessLookupError):
                os.killpg(app.pid, signal.SIGTERM)
            with suppress(subprocess.TimeoutExpired):
                app.wait(timeout=5)
            # The runtime can exit before its application child.
            with suppress(ProcessLookupError):
                os.killpg(app.pid, signal.SIGKILL)
            app.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("launcher", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="gitwave-appimage-smoke-") as directory:
        check_startup(args.launcher.resolve(strict=True), Path(directory))
    print("GitWave started on X11 and its database passed quick_check")
