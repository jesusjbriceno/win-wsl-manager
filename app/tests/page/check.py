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
    "refuseNext": None, "failPosts": 0, "failBackupGets": 0, "failAnalysisGets": 0,
    "poison": 0, "freeDrift": False,
    # The analysis part (W1-W8): its phase, the result or error shown, the environments the
    # page may offer, and one refusal for the next analysis request.
    "analysisPhase": "idle", "analysisResult": None, "analysisError": None,
    "envs": [{"guid": "guid-example-1", "name": "Example-1", "other": False},
             {"guid": "guid-docker", "name": "docker-helper", "other": True},
             {"guid": "guid-hostile", "name": HOSTILE, "other": False}],
    "envUnreadable": False,
    "analysisRefuseNext": None,
    # Accepted starts whose analysis ends as an error before the next poll (one entry per
    # start, popped in order), and how many times the page read the environments.
    "analysisStartErrors": [], "envFetches": 0,
    # Every start request the page sent, so the checks can read exactly what traveled.
    "analysisStarts": [],
    # Test switches of the first screen: no distros, or a WSL that cannot be read; the state
    # word the inventory reports for the distros (P2: it must not go stale).
    "noDistros": False, "wslAbsent": False, "wslUnknown": False, "distroState": "Stopped",
    # Deterministic ordering hooks: hold the next accepted start response, or the next idle
    # analysis state GET, until the check releases it.
    "holdStartPost": False, "holdIdleGet": False, "idleGetHeld": False,
}

S = {}
START_POST_RELEASE = threading.Event()
IDLE_GET_RELEASE = threading.Event()
START_POST_RELEASE.set()
IDLE_GET_RELEASE.set()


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
    if S["wslAbsent"]:
        return {"windows_host": {"status": "present", "value": {"product_name": "Example OS", "display_version": "26H1", "build": "29999"}},
                "wsl": {"status": "absent"}}
    if S["wslUnknown"]:
        return {"windows_host": {"status": "present", "value": {"product_name": "Example OS", "display_version": "26H1", "build": "29999"}},
                "wsl": {"status": "unknown", "reason": "fake"}}
    distros = [] if S["noDistros"] else [{"name": "Example-1", "is_default": True, "state": S["distroState"], "version": "2"},
                                         {"name": HOSTILE, "is_default": False, "state": S["distroState"], "version": "2"}]
    return {"windows_host": {"status": "present", "value": {"product_name": "Example OS", "display_version": "26H1", "build": "29999"}},
            "wsl": {"status": "present", "value": {"version": {"status": "present", "value": "3.0.0.0"},
                                                   "distros": {"status": "present", "value": distros}}}}


# The component groups of the engine, as the analysis state carries them (W2).
GROUPS = [
    {"id": "basic", "default": True, "tools": ["bash", "git", "curl", "wget", "jq"]},
    {"id": "terminal", "default": False,
     "tools": ["ripgrep", "fd", "fzf", "zoxide", "eza", "starship", "lazygit", "delta", "fastfetch", "ghostty", "nerd-font"]},
    {"id": "development", "default": False, "tools": ["node", "npm", "python3", "pip3", "go", "dotnet", "opencode"]},
    {"id": "editor", "default": False, "tools": ["neovim"]},
]


def analysis_state_json():
    return json.dumps({"token": TOKEN, "phase": S["analysisPhase"], "groups": GROUPS,
                       "result": S["analysisResult"], "error": S["analysisError"],
                       "checking": None}).encode()


def environments_json():
    S["envFetches"] = S.get("envFetches", 0) + 1
    return json.dumps({"ok": True, "unreadable": S["envUnreadable"], "environments": S["envs"]}).encode()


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
        START_POST_RELEASE.set()
        IDLE_GET_RELEASE.set()
    for key in ("phase", "preview", "progress", "result", "error", "blocked", "drives",
                "drivesKnown", "closeRequested", "refuseNext", "failPosts", "failBackupGets",
                "failAnalysisGets", "poison", "freeDrift", "elapsed", "planDistros", "planId",
                "analysisPhase", "analysisResult", "analysisError", "envs", "envUnreadable",
                "analysisRefuseNext", "analysisStartErrors", "envFetches",
                "noDistros", "wslAbsent", "wslUnknown", "distroState",
                "holdStartPost", "holdIdleGet", "idleGetHeld"):
        if key in kw:
            S[key] = kw[key]
    if "holdStartPost" in kw:
        if kw["holdStartPost"]:
            START_POST_RELEASE.clear()
        else:
            START_POST_RELEASE.set()
    if "holdIdleGet" in kw:
        S["idleGetHeld"] = False
        if kw["holdIdleGet"]:
            IDLE_GET_RELEASE.clear()
        else:
            IDLE_GET_RELEASE.set()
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
            if S["failBackupGets"]:
                S["failBackupGets"] -= 1
                return self.reply(500, "application/json; charset=utf-8", b"{}")
            return self.reply(200, "application/json; charset=utf-8", state_json())
        if path == "/api/analysis/state":
            if S["failAnalysisGets"]:
                S["failAnalysisGets"] -= 1
                return self.reply(500, "application/json; charset=utf-8", b"{}")
            if S["holdIdleGet"] and S["analysisPhase"] == "idle" and not S["idleGetHeld"]:
                # Hold one old idle observation; later requests continue normally.
                S["holdIdleGet"] = False
                S["idleGetHeld"] = True
                snapshot = analysis_state_json()
                IDLE_GET_RELEASE.wait(15)
                return self.reply(200, "application/json; charset=utf-8", snapshot)
            return self.reply(200, "application/json; charset=utf-8", analysis_state_json())
        if path == "/api/analysis/environments":
            return self.reply(200, "application/json; charset=utf-8", environments_json())
        self.reply(404, "text/plain; charset=utf-8", b"")

    def do_POST(self):
        path = self.path.split("?")[0]
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length).decode("utf-8", "replace")
        if path == "/__control":
            return self.reply(200, "application/json; charset=utf-8", json.dumps(apply_control(**json.loads(body))).encode())
        if not path.startswith("/api/backup/") and not path.startswith("/api/analysis/"):
            return self.reply(404, "text/plain; charset=utf-8", b"")
        if S["failPosts"]:
            S["failPosts"] -= 1
            self.close_connection = True  # no answer at all: the page cannot talk to the program
            return
        if not token_ok(self):
            return self.reply(403, "application/json; charset=utf-8", refused("refused"))
        if path.startswith("/api/analysis/"):
            return self.reply(200, "application/json; charset=utf-8", self.analysis_post(path[len("/api/analysis/"):], body))
        if S["refuseNext"]:
            code, S["refuseNext"] = S["refuseNext"], None
            return self.reply(200, "application/json; charset=utf-8", refused(code))
        answer = self.backup_post(path[len("/api/backup/"):], body)
        return self.reply(200, "application/json; charset=utf-8", answer)

    def analysis_post(self, action, body):
        if action == "start":
            if S["analysisRefuseNext"]:
                code, S["analysisRefuseNext"] = S["analysisRefuseNext"], None
                return refused(code)
            # The program refuses these before any thread starts (E1); the fake says the same.
            asked = json.loads(body or "{}")
            if not (asked.get("guid") or "").strip():
                return refused("unknown-distro")
            known = [tool for group in GROUPS for tool in group["tools"]]
            ids = asked.get("ids") or []
            if not ids:
                return refused("nothing-chosen")
            if any(one not in known for one in ids):
                return refused("unknown-id")
            # The page may send only the GUID, known ids and the consent (W7): whatever else
            # travels is recorded, and the checks read it.
            S["analysisStarts"].append(json.loads(body or "{}"))
            if S["analysisStartErrors"]:
                # Accepted (ok:true) but its analysis already ended as an error before the
                # next poll, exactly like the engine's thread finishing at once.
                S["analysisPhase"] = "error"
                S["analysisError"] = S["analysisStartErrors"].pop(0)
                S["analysisResult"] = None
            else:
                S["analysisPhase"] = "checking"
                S["analysisError"] = None
            if S["holdStartPost"]:
                START_POST_RELEASE.wait(15)
            return json.dumps({"ok": True}).encode()
        if action == "cancel":
            S["analysisPhase"] = "idle"
            S["analysisResult"] = None
            S["analysisError"] = None
            return json.dumps({"ok": True}).encode()
        return refused("refused")

    def backup_post(self, action, body):
        if action == "preview":
            # The backup and the analysis share one busy place (W6).
            if S["phase"] in ("planning", "running") or S["analysisPhase"] == "checking":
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


def tc(browser, expression):
    """One call into the page's own texts, evaluated whole (some texts are functions)."""
    return browser.evaluate(f"TEXTS[document.documentElement.lang].{expression}")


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


def wait_analysis_idle(browser):
    """The page's own view of the analysis must be idle before a start can be clicked: a poll
    may still carry the previous check's state."""
    check(browser.wait("typeof analysis !== 'undefined' && analysis && analysis.phase === 'idle'"),
          "the page still saw the previous analysis")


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


# --- The analysis of one environment (T5a, W1-W8) --------------------------------

def analysis_words(browser, lang, code):
    """The page's own words for an analysis code, read from the real page script."""
    return browser.evaluate(f"analysisWords({code!r})")


def group_of(tool):
    return next(group["id"] for group in GROUPS if tool in group["tools"])


def needs_start_result(ticked):
    """The JSON the real engine answers for a stopped environment (engine/src/analysis.rs):
    the chosen components, every one not-checked."""
    return {"guid": "guid-example-1", "name": "Example-1", "state": "needs-start", "started": False,
            "defaultUserRoot": False, "loginShell": "unknown",
            "tools": [{"id": one, "group": group_of(one), "state": "not-checked", "version": None,
                       "origin": None, "notes": [], "configs": [], "copies": []} for one in ticked]}


def failed_shell_result():
    """The engine's answer when the login shell failed: commands are not checked, but Nerd
    Fonts are looked at on their own and can still be Missing (engine/src/analysis.rs)."""
    return {"guid": "guid-example-1", "name": "Example-1", "state": "analysed", "started": False,
            "defaultUserRoot": False, "loginShell": "failed",
            "tools": [
                {"id": "bash", "group": "basic", "state": "not-checked", "version": None, "origin": None,
                 "notes": [], "configs": [], "copies": []},
                {"id": "nerd-font", "group": "terminal", "state": "missing", "version": None, "origin": None,
                 "notes": [], "configs": [], "copies": []},
            ]}


def analysis_result():
    """A result with one component in every state, notes, copies and configs (W5)."""
    return {"guid": "guid-example-1", "name": "Example-1", "state": "analysed", "started": True,
            "defaultUserRoot": False, "loginShell": "failed",
            "tools": [
                {"id": "git", "group": "basic", "state": "ready", "version": "2.43.0", "origin": "apt", "notes": ["git-no-name", "git-no-email"], "configs": [], "copies": []},
                {"id": "bash", "group": "basic", "state": "ready", "version": "5.2.1", "origin": "user folder", "notes": [], "configs": [], "copies": ["Homebrew", "snap"]},
                {"id": "curl", "group": "basic", "state": "old", "version": "1.0.0", "origin": "apt", "notes": [], "configs": [], "copies": ["NVM"]},
                {"id": "jq", "group": "basic", "state": "missing", "version": None, "origin": None, "notes": [], "configs": [], "copies": []},
                {"id": "fd", "group": "terminal", "state": "not-found-by-terminal", "version": None, "origin": "user folder", "notes": [], "configs": [], "copies": []},
                {"id": "node", "group": "development", "state": "not-checked", "version": None, "origin": None, "notes": ["loaded-by-shell"], "configs": [], "copies": []},
                {"id": "dotnet", "group": "development", "state": "not-checked", "version": None, "origin": None, "notes": ["dotnet-no-sdk"], "configs": [], "copies": []},
                {"id": "neovim", "group": "editor", "state": "ready", "version": "0.10.2", "origin": "system", "notes": ["nvim-configs"], "configs": ["my-setup", "all-in-one"], "copies": []},
            ]}


def c_analysis_offered_by_the_real_state(browser, lang):
    """W1: offered only with distros, next to the backup, with what is not built yet as text."""
    control(browser, reset=True)
    check(browser.wait("!document.getElementById('analysis').hidden"), "the analysis did not show with distros")
    check(browser.evaluate("!document.getElementById('backup').hidden"), "the backup disappeared when the analysis appeared")
    check(browser.evaluate("document.getElementById('analysisTitle').textContent === TEXTS[document.documentElement.lang].analysisTitle"),
          "the review heading did not show")
    not_yet = browser.evaluate("document.getElementById('analysisNotYet').textContent")
    check(TEXTS(browser, "createNotYet") in not_yet and TEXTS(browser, "installNotYet") in not_yet,
          f"the not-available choices were not said as text: {not_yet}")
    check(not browser.evaluate("!!document.querySelector('#analysisNotYet button')"), "a not-available choice became a button")
    # Without distros, or with WSL absent or unreadable, nothing is offered: the page learns
    # the new state when the user asks it to check again (W1). The not-available text stays,
    # as text, in every ready state (W1).
    control(browser, reset=True, noDistros=True)
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('analysis').hidden"), "the analysis was offered without distros")
    check(browser.wait("!document.getElementById('analysisNotYet').hidden && document.getElementById('analysisNotYet').getClientRects().length > 0 && document.getElementById('analysisNotYet').textContent.indexOf(TEXTS[document.documentElement.lang].createNotYet) === 0"),
          "the not-available text did not show without environments")
    control(browser, reset=True, wslAbsent=True)
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('analysis').hidden"), "the analysis was offered without WSL")
    check(browser.wait("!document.getElementById('analysisNotYet').hidden && document.getElementById('analysisNotYet').getClientRects().length > 0"), "the not-available text did not show without WSL")
    control(browser, reset=True, wslUnknown=True)
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('analysis').hidden"), "the analysis was offered with an unreadable WSL")
    check(browser.wait("!document.getElementById('analysisNotYet').hidden && document.getElementById('analysisNotYet').getClientRects().length > 0"), "the not-available text did not show with an unreadable WSL")
    # And the page goes back to its own real state for the checks that follow.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("!document.getElementById('analysis').hidden && !document.getElementById('backup').hidden"),
          "the page did not go back to the distros")


def c_analysis_chooser_steps(browser, lang):
    """W2: environment with its state word and default mark, other programs apart, one tick
    per component in four groups with all/none per group."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("!document.getElementById('envList').hidden && document.getElementById('envList').children.length >= 1"),
          "the environment chooser never filled")
    radios = browser.evaluate("Array.from(document.querySelectorAll('#envList input')).map(i => i.value)")
    check(radios == ["guid-example-1", "guid-hostile"], f"the environments of other programs became choices: {radios}")
    check(browser.evaluate("document.querySelector('#envList input').checked"), "the default environment was not preselected")
    labels = browser.evaluate("Array.from(document.querySelectorAll('#envList label')).map(l => l.textContent)")
    state_word = browser.evaluate("TEXTS[document.documentElement.lang].states.Stopped")
    check(all(state_word in label for label in labels), f"the state word of the environment was missing: {labels}")
    check(TEXTS(browser, "isDefault") in labels[0], f"the default mark was missing: {labels[0]}")
    others = browser.evaluate("document.getElementById('otherPrograms').textContent")
    check("docker-helper" in others and TEXTS(browser, "otherPrograms") in others, f"the other programs were not explained apart: {others}")
    check(not browser.evaluate("!!document.querySelector('#otherPrograms input')"), "an environment of another program became a choice")
    # One tick per component, four groups, the basic one ticked by default.
    ticks = browser.evaluate("Array.from(document.querySelectorAll('#compGroups input')).map(i => i.dataset.id)")
    expected = [tool for group in GROUPS for tool in group["tools"]]
    check(sorted(ticks) == sorted(expected), f"the ticks are not one per component: {ticks}")
    checked = browser.evaluate("Array.from(document.querySelectorAll('#compGroups input:checked')).map(i => i.dataset.id)")
    check(sorted(checked) == sorted(GROUPS[0]["tools"]), f"the defaults were wrong: {checked}")
    heads = browser.evaluate("Array.from(document.querySelectorAll('#compGroups legend')).map(l => l.textContent)")
    check(heads == [TEXTS(browser, "groupNames")[group["id"]] for group in GROUPS], f"the group names are wrong: {heads}")
    # All/none per group, without losing the ticks of the others.
    try:
        browser.evaluate("document.querySelector('#compGroups button[data-action=none][data-group=basic]').click()")
        check(browser.evaluate("Array.from(document.querySelectorAll('#compGroups input:checked')).length") == 0, "none did not clear its group")
        browser.evaluate("document.querySelector('#compGroups button[data-action=all][data-group=terminal]').click()")
        checked = browser.evaluate("Array.from(document.querySelectorAll('#compGroups input:checked')).map(i => i.dataset.id)")
        check(sorted(checked) == sorted(GROUPS[1]["tools"]), f"all did not tick its group alone: {checked}")
        browser.evaluate("document.querySelector('#compGroups button[data-action=all][data-group=basic]').click()")
    finally:
        # Leave the defaults for the checks that follow.
        browser.evaluate("document.querySelector('#compGroups button[data-action=none][data-group=terminal]').click()")


def c_analysis_promise_start_cancel_and_busy(browser, lang):
    """W3 and W6: what the page says before starting, the cancel of its own, and the words
    when something else is already running."""
    control(browser, reset=True)
    check(browser.wait("!document.getElementById('analysisPromise').hidden"), "the promise did not show before starting")
    promise = browser.evaluate("document.getElementById('analysisPromise').textContent")
    check(TEXTS(browser, "promiseNoChange") in promise, "the promise did not say that nothing is installed or changed")
    check(TEXTS(browser, "promiseOwnUser") in promise, "the promise did not say that the environment's own user runs their start-up files")
    check(TEXTS(browser, "promiseTime") in promise, "the promise did not say how long it can take")
    start_button = browser.evaluate("document.getElementById('analysisStart').textContent")
    check(start_button == TEXTS(browser, "analysisStart"), "the start button did not show its words")
    clicked(browser, "#analysisStart")
    check(browser.wait("document.getElementById('analysisChecking').hidden === false"), "the checking state never showed")
    starts = control_state(browser)["analysisStarts"]
    check(len(starts) == 1, f"the start request did not arrive: {starts}")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'analysisStatus'"),
          f"the focus left the checking state: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    cancel_button = browser.evaluate("document.getElementById('analysisCancel').textContent")
    check(cancel_button == TEXTS(browser, "analysisCancel"), "the cancel button did not show its words")
    clicked(browser, "#analysisCancel")
    check(browser.wait("document.getElementById('analysisChecking').hidden && !document.getElementById('analysisChoose').hidden"),
          "cancelling did not go back to the chooser")
    check(browser.evaluate("document.getElementById('analysisError').textContent === ''"), "a cancel showed an error")
    # One analysis at a time, and never together with a backup: the refusal has words (W6).
    control(browser, analysisRefuseNext="busy", phase="planning")
    settle(browser)
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'busy')!r}"),
          "the busy refusal was not visible with its words")


def c_analysis_needs_start_consent(browser, lang):
    """W4: a stopped environment is explained, the consent is one request for one
    environment, the ids the user chose survive a language change and a redraw, and going
    back cancels."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    # The user ticks one component beyond the defaults before starting.
    browser.evaluate("document.querySelector('#compGroups input[data-id=neovim]').click()")
    try:
        clicked(browser, "#analysisStart")
        check(browser.wait("document.getElementById('analysisChecking').hidden === false"), "the analysis did not start")
        chosen = sorted(control_state(browser)["analysisStarts"][0]["ids"])
    # The stopped environment comes back with the components the user chose, exactly as the
    # real engine answers (every one not-checked).
        control(browser, analysisPhase="done", analysisResult=needs_start_result(chosen))
        check(browser.wait("!document.getElementById('needsStart').hidden"), "the needs-start explanation never showed")
        text = browser.evaluate("document.getElementById('needsStartText').textContent")
        check(tc(browser, "needsStartExplain('Example-1')") in text and TEXTS(browser, "needsStartAsk") in text, f"the explanation was incomplete: {text}")
        check(browser.evaluate("document.getElementById('analysisResult').hidden"), "an empty needs-start result was drawn")
        # A language change must not lose or swap what the user chose.
        clicked(browser, f'[data-lang="{"en" if lang == "es" else "es"}"]')
        check(browser.wait("!document.getElementById('needsStart').hidden"), "the explanation was lost by the language change")
        clicked(browser, "#analysisStartStopped")
        check(browser.wait("document.getElementById('analysisChecking').hidden === false"), "continuing did not start the analysis")
        starts = control_state(browser)["analysisStarts"]
        check(len(starts) == 2 and starts[1]["allowStart"] is True, f"the consent did not travel with the request: {starts}")
        check(starts[1]["guid"] == "guid-example-1", f"the consent went to another environment: {starts}")
        check(sorted(starts[1]["ids"]) == chosen, f"the original choice was lost or swapped: {starts[1]} vs {chosen}")
        # The consent was spent: asked again, the page shows the explanation once more, and the
        # next request carries its own consent.
        control(browser, analysisPhase="done", analysisResult=needs_start_result(chosen))
        check(browser.wait("!document.getElementById('needsStart').hidden"), "the explanation did not come back for a new request")
        clicked(browser, "#analysisStartStopped")
        check(browser.wait("document.getElementById('analysisChecking').hidden === false"),
              "the second consent did not start the analysis")
        starts = control_state(browser)["analysisStarts"]
        check(len(starts) == 3 and starts[2]["allowStart"] is True, f"the second consent did not travel: {starts}")
        # Going back is a cancel, without a result or an error.
        control(browser, analysisPhase="done", analysisResult=needs_start_result(chosen))
        settle(browser)
        clicked(browser, "#analysisStopBack")
        check(browser.wait("document.getElementById('needsStart').hidden && !document.getElementById('analysisChoose').hidden"),
              "going back did not return to the chooser")
        # A stray click on the stopped consent handler with no result must not set the
        # in-flight guard and block the next real start.
        wait_analysis_idle(browser)
        browser.evaluate("document.getElementById('analysisStartStopped').click()")
        time.sleep(0.3)
        clicked(browser, "#analysisStart")
        check(browser.wait("document.getElementById('analysisChecking').hidden === false"),
              "the stopped consent handler without a result blocked the next start")
    finally:
        set_language(browser, lang)
        browser.evaluate("document.querySelector('#compGroups input[data-id=neovim]')?.click()")


def c_analysis_result_words_signs_and_summary(browser, lang):
    """W5: one word and one sign per state, version, origin, other copies and notes in plain
    words, a summary count, and why 'not checked' is not 'missing'."""
    control(browser, reset=True, analysisPhase="done", analysisResult=analysis_result())
    check(browser.wait("!document.getElementById('analysisResult').hidden"), "the result never showed")
    body_text = body(browser)
    words_by_state = TEXTS(browser, "stateWords")
    signs = browser.evaluate("TEXTS[document.documentElement.lang].stateSigns")
    rows = browser.evaluate("Array.from(document.querySelectorAll('#analysisGroups li')).map(li => li.textContent)")
    check(len(rows) == 8, f"the rows are not one per component: {rows}")
    # A word and a sign per state, never colour alone: every row carries both.
    for tool in analysis_result()["tools"]:
        name = browser.evaluate(f"TEXTS[document.documentElement.lang].tools[{tool['id']!r}]") or tool["id"]
        row = next(one for one in rows if name in one)
        check(words_by_state[tool["state"]] in row, f"the state word of {tool['id']} is missing: {row}")
        check(signs[tool["state"]] in row, f"the sign of {tool['state']} is missing: {row}")
    # The exact words of the task, in Spanish (and their English pair in the English run).
    for state in words_by_state:
        check(words_by_state[state] in body_text, f"the word for {state} did not show")
    check(tc(browser, "version('2.43.0')") in body_text, "the version did not show")
    check(tc(browser, "origin('apt')") in body_text, "the origin did not show")
    check(("Viene del sistema" if lang == "es" else "Comes from the system") in body_text, "the system origin reads badly")
    check(tc(browser, "copies('Homebrew, snap')") in body_text, "the other copies did not show")
    check(browser.evaluate("TEXTS[document.documentElement.lang].gitNoName") == ("A Git le falta tu nombre." if lang == "es" else "Git is missing your name."),
          f"the git-no-name wording is wrong: {browser.evaluate('TEXTS[document.documentElement.lang].gitNoName')}")
    started = browser.evaluate("TEXTS[document.documentElement.lang].startedNote")
    check("no lo detiene" in started if lang == "es" else "does not stop it" in started,
          f"the started note claims the environment is stopped again: {started}")
    check(browser.evaluate("TEXTS[document.documentElement.lang].loadedByShell.indexOf('NVM')") == -1,
          "the loaded-by-shell note explains more than the engine proves")
    check(browser.evaluate("document.getElementById('analysisNotes').getAttribute('aria-label')") == tc(browser, "notesLabel"),
          "the notes label did not follow the language")
    check(tc(browser, "gitNoName") in body_text, "the git-no-name note did not show")
    check(tc(browser, "gitNoEmail") in body_text, "the git-no-email note did not show")
    check(tc(browser, "loadedByShell") in body_text, "the loaded-by-shell note did not show")
    check(tc(browser, "dotnetNoSdk") in body_text, "the dotnet-no-sdk note did not show")
    check(tc(browser, "nvimConfigs('my-setup, all-in-one')") in body_text, "the Neovim configurations did not show")
    check(TEXTS(browser, "startedNote") in body_text, "the started note did not show (W5: a started environment is said)")
    check(TEXTS(browser, "shellFailedNote") in body_text, "the failed-shell note did not show (W5: a failed shell is said)")
    check(TEXTS(browser, "notCheckedNote") in body_text, "the not-checked note did not say why it is not 'missing'")
    # The summary counts every state once, and only the ones present.
    counts = {}
    for tool in analysis_result()["tools"]:
        counts[tool["state"]] = counts.get(tool["state"], 0) + 1
    order = ["ready", "old", "not-found-by-terminal", "missing", "not-checked"]
    expected = f"Example-1: " + " \u00b7 ".join(f"{TEXTS(browser, 'summaryLabels')[state]}: {counts[state]}" for state in order if state in counts)
    summary = browser.evaluate("document.getElementById('analysisSummary').textContent")
    check(summary == expected, f"the summary is wrong: {summary!r} != {expected!r}")
    check("Example-1" in summary, f"the result did not name the environment: {summary}")
    # The name stays after a language change, and it comes from the program's result, so it
    # also survives a reload.
    clicked(browser, f'[data-lang="{"en" if lang == "es" else "es"}"]')
    check(browser.wait("document.getElementById('analysisSummary').textContent.indexOf('Example-1') !== -1"),
          "the name was lost by the language change")
    set_language(browser, lang)
    check(browser.wait("document.getElementById('analysisSummary').textContent.indexOf('Example-1') !== -1"),
          "the name was lost by going back to the first language")
    # Q3: with a failed login shell commands stay "could not be checked" (never "missing"),
    # but absent Nerd Fonts are still Missing on their own; the note qualifies the commands.
    control(browser, analysisPhase="done", analysisResult=failed_shell_result())
    check(browser.wait("document.getElementById('analysisGroups').textContent.indexOf("
                       + repr(browser.evaluate("TEXTS[document.documentElement.lang].tools['nerd-font']")) + ") !== -1"),
          "the failed-shell result did not show")
    failed_rows = browser.evaluate("Array.from(document.querySelectorAll('#analysisGroups li')).map(li => li.textContent)")
    nerd_name = browser.evaluate("TEXTS[document.documentElement.lang].tools['nerd-font']")
    nerd_row = next((one for one in failed_rows if nerd_name in one), "")
    check(TEXTS(browser, "stateWords")["missing"] in nerd_row,
          f"absent Nerd Fonts are not Missing with a failed shell: {nerd_row}")
    bash_row = next((one for one in failed_rows if "Bash" in one), "")
    check(TEXTS(browser, "stateWords")["not-checked"] in bash_row,
          f"a command with a failed shell is not 'not checked': {bash_row}")
    note = TEXTS(browser, "shellFailedNote")
    if lang == "es":
        check("comandos" in note and "fuentes Nerd" in note,
              f"the failed-shell note does not qualify commands only: {note}")
    else:
        check("Commands" in note and "Nerd Fonts" in note,
              f"the failed-shell note does not qualify commands only: {note}")
    check(note in body(browser), "the qualified failed-shell note did not show")


def c_analysis_codes_and_notes_have_words(browser, lang):
    """Every code the analysis can answer with, and every note of the engine, has a sentence
    in this language; every component has a plain name."""
    codes = ["nothing-chosen", "unknown-id", "unknown-distro", "registry-unreadable", "state-unreadable",
             "distro-changed", "cancelled", "refused", "busy", "internal-error", "no-connection"]
    for code in codes:
        sentence = analysis_words(browser, lang, code)
        check(isinstance(sentence, str) and len(sentence) > 10, f"the code {code} has no sentence in {lang}")
    notes = ["loaded-by-shell", "git-no-name", "git-no-email", "dotnet-no-sdk", "nvim-configs"]
    for note in notes:
        sentence = browser.evaluate(f"noteWords({note!r}, [])")
        check(isinstance(sentence, str) and len(sentence) > 10, f"the note {note} has no sentence in {lang}")
    tools = browser.evaluate("Object.keys(TEXTS[document.documentElement.lang].tools)")
    expected = [tool for group in GROUPS for tool in group["tools"]]
    check(sorted(tools) == sorted(expected), f"a component has no plain name in {lang}: {sorted(set(expected) - set(tools))}")
    names = browser.evaluate("Array.from(document.querySelectorAll('#compGroups label')).map(l => l.textContent)")
    for tool in expected:
        name = browser.evaluate(f"TEXTS[document.documentElement.lang].tools[{tool!r}]")
        check(any(name in one for one in names), f"the name of {tool} did not show in the chooser")


def c_analysis_start_sends_only_what_is_allowed(browser, lang):
    """W7: the page sends only the GUID, known ids and the consent; names and Docker's
    environments never travel, and a hostile name stays text."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the environment chooser never filled")
    wait_analysis_idle(browser)
    clicked(browser, "#analysisStart")
    check(browser.wait("document.getElementById('analysisChecking').hidden === false"), "the analysis did not start")
    starts = control_state(browser)["analysisStarts"]
    check(len(starts) == 1, f"one request was expected: {starts}")
    check(set(starts[0].keys()) == {"guid", "ids", "allowStart"}, f"the page sent more than GUID, ids and consent: {starts[0]}")
    known = [tool for group in GROUPS for tool in group["tools"]]
    check(all(one in known for one in starts[0]["ids"]), f"an unknown id travelled: {starts[0]}")
    check(starts[0]["guid"] == "guid-example-1", f"the chosen GUID did not travel: {starts[0]}")
    check("docker-helper" not in json.dumps(starts), "the environments of other programs travelled")
    # The hostile name of the chooser stays text, never HTML.
    check(HOSTILE in browser.evaluate("document.getElementById('envList').textContent"), "the hostile name did not appear as text")
    check(browser.evaluate("window.__pwned === undefined && !document.querySelector('#analysis img, #analysis script')"),
          "a hostile name became HTML")
    # And the result carries no paths either: the page only reads what the state brings.
    control(browser, analysisPhase="done", analysisResult=analysis_result())
    check(browser.wait("!document.getElementById('analysisResult').hidden"), "the result did not show")
    check(browser.evaluate("window.__pwned === undefined"), "the result turned into HTML")


def c_analysis_420_and_focus(browser, lang):
    """W8: the result fits at 420 px and the focus is kept from the result into the chooser."""
    control(browser, reset=True, analysisPhase="done", analysisResult=analysis_result())
    check(browser.wait("!document.getElementById('analysisResult').hidden"), "the result did not show")
    browser.call("Emulation.setDeviceMetricsOverride", width=420, height=800, deviceScaleFactor=1, mobile=False)
    try:
        time.sleep(1.2)
        check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
              f"horizontal scroll at 420 px: {browser.evaluate('document.documentElement.scrollWidth')}")
    finally:
        browser.call("Emulation.clearDeviceMetricsOverride")
    # Going back keeps the keyboard in the page.
    clicked(browser, "#analysisBack")
    check(browser.wait("!document.getElementById('analysisChoose').hidden"), "going back did not return to the chooser")
    check(browser.evaluate("!!document.activeElement && document.getElementById('analysis').contains(document.activeElement)"),
          "the focus was lost after going back")


def c_analysis_environments_are_reread_and_the_choice_is_kept(browser, lang):
    """P2/W2: every check reads the environments again, the state words and the default mark
    follow the inventory, and the user's choice survives when the environment still exists."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("!document.getElementById('envList').hidden && document.getElementById('envList').children.length >= 1"),
          "the chooser never filled")
    clicked(browser, 'input[name="analysisEnv"][value="guid-example-1"]')
    # A new environment appears and the removed one goes away, after the user checks again.
    control(browser, envs=[{"guid": "guid-example-1", "name": "Example-1", "other": False},
                           {"guid": "guid-example-2", "name": "Example-2", "other": False}],
            distroState="Running")
    clicked(browser, "#again")
    check(browser.wait("Array.from(document.querySelectorAll('#envList input')).map(i => i.value).join(',') === 'guid-example-1,guid-example-2'"),
          "the list was not read again")
    check(browser.evaluate("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value") == "guid-example-1",
          "the user's choice was lost by the refresh")
    state_word = browser.evaluate("TEXTS[document.documentElement.lang].states.Running")
    check(state_word in browser.evaluate("document.getElementById('envList').textContent"), "the state word went stale")
    # The chosen environment disappeared: the default is offered again, never a stale choice.
    control(browser, envs=[{"guid": "guid-example-2", "name": "Example-2", "other": False}])
    clicked(browser, "#again")
    check(browser.wait("Array.from(document.querySelectorAll('#envList input')).map(i => i.value).join(',') === 'guid-example-2' && document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-2'"),
          "the default was not offered when the chosen environment disappeared")
    check(browser.evaluate("Array.from(document.querySelectorAll('#envList label')).map(l => l.textContent).every(t => t.indexOf('Example-1') === -1)"),
          "a removed environment stayed on the page")


def c_analysis_ticks_and_choice_survive_language_and_back(browser, lang):
    """P3/W2: the ticks and the focus survive a language change, and going back from a result
    keeps the ticks and the chosen environment."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    browser.evaluate("document.querySelector('#compGroups input[data-id=node]').focus()")
    browser.evaluate("document.querySelector('#compGroups input[data-id=node]').click()")
    try:
        # The user changes the language with its button, so the focus follows the click; what
        # must survive is the tick.
        other = "en" if lang == "es" else "es"
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.evaluate("document.querySelector('#compGroups input[data-id=node]').checked"),
              "the tick was lost when the language changed")
        check(browser.evaluate("!!document.activeElement && document.activeElement.closest('.languages') !== null"),
              f"the focus was lost when the language changed: {browser.evaluate('document.activeElement && document.activeElement.id')}")
        # Back from a result: the ticks and the environment stay.
        control(browser, analysisPhase="done", analysisResult=analysis_result())
        check(browser.wait("!document.getElementById('analysisResult').hidden"), "the result did not show")
        clicked(browser, "#analysisBack")
        check(browser.wait("!document.getElementById('analysisChoose').hidden"), "going back did not return to the chooser")
        check(browser.evaluate("document.querySelector('#compGroups input[data-id=node]').checked"), "the ticks were lost by going back")
        state = browser.evaluate("JSON.stringify({checked: (document.querySelector('input[name=\"analysisEnv\"]:checked') || {}).value, list: document.getElementById('envList').textContent.slice(0, 80)})")
        check('"checked":"guid-example-1"' in state,
              f"the chosen environment was lost by going back: {state}")
    finally:
        set_language(browser, lang)
        browser.evaluate("document.querySelector('#compGroups input[data-id=node]')?.click()")


def c_analysis_busy_words_are_true_in_both_directions(browser, lang):
    """P5/W6: the busy words hold when a backup or its preparation refuses an analysis, and
    the other way around, in both languages."""
    busy = words(browser, lang, "busy")
    if lang == "es":
        check("copia" in busy and "an\u00e1lisis" in busy, f"the busy words are not true for both parts: {busy}")
    else:
        low = busy.lower()
        check("backup" in low and "analysis" in low, f"the busy words are not true for both parts: {busy}")
    # Backup direction: the analysis is refused while a backup is preparing.
    control(browser, reset=True, analysisRefuseNext="busy", phase="planning")
    settle(browser)
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {busy!r}"),
          "the busy refusal did not show for the analysis")
    # Analysis direction: the backup is refused while an analysis is on.
    control(browser, refuseNext="busy", analysisPhase="checking")
    settle(browser)
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {busy!r}"),
          "the busy refusal did not show for the backup")


def c_analysis_none_stays_none_across_language(browser, lang):
    """Q1/W2: "none" is a real choice: it survives a language change, and starting without
    any component is refused with its words."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    for group in ["basic", "terminal", "development", "editor"]:
        browser.evaluate(f"document.querySelector('#compGroups button[data-action=none][data-group={group}]').click()")
    check(browser.evaluate("Array.from(document.querySelectorAll('#compGroups input:checked')).length") == 0,
          "none did not clear its groups")
    clicked(browser, f'[data-lang="{"en" if lang == "es" else "es"}"]')
    check(browser.wait("Array.from(document.querySelectorAll('#compGroups input:checked')).length === 0"),
          "the ticks came back after the language change")
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'nothing-chosen')!r}"),
          "starting with nothing ticked was not refused with its words")
    # Leave the defaults for the checks that follow.
    browser.evaluate("document.querySelector('#compGroups button[data-action=all][data-group=basic]').click()")
    set_language(browser, lang)


def c_analysis_busy_refusal_is_true_and_starts_are_ignored(browser, lang):
    """Q5/W6: a busy refusal is true while the backup is preparing and clears when that ends,
    never sits next to a running analysis, and a second start while one is in flight is
    ignored, not queued."""
    control(browser, reset=True, analysisRefuseNext="busy", phase="planning")
    settle(browser)
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'busy')!r}"),
          "the true busy refusal did not show")
    # The other work ends: the refusal is no longer true and clears by itself.
    control(browser, phase="idle")
    check(browser.wait("document.getElementById('analysisError').textContent === ''"),
          "the busy refusal stayed after the other work ended")
    # A second start while one is in flight is ignored, not sent.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    browser.evaluate("document.getElementById('analysisStart').click(); document.getElementById('analysisStart').click()")
    time.sleep(1.6)
    check(len(control_state(browser)["analysisStarts"]) == 1, "a second start was sent while one was in flight")
    check(browser.evaluate("!document.getElementById('analysisChecking').hidden && document.getElementById('analysisError').textContent === ''"),
          "a refusal sits next to the running analysis")
    # R4-001: a true backend busy refusal shows even when the cached backup phase is idle;
    # stale polls do not clear it, fresh evidence that it is no longer busy does, and an
    # unrelated refusal is not cleared.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    control(browser, analysisRefuseNext="busy", phase="planning", failBackupGets=99)
    check(browser.evaluate("backup && backup.phase === 'idle'"), "the cached backup phase was not idle")
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'busy')!r}"),
          "the busy refusal cleared on the same render while the cached backup phase was idle")
    time.sleep(1.4)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "busy"),
          "a stale poll cleared the busy refusal")
    control(browser, failBackupGets=0)
    time.sleep(1.4)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "busy"),
          "a fresh busy poll cleared the refusal")
    control(browser, phase="idle")
    check(browser.wait("document.getElementById('analysisError').textContent === ''"),
          "the busy refusal did not clear on fresh evidence that it is no longer busy")
    control(browser, analysisRefuseNext="nothing-chosen")
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'nothing-chosen')!r}"),
          "the unrelated refusal did not show")
    time.sleep(1.4)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "nothing-chosen"),
          "fresh polling cleared an unrelated refusal")
    check(browser.evaluate("!document.getElementById('analysisStart').disabled && document.activeElement && document.activeElement.id === 'analysisStart'"),
          "the keyboard was lost after the refusal")
    # Q5/W6: an analysis holds the busy place; requesting a backup is refused with "busy",
    # and cancelling the analysis makes that refusal untrue: polling clears it, while an
    # unrelated refusal stays across polling.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    clicked(browser, "#analysisStart")
    check(browser.wait("!document.getElementById('analysisChecking').hidden"), "the analysis did not start")
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'busy')!r}"),
          "the backup busy refusal did not show while the analysis ran")
    clicked(browser, "#analysisCancel")
    check(browser.wait("!document.getElementById('analysisChoose').hidden"), "cancel did not return to the chooser")
    check(browser.wait("document.getElementById('backupError').textContent === ''"),
          "the backup busy message did not clear on polling after the analysis was cancelled")
    control(browser, refuseNext="no-drive")
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'no-drive')!r}"),
          "the unrelated backup refusal did not show")
    time.sleep(2.2)
    check(browser.evaluate("document.getElementById('backupError').textContent") == words(browser, lang, "no-drive"),
          "polling cleared an unrelated backup refusal")
    # Fresh polls in the backup direction: a busy refusal is not cleared while the analysis
    # state poll is stale, and clears once fresh polls report nothing busy.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    control(browser, analysisPhase="checking", failAnalysisGets=99)
    clicked(browser, "#backupOpen")
    check(browser.wait(f"document.getElementById('backupError').textContent === {words(browser, lang, 'busy')!r}"),
          "the backup busy refusal did not show with a stale analysis cache")
    control(browser, analysisPhase="idle")
    time.sleep(1.6)
    check(browser.evaluate("document.getElementById('backupError').textContent") == words(browser, lang, "busy"),
          "a stale analysis poll cleared the backup busy refusal")
    control(browser, failAnalysisGets=0)
    check(browser.wait("document.getElementById('backupError').textContent === ''"),
          "the backup busy refusal did not clear on fresh polls")
    # Blocker 2: an old idle analysis GET started before newer actions must never land after
    # them and erase a refusal or restore the old state.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    control(browser, holdIdleGet=True)
    limit = time.time() + 10
    while not control_state(browser)["idleGetHeld"]:
        check(time.time() < limit, "no idle analysis state poll was held")
        time.sleep(0.05)
    control(browser, analysisStartErrors=[{"code": "registry-unreadable"}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'registry-unreadable')!r}"),
          "the registry-unreadable error did not show")
    control(browser, analysisRefuseNext="nothing-chosen")
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'nothing-chosen')!r}"),
          "the nothing-chosen refusal did not show")
    control(browser, holdIdleGet=False)
    time.sleep(0.5)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "nothing-chosen"),
          "the late idle poll erased the refusal")
    check(browser.evaluate("analysis && analysis.phase === 'error' && analysis.error && analysis.error.code === 'registry-unreadable'"),
          "the late idle poll restored an older state")
    time.sleep(1.3)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "nothing-chosen"),
          "a later poll hid the refusal")


def c_analysis_environments_are_reread_after_environment_errors(browser, lang):
    """Q6/W7: after unknown-distro or distro-changed the page reads the environments again,
    and the message stays visible."""
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    # The next start is refused as unknown-distro; the list the page would re-read is new.
    wait_analysis_idle(browser)
    control(browser, analysisRefuseNext="unknown-distro",
            envs=[{"guid": "guid-example-9", "name": "Example-9", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'unknown-distro')!r}"),
          "the unknown-distro refusal did not show")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-9') !== -1"),
          "the environments were not read again after unknown-distro")
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "unknown-distro"),
          "the message did not stay while the list was read again")
    # The same for distro-changed.
    control(browser, analysisRefuseNext="distro-changed",
            envs=[{"guid": "guid-example-8", "name": "Example-8", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'distro-changed')!r}"),
          "the distro-changed refusal did not show")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-8') !== -1"),
          "the environments were not read again after distro-changed")
    # Q6/W7: two accepted starts (POST ok:true) whose analysis ends as an error before the
    # next poll: phase stays "error" from unknown-distro to distro-changed, and both errors
    # read the list again, once each, with the message visible and no polling loop.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    base = control_state(browser)["envFetches"]
    control(browser, analysisStartErrors=[{"code": "unknown-distro"}],
            envs=[{"guid": "guid-example-9", "name": "Example-9", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'unknown-distro')!r}"),
          "the async unknown-distro error did not show")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-9') !== -1"),
          "the environments were not read again after the async unknown-distro error")
    fetches = control_state(browser)["envFetches"]
    check(fetches == base + 1, f"the async unknown-distro error refreshed the list more than once: {fetches} vs {base}")
    control(browser, analysisStartErrors=[{"code": "distro-changed"}],
            envs=[{"guid": "guid-example-8", "name": "Example-8", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'distro-changed')!r}"),
          "the async distro-changed error did not show")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-8') !== -1"),
          "the environments were not read again after the async distro-changed error")
    fetches2 = control_state(browser)["envFetches"]
    check(fetches2 == fetches + 1, f"the async distro-changed error refreshed the list more than once: {fetches2} vs {fetches}")
    time.sleep(1.3)  # more than one poll: no polling loop kept reading the environments
    check(control_state(browser)["envFetches"] == fetches2, "the environments kept being read after the errors")
    # Repeated rapid accepted errors, even with the same code, each read the list once and
    # never start a polling loop; a real refusal stays visible.
    control(browser, analysisStartErrors=[{"code": "unknown-distro"}],
            envs=[{"guid": "guid-example-7", "name": "Example-7", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-7') !== -1"),
          "the repeated async error did not read the list again")
    fetches3 = control_state(browser)["envFetches"]
    check(fetches3 == fetches2 + 1, f"the repeated async error refreshed the list more than once: {fetches3} vs {fetches2}")
    control(browser, analysisStartErrors=[{"code": "unknown-distro"}],
            envs=[{"guid": "guid-example-6", "name": "Example-6", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-6') !== -1"),
          "the second repeated async error did not read the list again")
    fetches4 = control_state(browser)["envFetches"]
    check(fetches4 == fetches3 + 1, f"the second repeated error refreshed the list more than once: {fetches4} vs {fetches3}")
    time.sleep(1.3)
    check(control_state(browser)["envFetches"] == fetches4, "the environments kept being read after repeated errors")
    control(browser, analysisRefuseNext="nothing-chosen")
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'nothing-chosen')!r}"),
          "a real refusal did not show after the repeated errors")
    time.sleep(1.3)
    check(browser.evaluate("document.getElementById('analysisError').textContent") == analysis_words(browser, lang, "nothing-chosen"),
          "polling hid a real refusal")
    # Blocker 1: an accepted start whose response is delayed until a periodic poll already
    # observed its unknown-distro error must read the environments once, not twice.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.querySelector('input[name=\"analysisEnv\"]:checked')?.value === 'guid-example-1'"),
          "the chooser never filled")
    wait_analysis_idle(browser)
    base = control_state(browser)["envFetches"]
    control(browser, holdStartPost=True, analysisStartErrors=[{"code": "unknown-distro"}],
            envs=[{"guid": "guid-example-5", "name": "Example-5", "other": False}])
    clicked(browser, "#analysisStart")
    check(browser.wait(f"document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'unknown-distro')!r}"),
          "the periodic poll did not observe the unknown-distro error")
    check(browser.wait("document.getElementById('envList').textContent.indexOf('Example-5') !== -1"),
          "the periodic poll did not refresh the list")
    check(control_state(browser)["envFetches"] == base + 1,
          f"the periodic poll refreshed the list more than once: {control_state(browser)['envFetches']} vs {base}")
    control(browser, holdStartPost=False)
    check(browser.wait("analysisStarting === false"), "the delayed start response did not finish")
    time.sleep(0.4)
    check(control_state(browser)["envFetches"] == base + 1,
          f"the delayed start response refreshed the list again: {control_state(browser)['envFetches']} vs {base}")


def c_analysis_progress_and_result_without_inventory(browser, lang):
    """Q8/W1: while an analysis runs or a result is shown, they stay visible even when the
    inventory has no environments or cannot be read; the offer returns only with environments."""
    control(browser, reset=True, noDistros=True)
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('analysis').hidden"), "the analysis was offered without environments")
    control(browser, analysisPhase="checking")
    check(browser.wait("!document.getElementById('analysisChecking').hidden && !document.getElementById('analysisCancel').hidden"),
          "the running analysis hid without an inventory")
    control(browser, analysisPhase="done", analysisResult=analysis_result())
    check(browser.wait("!document.getElementById('analysisResult').hidden"), "the result hid without an inventory")
    control(browser, analysisPhase="idle")
    check(browser.wait("document.getElementById('analysis').hidden"), "an empty chooser showed without environments")
    # R2-001: an analysis error stays visible when the inventory becomes empty or unreadable,
    # without offering a stale chooser.
    control(browser, reset=True, analysisPhase="error", analysisError={"code": "unknown-distro"})
    clicked(browser, "#again")
    check(browser.wait(f"!document.getElementById('analysis').hidden && document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'unknown-distro')!r}"),
          "the analysis error did not show with environments")
    for flags in ({"noDistros": True}, {"wslUnknown": True}):
        control(browser, reset=True, analysisPhase="error",
                analysisError={"code": "unknown-distro"}, **flags)
        clicked(browser, "#again")
        check(browser.wait(f"!document.getElementById('analysis').hidden && document.getElementById('analysisError').textContent === {analysis_words(browser, lang, 'unknown-distro')!r}"),
              f"the analysis error hid without an inventory: {flags}")
        check(browser.evaluate("document.getElementById('analysisChoose').getClientRects().length === 0"),
              f"a stale chooser was offered without an inventory: {flags}")
    # Back to the default state for the checks that follow.
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("!document.getElementById('analysis').hidden"), "the page did not go back to the environments")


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
    (c_analysis_offered_by_the_real_state, "analysis offered by the real state"),
    (c_analysis_chooser_steps, "analysis chooser steps"),
    (c_analysis_promise_start_cancel_and_busy, "analysis promise, start, cancel and busy"),
    (c_analysis_needs_start_consent, "analysis needs-start consent"),
    (c_analysis_environments_are_reread_and_the_choice_is_kept, "analysis environments reread and choice kept"),
    (c_analysis_ticks_and_choice_survive_language_and_back, "analysis ticks survive language and back"),
    (c_analysis_busy_words_are_true_in_both_directions, "analysis busy words true in both directions"),
    (c_analysis_none_stays_none_across_language, "analysis none stays none across language"),
    (c_analysis_busy_refusal_is_true_and_starts_are_ignored, "analysis busy refusal true and starts ignored"),
    (c_analysis_environments_are_reread_after_environment_errors, "analysis environments reread after errors"),
    (c_analysis_progress_and_result_without_inventory, "analysis progress and result without inventory"),
    (c_analysis_result_words_signs_and_summary, "analysis result words, signs and summary"),
    (c_analysis_codes_and_notes_have_words, "analysis codes and notes have words"),
    (c_analysis_start_sends_only_what_is_allowed, "analysis sends only GUID, ids and consent"),
    (c_analysis_420_and_focus, "analysis at 420 px and focus"),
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
