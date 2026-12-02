"""Replay conflict explanations against a disposable loopback AI provider."""

import json
import sys
import threading
import time
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from index_replay import git, words
from merge_conflict_replay import BANNER, FILES, blue, colored_button
from workspace_menu_replay import (
    client_scale, controls, mac_window_width, menu_region, ocr_text, workbench_crop,
)
from workspace_selection_replay import mac_focus, press_mac_button, run_isolated

PROMPT = (198, 74, 1004, 733)
CONFLICT_ACTIONS = (255, 205, 790, 251)
FIXTURE_EMAIL = "mock.contact@example.invalid"


def explain_point(frame, crop):
    left, top, right, bottom = CONFLICT_ACTIONS
    panel = crop(frame, CONFLICT_ACTIONS).resize((right - left, bottom - top))
    return next(((round(x), round(y)) for text, x, y in words(panel, CONFLICT_ACTIONS)
                 if text.casefold() == "explain"), None)


def replay(handle, pid, screenshot, capture, *, atlas, result, requests):
    baseline = screenshot.stem == "tauri"
    click, press, _ = controls(handle, pid, baseline)
    width = mac_window_width(handle)
    scale = client_scale(handle)
    crop = partial(workbench_crop, baseline=baseline, mac_width=width, scale=scale)
    client_width = round(width or capture(handle).width / scale)
    # The explanation is in the right-hand pane, which shifts on narrower windows.
    explanation = (round(client_width * 0.72), 295, client_width - 2, 539)
    rules = atlas / ".gitwave"
    rules.mkdir()
    (rules / "AI.md").write_bytes(f"Fixture owner: {FIXTURE_EMAIL}.\n".encode())

    def state():
        return {
            "worktree": (atlas / "conflict-demo.txt").read_bytes(),
            "index": git(atlas, "ls-files", "--stage", "-z"),
            "head": git(atlas, "rev-parse", "HEAD"),
            "merge_head": (atlas / ".git" / "MERGE_HEAD").read_bytes(),
        }

    before = state()
    # The previous application's failed replay must not change the next response.
    requests.clear()
    activation = result.setdefault("preview_activation", {})

    def wait(stage, match):
        deadline = time.monotonic() + 16
        while True:
            frame = capture(handle)
            if match(frame):
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}"))
                return frame
            if time.monotonic() >= deadline:
                frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-failure"))
                raise RuntimeError(f"{stage}: expected AI conflict UI did not appear")
            time.sleep(0.25)

    def expect(stage, bounds, *present, absent=()):
        def match(frame):
            text = "".join(ocr_text(crop(frame, bounds)).split())
            return (all(phrase.replace(" ", "") in text for phrase in present)
                    and all(phrase.replace(" ", "") not in text for phrase in absent))
        return wait(stage, match)

    def unshaded(frame):
        # Sample to the left of the modal, where the normal workbench is near-white.
        return crop(frame, (110, 231, 130, 251)).convert("L").resize((1, 1)).getpixel((0, 0)) > 210

    def open_prompt(stage):
        click((475, 232))
        activation[stage] = {"method": "mouse"}
        if sys.platform != "darwin":
            return

        time.sleep(0.65)
        frame = capture(handle)
        if not unshaded(frame):
            return
        frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-first-mouse"))
        activation[stage]["first_mouse_focus"] = mac_focus(pid, "Preview prompt")
        if not unshaded(capture(handle)):
            return
        click((475, 232))
        activation[stage]["method"] = "mouse retry"
        time.sleep(0.65)
        frame = capture(handle)
        if unshaded(frame):
            frame.save(screenshot.with_stem(f"{screenshot.stem}-{stage}-mouse-retry"))
            activation[stage]["method"] = "AXPress attempted after mouse retry"
            press_mac_button(pid, "Preview prompt")
            activation[stage]["method"] = "AXPress after mouse retry"

    def send_prompt():
        send_label = "Send and generate"
        send = {"method": "keyboard"}
        activation["send"] = send
        mac = sys.platform == "darwin"
        if mac:
            send["focus"] = [mac_focus(pid, send_label)]
        for _ in range(3):
            press("tab")
            if mac:
                send["focus"].append(mac_focus(pid, send_label))
        press("enter")
        if not mac:
            return

        def still_open():
            # The request starts asynchronously, but a successful Send dismisses
            # the preview. Only try another input if the same modal remains open.
            time.sleep(0.65)
            frame = capture(handle)
            if not requests and not unshaded(frame):
                return frame

        frame = still_open()
        if frame is None:
            return
        frame.save(screenshot.with_stem(f"{screenshot.stem}-send-keyboard-focus"))
        send["after_enter"] = mac_focus(pid, send_label)
        frame = still_open()
        if frame is None:
            return
        point = colored_button(frame, crop, (834, 471, 993, 715), blue)
        if point:
            click(point)
            send["method"] = "mouse after keyboard"
            if still_open() is None:
                return
        send["method"] = "AXPress attempted after keyboard"
        press_mac_button(pid, send_label)
        send["method"] = "AXPress after keyboard"

    click()
    wait("workspaces", lambda frame: "gpui replay" in ocr_text(
        menu_region(frame, baseline, width, rows=2)))
    press("g")
    press("enter")
    expect("beacon", (241, 100, 640, 215), "beacon ready")
    click("atlas")
    frame = expect("merge-banner", BANNER, "1 conflicted")
    resolve = colored_button(frame, crop, (800, 41, 1194, 80), blue)
    assert resolve, "Could not locate Resolve in the merge banner"
    click(resolve)
    expect("conflicts", FILES, "conflict-demo.txt")
    click((83, 185))
    expect("source", (255, 164, 1025, 412), "preview prompt", "incoming line")

    open_prompt("prompt")
    expect("prompt", PROMPT, "prepared on this device", "system message", "user message",
           "shared line", "incoming line")
    press("enter")
    frame = expect("initial-enter", PROMPT, "prepared on this device", "system message")
    assert not requests
    send = colored_button(frame, crop, (834, 471, 993, 715), blue)
    assert send, "Could not locate Send and generate in the preview footer"
    click((send[0] - 97, send[1]))
    expect("cancelled", (0, 112, 1014, 460), "merge conflicts", "preview prompt",
           absent=("prepared on this device",))
    assert not requests

    open_prompt("reopened")
    expect("reopened", PROMPT, "prepared on this device", "incoming line")
    send_prompt()
    frame = expect("sent", explanation, "explanation", "reviewed fixture advice", "both fixture versions")
    assert len(requests) == 1
    reviewed = requests[-1]

    direct_point = (581, 232)
    if sys.platform == "darwin":
        direct_point = explain_point(frame, crop)
        if direct_point is None:
            raise RuntimeError("Could not locate Explain in the macOS conflict action row")
    click(direct_point)
    try:
        wait("direct-request", lambda _: len(requests) >= 2)
    except RuntimeError as error:
        if sys.platform != "darwin":
            raise
        diagnostic = {
            "point": direct_point,
            "focus": mac_focus(pid, "Explain"),
            "preview_inputs": {stage: activation[stage]["method"]
                               for stage in ("prompt", "reopened", "send")},
        }
        try:
            press_mac_button(pid, "Explain")
            wait("direct-ax-request", lambda _: len(requests) >= 2)
            diagnostic["ax_request"] = "received"
        except RuntimeError as probe_error:
            diagnostic["ax_request"] = str(probe_error)
        activation["direct"] = diagnostic
        raise RuntimeError(f"{error}. macOS Explain diagnostics: {diagnostic}") from error
    expect("direct", explanation, "explanation", "direct fixture advice", "both fixture versions")
    assert len(requests) == 2
    direct = requests[-1]
    assert reviewed == direct and reviewed[0] == "/api/chat"
    messages = reviewed[1]["messages"]
    assert FIXTURE_EMAIL not in json.dumps(reviewed)
    assert "[EMAIL]" in messages[0]["content"]
    assert all(line in messages[1]["content"] for line in ("shared line", "local line", "incoming line"))
    assert state() == before
    result["ai"] = {"requests": [reviewed, direct], "zero_requests_before_send": True,
                    "git_unchanged": True}
    return result


def run(baseline, candidate, database, backup, output, capture, save):
    requests = []

    class Provider(BaseHTTPRequestHandler):
        def do_POST(self):
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            requests.append((self.path, payload))
            kind = "Reviewed" if len(requests) % 2 else "Direct"
            response = json.dumps({"message": {"content": f"{kind} fixture advice. Compare both fixture versions."},
                                   "done": True}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(response)))
            self.end_headers()
            self.wfile.write(response)

    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        settings = {"ai_offline": True, "ai_provider": "ollama", "ai_model": "fixture-model",
                    "ai_base_url": f"http://127.0.0.1:{server.server_port}"}
        try:
            result = run_isolated(baseline, candidate, database, backup, output, capture, save,
                                  scenario="conflict-ai", replay=partial(replay, requests=requests),
                                  completed="ai", merge_conflict=True, workspace_settings=settings)
        finally:
            server.shutdown()
            worker.join()
    if result["tauri"]["ai"] != result["gpui"]["ai"]:
        raise RuntimeError("The release and preview sent different conflict prompts")
    for stage in ("prompt", "reopened"):
        expected = result["tauri"]["preview_activation"][stage]["method"]
        actual = result["gpui"]["preview_activation"][stage]["method"]
        if expected != actual:
            raise RuntimeError(f"{stage}: release used {expected}, while preview used {actual}")
        if expected != "mouse":
            raise RuntimeError(f"{stage}: both applications required {expected}")
    for app in ("tauri", "gpui"):
        method = result[app]["preview_activation"]["send"]["method"]
        if method != "keyboard":
            raise RuntimeError(f"{app}: Send and generate required {method}")
