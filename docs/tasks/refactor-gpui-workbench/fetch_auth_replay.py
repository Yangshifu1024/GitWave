"""Compare Fetch credential recovery on disposable workspaces and a loopback Git server."""

import base64
import os
import subprocess
import sys
import threading
import time
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest.mock import patch
from urllib.parse import urlsplit

from index_replay import git, words, worktree_contents
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, type_text, workbench_crop,
)
from workspace_selection_replay import press_mac_footer, run_isolated

USERNAME = "fixture-user"
TOKEN = "disposable-token"
AUTHORIZATION = "Basic " + base64.b64encode(f"{USERNAME}:{TOKEN}".encode()).decode()


class LoopbackGit(BaseHTTPRequestHandler):
    def do_GET(self):
        self.serve_git()

    def do_POST(self):
        self.serve_git()

    def serve_git(self):
        request = urlsplit(self.path)
        if request.path not in ("/origin.git/info/refs", "/origin.git/git-upload-pack"):
            self.send_error(404)
            return
        auth = self.headers.get("Authorization")
        self.server.requests.append({"path": request.path, "authorized": auth == AUTHORIZATION,
                                     "credentials_supplied": auth is not None})
        if auth != AUTHORIZATION:
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="GitWave Replay"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return

        size = self.headers.get("Content-Length", "0")
        env = {key: value for key, value in os.environ.items() if not key.upper().startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                   GIT_PROJECT_ROOT=str(self.server.repository_root), GIT_HTTP_EXPORT_ALL="1",
                   PATH_INFO=request.path, QUERY_STRING=request.query, REQUEST_METHOD=self.command,
                   CONTENT_TYPE=self.headers.get("Content-Type", ""), CONTENT_LENGTH=size,
                   REMOTE_ADDR="127.0.0.1")
        backend = subprocess.run(["git", "http-backend"], input=self.rfile.read(int(size)),
                                 capture_output=True, env=env, check=True, timeout=15)
        headers, body = backend.stdout.split(b"\r\n\r\n", 1)
        headers = [line.decode().split(": ", 1) for line in headers.split(b"\r\n")]
        status = next((value for name, value in headers if name.lower() == "status"), "200 OK")
        self.send_response(int(status.split()[0]))
        for name, value in headers:
            if name.lower() not in ("status", "content-length"):
                self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def replay(handle, pid, screenshot, capture, *, atlas, result, server):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width = mac_window_width(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=client_scale(handle))
    history = (240, 76, 1188, 231)
    prompt = (349, 226, 850, 574)
    log = (268, 232, 927, 574)
    beacon = atlas.with_name("Beacon")
    bare = atlas.with_name("origin.git")
    writer = atlas.with_name("upstream-writer")
    server.repository_root = atlas.parent
    server.requests = []
    result["requests"] = server.requests

    def wait(stage, predicate):
        end = time.monotonic() + 18
        while True:
            frame = capture(handle)
            value = predicate(frame)
            if value:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}"))
                return value
            if time.monotonic() >= end:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-failure"))
                raise RuntimeError(f"Fetch authentication did not reach {stage}")
            time.sleep(0.25)

    def expect(stage, bounds, *phrases):
        def match(frame):
            sampled = " ".join(ocr_text(crop(frame, bounds)).split())
            return sampled if all(phrase in sampled for phrase in phrases) else None
        return wait(stage, match)

    def at_scale(frame, bounds):
        panel = crop(frame, bounds).resize((bounds[2] - bounds[0], bounds[3] - bounds[1]))
        return words(panel, bounds)

    def button(frame):
        return next(((round(x), round(y)) for word, x, y in at_scale(frame, (675, 3, 1198, 38))
                     if word == "fetch"), None)

    def remembering(frame):
        label = next((round(y) for word, _, y in at_scale(frame, (408, 425, 705, 490))
                      if word == "keychain"), None)
        if label is None:
            return None
        # Sample inside the mark, so the focus ring around an unchecked box
        # does not look like a checked one.
        center = crop(frame, (393, label - 3, 401, label + 4)).convert("RGB")
        return any(r < 70 and 90 < g < 185 and b > 205 for r, g, b in center.getdata())

    def entered_username(frame):
        # The password placeholder locates the username input above it, even
        # when window chrome changes the center of the confirmation surface.
        tokens = [round(y) for word, _, y in at_scale(frame, (387, 327, 625, 483))
                  if word == "token"]
        if tokens:
            y = max(tokens)
            field = (389, y - 54, 640, y - 22)
            if USERNAME in ocr_text(crop(frame, field), mode=7):
                return field

    def open_log():
        if sys.platform == "darwin":
            press_mac_footer(pid)
        else:
            click("footer")

    def state():
        return (git(atlas, "rev-parse", "HEAD"), git(atlas, "ls-files", "--stage", "-z"),
                git(atlas, "status", "--porcelain=v1", "-z"), worktree_contents(atlas),
                git(beacon, "for-each-ref", "--format=%(refname) %(objectname)"))

    git(atlas, "init", "--bare", "--initial-branch=main", str(bare))
    git(atlas, "remote", "add", "origin", str(bare))
    git(atlas, "push", "--quiet", "--set-upstream", "origin", "main")
    original_ref = git(atlas, "rev-parse", "refs/remotes/origin/main")
    before = state()
    click()
    wait("workspace-menu", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", history, "beacon ready")
    click("atlas")
    expect("atlas", history, "review", "wording")

    git(atlas, "clone", "--quiet", "--branch", "main", str(bare), str(writer))
    (writer / "remote-only.txt").write_text("Synthetic upstream edit\n", encoding="utf-8")
    git(writer, "add", "remote-only.txt")
    git(writer, "-c", "user.name=GitWave Fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "Advance synthetic upstream")
    upstream = git(writer, "rev-parse", "HEAD")
    git(writer, "push", "--quiet", "origin", "main")
    git(atlas, "remote", "set-url", "origin", f"http://127.0.0.1:{server.server_port}/origin.git")

    click(wait("fetch-control", button))
    expect("prompt", prompt, "authentication required", "origin", "access token")
    initial_requests = list(server.requests)
    assert initial_requests and not any(req["credentials_supplied"] for req in initial_requests)
    press("enter")
    expect("empty-enter", prompt, "authentication required", "access token")
    assert initial_requests == server.requests
    press("escape")
    expect("dismissed", history, "review", "wording")
    open_log()
    expect("cancelled-history", log, "atlas fetch cancelled")
    press("escape")
    assert git(atlas, "rev-parse", "refs/remotes/origin/main") == original_ref

    click(wait("fetch-after-cancel", button))
    expect("retry-prompt", prompt, "authentication required", "access token")
    wait("remember-default", remembering)
    type_text(USERNAME, press)
    # Clipboard paste returns before Windows has dispatched the input event.
    # Wait for the form before replacing the clipboard with the fixture token.
    username_field = wait("username-entered", entered_username)
    press("tab")
    type_text(TOKEN, press)
    press("tab")
    press("space")
    wait("remember-unchecked", lambda frame: remembering(frame) is False)
    press("tab")
    press("tab")
    expect("before-submit", prompt, "authentication required")
    frame = capture(handle)
    assert USERNAME in ocr_text(crop(frame, username_field), mode=7)
    assert TOKEN not in ocr_text(crop(frame, prompt)), "The access token is visible in the form"
    assert not any(req["credentials_supplied"] for req in server.requests)
    press("enter")
    expect("updated-history", history, "advance synthetic upstream")
    assert git(atlas, "rev-parse", "refs/remotes/origin/main") == upstream != original_ref
    assert git(atlas, "rev-list", "--count", "HEAD..origin/main").strip() == "1"
    assert state() == before and not (atlas / "remote-only.txt").exists()
    assert any(req["path"].endswith("/git-upload-pack") and req["authorized"]
               for req in server.requests)
    assert all(not req["credentials_supplied"] or req["authorized"] for req in server.requests)
    open_log()
    operation_history = expect("succeeded-history", log, "atlas fetch succeeded", "atlas fetch cancelled")
    assert operation_history.count("atlas fetch succeeded") == 1
    assert operation_history.count("atlas fetch cancelled") == 1
    assert "fetch failed" not in operation_history
    result.update(operation_history=operation_history, worktree_index_and_beacon_unchanged=True, behind=1)
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    # Only these disposable application processes may query a helper. Keep
    # inherited Git config, credential prompts and network proxies out of them.
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith("GIT_") and key.upper() not in
           {"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "SSH_ASKPASS"}}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0",
               GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="credential.helper", GIT_CONFIG_VALUE_0="")
    with patch.dict(os.environ, env, clear=True), ThreadingHTTPServer(("127.0.0.1", 0), LoopbackGit) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            return run_isolated(baseline, candidate, database, backup, output, capture, save,
                                scenario="fetch-auth", replay=partial(replay, server=server))
        finally:
            server.shutdown()
            worker.join()
