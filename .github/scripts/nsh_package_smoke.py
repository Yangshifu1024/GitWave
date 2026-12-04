"""Install an NSH package and apply an update signed by a temporary key."""

import argparse
import hashlib
import json
import os
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import sqlite3
import subprocess
from threading import Thread
import time


BASE_VERSION = "0.0.1"
UPDATE_VERSION = "0.0.2"
MARKER = "nsh.package_smoke"
MANIFEST_NAME = "nsh-latest.json"


def run(*args, **options):
    return subprocess.run(args, check=True, **options)


def wait_for(condition, description, process=None, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process is not None and process.poll() is not None:
            raise RuntimeError(f"GitWave exited with {process.returncode} while waiting for {description}")
        if condition():
            return
        time.sleep(0.25)
    raise RuntimeError(f"Timed out waiting for {description}")


def install(target, package, work):
    installed = work / "installed"
    installed.mkdir()
    if target == "windows":
        app = installed / "GitWave"
        run(str(package / "GitWave-setup.exe"), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", f"/DIR={app}")
        return app, app / "GitWave.exe", app / "nsh"
    if target == "macos":
        app = installed / "GitWave.app"
        run("ditto", package / "GitWave.app", app)
        run("codesign", "--verify", "--deep", "--strict", app)
        return app, app / "Contents/MacOS/GitWave", app / "Contents/Resources/nsh"
    run("tar", "-xzf", package / "GitWave.tar.gz", "-C", installed)
    app = installed / "GitWave"
    return app, app / "GitWave", app / "nsh"


def close_window(target, process, work):
    if target == "windows":
        run("pwsh", "-NoProfile", "-NonInteractive", "-Command",
            f"$app = Get-Process -Id {process.pid}; if (-not $app.CloseMainWindow()) {{ exit 1 }}")
    elif target == "macos":
        source = work / "terminate.swift"
        source.write_text(
            "import AppKit\n"
            "let pid = pid_t(CommandLine.arguments[1])!\n"
            "if NSRunningApplication(processIdentifier: pid)?.terminate() != true { exit(1) }\n",
            encoding="utf-8",
        )
        run("swift", source, str(process.pid), timeout=60)
    else:
        window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid), "--name", "^GitWave$",
                     stdout=subprocess.PIPE, text=True).stdout.splitlines()[0]
        run("xdotool", "windowfocus", window, "key", "ctrl+q")


def database_path(target, environ, work):
    if target == "windows":
        parent = Path(environ["APPDATA"])
    elif target == "macos":
        parent = Path.home() / "Library/Application Support"
    else:
        parent = work / "xdg-data"
        environ["XDG_DATA_HOME"] = str(parent)
        environ["GSK_RENDERER"] = "cairo"
    return parent / "GitWave/state.db"


def seed_legacy_preferences(target, environ, work):
    if target == "windows":
        parent = Path(environ["LOCALAPPDATA"])
    elif target == "macos":
        parent = Path.home() / "Library/Application Support"
    else:
        parent = work / "xdg-config"
        environ["XDG_CONFIG_HOME"] = str(parent)
    layout = parent / "GitWave/layout-gpui.db"
    assert not layout.exists(), f"Expected an unused legacy layout path at {layout}"
    layout.parent.mkdir(parents=True, exist_ok=True)
    preferences = {
        "gitwave-theme": "dark",
        "gitwave-font-sans-size": "18",
        "gitwave-font-mono-size": "16",
        "gitwave.language": "zh-CN",
    }
    with sqlite3.connect(layout) as db:
        db.execute("create table appearance (name text primary key, value text not null)")
        db.executemany("insert into appearance values (?,?)", {**preferences, "gitwave-palette": "tide"}.items())
    return preferences


def digest(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def logs_contain(logs, message):
    return any(message in file.read_text(encoding="utf-8", errors="replace")
               for file in logs.glob("*.log"))


def exercise_installation(target, work, baseline, candidate, manifest_requests):
    app, executable, resources = install(target, baseline, work)
    installed_config = resources / "assets/nsh-updater.json"
    assert json.loads(installed_config.read_text(encoding="utf-8"))["version"] == BASE_VERSION
    candidate_app = candidate / app.name
    candidate_executable = candidate_app / executable.relative_to(app)
    expected_digest = digest(candidate_executable)
    expected_config = (candidate_app / installed_config.relative_to(app)).read_bytes()
    uninstallers = sorted(app.glob("unins*.exe"))
    if target == "windows":
        assert uninstallers, "The Windows installer did not install an uninstaller"
    logs = work / "logs"
    env = {**os.environ, "RUST_LOG": "warn,nsh_core::runtime::updater=info"}
    database = database_path(target, env, work)
    assert not database.exists(), f"Expected a fresh smoke-test profile at {database}"
    legacy_preferences = seed_legacy_preferences(target, env, work)

    update_settings = work / "nsh-data/updates/prompt.json"
    update_settings.parent.mkdir(parents=True)
    update_settings.write_text('{"automatic":true}\n', encoding="utf-8")

    with (logs / "baseline.stdout.log").open("wb") as output:
        first = subprocess.Popen([str(executable)], env=env, stdout=output, stderr=subprocess.STDOUT)
        try:
            def database_ready():
                if not database.is_file():
                    return False
                with sqlite3.connect(database) as connection:
                    if not connection.execute("select 1 from sqlite_master where name='app_settings'").fetchone():
                        return False
                    return connection.execute(
                        "select 1 from app_settings where key='nsh.gpui_appearance_imported'"
                    ).fetchone()

            wait_for(database_ready, "the workspace database", first)
            with sqlite3.connect(database) as connection:
                connection.execute(
                    "insert into app_settings (key,value_json,updated_at) values (?,?,?)",
                    (MARKER, '"before update"', int(time.time())),
                )
            wait_for(lambda: logs_contain(logs, f"version {UPDATE_VERSION} installs as the app quits"),
                     "the signed update to finish staging", first, timeout=120)
            close_window(target, first, work)
            assert first.wait(timeout=60) == 0, "GitWave did not quit normally"
        finally:
            if first.poll() is None:
                first.kill()
                first.wait(timeout=10)

    assert installed_config.read_bytes() == expected_config, "The application did not install the new package"
    assert digest(executable) == expected_digest, "Installed executable differs from the signed package"
    assert all(path.is_file() for path in uninstallers), "The update removed the Windows uninstaller"
    if target == "macos":
        run("codesign", "--verify", "--deep", "--strict", app)

    with (logs / "updated.stdout.log").open("wb") as output:
        requests_before_launch = len(manifest_requests)
        updated = subprocess.Popen([str(executable)], env=env, stdout=output, stderr=subprocess.STDOUT)
        try:
            # The startup check reaches the new package's feed only after its
            # workbench has opened the workspace database.
            wait_for(lambda: len(manifest_requests) > requests_before_launch,
                     "the native startup after the update", updated)
            close_window(target, updated, work)
            assert updated.wait(timeout=60) == 0
        finally:
            if updated.poll() is None:
                updated.kill()
                updated.wait(timeout=10)
    with sqlite3.connect(database) as connection:
        assert connection.execute("pragma quick_check").fetchone() == ("ok",)
        assert connection.execute("select 1 from app_settings where key='gitwave-palette'").fetchone() is None
        for key, expected in {**legacy_preferences, MARKER: "before update"}.items():
            result = connection.execute("select value_json from app_settings where key=?", (key,)).fetchone()
            assert result and json.loads(result[0]) == expected, f"Lost preference {key} during migration or update"
    print(f"Installed {target} package, applied a signed {UPDATE_VERSION} update and preserved the workspace database.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=("linux", "macos", "windows"))
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    work = args.work.resolve()
    feed = work / "candidate"
    feed.mkdir(parents=True)
    (work / "logs").mkdir()
    key = work / "signing-key"
    run("nsh", "keygen", key)

    config = Path("nsh.json")
    original = config.read_bytes()
    settings = json.loads(original)
    manifest_requests = []

    class Feed(SimpleHTTPRequestHandler):
        def do_GET(self):
            if self.path == f"/{MANIFEST_NAME}":
                manifest_requests.append(self.path)
            super().do_GET()

    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Feed, directory=feed)) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            settings.update(version=UPDATE_VERSION, dataDir=str(work / "nsh-data"), logDir=str(work / "logs"), updater={
                "url": f"http://127.0.0.1:{server.server_port}/{MANIFEST_NAME}",
                "publicKey": key.with_suffix(".pub").read_text(encoding="utf-8").strip(),
            })
            config.write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")
            baseline = work / "baseline"
            for version, output in [(BASE_VERSION, baseline), (UPDATE_VERSION, feed)]:
                run("nsh", "package", "--target", args.target, "--app-version", version, "--out", output)
            extension = "zip" if args.target == "windows" else "tar.gz"
            archive, = feed.glob(f"GitWave-{UPDATE_VERSION}-*.{extension}")
            run("nsh", "update-manifest", "--key", key.with_suffix(".secret"), "--out", feed, archive)
            (feed / "latest.json").rename(feed / MANIFEST_NAME)
            exercise_installation(args.target, work, baseline, feed, manifest_requests)
        finally:
            config.write_bytes(original)
            server.shutdown()
            key.with_suffix(".secret").unlink(missing_ok=True)


if __name__ == "__main__":
    try:
        main()
    except (AssertionError, OSError, RuntimeError, subprocess.CalledProcessError) as error:
        message = str(error).replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        print(f"::error title=NSH package smoke test::{message}", flush=True)
        raise
