#!/usr/bin/env python3
"""Page checks of the backup window (V9d), run from the repository with one command.

Serves the real page files (`ui/`, `assets/`) with the real content policy (read from
`src/lib.rs`) and a fake API, drives headless Chromium through the DevTools pipe, and checks
the whole backup conversation in Spanish and in English. Python standard library only.

    python3 tests/page/check.py            # or: WWM_BROWSER=/path/to/chrome python3 tests/page/check.py

Chromium is taken from `WWM_BROWSER` when set, otherwise from the Playwright cache.
Exit codes: 0 every check passed; 1 a check failed; 3 no browser found.
"""

import glob
import json
import os
import re
import subprocess
import sys
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
UI = os.path.join(ROOT, "ui")
ASSETS = os.path.join(ROOT, "assets")
POLICY = re.search(r'CONTENT_POLICY[^"]*"([^"]+)"', open(os.path.join(ROOT, "src", "lib.rs")).read()).group(1)

FILES = {"/": ("index.html", "text/html; charset=utf-8"), "/app.js": ("app.js", "text/javascript; charset=utf-8"),
         "/styles.css": ("styles.css", "text/css; charset=utf-8"), "/app-icon.svg": ("app-icon.svg", "image/svg+xml")}
HOSTILE = '<img src=x onerror=window.__pwned=1>'
FOLDER = "D:\\WinWslManager-backup-2026-02-14-153004"
TOKEN = "0123456789abcdef0123456789abcdef"


def find_browser():
    """The browser: `WWM_BROWSER`, else the newest one in the Playwright cache."""
    env = os.environ.get("WWM_BROWSER", "").strip()
    if env:
        return env if os.path.isfile(env) and os.access(env, os.X_OK) else None
    home = os.path.expanduser("~")
    patterns = [os.path.join(home, ".cache", "ms-playwright", "chromium-*", "chrome-linux*", "chrome"),
                os.path.join(home, ".cache", "ms-playwright", "chromium_headless_shell-*", "chrome-linux*", "chrome-headless-shell")]
    for pattern in patterns:
        found = sorted(glob.glob(pattern))
        if found:
            return found[-1]
    return None


# --- The fake backend ----------------------------------------------------------

DEFAULTS = {
    "token": TOKEN,
    "phase": "idle", "closeRequested": False, "drivesKnown": True, "blocked": None,
    "drives": [{"letter": "C:", "free": 12345678901, "recommended": False, "holdsDistros": True},
               {"letter": "D:", "free": 98765432101, "recommended": True, "holdsDistros": False},
               {"letter": "E:", "free": 5000000000, "recommended": False, "holdsDistros": False}],
    "preview": None, "progress": None, "result": None, "error": None,
    "planDistros": [{"name": "Example-1", "size": 75000000000, "acl": "elsewhere", "aclCount": 7},
                    {"name": "Example-2", "size": 12000000000, "acl": "none", "aclCount": 0}],
    "planId": "backup-0000000000000000000000000000000000000000000000000000000000000000",
    "startedLang": None,
    # Test switches: one refusal for the next changing request, this many dropped
    # connections, this many poisoned state answers, and a drive-list redraw every poll.
    "refuseNext": None, "failPosts": 0, "poison": 0, "freeDrift": False,
}

S = {}


def reset():
    S.clear()
    S.update(json.loads(json.dumps(DEFAULTS)))


reset()


def plan_preview():
    return {"backupId": S["planId"], "folder": FOLDER, "free": S["drives"][1]["free"],
            "stoppedWarning": True, "notImportedWarning": True, "privacyWarning": True,
            "distros": [dict(d) for d in S["planDistros"]]}


def default_progress():
    return {"current": "Example-1", "stage": "exporting", "bytes": 1234567,
            "expected": S["planDistros"][0]["size"], "estimated": True,
            "copied": [], "folder": FOLDER}


def default_result(state):
    copied = [d["name"] for d in S["planDistros"]] if state == "done" else []
    missing = [d["name"] for d in S["planDistros"] if d["name"] not in copied]
    return {"state": state, "folder": FOLDER, "copied": copied, "missing": missing,
            "problem": None, "cleanupFailed": []}


def inventory():
    distros = [{"name": "Example-1", "is_default": True, "state": "Stopped", "version": "2"},
               {"name": HOSTILE, "is_default": False, "state": "Stopped", "version": "2"}]
    return {"windows_host": {"status": "present", "value": {"product_name": "Example OS", "display_version": "26H1", "build": "29999"}},
            "wsl": {"status": "present", "value": {"version": {"status": "present", "value": "3.0.0.0"},
                                                   "distros": {"status": "present", "value": distros}}}}


def state_json():
    if S["freeDrift"]:
        for drive in S["drives"]:
            drive["free"] += 4096
    out = {"token": S["token"], "phase": S["phase"], "closeRequested": S["closeRequested"],
           "drivesKnown": S["drivesKnown"], "blocked": S["blocked"], "drives": S["drives"],
           "preview": S["preview"], "progress": S["progress"], "result": S["result"],
           "error": S["error"], "elapsed": S.get("elapsed", 0)}
    if S["poison"]:
        S["poison"] -= 1
        out["phase"] = "ready"
        out["preview"] = dict(S["preview"] or plan_preview())
        out["preview"]["distros"] = [None]
    return json.dumps(out).encode()


def apply_control(**kw):
    if kw.get("reset"):
        reset()
    for key in ("phase", "preview", "progress", "result", "error", "blocked", "drives",
                "drivesKnown", "closeRequested", "refuseNext", "failPosts", "poison",
                "freeDrift", "elapsed", "planDistros", "planId"):
        if key in kw:
            S[key] = kw[key]
    phase = S["phase"]
    if phase == "ready" and not S["preview"]:
        S["preview"] = plan_preview()
    if phase == "running" and not S["progress"]:
        S["progress"] = default_progress()
    if phase == "finished" and (not S["result"] or "resultState" in kw):
        S["result"] = default_result(kw.get("resultState", "done"))
    if phase == "error" and not S["error"]:
        S["error"] = {"code": S.get("errorCode", "busy"), "detail": "fake"}
    return {"ok": True}


def token_ok(request):
    return request.headers.get("X-Wwm-Token") == S["token"]


def refused(code):
    return json.dumps({"ok": False, "code": code}).encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, ctype, body):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Security-Policy", POLICY)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/__control":
            return self.reply(200, "application/json; charset=utf-8", json.dumps(S).encode())
        if path in FILES:
            name, ctype = FILES[path]
            folder = ASSETS if path == "/app-icon.svg" else UI
            return self.reply(200, ctype, open(os.path.join(folder, name), "rb").read())
        if path == "/favicon.ico":
            return self.reply(200, "image/x-icon", b"")
        if path == "/api/inventory":
            return self.reply(200, "application/json; charset=utf-8", json.dumps(inventory()).encode())
        if path == "/api/backup/state":
            return self.reply(200, "application/json; charset=utf-8", state_json())
        self.reply(404, "text/plain; charset=utf-8", b"")

    def do_POST(self):
        path = self.path.split("?")[0]
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length).decode("utf-8", "replace")
        if path == "/__control":
            return self.reply(200, "application/json; charset=utf-8", json.dumps(apply_control(**json.loads(body))).encode())
        if not path.startswith("/api/backup/"):
            return self.reply(404, "text/plain; charset=utf-8", b"")
        if S["failPosts"]:
            S["failPosts"] -= 1
            self.close_connection = True  # no answer at all: the page cannot talk to the program
            return
        if not token_ok(self):
            return self.reply(403, "application/json; charset=utf-8", refused("refused"))
        if S["refuseNext"]:
            code, S["refuseNext"] = S["refuseNext"], None
            return self.reply(200, "application/json; charset=utf-8", refused(code))
        answer = self.backup_post(path[len("/api/backup/"):], body)
        return self.reply(200, "application/json; charset=utf-8", answer)

    def backup_post(self, action, body):
        if action == "preview":
            if S["phase"] in ("planning", "running"):
                return refused("busy")
            drive = json.loads(body or "{}").get("drive", "")
            letter = drive.strip().rstrip(":").upper()
            if letter not in [d["letter"][:1] for d in S["drives"]]:
                return refused("no-drive")
            S["phase"] = "planning"
            # The preview only arrives while the fake is still planning: a state that moved on
            # (a reset, a finished run) is never overridden by a late timer.
            timer = threading.Timer(0.15, lambda: S["phase"] == "planning" and S.update(phase="ready", preview=plan_preview()))
            timer.daemon = True
            timer.start()
            return json.dumps({"ok": True}).encode()
        if action == "start":
            asked = json.loads(body or "{}")
            if S["phase"] != "ready" or not S["preview"]:
                return refused("no-preview")
            if asked.get("confirm") is not True:
                return refused("confirm-missing")
            if asked.get("backupId") != S["preview"]["backupId"]:
                return refused("authorization-stale")
            # The language the page tells with the start request (V9b).
            lang = asked.get("lang")
            S["startedLang"] = lang if lang in ("es", "en") else "en"
            S["phase"] = "running"
            S["progress"] = default_progress()
            return json.dumps({"ok": True}).encode()
        if action == "cancel":
            if S["phase"] == "running":
                S["result"] = default_result("cancelled")
                S["phase"] = "finished"
                S["progress"] = None
            else:
                S["phase"] = "idle"
                S["preview"] = None
            return json.dumps({"ok": True}).encode()
        return refused("refused")


# --- Headless Chromium through the DevTools pipe --------------------------------

class Browser:
    """One headless Chromium driven over `--remote-debugging-pipe`: messages are
    NUL-terminated JSON on file descriptors 3 (commands) and 4 (events)."""

    def __init__(self, exe):
        self.proc = None
        self.next_id = 0
        self.pending = {}
        self.wake = threading.Condition()
        self.console = []      # every console message, log entry and page exception
        self.exceptions = 0
        self.loaded = threading.Event()
        self.dead = None
        self.session = None

        cmd_r, _cmd_w = os.pipe()     # the child reads commands from fd 3
        evt_r, evt_w = os.pipe()      # the child writes on fd 4
        self.write_fd = os.dup(_cmd_w)
        os.close(_cmd_w)
        os.dup2(evt_w, 4)
        os.close(evt_w)
        self.read_fd = evt_r

        args = [exe, "--remote-debugging-pipe", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
                "--no-first-run", "--no-default-browser-check", "about:blank"]
        if "headless" not in os.path.basename(exe):
            args.insert(1, "--headless=new")
        self.proc = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, pass_fds=(3, 4))
        os.close(3)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        buffer = b""
        try:
            while True:
                chunk = os.read(self.read_fd, 65536)
                if not chunk:
                    break
                buffer += chunk
                while b"\0" in buffer:
                    message, buffer = buffer.split(b"\0", 1)
                    self._dispatch(json.loads(message))
        except OSError:
            pass
        with self.wake:
            self.dead = "the browser closed the pipe"
            self.wake.notify_all()

    def _dispatch(self, message):
        if "id" in message:
            with self.wake:
                self.pending[message["id"]] = message
                self.wake.notify_all()
            return
        if "sessionId" in message and self.session and message["sessionId"] != self.session:
            return
        method = message.get("method", "")
        params = message.get("params", {})
        if method == "Page.loadEventFired":
            self.loaded.set()
        if method == "Runtime.exceptionThrown":
            detail = params.get("exceptionDetails", {})
            self.console.append("exception: " + json.dumps(detail.get("exception", detail))[:300])
            self.exceptions += 1
        if method == "Runtime.consoleAPICalled":
            self.console.append("console-" + params.get("type", "") + ": " + " ".join(str(a.get("value", a.get("description", "")))[:200] for a in params.get("args", [])))
        if method == "Log.entryAdded":
            entry = params.get("entry", {})
            self.console.append(f"log-{params.get('source', '')}: {entry.get('text', '')} {entry.get('url', '')}")

    def send(self, method, **params):
        self.next_id += 1
        message = {"id": self.next_id, "method": method, "params": params}
        if self.session:
            message["sessionId"] = self.session
        os.write(self.write_fd, json.dumps(message).encode() + b"\0")
        return self.next_id

    def call(self, method, timeout=15.0, **params):
        ident = self.send(method, **params)
        limit = time.time() + timeout
        with self.wake:
            while ident not in self.pending:
                if self.dead:
                    raise RuntimeError(self.dead)
                left = limit - time.time()
                if left <= 0:
                    raise RuntimeError(f"{method} timed out")
                self.wake.wait(left)
            answer = self.pending.pop(ident)
        if "error" in answer:
            raise RuntimeError(f"{method}: {answer['error']}")
        return answer.get("result", {})

    def evaluate(self, expression):
        result = self.call("Runtime.evaluate", expression=expression, returnByValue=True)
        if result.get("exceptionDetails"):
            raise RuntimeError("page error in: " + expression[:120])
        return result.get("result", {}).get("value")

    def wait(self, expression, timeout=10.0):
        limit = time.time() + timeout
        while time.time() < limit:
            if self.evaluate(expression):
                return True
            time.sleep(0.05)
        return False

    def navigate(self, url):
        self.loaded.clear()
        self.call("Page.navigate", url=url)
        if not self.loaded.wait(15.0):
            raise RuntimeError("the page did not load")

    def open(self, url):
        # The pipe speaks to the browser target: attach to the page's session first.
        targets = self.call("Target.getTargets").get("targetInfos", [])
        page = next((t for t in targets if t["type"] == "page"), None)
        if not page:
            raise RuntimeError("the browser opened no page")
        self.session = self.call("Target.attachToTarget", targetId=page["targetId"], flatten=True)["sessionId"]
        self.call("Page.addScriptToEvaluateOnNewDocument", source="window.__errors=[];"
                  "window.addEventListener('error',e=>window.__errors.push(String(e.message)));"
                  "window.addEventListener('unhandledrejection',e=>window.__errors.push(String(e.reason)));")
        self.call("Page.enable")
        self.call("Runtime.enable")
        self.call("Log.enable")
        self.navigate(url)

    def close(self):
        if self.proc:
            self.proc.terminate()
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        for fd in (getattr(self, "write_fd", None), getattr(self, "read_fd", None)):
            if fd:
                os.close(fd)


def control(browser, **kw):
    request = urllib.request.Request(SERVER + "/__control", data=json.dumps(kw).encode(), method="POST")
    urllib.request.urlopen(request, timeout=5).read()


def control_state(browser):
    return json.loads(urllib.request.urlopen(SERVER + "/__control", timeout=5).read())


# --- The checks -----------------------------------------------------------------

class Failure(Exception):
    pass


def check(condition, message):
    if not condition:
        raise Failure(message)


def words(browser, lang, code):
    """The page's own words for a code, read from the real page script."""
    return browser.evaluate(f"ERRORS[{code!r}][{0 if lang == 'es' else 1}]")


def text_of(browser, ident):
    return browser.evaluate(f"document.getElementById({ident!r}).textContent")


def hidden(browser, ident):
    return browser.evaluate(f"document.getElementById({ident!r}).hidden")


def clicked(browser, selector):
    # A real user's click focuses the element first; a bare .click() does not.
    browser.evaluate(f"document.querySelector({selector!r}).focus(); document.querySelector({selector!r}).click()")


def settle(browser):
    """One poll cycle: the page sees the state the control just set before we click anything."""
    time.sleep(1.3)


def body(browser):
    return browser.evaluate("document.body.innerText")


def set_language(browser, lang):
    clicked(browser, f'[data-lang="{lang}"]')
    check(browser.evaluate("document.documentElement.lang") == lang, "the language did not change")


def c_chosen_drive_kept_across_refreshes(browser, lang):
    control(browser, reset=True, freeDrift=True)
    clicked(browser, 'input[name="drive"][value="C"]')
    time.sleep(2.6)  # more than two polls, and the drift redraws the drive list every second
    check(browser.evaluate('document.querySelector("input[name=\\"drive\\"]:checked")?.value') == "C",
          "the chosen drive was lost across refreshes")


def c_tick_required_for_each_preview(browser, lang):
    control(browser, reset=True)
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden"), "the preview never appeared")
    check(browser.evaluate("document.getElementById('backupStart').disabled"), "Start was enabled without the tick")
    clicked(browser, "#confirmSave")
    check(browser.wait("!document.getElementById('backupStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#backupBack")
    check(browser.wait("document.getElementById('preview').hidden"), "going back did not leave the preview")
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden"), "the second preview never appeared")
    check(browser.evaluate("document.getElementById('backupStart').disabled && !document.getElementById('confirmSave').checked"),
          "the second preview kept the old tick")


def c_refusals_visible_and_cleared_on_a_phase_change(browser, lang):
    control(browser, reset=True, refuseNext="busy")
    settle(browser)
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'busy')!r}"),
          "the refusal was not visible")
    control(browser, phase="ready")
    check(browser.wait("document.getElementById('backupError').textContent === '' && document.getElementById('backupError').hidden"),
          "a stale refusal survived the phase change")
    check(browser.wait("!document.getElementById('preview').hidden"), "the preview did not show after the refusal")


def c_focus_after_prepare_start_and_in_the_finished_state(browser, lang):
    control(browser, reset=True)
    settle(browser)
    clicked(browser, "#backupOpen")
    check(browser.wait("document.activeElement && document.activeElement.id === 'confirmSave'"),
          f"after Prepare the focus is {browser.evaluate('document.activeElement && document.activeElement.id')}")
    clicked(browser, "#confirmSave")
    clicked(browser, "#backupStart")
    check(browser.wait("document.activeElement && document.activeElement.id === 'runStatus'"), "after Start the focus left the run")
    control(browser, closeRequested=False, phase="finished", resultState="done")
    check(browser.wait("document.activeElement && document.activeElement.id === 'resultState'"), "the finished state lost the focus")
    check(control_state(browser)["startedLang"] == lang, f"the start request did not tell {lang}")


def c_close_warning(browser, lang):
    control(browser, reset=True, phase="running", closeRequested=True)
    check(browser.wait(f"!document.getElementById('closeWarning').hidden && document.getElementById('closeWarning').textContent === "
                       f"TEXTS[document.documentElement.lang].closeWarning"), "the close warning did not show")
    control(browser, closeRequested=False)
    check(browser.wait("document.getElementById('closeWarning').hidden"), "the close warning did not clear")


def c_no_zero_bytes_between_distros(browser, lang):
    control(browser, reset=True, phase="running",
            progress={"current": None, "stage": "exporting", "bytes": 0, "expected": 0, "estimated": True,
                      "copied": ["Example-1"], "folder": FOLDER})
    time.sleep(1.6)
    check("0 B" not in body(browser), f"a '0 B' was shown between distros: {body(browser)[:300]}")


def c_unknown_drives_note(browser, lang):
    # The program still suggests a drive; the page must not present it as recommended.
    drives = [dict(d) for d in DEFAULTS["drives"]]
    control(browser, reset=True, drivesKnown=False, drives=drives)
    check(browser.wait(f"!document.getElementById('drivesUnknown').hidden && "
                       f"document.getElementById('drivesUnknown').textContent === TEXTS[document.documentElement.lang].drivesUnknown"),
          "the unknown-drives note did not show")
    check(TEXTS(browser, "recommended") not in body(browser), "a drive was still presented as recommended")


def TEXTS(browser, key):
    return browser.evaluate(f"TEXTS[document.documentElement.lang].{key}")


def c_retry_after_a_failure(browser, lang):
    control(browser, reset=True, phase="finished", resultState="failed",
            result={"state": "failed", "folder": FOLDER, "copied": [], "missing": ["Example-1", "Example-2"],
                    "problem": {"distro": "Example-1", "code": "export-failed", "detail": "fake WSL words"},
                    "cleanupFailed": []})
    settle(browser)
    check(browser.wait(f"!document.getElementById('result').hidden && "
                       f"document.getElementById('resultState').textContent === TEXTS[document.documentElement.lang].resultFailed"),
          "the failure was not visible")
    clicked(browser, 'input[name="drive"][value="D"]')
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden"), "a new preview was refused after a failure")
    clicked(browser, "#confirmSave")
    clicked(browser, "#backupStart")
    check(browser.wait("document.getElementById('run').hidden === false"), "the retry did not start")
    control(browser, phase="finished", resultState="done")
    check(browser.wait(f"document.getElementById('resultState').textContent === TEXTS[document.documentElement.lang].resultDone", timeout=5),
          "the retry did not finish well")


def c_blocked_program(browser, lang):
    control(browser, reset=True, blocked={"code": "program-inside-wsl"})
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'program-inside-wsl')!r}"),
          "the blocked-program message did not show")
    check(browser.evaluate("document.getElementById('drives').hidden && document.getElementById('backupOpen').hidden"),
          "the blocked program still offered the drives")


def c_recovery_after_a_drawing_error(browser, lang):
    control(browser, reset=True)
    settle(browser)
    before = len(browser.evaluate("window.__errors"))
    # The page's follow loop catches a drawing error and draws again; to see it, count the
    # throws out of the page's own renderBackup.
    browser.evaluate("(() => { if (window.__drawErrors === undefined) { const orig = renderBackup; "
                     "window.__drawErrors = 0; window.renderBackup = (...a) => { try { return orig(...a); } "
                     "catch (e) { window.__drawErrors++; throw e; } }; } })()")
    before_draw = browser.evaluate("window.__drawErrors")
    control(browser, poison=1)
    check(browser.wait("!document.getElementById('preview').hidden && "
                       "document.getElementById('previewFolder').textContent === " + repr(FOLDER), timeout=15),
          "the page did not recover after a drawing error")
    check(browser.evaluate("window.__drawErrors") > before_draw and len(browser.evaluate("window.__errors")) >= before,
          "the drawing error never happened, so recovery was not proved")
    control(browser, phase="running")
    check(browser.wait("!document.getElementById('run').hidden"), "polling stopped after a drawing error")


def c_connection_error_text(browser, lang):
    control(browser, reset=True, failPosts=1)
    settle(browser)
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'no-connection')!r}"),
          "the connection error text did not show")
    clicked(browser, "#backupOpen")  # the next try works again
    check(browser.wait("!document.getElementById('preview').hidden"), "the page did not recover after a connection error")


def c_elapsed_time(browser, lang):
    control(browser, reset=True, phase="running", elapsed=725)
    check(browser.wait(f"document.getElementById('runElapsed').textContent === "
                       f"TEXTS[document.documentElement.lang].elapsed(725)"), "the elapsed time did not show during the run")
    check("12 min 05 s" in body(browser), f"the formatted time is wrong: {body(browser)[:300]}")
    check(browser.evaluate("!document.getElementById('runElapsed').hasAttribute('aria-live')"),
          "the elapsed line would be repeated by a screen reader every second")
    control(browser, elapsed=45)
    check(browser.wait("document.getElementById('runElapsed').textContent === TEXTS[document.documentElement.lang].elapsed(45)"),
          "a short elapsed time is wrong")
    control(browser, phase="finished", resultState="done", elapsed=725)
    check(browser.wait("document.getElementById('resultElapsed').textContent === TEXTS[document.documentElement.lang].elapsed(725)"),
          "the result did not keep the elapsed time")


def c_cancel_while_preparing(browser, lang):
    """While preparing there is a cancel button of its own (nothing is copied yet): going back
    leaves no preview and no error, and the focus is not lost when the drives return."""
    control(browser, reset=True, phase="planning")
    check(browser.wait("!document.getElementById('planningCancel').hidden && "
                       "document.getElementById('planningCancel').textContent === TEXTS[document.documentElement.lang].planningCancel"),
          "the cancel button did not show while preparing")
    check(browser.evaluate("document.getElementById('planningCancel').textContent !== "
                           "document.getElementById('backupCancel').textContent"),
          "the words of preparing are those of the copy, which has not started")
    clicked(browser, "#planningCancel")
    check(browser.wait("document.getElementById('planningCancel').hidden && !document.getElementById('drives').hidden"),
          "cancelling while preparing did not go back to the drives")
    check(browser.evaluate("document.getElementById('preview').hidden && "
                           "document.getElementById('backupError').textContent === ''"),
          "a cancel while preparing must not show a preview or an error")
    check(browser.evaluate("document.activeElement && document.getElementById('driveList').contains(document.activeElement)"),
          f"the focus was lost after the cancel: {browser.evaluate('document.activeElement && document.activeElement.id')}")


def c_acl_notes(browser, lang):
    """The ACL search: the explanation is always there, the per-distro notes match the state,
    and a distro without ACLs gets no note at all."""
    control(browser, reset=True, planDistros=[
        {"name": "Example-1", "size": 100, "acl": "elsewhere", "aclCount": 7},
        {"name": "Example-2", "size": 200, "acl": "logs", "aclCount": 3},
        {"name": "Example-3", "size": 300, "acl": "unknown", "aclCount": 0},
    ])
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden && "
                       "document.getElementById('previewAcls').children.length === 3"), "the preview never appeared")
    warnings = browser.evaluate("document.getElementById('previewWarnings').textContent")
    check(TEXTS(browser, "aclAlways") in warnings, "the ACL explanation did not show in the warnings")
    lines = browser.evaluate("Array.from(document.getElementById('previewAcls').children).map(li => li.textContent)")
    t = browser.evaluate("TEXTS[document.documentElement.lang].aclElsewhere(7)")
    expected = [f"Example-1: {t}",
                f"Example-2: {browser.evaluate('TEXTS[document.documentElement.lang].aclLogs(3)')}",
                f"Example-3: {browser.evaluate('TEXTS[document.documentElement.lang].aclUnknown()')}"]
    check(lines == expected, f"the per-distro notes are wrong: {lines}")
    classes = browser.evaluate("Array.from(document.getElementById('previewAcls').children).map(li => li.className)")
    check(classes == ["warn", "", ""], f"only the ACLs outside the logs are a warning: {classes}")
    check(browser.evaluate("!!(document.getElementById('previewAcls').compareDocumentPosition("
                           "document.getElementById('confirmSave')) & Node.DOCUMENT_POSITION_FOLLOWING)"),
          "the ACL notes must come before the tick")
    one = browser.evaluate("TEXTS[document.documentElement.lang].aclElsewhere(1)")
    check(("1 permiso extra" if lang == "es" else "1 extra permission ") in one, f"wrong singular: {one}")
    # ONE ACL is written in the singular in both notes, and the pronoun with it; several, in
    # the plural (L83).
    one_logs = browser.evaluate("TEXTS[document.documentElement.lang].aclLogs(1)")
    many_logs = browser.evaluate("TEXTS[document.documentElement.lang].aclLogs(3)")
    if lang == "es":
        check("no lo guarda" in one_logs and "no los guarda" not in one_logs, f"wrong singular in the logs: {one_logs}")
        check("no los guarda" in many_logs, f"wrong plural in the logs: {many_logs}")
        check("no lo guarda" in one and "no los guarda" not in one, f"wrong singular elsewhere: {one}")
        check("no los guarda" in t, f"wrong plural elsewhere: {t}")
    else:
        check("will not keep it" in one_logs and "will not keep them" not in one_logs, f"wrong singular in the logs: {one_logs}")
        check("will not keep them" in many_logs, f"wrong plural in the logs: {many_logs}")
        check("will not keep it" in one and "will not keep them" not in one, f"wrong singular elsewhere: {one}")
        check("will not keep them" in t, f"wrong plural elsewhere: {t}")
    # A distro without ACLs gets no note; the explanation is still there.
    control(browser, reset=True)
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden && "
                       "document.getElementById('previewAcls').children.length === 1"), "the second preview never appeared")
    lines = browser.evaluate("Array.from(document.getElementById('previewAcls').children).map(li => li.textContent)")
    check(lines == [f"Example-1: {browser.evaluate('TEXTS[document.documentElement.lang].aclElsewhere(7)')}"],
          f"a distro without ACLs got a note: {lines}")
    check(TEXTS(browser, "aclAlways") in browser.evaluate("document.getElementById('previewWarnings').textContent"),
          "the ACL explanation did not show in the second preview")


def c_hostile_names_as_text(browser, lang):
    control(browser, reset=True, planDistros=[{"name": HOSTILE, "size": 1000000}])
    settle(browser)
    clicked(browser, "#backupOpen")
    check(browser.wait("!document.getElementById('preview').hidden && "
                       "document.getElementById('previewDistros').textContent.indexOf(" + repr(HOSTILE) + ") === 0"),
          "the hostile distro did not show")
    check(HOSTILE in body(browser), "the hostile name did not appear as text")
    check(browser.evaluate("window.__pwned === undefined && !document.querySelector('#backup img, #list img')"),
          "the hostile name became HTML")


def c_no_horizontal_scroll_at_420(browser, lang):
    control(browser, reset=True, phase="finished", resultState="done",
            result={"state": "done", "folder": FOLDER + "\\very-long-name-of-a-copied-environment",
                    "copied": ["Example-1", "Example-2"], "missing": [], "problem": None, "cleanupFailed": []})
    settle(browser)
    browser.call("Emulation.setDeviceMetricsOverride", width=420, height=800, deviceScaleFactor=1, mobile=False)
    try:
        check(browser.wait("!document.getElementById('result').hidden"), "the result did not show at 420 px")
        time.sleep(1.2)
        check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
              f"horizontal scroll at 420 px: {browser.evaluate('document.documentElement.scrollWidth')}")
    finally:
        browser.call("Emulation.clearDeviceMetricsOverride")


CHECKS = [
    (c_chosen_drive_kept_across_refreshes, "chosen drive kept across refreshes"),
    (c_tick_required_for_each_preview, "tick required for each preview"),
    (c_refusals_visible_and_cleared_on_a_phase_change, "refusals visible and cleared on a phase change"),
    (c_focus_after_prepare_start_and_in_the_finished_state, "focus after Prepare, Start and in the finished state"),
    (c_close_warning, "close warning"),
    (c_no_zero_bytes_between_distros, "no '0 B' between distros"),
    (c_unknown_drives_note, "unknown drives note"),
    (c_retry_after_a_failure, "retry after a failure"),
    (c_blocked_program, "blocked program"),
    (c_cancel_while_preparing, "cancel while preparing"),
    (c_recovery_after_a_drawing_error, "recovery after a drawing error"),
    (c_connection_error_text, "connection error text"),
    (c_elapsed_time, "elapsed time"),
    (c_acl_notes, "ACL notes"),
    (c_hostile_names_as_text, "hostile names as text"),
    (c_no_horizontal_scroll_at_420, "no horizontal scroll at 420 px"),
]


def run_suite(browser, lang):
    results = []
    set_language(browser, lang)
    browser.call("Emulation.setDeviceMetricsOverride", width=1000, height=720, deviceScaleFactor=1, mobile=False)
    for function, name in CHECKS:
        try:
            function(browser, lang)
            results.append((name, True, ""))
        except (Failure, RuntimeError) as error:
            results.append((name, False, str(error)))
    # A poisoned drawing is expected to have thrown exactly once per suite.
    expected_exceptions = sum(1 for name, _, _ in results if name == "recovery after a drawing error")
    results.append(("no policy violation and no unexpected page errors", True, ""))
    violations = [line for line in browser.console
                  if re.search(r"Refused|Content Security Policy|violat|net::ERR", line)
                  # the connection error check drops one request on purpose
                  and not ("ERR_EMPTY_RESPONSE" in line and "/api/backup/" in line)]
    if violations:
        results[-1] = ("no policy violation and no unexpected page errors", False, "; ".join(violations[:3]))
    elif browser.exceptions > expected_exceptions:
        results[-1] = ("no policy violation and no unexpected page errors", False,
                       "unexpected page errors: " + "; ".join(browser.console[:3]))
    return results


def main():
    browser_path = find_browser()
    if not browser_path:
        print("check: no headless Chromium found (or WWM_BROWSER is not a program). Set WWM_BROWSER to the browser's path, "
              "or install Playwright's Chromium (python3 -m playwright install chromium).")
        return 3
    print(f"check: {browser_path}")
    # The browser is spawned before the server so the DevTools pipes land exactly on file
    # descriptors 3 and 4, where Chromium expects them.
    browser = Browser(browser_path)
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    global SERVER
    SERVER = f"http://127.0.0.1:{server.server_address[1]}"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    everything_ok = True
    try:
        browser.open(SERVER + "/")
        for lang in ("es", "en"):
            for name, ok, detail in run_suite(browser, lang):
                print(f"{'ok  ' if ok else 'FAIL'} [{lang}] {name}" + (f": {detail}" if detail else ""))
                everything_ok &= ok
    finally:
        browser.close()
        server.shutdown()
    return 0 if everything_ok else 1


if __name__ == "__main__":
    sys.exit(main())
