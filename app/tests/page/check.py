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
# More than two one-second state polls: proves a one-shot refresh does not loop.
REFRESH_QUIET_SECONDS = 2.4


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
    # The install step (X1-X12): its phase, the shown preview or result, the error, the
    # close refusal, one refusal for the next install request, and the recorded starts.
    "installPhase": "idle", "installPreview": None, "installResult": None, "installError": None,
    "installCloseRequested": False, "installRefuseNext": None, "installStarts": [],
    "installElapsed": 0, "installPlanData": None,
    # The creation part (T5c): its phase, preview, progress, result, error, journal notices,
    # recorded requests, and deterministic ordering hooks.
    "createPhase": "idle", "createPreview": None, "createProgress": None,
    "createFinished": None, "createError": None, "createCloseRequested": False,
    "createCancelRequested": False, "createUnsettled": None, "createResumable": [],
    "createJournalError": None, "createFreshPreviewRequired": False,
    "createRefuseNext": None, "createPreviewData": None, "createPreviews": [],
    "createStarts": [], "createCancelBodies": [], "createCancels": 0,
    "createResumes": [], "createSettles": [],
    "createPlanCounter": 0, "createNeverCalled": [],
    "holdCreateGet": False, "holdCreateGetHeld": False,
    # An optional inventory override for the suggested name check, and the inventory read
    # counter / hold used by the refresh-after-finish check.
    "distroNames": None, "inventoryFetches": 0,
    "holdInventoryGet": False, "inventoryGetHeld": False,
}

S = {}
START_POST_RELEASE = threading.Event()
IDLE_GET_RELEASE = threading.Event()
CREATE_GET_RELEASE = threading.Event()
INVENTORY_GET_RELEASE = threading.Event()
START_POST_RELEASE.set()
IDLE_GET_RELEASE.set()
CREATE_GET_RELEASE.set()
INVENTORY_GET_RELEASE.set()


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
    if S.get("distroNames") is not None:
        distros = [{"name": name, "is_default": index == 0, "state": S["distroState"], "version": "2"}
                   for index, name in enumerate(S["distroNames"])]
    else:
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


# The install preview the engine would answer for the missing tools of `analysis_result`
# (engine/src/install.rs): one offered with its exact version, one without a package, one
# not in the archive, and one apt could not answer about.
def install_preview():
    data = S["installPlanData"] or {
        "guid": "guid-example-1", "name": "Example-1", "state": "analysed", "started": False,
        "aptGet": True, "root": False, "sudo": True, "lists": True,
        # Engine M6: one unknown tool (dotnet, no-answer) makes all four
        # counts null, never a number beside an unknown.
        "extraPackages": None, "updatedPackages": None, "downgradedPackages": None, "removePackages": None,
        "notes": [],
        "tools": [
            {"id": "jq", "group": "basic", "package": "jq", "state": "offered", "version": "1.0-1", "reason": None},
            {"id": "pip3", "group": "development", "package": None, "state": "not-offered", "version": None, "reason": "no-package"},
            {"id": "fastfetch", "group": "terminal", "package": None, "state": "not-offered", "version": None, "reason": "not-in-archive"},
            {"id": "dotnet", "group": "development", "package": None, "state": "unknown", "version": None, "reason": "no-answer"},
        ],
        "previewId": "install-preview-abcdef0123456789",
    }
    return json.dumps(data).encode()


def install_result(reason, outcomes, not_attempted=None):
    tools = [{"id": one, "group": group_of(one), "outcome": outcome} for one, outcome in outcomes]
    return json.dumps({"guid": "guid-example-1", "name": "Example-1", "exitCode": 0 if reason == "done" else 12,
                       "reason": reason, "started": False, "tools": tools,
                       "notAttempted": not_attempted or []}).encode()


def install_state_json():
    return json.dumps({"token": TOKEN, "phase": S["installPhase"], "elapsed": S["installElapsed"],
                       "closeRequested": S["installCloseRequested"], "preview": S["installPreview"],
                       "result": S["installResult"], "error": S["installError"]}).encode()


def strict_json_object(text):
    """Strict like the backend: one JSON object, no duplicate keys, no trailing data."""
    def pairs(items):
        out = {}
        for key, value in items:
            if key in out:
                raise ValueError("duplicate key")
            out[key] = value
        return out
    try:
        value = json.loads(text, object_pairs_hook=pairs)
    except (ValueError, TypeError):
        return None
    return value if isinstance(value, dict) else None


def create_is_busy():
    return (S["phase"] in ("planning", "running") or S["analysisPhase"] == "checking"
            or S["installPhase"] in ("planning", "running")
            or S["createPhase"] in ("planning", "running"))


def default_resume_progress():
    steps = create_steps()
    out = [{"id": step["id"], "state": "pending", "code": None} for step in steps]
    if out:
        out[0]["state"] = "started"
    return out


def valid_create_name(name):
    return (isinstance(name, str) and 0 < len(name) <= 64 and name[0].isascii() and name[0].isalnum()
            and all(c.isascii() and (c.isalnum() or c in "._-") for c in name))


def create_steps(ids=None):
    facts = {"wsl2": (True, True, False), "distro": (False, False, False),
             "linux-user": (False, False, True), "wsl-conf": (False, False, False),
             "distro-restart": (False, False, False)}
    out = []
    for step in (["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"] if ids is None else ids):
        admin, restart, interactive = facts.get(step, (False, False, False))
        out.append({"id": step, "needsAdmin": admin, "mayRestartWindows": restart, "interactive": interactive})
    return out


def create_plan(name="Ubuntu-26.04", steps=None, warnings=None, problems=None, blocked=False,
                plan_id="create-plan-0001"):
    problems = list(problems or [])
    chosen = create_steps() if steps is None else steps
    return {"planId": plan_id, "name": name, "profile": "wsl-base", "release": "Ubuntu-26.04",
            "status": "blocked" if (blocked or problems) else "ready",
            "blocked": bool(blocked or problems), "replanAfter": bool(chosen),
            "warnings": list(warnings or []), "problems": problems, "steps": chosen}


def default_create_preview(name):
    if S.get("wslAbsent"):
        return create_plan(name, steps=create_steps(["wsl2"]), plan_id=None)
    return create_plan(name, plan_id=None)


def new_create_plan_id():
    S["createPlanCounter"] = S.get("createPlanCounter", 0) + 1
    return f"create-plan-{S['createPlanCounter']:064d}"


def finish_create_preview(name, data):
    if S["createPhase"] != "planning":
        return
    preview = default_create_preview(name) if data is None else json.loads(json.dumps(data))
    preview.setdefault("profile", "wsl-base")
    preview.setdefault("release", "Ubuntu-26.04")
    preview.setdefault("warnings", [])
    preview.setdefault("problems", [])
    preview.setdefault("steps", create_steps())
    preview["name"] = name
    preview["blocked"] = bool(preview.get("blocked") or preview.get("problems"))
    preview["status"] = "blocked" if preview["blocked"] else "ready"
    preview["replanAfter"] = bool(preview.get("steps"))
    preview["planId"] = new_create_plan_id()
    S["createPreview"] = preview
    S["createPhase"] = "ready"
    S["createFreshPreviewRequired"] = False


def create_state_json():
    running = S["createPhase"] == "running"
    return json.dumps({"token": TOKEN, "phase": S["createPhase"],
                       "closeRequested": S["createCloseRequested"],
                       "cancelRequested": S["createCancelRequested"],
                       "preview": S["createPreview"], "progress": S["createProgress"],
                       "finished": S["createFinished"], "error": S["createError"],
                       "unsettled": None if running else S["createUnsettled"],
                       "journalError": S["createJournalError"],
                       "resumable": [] if running else S["createResumable"],
                       "freshPreviewRequired": S["createFreshPreviewRequired"]}).encode()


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
        CREATE_GET_RELEASE.set()
        INVENTORY_GET_RELEASE.set()
    for key in ("phase", "preview", "progress", "result", "error", "blocked", "drives",
                "drivesKnown", "closeRequested", "refuseNext", "failPosts", "failBackupGets",
                "failAnalysisGets", "poison", "freeDrift", "elapsed", "planDistros", "planId",
                "analysisPhase", "analysisResult", "analysisError", "envs", "envUnreadable",
                "analysisRefuseNext", "analysisStartErrors", "envFetches",
                "noDistros", "wslAbsent", "wslUnknown", "distroState",
                "holdStartPost", "holdIdleGet", "idleGetHeld", "installPhase",
                "installPreview", "installResult", "installError", "installCloseRequested",
                "installRefuseNext", "installStarts", "installElapsed", "installPlanData",
                "createPhase", "createPreview", "createProgress", "createFinished",
                "createError", "createCloseRequested", "createCancelRequested",
                "createUnsettled", "createResumable", "createJournalError",
                "createFreshPreviewRequired", "createRefuseNext", "createPreviewData",
                "createPreviews", "createStarts", "createCancelBodies", "createCancels",
                "createResumes", "createSettles",
                "createPlanCounter", "createNeverCalled",
                "distroNames"):
        if key in kw:
            S[key] = kw[key]
    if "holdCreateGet" in kw:
        S["holdCreateGet"] = kw["holdCreateGet"]
        S["holdCreateGetHeld"] = False
        if kw["holdCreateGet"]:
            CREATE_GET_RELEASE.clear()
        else:
            CREATE_GET_RELEASE.set()
    if "holdInventoryGet" in kw:
        S["holdInventoryGet"] = kw["holdInventoryGet"]
        S["inventoryGetHeld"] = False
        if kw["holdInventoryGet"]:
            INVENTORY_GET_RELEASE.clear()
        else:
            INVENTORY_GET_RELEASE.set()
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
    if S["createPhase"] == "ready" and not S["createPreview"]:
        auto = default_create_preview("Ubuntu-26.04")
        auto["planId"] = new_create_plan_id()
        S["createPreview"] = auto
    if S["createPhase"] == "finished" and not S["createFinished"]:
        S["createFinished"] = {"run": "run-example", "state": "done", "code": None}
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
            S["inventoryFetches"] = S.get("inventoryFetches", 0) + 1
            snapshot = json.dumps(inventory()).encode()
            if S["holdInventoryGet"] and not S["inventoryGetHeld"]:
                S["holdInventoryGet"] = False
                S["inventoryGetHeld"] = True
                INVENTORY_GET_RELEASE.wait(15)
            return self.reply(200, "application/json; charset=utf-8", snapshot)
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
        if path == "/api/install/state":
            return self.reply(200, "application/json; charset=utf-8", install_state_json())
        if path == "/api/create/state":
            if S["holdCreateGet"] and S["createPhase"] == "idle" and not S["holdCreateGetHeld"]:
                S["holdCreateGet"] = False
                S["holdCreateGetHeld"] = True
                snapshot = create_state_json()
                CREATE_GET_RELEASE.wait(15)
                return self.reply(200, "application/json; charset=utf-8", snapshot)
            return self.reply(200, "application/json; charset=utf-8", create_state_json())
        self.reply(404, "text/plain; charset=utf-8", b"")

    def do_POST(self):
        path = self.path.split("?")[0]
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length).decode("utf-8", "replace")
        if path == "/__control":
            return self.reply(200, "application/json; charset=utf-8", json.dumps(apply_control(**json.loads(body))).encode())
        if not path.startswith("/api/backup/") and not path.startswith("/api/analysis/") and not path.startswith("/api/install/") and not path.startswith("/api/create/"):
            return self.reply(404, "text/plain; charset=utf-8", b"")
        if S["failPosts"]:
            S["failPosts"] -= 1
            self.close_connection = True  # no answer at all: the page cannot talk to the program
            return
        if not token_ok(self):
            return self.reply(403, "application/json; charset=utf-8", refused("refused"))
        if path.startswith("/api/analysis/"):
            return self.reply(200, "application/json; charset=utf-8", self.analysis_post(path[len("/api/analysis/"):], body))
        if path.startswith("/api/install/"):
            return self.reply(200, "application/json; charset=utf-8", self.install_post(path[len("/api/install/"):], body))
        if path.startswith("/api/create/"):
            return self.reply(200, "application/json; charset=utf-8", self.create_post(path[len("/api/create/"):], body))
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

    def install_post(self, action, body):
        if S["installRefuseNext"]:
            code, S["installRefuseNext"] = S["installRefuseNext"], None
            return refused(code)
        if action == "preview":
            # The install shares one busy place with the backup and the analysis (X8).
            if (S["phase"] in ("planning", "running") or S["analysisPhase"] == "checking"
                    or S["installPhase"] in ("planning", "running")
                    or S["createPhase"] in ("planning", "running")):
                return refused("busy")
            asked = json.loads(body or "{}")
            if not (asked.get("guid") or "").strip():
                return refused("unknown-distro")
            known = [tool for group in GROUPS for tool in group["tools"]]
            ids = asked.get("ids") or []
            if not ids:
                return refused("nothing-chosen")
            if any(one not in known for one in ids):
                return refused("unknown-id")
            # The page may send only the GUID, the ticked ids and the consent for a stopped
            # environment (X1, X12): whatever else travels is recorded.
            S["installStarts"].append({"kind": "preview", **json.loads(body or "{}")})
            S["installPhase"] = "planning"
            timer = threading.Timer(0.15, lambda: S["installPhase"] == "planning" and S.update(
                installPhase="ready", installPreview=json.loads(install_preview())))
            timer.daemon = True
            timer.start()
            return json.dumps({"ok": True}).encode()
        if action == "start":
            asked = json.loads(body or "{}")
            if S["installPhase"] == "running":
                return refused("busy")
            if S["installPhase"] != "ready" or not S["installPreview"]:
                return refused("no-preview")
            if asked.get("consent") is not True:
                return refused("consent-missing")
            if asked.get("previewId") != S["installPreview"]["previewId"]:
                return refused("preview-stale")
            # The page sends only the GUID, the ticked ids, the preview id, the consent and
            # the language — never a package name or version (X1, X12).
            S["installStarts"].append(json.loads(body or "{}"))
            S["installPhase"] = "running"
            return json.dumps({"ok": True}).encode()
        if action == "cancel":
            # While the terminal is open there is nothing to cancel (X9, J10).
            if S["installPhase"] in ("planning", "ready", "finished", "error"):
                S["installPhase"] = "idle"
                S["installPreview"] = None
                S["installResult"] = None
                S["installError"] = None
            return json.dumps({"ok": True}).encode()
        return refused("refused")

    def create_post(self, action, body):
        if S["createRefuseNext"]:
            code, S["createRefuseNext"] = S["createRefuseNext"], None
            return refused(code)
        if action == "preview":
            asked = strict_json_object(body or "")
            if asked is None or set(asked.keys()) != {"name"} or not isinstance(asked.get("name"), str):
                return refused("invalid-request")
            S["createPreviews"].append(asked)
            if create_is_busy():
                return refused("busy")
            name = asked["name"]
            if not valid_create_name(name):
                return refused("invalid-distro-name")
            S["createPhase"] = "planning"
            S["createFinished"] = None
            S["createError"] = None
            S["createPreview"] = None
            S["createProgress"] = None
            S["createCancelRequested"] = False
            S["createCloseRequested"] = False
            data = S["createPreviewData"]
            timer = threading.Timer(0.15, lambda: finish_create_preview(name, data))
            timer.daemon = True
            timer.start()
            return json.dumps({"ok": True}).encode()
        if action == "start":
            asked = strict_json_object(body or "")
            if (asked is None or set(asked.keys()) != {"planId", "lang"}
                    or not isinstance(asked.get("planId"), str) or not isinstance(asked.get("lang"), str)):
                return refused("invalid-request")
            if asked["lang"] not in ("es", "en"):
                return refused("bad-language")
            if create_is_busy():
                return refused("busy")
            if S["createPhase"] != "ready" or not S["createPreview"]:
                return refused("no-preview")
            if S["createPreview"].get("blocked") or S["createPreview"].get("problems"):
                return refused("preview-blocked")
            if asked.get("planId") != S["createPreview"].get("planId"):
                return refused("preview-stale")
            if S["createJournalError"]:
                return refused(S["createJournalError"]["code"])
            if S["createUnsettled"]:
                return refused("unfinished-run")
            S["createStarts"].append(asked)
            steps = S["createPreview"].get("steps") or []
            S["createProgress"] = [{"id": step["id"], "state": "pending", "code": None} for step in steps]
            S["createPreview"] = None
            S["createPhase"] = "running"
            S["createCancelRequested"] = False
            S["createCloseRequested"] = False
            S["createFinished"] = None
            return json.dumps({"ok": True}).encode()
        if action == "cancel":
            S["createCancels"] = S.get("createCancels", 0) + 1
            try:
                S["createCancelBodies"].append(json.loads(body) if body else None)
            except ValueError:
                S["createCancelBodies"].append(body)
            requested = S["createPhase"] == "running"
            if requested:
                S["createCancelRequested"] = True
            return json.dumps({"ok": True, "requested": requested}).encode()
        if action == "resume":
            asked = strict_json_object(body or "")
            if (asked is None or set(asked.keys()) != {"run", "lang"}
                    or not isinstance(asked.get("run"), str) or not isinstance(asked.get("lang"), str)):
                return refused("invalid-request")
            if asked["lang"] not in ("es", "en"):
                return refused("bad-language")
            if create_is_busy():
                return refused("busy")
            unsettled = None if S["createPhase"] == "running" else S["createUnsettled"]
            if unsettled is not None:
                if unsettled.get("run") != asked["run"]:
                    return refused("not-unsettled")
                if unsettled.get("needsRemoval") or not unsettled.get("canResume"):
                    return refused("not-resumable")
            elif not any(run.get("run") == asked["run"] for run in S["createResumable"]):
                return refused("not-unsettled")
            S["createResumes"].append(asked)
            if unsettled is None:
                S["createResumable"] = [run for run in S["createResumable"] if run.get("run") != asked["run"]]
            S["createProgress"] = default_resume_progress()
            S["createPreview"] = None
            S["createPhase"] = "running"
            S["createCancelRequested"] = False
            S["createCloseRequested"] = False
            S["createFinished"] = None
            S["createError"] = None
            return json.dumps({"ok": True}).encode()
        if action == "settle":
            asked = strict_json_object(body or "")
            if (asked is None or not set(asked.keys()) <= {"run", "acknowledged"}
                    or not isinstance(asked.get("run"), str)):
                return refused("invalid-request")
            ack = asked.get("acknowledged", False)
            if not isinstance(ack, bool):
                return refused("invalid-request")
            if ack is not True:
                return refused("acknowledgement-required")
            if create_is_busy():
                return refused("busy")
            unsettled = None if S["createPhase"] == "running" else S["createUnsettled"]
            if unsettled is None or unsettled.get("run") != asked["run"]:
                return refused("not-unsettled")
            S["createSettles"].append(asked)
            S["createUnsettled"] = None
            return json.dumps({"ok": True}).encode()
        return refused("refused")

    def backup_post(self, action, body):
        if action == "preview":
            # The backup, analysis, install and creation share one busy place (W6, X8).
            if (S["phase"] in ("planning", "running") or S["analysisPhase"] == "checking"
                    or S["installPhase"] in ("planning", "running")
                    or S["createPhase"] in ("planning", "running")):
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


def reload_page(browser, lang):
    """Loads the page fresh, so a check starts without local page state from the last one."""
    browser.navigate(SERVER + "/")
    set_language(browser, lang)


def reload_create_idle(browser, lang):
    """Loads the page fresh with the creation part idle and its token already read."""
    reload_page(browser, lang)
    check(browser.wait("typeof create !== 'undefined' && create && create.phase === 'idle' && Boolean(create.token)"),
          "the creation state did not load")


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
    """W1: the analysis is offered only with distros, next to the backup and the creation
    section; the old "creating is not available" text is gone and creating is reachable in
    every ready state (no WSL, no environments, with environments)."""
    control(browser, reset=True)
    check(browser.wait("!document.getElementById('analysis').hidden"), "the analysis did not show with distros")
    check(browser.evaluate("!document.getElementById('backup').hidden"), "the backup disappeared when the analysis appeared")
    check(browser.evaluate("document.getElementById('analysisTitle').textContent === TEXTS[document.documentElement.lang].analysisTitle"),
          "the review heading did not show")
    check(browser.wait("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden"),
          "the creation section did not show with distros")
    check(browser.evaluate("document.getElementById('analysisNotYet') === null"), "the old not-available text stayed")
    check("no est\u00e1 disponible" not in body(browser).lower() if lang == "es" else "not available" not in body(browser).lower(),
          "the old not-available text is still visible")
    # Without distros, WSL absent or unreadable, the analysis is not offered, and creating an
    # environment is reachable as the main action. The page learns the new state when the
    # user asks it to check again (W1).
    for flags in ({"noDistros": True}, {"wslAbsent": True}, {"wslUnknown": True}):
        control(browser, reset=True, **flags)
        clicked(browser, "#again")
        check(browser.wait("document.getElementById('analysis').hidden"), f"the analysis was offered in {flags}")
        check(browser.wait("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden "
                           "&& document.getElementById('createName').getClientRects().length > 0"),
              f"creating an environment was not reachable in {flags}")
        check(browser.evaluate("document.getElementById('backup').hidden"), f"the backup was offered in {flags}")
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


# --- The install step (T5b, X1-X12) --------------------------------------------

INSTALL_WORDS = {"es": "Instalada", "en": "Installed"}


def install_code_words(browser, code):
    """The page's own words for an install code, read from the real page script."""
    return browser.evaluate(f"installWords({code!r})")


def install_analysis_on(browser, missing=True):
    """Shows the finished analysis whose missing tools the install step follows (X1)."""
    result = analysis_result()
    if not missing:
        for tool in result["tools"]:
            tool["state"] = "ready"
    control(browser, reset=True, analysisPhase="done", analysisResult=result)


def c_install_offered_by_the_missing_tools(browser, lang):
    """X1: the step appears only after a finished analysis with missing tools; creating an
    environment has its own real section, and the old misleading not-available text is gone."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('install').hidden && !document.getElementById('installChoose').hidden"),
          "the install step did not appear with missing tools")
    check(browser.wait("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden"),
          "the creation section did not show next to the install step")
    check(browser.evaluate("document.getElementById('analysisNotYet') === null"), "the old not-available text stayed")
    ticks = browser.evaluate("Array.from(document.querySelectorAll('#installTools input')).map(i => i.dataset.id)")
    check(ticks == ["jq"], f"the missing tools are not the chooser: {ticks}")
    check(browser.evaluate("Array.from(document.querySelectorAll('#installTools input:checked')).length") == 1,
          "the missing tools were not ticked by default")
    # Without missing tools there is no install step; creating an environment stays reachable
    # and nothing is called not available.
    install_analysis_on(browser, missing=False)
    check(browser.wait("document.getElementById('install').hidden"),
          "the install step was offered without missing tools")
    check(browser.evaluate("document.getElementById('analysisNotYet') === null"), "the old not-available text came back")
    check(browser.evaluate("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden"),
          "creating an environment disappeared without missing tools")
    check("no est\u00e1 disponible" not in body(browser).lower() if lang == "es" else "not available" not in body(browser).lower(),
          "misleading not-available text remained")
    check(not browser.evaluate("!!document.querySelector('#installChoose button')") or
          browser.evaluate("document.getElementById('install').hidden"), "a dead install button was offered")


def c_install_preview_words_and_counts(browser, lang):
    """X2, X3: the preview shows the exact version, plain words for the rest, the totals,
    and the shared-libraries note; raw codes never reach the reader."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlanning').hidden"), "the checking state never showed")
    check(browser.evaluate("document.getElementById('installCancel').textContent === TEXTS[document.documentElement.lang].installPlanningCancel"),
          "the cancel words are wrong")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the preview never appeared")
    body_text = body(browser)
    # The exact version, and plain words for not offered and unknown (X3).
    check("1.0-1" in body_text, f"the exact version did not show: {body_text[:400]}")
    check(TEXTS(browser, "installStates")["no-package"] in body_text, "the no-package words did not show")
    check(TEXTS(browser, "installStates")["not-in-archive"] in body_text, "the not-in-archive words did not show")
    # An unknown reason code the page does not know never reaches the reader either.
    for raw in ["not-in-archive", "no-package", "lists-never-downloaded", "third-party"]:
        check(f"'{raw}':" not in body_text and raw not in body_text, f"a raw code reached the reader: {raw}")
    # Totals as whole sentences, with singular and plural, and only non-zero extras.
    counts = browser.evaluate("installCountsSentence({added: 1, updated: 0, downgraded: 0, removed: 0}, "
                              "{head: (n) => `H ${n}`, connector: 'A ', and: ' y ', update: (n) => `U ${n}`, "
                              "downgrade: (n) => `D ${n}`, remove: (n) => `R ${n}`, unknown: 'X'})")
    check(counts == "H 1." and "(s)" not in counts, f"the counts sentence is wrong: {counts}")
    joiner = " y " if lang == "es" else " and "
    plural = browser.evaluate("installCountsSentence({added: 3, updated: 2, downgraded: 1, removed: 4}, "
                              "{head: (n) => `H ${n}`, connector: 'A ', and: " + repr(joiner) + ", update: (n) => `U ${n}`, "
                              "downgrade: (n) => `D ${n}`, remove: (n) => `R ${n}`, unknown: 'X'})")
    check(plural == "H 3. A U 2, D 1 y R 4." if lang == "es" else plural == "H 3. A U 2, D 1 and R 4.",
          f"the counts sentence with extras is wrong: {plural}")
    # A zero extra is never mentioned: the sentence stops after the added packages.
    real = browser.evaluate('TEXTS[document.documentElement.lang].installCounts({"added": 2, "updated": 0, "downgraded": 0, "removed": 0})')
    check(real.count("0") == 0 and real.count("2") == 1, f"the real counts sentence is wrong: {real}")
    check(TEXTS(browser, "installSharedLibs") in body_text, "the shared-libraries note did not show (J7)")
    unknown_line = browser.evaluate("installCountsSentence({added: '?'}, "
                                    "{head: (n) => `H ${n}`, connector: 'A ', and: ' y ', update: (n) => `U ${n}`, "
                                    "downgrade: (n) => `D ${n}`, remove: (n) => `R ${n}`, unknown: 'X'})")
    check(unknown_line == "X", f"an unknown count was shown as a number: {unknown_line}")


def c_install_consent_terminal_and_start(browser, lang):
    """X6, X7: the terminal explanation, the consent tick that enables the button, the
    backup recommendation with its link, and what the start request carries."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the preview never appeared")
    check(browser.evaluate("document.getElementById('installStart').disabled"), "Start was enabled without the tick")
    # X7: the explanation before consent is the sudo one for this non-root preview: Linux
    # may ask (sudo remembers it for a few minutes), hidden and never seen by the app.
    check(browser.wait("document.getElementById('installTerminal').textContent === "
                       "TEXTS[document.documentElement.lang].installTerminalSudo"),
          "the sudo terminal explanation did not show (X7)")
    check("sudo" in browser.evaluate("document.getElementById('installTerminal').textContent"),
          "the explanation does not say why the password may or may not be asked")
    check(TEXTS(browser, "installConsent") in body(browser), "the consent words did not show")
    check(browser.evaluate("!!(document.getElementById('installTerminal').compareDocumentPosition("
                           "document.getElementById('installConsent')) & Node.DOCUMENT_POSITION_FOLLOWING)"),
          "the terminal explanation must come before the consent tick (X7)")
    check(TEXTS(browser, "installBackupFirst") in body(browser), "the backup recommendation did not show (X5)")
    check(browser.evaluate("document.getElementById('installBackupFirst').querySelector('a')?.href.endsWith('#backup')"),
          "the backup recommendation has no link to its section")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#installStart")
    check(browser.wait("!document.getElementById('installRun').hidden"), "the install did not start")
    starts = control_state(browser)["installStarts"]
    start = starts[-1]
    check(set(start.keys()) == {"guid", "ids", "previewId", "consent", "lang", "allowStart"},
          f"the page sent more than GUID, ids, preview id, consent and language: {start}")
    check(start["previewId"] == "install-preview-abcdef0123456789" and start["consent"] is True and start["lang"] == lang,
          f"the start request is wrong: {start}")
    check("jq" in start["ids"] and "package" not in json.dumps(start) and "1.0-1" not in json.dumps(start),
          "a package name or version travelled from the page (X1)")
    # X9: while the terminal is open there is no cancel button, and the words say so.
    check(not browser.evaluate("!!document.querySelector('#installRun button')"), "a cancel button was offered while the terminal is open")
    check(TEXTS(browser, "installRunning") in body(browser), "the running words did not say to go on in the terminal")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'installRunText'"),
          f"the focus left the running text: {browser.evaluate('document.activeElement && document.activeElement.id')}")


def c_install_close_refused_and_elapsed(browser, lang):
    """X9: closing is refused with its words; the elapsed time shows while it runs."""
    control(browser, installPhase="running", installCloseRequested=True, installElapsed=95)
    check(browser.wait("!document.getElementById('installCloseWarning').hidden && "
                       "document.getElementById('installCloseWarning').textContent === TEXTS[document.documentElement.lang].installCloseWarning"),
          "the close warning did not show")
    check(browser.evaluate("document.getElementById('installRunElapsed').textContent === TEXTS[document.documentElement.lang].elapsed(95)"),
          "the elapsed time did not show during the run")
    control(browser, installCloseRequested=False)
    check(browser.wait("document.getElementById('installCloseWarning').hidden"), "the close warning did not clear")


def c_install_consent_bound_and_requests_recover(browser, lang):
    """X6: any change of tools clears the consent and discards the plan; a refused request
    resets the page so the next one works; the consent of another preview id refuses."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the preview never appeared")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the tick did not enable Start")
    # A change of tools clears the consent and leaves the plan (X6).
    browser.evaluate("document.querySelector('#installTools input[data-id=jq]').click()")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "a change of tools did not leave the plan")
    check(browser.evaluate("document.getElementById('installConsent').checked") is False, "the consent survived the change of tools")
    # A refusal resets the page: the next request works (and installStarting is not stuck).
    # The ticked tool was unticked by the change above: tick it again first.
    browser.evaluate("document.querySelector('#installTools input[data-id=jq]').click()")
    control(browser, installRefuseNext="busy")
    clicked(browser, "#installOpen")
    check(browser.wait(f"document.getElementById('installError').textContent === {install_code_words(browser, 'busy')!r}"),
          "the busy refusal did not show")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back after the refusal")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "a refused request left the page stuck")
    check(browser.evaluate("document.getElementById('installError').textContent === ''"), "the old refusal stayed")
    clicked(browser, "#installConsent")
    clicked(browser, "#installStart")
    check(browser.wait("!document.getElementById('installRun').hidden"), "the start after the refusal did not work")
    # The consent of another preview id refuses with its words (X6). Coming back from a
    # run, the consent is gone and a new tick is needed for the fresh plan.
    control(browser, installPhase="ready")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan did not come back")
    check(browser.evaluate("!document.getElementById('installStart').disabled") is False,
          "Start was enabled without a new tick after the run")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the fresh tick did not enable Start")
    control(browser, installRefuseNext="preview-stale")
    clicked(browser, "#installStart")
    check(browser.wait(f"document.getElementById('installError').textContent === {install_code_words(browser, 'preview-stale')!r}"),
          "the stale-preview refusal did not show")


def c_install_engine_refusals_say_no_button(browser, lang):
    """X4: when the engine would refuse, the reason is said and no install button is
    offered; the refusals of the run show with their words too."""
    install_analysis_on(browser, missing=True)
    # apt would remove something: the reason is said, the button is not offered.
    preview = json.loads(install_preview())
    preview["notes"] = ["would-remove"]
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the preview never appeared")
    check(browser.wait("!document.getElementById('installPlanRefusal').hidden && "
                       "document.getElementById('installPlanRefusal').textContent === " + repr(install_code_words(browser, "removal-reported"))),
          "the removal reason did not show")
    check(browser.evaluate("document.getElementById('installGo').hidden"), "an install button was offered for a refused preview")
    # No privileges: plain words, with the technical word in brackets.
    preview = json.loads(install_preview())
    preview["notes"] = []
    preview["root"] = False
    preview["sudo"] = False
    control(browser, installPreview=preview)
    check(browser.wait("document.getElementById('installPlanRefusal').textContent === " + repr(install_code_words(browser, "no-privileges"))),
          "the no-privileges reason did not show")
    check("sudo" not in browser.evaluate("document.getElementById('installPlanRefusal').textContent").split("(")[0],
          "the plain words did not come first")
    # The engine refused at start: the code's words show, without raw text.
    control(browser, installPhase="error", installError={"code": "console-refused"}, installPreview=None)
    check(browser.wait(f"document.getElementById('installError').textContent === {install_code_words(browser, 'console-refused')!r}"),
          "the console-refused words did not show")
    check(not browser.evaluate("!!document.querySelector('#installRun button')"), "a cancel button appeared for an error")


def c_install_result_states(browser, lang):
    """X10: success only when the run ended well AND everything attempted is installed;
    a present tool after a bad end is said as found but not finished well; a bad end always
    carries its reason and what to do next; nothing is said as installed when the final
    analysis could not answer; the tools nothing was attempted for are named."""
    install_analysis_on(browser, missing=True)
    outcomes = browser.evaluate("TEXTS[document.documentElement.lang].installOutcomes")
    # The good end.
    control(browser, installPhase="finished",
            installResult=json.loads(install_result("done", [("jq", "installed")])), installElapsed=61)
    check(browser.wait(f"document.getElementById('installResultState').textContent === TEXTS[document.documentElement.lang].installResultDone"),
          "the good end did not show")
    check(INSTALL_WORDS[lang] in browser.evaluate("document.getElementById('installResultTools').textContent"),
          "the installed word did not show in the install result")
    check(browser.evaluate("document.getElementById('installResultElapsed').textContent === TEXTS[document.documentElement.lang].elapsed(61)"),
          "the elapsed time was not kept in the result")
    # A bad end with the tool present: found, but not finished well, and the reason said.
    control(browser, installResult=json.loads(install_result("not-finished", [("jq", "installed")])))
    check(browser.wait(f"document.getElementById('installResultTools').textContent.indexOf({outcomes['found']!r}) !== -1"),
          "the found-but-not-finished words did not show")
    check(browser.evaluate("document.getElementById('installResultState').textContent === TEXTS[document.documentElement.lang].installResultBad"),
          "the bad end read as success")
    check(TEXTS(browser, "installReasons")["not-finished"] in browser.evaluate("document.getElementById('installResult').textContent"),
          "the reason did not follow the bad end")
    # Exit 0 but the analysis still finds it missing: never success, and the next step said.
    control(browser, installResult=json.loads(install_result("done", [("jq", "still-missing")])))
    check(browser.wait(f"document.getElementById('installResultTools').textContent.indexOf({outcomes['still-missing']!r}) !== -1"),
          "the still-missing word did not show")
    check(browser.evaluate("document.getElementById('installResultState').textContent === TEXTS[document.documentElement.lang].installResultBad"),
          "a still-missing tool read as success")
    check(TEXTS(browser, "installReasonNext") in browser.evaluate("document.getElementById('installResult').textContent"),
          "the next step did not follow the bad end")
    # The final analysis could not answer: nothing is said as installed. The not-checked
    # word also appears in the analysis result, so the wait goes for the unique reason.
    control(browser, installResult=json.loads(install_result("interrupted", [("jq", "not-checked")])))
    check(browser.wait("document.body.innerText.indexOf(TEXTS[document.documentElement.lang].installReasons['interrupted']) !== -1"),
          "the interrupted reason did not show")
    tools_text = browser.evaluate("document.getElementById('installResultTools').textContent")
    check(outcomes["not-checked"] in tools_text, "the not-checked word did not show")
    check(browser.evaluate("document.getElementById('installResultState').textContent === TEXTS[document.documentElement.lang].installResultBad"),
          "a failed analysis read as success")
    check(INSTALL_WORDS[lang] not in tools_text and outcomes["found"] not in tools_text,
          "something was said as installed when the analysis could not answer")
    check(TEXTS(browser, "installReasons")["interrupted"] in browser.evaluate("document.getElementById('installResult').textContent"),
          "the interrupted reason did not show")
    # The tools nothing was attempted for are named, never as installed.
    control(browser, installResult=json.loads(install_result("done", [("jq", "installed")], ["pip3"])))
    check(browser.wait(f"document.getElementById('installResultState').textContent === TEXTS[document.documentElement.lang].installResultDone"), "the not-attempted step did not end well")
    check(TEXTS(browser, "installNotAttempted") in body(browser) and browser.evaluate("TEXTS[document.documentElement.lang].tools['pip3']") in body(browser),
          "the not-attempted tools were not named")


def c_install_420_and_focus(browser, lang):
    """W8: the install step fits at 420 px and going back keeps the keyboard inside."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the preview never appeared")
    browser.call("Emulation.setDeviceMetricsOverride", width=420, height=800, deviceScaleFactor=1, mobile=False)
    try:
        time.sleep(1.2)
        check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
              f"horizontal scroll at 420 px: {browser.evaluate('document.documentElement.scrollWidth')}")
    finally:
        browser.call("Emulation.clearDeviceMetricsOverride")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "going back did not return to the chooser")
    check(browser.evaluate("!!document.activeElement && document.getElementById('install').contains(document.activeElement)"),
          "the focus was lost after going back")


def c_install_refused_plan_and_error_have_visible_back(browser, lang):
    """X4/X12: a refused preview and the error phase both have a visible, keyboard-focusable
    Back, no install button; unknown codes get localized words; a stopped environment gives
    needs-start guidance instead of a dead end."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    preview = json.loads(install_preview())
    preview["notes"] = ["would-remove"]
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the refused plan never showed")
    check(browser.evaluate("document.getElementById('installGo').hidden"), "an install form was offered for a refused preview")
    check(browser.wait("!document.getElementById('installBack').hidden && document.getElementById('installBack').getClientRects().length > 0"),
          "no visible Back in a refused preview")
    check(browser.evaluate("!document.getElementById('installBack').disabled"), "the Back of a refused preview is disabled")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "Back from a refused preview did not return to the chooser")
    check(browser.evaluate("install && install.phase === 'idle'"), "the refused preview was not discarded")
    # A stopped environment: proper needs-start guidance, no install button, visible Back.
    preview = json.loads(install_preview())
    preview["state"] = "needs-start"
    preview["tools"] = []
    preview["root"] = None
    preview["sudo"] = None
    preview["notes"] = []
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the needs-start preview never showed")
    refusal = browser.evaluate("document.getElementById('installPlanRefusal').textContent")
    check(("detenido" in refusal if lang == "es" else "stopped" in refusal.lower()),
          f"no needs-start guidance: {refusal}")
    check(browser.evaluate("document.getElementById('installGo').hidden"), "an install form was offered for a stopped environment")
    check(browser.wait("!document.getElementById('installBack').hidden && document.getElementById('installBack').getClientRects().length > 0"),
          "no Back with the needs-start guidance")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "Back from needs-start did not return")
    # An unknown error code: localized fallback, never the raw code; visible Back.
    control(browser, installPhase="error", installError={"code": "not-a-real-code"}, installPreview=None)
    check(browser.wait("document.getElementById('installError').textContent.length > 10"), "the error did not show")
    err = browser.evaluate("document.getElementById('installError').textContent")
    check("not-a-real-code" not in err and len(err) > 10, f"unknown error code reached the reader: {err}")
    check(browser.wait("!document.getElementById('installErrorBack').hidden && document.getElementById('installErrorBack').getClientRects().length > 0"),
          "no visible Back in the error phase")
    check(browser.evaluate("!document.getElementById('installErrorBack').disabled"), "the Back of the error is disabled")
    clicked(browser, "#installErrorBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "Back from the error did not return to the chooser")
    check(browser.evaluate("document.getElementById('installError').textContent === ''"), "the error stayed after going back")


def c_install_preview_matches_engine_refusals(browser, lang):
    """X4/X12: the page decides refusals exactly as the engine does: root/sudo unknown,
    notes in order, unknown notes, and null counts never shown as numbers."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    base = json.loads(install_preview())
    cases = [
        ({"root": None, "sudo": None}, "privileges-unknown"),
        ({"root": False, "sudo": None}, "privileges-unknown"),
        ({"root": False, "sudo": False}, "no-privileges"),
        ({"root": False, "sudo": True}, None),
        ({"root": True, "sudo": False}, None),
        ({"notes": ["would-remove"]}, "removal-reported"),
        ({"notes": ["simulation-failed"]}, "simulation-failed"),
        ({"notes": ["extra-third-party"]}, "extra-third-party"),
        ({"notes": ["would-downgrade"]}, "would-downgrade"),
        # The first note in the preview's own order decides, as engine refuse_notes does.
        ({"notes": ["would-downgrade", "would-remove"]}, "would-downgrade"),
        ({"notes": ["future-note"]}, "unknown-note"),
    ]
    for changes, code in cases:
        preview = dict(base)
        preview.update(changes)
        control(browser, installPhase="ready", installPreview=preview)
        check(browser.wait("!document.getElementById('installPlan').hidden"), f"the plan never showed for {changes}")
        if code is None:
            check(browser.wait("!document.getElementById('installGo').hidden"), f"the install button was hidden for {changes}")
            expected_key = "installTerminalRoot" if preview.get("root") is True else "installTerminalSudo"
            check(browser.wait("document.getElementById('installTerminal').textContent === "
                               f"TEXTS[document.documentElement.lang].{expected_key}"),
                  f"wrong terminal explanation for {changes}")
            if preview.get("root") is True:
                text = browser.evaluate("document.getElementById('installTerminal').textContent")
                check(("administrador" in text if lang == "es" else "administrator" in text)
                      and ("sin pedir contrase" in text if lang == "es" else "without asking for a password" in text),
                      f"the root note does not say it runs as administrator without a password: {text}")
        else:
            words = install_code_words(browser, code)
            check(browser.wait("document.getElementById('installPlanRefusal').textContent === " + repr(words)),
                  f"refusal for {changes} did not show {code} words: {browser.evaluate('document.getElementById(\'installPlanRefusal\').textContent')}")
            check(browser.evaluate("document.getElementById('installGo').hidden"), f"the install button was offered for {changes}")
            check(browser.wait("!document.getElementById('installBack').hidden && document.getElementById('installBack').getClientRects().length > 0"),
                  f"no Back in the refused plan for {changes}")
        clicked(browser, "#installBack")
        check(browser.wait("!document.getElementById('installChoose').hidden"), f"Back failed after {changes}")
    # Counts that apt could not read are said as unknown, never as 0 or a placeholder.
    preview = dict(base)
    preview.update({"root": False, "sudo": True, "notes": [],
                    "extraPackages": None, "updatedPackages": None, "downgradedPackages": None, "removePackages": None})
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan with unknown counts never showed")
    expected = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: null, updated: null, downgraded: null, removed: null})")
    check(browser.wait("document.getElementById('installCounts').textContent === " + repr(expected)),
          f"unknown counts are not said as unknown: {browser.evaluate('document.getElementById(\'installCounts\').textContent')}")
    check("?" not in expected and "0" not in expected, f"unknown counts showed a placeholder or zero: {expected}")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back at the end")


def c_install_discards_preview_on_analysis_change(browser, lang):
    """X6: Analysis Back and a different chosen environment discard the install preview and
    clear consent even when the same ids come back; consent is never carried across
    running to ready with the same preview id; a new preview id clears the tick."""
    # The other environment is chosen below, so this check must not start on it.
    browser.evaluate("document.querySelector('input[name=\"analysisEnv\"][value=\"guid-example-1\"]')?.click()")
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan never showed")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#analysisBack")
    check(browser.wait("install && install.phase === 'idle'"), "Analysis Back kept the install preview")
    check(browser.wait("analysis && analysis.phase === 'idle'"), "Analysis Back did not end the analysis")
    check(browser.evaluate("installConsentFor === null && !document.getElementById('installConsent').checked"),
          "consent survived Analysis Back")
    # The same analysis comes again: the preview was not reused and no consent carries over.
    control(browser, analysisPhase="done", analysisResult=analysis_result())
    check(browser.wait("analysis && analysis.phase === 'done' && !document.getElementById('install').hidden && "
                       "!document.getElementById('installChoose').hidden"),
          "the preview came back by itself after the same analysis")
    check(not browser.evaluate("document.getElementById('installConsent').checked"), "the tick survived")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the fresh plan never showed")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the fresh tick did not enable Start")
    # Choosing another environment discards the preview and its consent.
    browser.evaluate("document.querySelector('input[name=\"analysisEnv\"][value=\"guid-hostile\"]').focus(); "
                     "document.querySelector('input[name=\"analysisEnv\"][value=\"guid-hostile\"]').click()")
    check(browser.wait("install && install.phase === 'idle'"), "changing the environment kept the install preview")
    check(browser.evaluate("installConsentFor === null && !document.getElementById('installConsent').checked"),
          "consent survived the environment change")
    # Consent is not carried across running to ready, even with the same deterministic id.
    install_analysis_on(browser, missing=True)
    check(browser.wait("analysis && analysis.phase === 'done' && !document.getElementById('install').hidden && "
                       "!document.getElementById('installChoose').hidden"), "the chooser did not return")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan did not show again")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#installStart")
    check(browser.wait("!document.getElementById('installRun').hidden"), "the run did not start")
    preview = json.loads(install_preview())
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("install && install.phase === 'ready' && !document.getElementById('installPlan').hidden"),
          "the plan did not come back after the run")
    check(browser.evaluate("!document.getElementById('installConsent').checked && document.getElementById('installStart').disabled && installConsentFor === null"),
          "consent carried across running to ready")
    # Ticking for this plan then receiving a different preview id clears the tick and
    # clicking Start sends nothing.
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the new tick did not enable")
    preview2 = dict(preview)
    preview2["previewId"] = "install-preview-other-id"
    control(browser, installPreview=preview2)
    check(browser.wait("!document.getElementById('installConsent').checked && document.getElementById('installStart').disabled"),
          "the tick survived a new preview id")
    before = len(control_state(browser)["installStarts"])
    clicked(browser, "#installStart")
    time.sleep(0.6)
    check(len(control_state(browser)["installStarts"]) == before, "a stale plan sent a start request")


def c_install_tools_deselection_and_disabled_style(browser, lang):
    """X6/X12: a deselected tool survives a language change; a disabled install button looks
    disabled; the bound preview id is checked at click."""
    result = analysis_result()
    for tool in result["tools"]:
        if tool["id"] in ("jq", "fd"):
            tool["state"] = "missing"
    control(browser, reset=True, analysisPhase="done", analysisResult=result)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    check(browser.evaluate("Array.from(document.querySelectorAll('#installTools input:checked')).length") == 2,
          "both missing tools were not ticked by default")
    browser.evaluate("document.querySelector('#installTools input[data-id=fd]').focus(); "
                     "document.querySelector('#installTools input[data-id=fd]').click()")
    other = "en" if lang == "es" else "es"
    try:
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.wait("document.querySelector('#installTools input[data-id=jq]').checked && "
                           "!document.querySelector('#installTools input[data-id=fd]').checked"),
              "the deselected tool came back after the language change")
        clicked(browser, f'[data-lang="{lang}"]')
        check(browser.wait("document.querySelector('#installTools input[data-id=jq]').checked && "
                           "!document.querySelector('#installTools input[data-id=fd]').checked"),
              "the deselection did not survive the language change back")
    finally:
        set_language(browser, lang)
    # A disabled install button is visually distinguished from an enabled one.
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan never showed")
    disabled_opacity = float(browser.evaluate("getComputedStyle(document.getElementById('installStart')).opacity"))
    check(disabled_opacity < 0.9, f"the disabled install button looks enabled: opacity {disabled_opacity}")
    clicked(browser, "#installConsent")
    check(browser.wait("!document.getElementById('installStart').disabled"), "the tick did not enable Start")
    enabled_opacity = float(browser.evaluate("getComputedStyle(document.getElementById('installStart')).opacity"))
    check(enabled_opacity > disabled_opacity, f"enabled and disabled look the same: {enabled_opacity} vs {disabled_opacity}")


def c_install_counts_fixture_and_mixed_null(browser, lang):
    """X3: the fixture follows the engine (an unknown tool makes all four counts null); a
    mixed null count never shows a partial number, and a separate all-numeric case shows the
    numeric sentence."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    base = json.loads(install_preview())
    keys = ["extraPackages", "updatedPackages", "downgradedPackages", "removePackages"]
    check(all(base[key] is None for key in keys), f"the fixture is not aligned with engine M6: {base}")
    clicked(browser, "#installOpen")
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the plan never showed")
    unknown = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: null, updated: null, downgraded: null, removed: null})")
    check(browser.wait("document.getElementById('installCounts').textContent === " + repr(unknown)),
          f"null counts did not show the unknown sentence: {browser.evaluate('document.getElementById(\'installCounts\').textContent')}")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back")
    # Mixed null/numeric counts: never a partial number, the whole sentence is unknown.
    preview = dict(base)
    preview.update({"root": False, "sudo": True, "notes": [], "previewId": "install-preview-mixed",
                    "extraPackages": 1, "updatedPackages": None, "downgradedPackages": 0, "removePackages": 0})
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the mixed-null plan never showed")
    check(browser.wait("document.getElementById('installCounts').textContent === " + repr(unknown)),
          f"mixed null counts showed numbers: {browser.evaluate('document.getElementById(\'installCounts\').textContent')}")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back after mixed")
    # Separate all-numeric case: the real numeric sentence.
    preview = dict(preview)
    preview.update({"previewId": "install-preview-numeric", "extraPackages": 1, "updatedPackages": 2,
                    "downgradedPackages": 1, "removePackages": 0})
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the numeric plan never showed")
    numeric = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: 1, updated: 2, downgraded: 1, removed: 0})")
    check(browser.wait("document.getElementById('installCounts').textContent === " + repr(numeric)),
          f"the numeric case did not show its sentence: {browser.evaluate('document.getElementById(\'installCounts\').textContent')}")
    check("1" in numeric and "2" in numeric, f"the numeric sentence lost its numbers: {numeric}")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back at the end")
    # Zero added packages is never said: nothing else non-zero omits the sentence; other
    # counts alone say only those.
    zero = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: 0, updated: 0, downgraded: 0, removed: 0})")
    check(zero == "", f"zero added packages still says a sentence: {zero}")
    only_updates = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: 0, updated: 2, downgraded: 0, removed: 0})")
    check("0 " not in only_updates and "2" in only_updates,
          f"zero added packages is mentioned beside updates: {only_updates}")
    whole = "apt actualizaría 2 paquetes." if lang == "es" else "apt would update 2 packages."
    check(only_updates == whole, f"the sentence without added packages does not stand alone: {only_updates}")
    preview = dict(preview)
    preview.update({"previewId": "install-preview-zero", "extraPackages": 0, "updatedPackages": 0,
                    "downgradedPackages": 0, "removePackages": 0})
    control(browser, installPhase="ready", installPreview=preview)
    check(browser.wait("!document.getElementById('installPlan').hidden"), "the zero-count plan never showed")
    check(browser.wait("document.getElementById('installCounts').textContent === '' && document.getElementById('installCounts').hidden"),
          "a zero-count preview still shows a counts line")
    clicked(browser, "#installBack")
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser did not come back after zero")


def c_install_no_tools_ticked_disables_preview(browser, lang):
    """X2/X6: with no tool ticked the preview button is disabled and a short visible
    explanation says why, in the current language."""
    install_analysis_on(browser, missing=True)
    check(browser.wait("!document.getElementById('installChoose').hidden"), "the chooser never filled")
    browser.evaluate("document.querySelector('#installTools input[data-id=jq]').focus(); "
                     "document.querySelector('#installTools input[data-id=jq]').click()")
    check(browser.wait("document.getElementById('installOpen').disabled"),
          "the preview button stayed enabled with no tool ticked")
    check(browser.wait("!document.getElementById('installNoTools').hidden && "
                       "document.getElementById('installNoTools').getClientRects().length > 0 && "
                       "document.getElementById('installNoTools').textContent === "
                       "TEXTS[document.documentElement.lang].installNoTools"),
          "the no-tools explanation did not show")
    before = len(control_state(browser)["installStarts"])
    clicked(browser, "#installOpen")
    time.sleep(0.4)
    check(len(control_state(browser)["installStarts"]) == before,
          "a disabled preview button still sent a request")
    other = "en" if lang == "es" else "es"
    try:
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.wait("document.getElementById('installNoTools').textContent === "
                           "TEXTS[document.documentElement.lang].installNoTools && "
                           "document.getElementById('installOpen').disabled"),
              "the no-tools explanation or disabled button was lost on the language change")
    finally:
        set_language(browser, lang)
    browser.evaluate("document.querySelector('#installTools input[data-id=jq]').click()")
    check(browser.wait("!document.getElementById('installOpen').disabled && "
                       "document.getElementById('installNoTools').hidden"),
          "ticking a tool did not enable the preview button and hide the explanation")


def c_install_wording_is_natural(browser, lang):
    """X3/X7/X10 wording: Spanish without "rebajaría", a natural terminal and password
    explanation, and a simple result sentence; English in step."""
    counts = browser.evaluate("TEXTS[document.documentElement.lang].installCounts({added: 1, updated: 2, downgraded: 1, removed: 0})")
    check("rebajar" not in counts.lower(), f"the counts wording is still unnatural: {counts}")
    if lang == "es":
        check("bajaría de versión 1 paquete" in counts, f"downgrade wording is wrong: {counts}")
        check("1 paquete nuevo" in counts and "2 paquetes" in counts, f"counts wording is wrong: {counts}")
    else:
        check("downgrade 1 package" in counts and "update 2 packages" in counts, f"counts wording is wrong: {counts}")
    sudo_text = TEXTS(browser, "installTerminalSudo")
    root_text = TEXTS(browser, "installTerminalRoot")
    if lang == "es":
        check("ventana de terminal" in sudo_text and "puede pedirte" in sudo_text and "contraseña" in sudo_text
              and "nunca la ve" in sudo_text and "sudo" in sudo_text,
              f"the sudo terminal explanation is not natural or does not explain caching: {sudo_text}")
        check("administrador" in root_text and "sin pedir contraseña" in root_text,
              f"the root explanation does not say administrator without password: {root_text}")
        check("contraseña" in root_text and "sin pedir" not in root_text.replace("sin pedir contraseña", ""),
              f"the root explanation promises a password: {root_text}")
        check("propia" not in sudo_text and "propia" not in root_text,
              "the terminal explanation still reads stiff")
    else:
        check("terminal window" in sudo_text and "may ask" in sudo_text and "password" in sudo_text
              and "never sees" in sudo_text and "sudo" in sudo_text,
              f"the sudo terminal explanation is not natural or does not explain caching: {sudo_text}")
        check("administrator" in root_text and "without asking for a password" in root_text,
              f"the root explanation does not say administrator without password: {root_text}")
        check("password" not in root_text.replace("without asking for a password", ""),
              f"the root explanation promises a password: {root_text}")
    done = TEXTS(browser, "installResultDone")
    check(done == ("Todo lo que se intentó instalar quedó instalado." if lang == "es" else "Everything attempted was installed."),
          f"the result sentence is not the simple one: {done}")



# --- The creation of one environment (T5c) -------------------------------------

def create_code_words(browser, code):
    """The page's own words for a creation code, read from the real page script."""
    return browser.evaluate(f"createWords({code!r})")


def create_problem_words(browser, code):
    return browser.evaluate(f"createProblemWords({code!r})")


def create_reason_words(browser, code):
    return browser.evaluate(f"createReasonWords({code!r})")


def c_create_reachable_name_and_no_auto_preview(browser, lang):
    """T5c 1: creating is reachable with distros, without distros and without WSL; the name
    has a sensible suggestion that is not listed, explains allowed characters in plain words
    without "distro", and no preview is asked for until the button is clicked."""
    control(browser, reset=True)
    reload_page(browser, lang)
    check(browser.wait("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden"),
          "the creation section did not show with distros")
    check(browser.evaluate("document.getElementById('createTitle').textContent === TEXTS[document.documentElement.lang].createTitle"),
          "the creation heading did not show")
    check(browser.evaluate("document.getElementById('analysisNotYet') === null"), "the old not-available text is still there")
    # No preview is requested by loading the page, changing a field or polling.
    time.sleep(1.3)
    check(len(control_state(browser)["createPreviews"]) == 0,
          f"a preview was requested without a click: {control_state(browser)['createPreviews']}")
    listed = ["Example-1", HOSTILE]
    suggested = browser.evaluate("document.getElementById('createName').value")
    check(bool(suggested) and suggested.lower() not in [name.lower() for name in listed],
          f"the suggested name is empty or already listed: {suggested!r}")
    check(browser.evaluate("document.getElementById('createNameHelp').textContent === TEXTS[document.documentElement.lang].createNameHelp"),
          "the allowed-character explanation did not show")
    help_text = browser.evaluate("document.getElementById('createNameHelp').textContent")
    for piece in (["letras", "números", "puntos", "guiones", "64"] if lang == "es" else ["letters", "numbers", "dots", "hyphens", "64"]):
        check(piece in help_text, f"the allowed characters do not explain {piece}: {help_text}")
    check("distro" not in browser.evaluate("document.getElementById('create').textContent.toLowerCase()"),
          "the creation section says distro instead of the page's own word")
    next_text = browser.evaluate("document.getElementById('next').textContent")
    check(next_text == TEXTS(browser, "nextSome") and
          ("aquí abajo" if lang == "es" else "below") in next_text,
          f"nextSome does not point to the creation section below: {next_text}")
    # A suggested name that avoids the names already listed, also when the base name is taken.
    control(browser, reset=True, distroNames=["Ubuntu-26.04", "Ubuntu-26.04-2"])
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('createName').value === 'Ubuntu-26.04-3'"),
          "the suggestion collides with a listed environment")
    # Without environments, without WSL or with an unreadable WSL, creating is reachable as
    # the main action and the preview button is a real button.
    for flags, next_key in (({"noDistros": True}, "nextEmpty"), ({"wslAbsent": True}, "nextNoWsl"),
                            ({"wslUnknown": True}, "nextUnknown")):
        control(browser, reset=True, **flags)
        clicked(browser, "#again")
        check(browser.wait("!document.getElementById('create').hidden && !document.getElementById('createForm').hidden "
                           "&& document.getElementById('createName').getClientRects().length > 0 "
                           "&& document.getElementById('createPreview').getClientRects().length > 0"),
              f"creating was not reachable in {flags}")
        check(browser.evaluate("document.getElementById('analysis').hidden && document.getElementById('backup').hidden"),
              f"another action was offered in {flags}")
        next_text = browser.evaluate("document.getElementById('next').textContent")
        check(next_text == TEXTS(browser, next_key), f"{next_key} did not show in {flags}: {next_text}")
        if next_key in ("nextEmpty", "nextNoWsl"):
            check(("aquí abajo" if lang == "es" else "below") in next_text,
                  f"{next_key} does not point to the creation section below: {next_text}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle' && !document.getElementById('createForm').hidden"),
          "the page did not go back to the creation form")


def c_create_name_validation_and_preview_request(browser, lang):
    """T5c 1: an invalid name is refused with plain words and no preview; a valid name sends
    exactly {"name": ...} and shows its preview."""
    control(browser, reset=True, distroNames=["Ubuntu-26.04", "Ubuntu-26.04-2"])
    reload_create_idle(browser, lang)
    check(browser.wait("document.getElementById('createName').value === 'Ubuntu-26.04-3'"),
          "the suggestion did not avoid the listed names")
    browser.evaluate("var n = document.getElementById('createName'); n.value = '- bad name'; n.dispatchEvent(new Event('input', {bubbles: true}))")
    clicked(browser, "#createPreview")
    check(browser.wait("document.getElementById('createError').textContent === " + repr(create_code_words(browser, "invalid-distro-name"))),
          "the invalid name was not refused with plain words")
    check("invalid-distro-name" not in body(browser), "the raw invalid-name code reached the reader")
    previews = control_state(browser)["createPreviews"]
    check(len(previews) == 1 and previews[0] == {"name": "- bad name"},
          f"the preview request is not exactly the name: {previews}")
    check(browser.evaluate("document.getElementById('createPlan').hidden && !document.getElementById('createForm').hidden"),
          "an invalid name still showed a preview or hid the form")
    # A valid name is sent as typed, and the preview shows it as text.
    browser.evaluate("var n = document.getElementById('createName'); n.value = 'My-Linux_1'; n.dispatchEvent(new Event('input', {bubbles: true}))")
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview never appeared")
    previews = control_state(browser)["createPreviews"]
    check(len(previews) == 2 and previews[1] == {"name": "My-Linux_1"},
          f"the valid preview request is wrong: {previews}")
    check(set(previews[1].keys()) == {"name"}, f"the preview sent more than the name: {previews[1]}")
    check(browser.evaluate("document.getElementById('createName').value") == "My-Linux_1",
          "the typed name was lost")
    expected = browser.evaluate("TEXTS[document.documentElement.lang].createPlanName('My-Linux_1')")
    check(expected in browser.evaluate("document.getElementById('createPlan').textContent"),
          "the preview does not show the name that will be created")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_preview_steps_warnings_explanations_and_blocked(browser, lang):
    """T5c 2-3: the preview lists the steps in order from their ids, the warnings in plain
    words, that existing environments are untouched, the explanations before starting; a
    blocked preview gives plain reasons, a visible Back and no start button."""
    control(browser, reset=True, createPreviewData={"steps": create_steps(),
                                                    "warnings": ["wsl2-unproven"]})
    reload_create_idle(browser, lang)
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"),
          "the preview never appeared")
    steps = browser.evaluate("Array.from(document.querySelectorAll('#createSteps li')).map(li => li.textContent)")
    expected_steps = [browser.evaluate(f"TEXTS[document.documentElement.lang].createStepDetails[{one!r}]")
                      for one in ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"]]
    check(steps == expected_steps, f"the steps are not in order or not from their ids: {steps} vs {expected_steps}")
    joined = " ".join(steps)
    pieces = (["administrador", "reiniciar", "Ubuntu 26.04 LTS", "varios minutos", "contraseña", "ventana", "Configuración final"]
              if lang == "es" else
              ["administrator", "restart", "Ubuntu 26.04 LTS", "several minutes", "password", "window", "Final setup"])
    for piece in pieces:
        check(piece in joined, f"the plain step words lack {piece}: {joined}")
    warnings = browser.evaluate("document.getElementById('createWarnings').textContent")
    check(create_problem_words(browser, "wsl2-unproven") in warnings,
          "the wsl2-unproven warning is not in plain words")
    check("wsl2-unproven" not in body(browser), "the raw warning code reached the reader")
    untouched = browser.evaluate("document.getElementById('createUntouched').textContent")
    check(untouched == TEXTS(browser, "createUntouched"), "the existing environments note did not show")
    check(browser.evaluate("document.getElementById('createPlatformOnly').hidden"),
          "a full plan was described as platform-only")
    # The explanations before starting come before the consent tick.
    for ident, key in [("createPassword", "createPassword"), ("createExit", "createExit"),
                       ("createCancelNotePreview", "createCancelNote"), ("createCloseNotePreview", "createCloseNote")]:
        check(browser.wait(f"document.getElementById({ident!r}).textContent === TEXTS[document.documentElement.lang].{key}"),
              f"{key} explanation did not show")
        following = browser.evaluate("!!(document.getElementById(" + repr(ident) + ").compareDocumentPosition("
                                     "document.getElementById('createConsent')) & Node.DOCUMENT_POSITION_FOLLOWING)")
        check(following, f"{key} must come before the consent tick")
    check(TEXTS(browser, "createConsent") in body(browser), "the consent words did not show")
    check(browser.evaluate("document.getElementById('createStart').disabled"), "Start was enabled without the tick")
    check(browser.evaluate("document.getElementById('createBack').getClientRects().length > 0 "
                           "&& !document.getElementById('createBack').disabled"), "no visible Back in the preview")
    # Blocked preview: plain reason, visible Back, no start button.
    control(browser, createPhase="ready", createPreview=create_plan(name="Blocked-Name", blocked=True,
                                                                    problems=["distro-exists"]))
    check(browser.wait("!document.getElementById('createPlan').hidden && "
                       "document.getElementById('createPlanRefusal').textContent === " + repr(create_problem_words(browser, "distro-exists"))),
          "the blocked reason did not show in plain words")
    check("distro-exists" not in body(browser), "the raw problem code reached the reader")
    check(browser.evaluate("document.getElementById('createGo').hidden && "
                           "document.getElementById('createStart').getClientRects().length === 0"),
          "a start button was offered for a blocked preview")
    check(browser.evaluate("!document.getElementById('createBack').hidden && "
                           "document.getElementById('createBack').getClientRects().length > 0"),
          "no visible Back in a blocked preview")
    clicked(browser, "#createBack")
    check(browser.wait("!document.getElementById('createForm').hidden && document.getElementById('createPlan').hidden"),
          "Back from a blocked preview did not return to the form")
    # An unknown problem code gets plain words, never the raw code.
    control(browser, createPreviewData={"blocked": True, "problems": ["future-problem-xyz"]})
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden && "
                       "document.getElementById('createPlanRefusal').textContent === " + repr(create_problem_words(browser, "future-problem-xyz"))),
          "an unknown problem did not get plain fallback words")
    check("future-problem-xyz" not in body(browser), "an unknown problem code reached the reader")
    check(browser.evaluate("document.getElementById('createBack').getClientRects().length > 0"),
          "the unknown-problem preview lost its Back")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_platform_only_preview_and_done(browser, lang):
    """T5c 2 and 5: a platform-only plan says the environment is created afterwards with a
    new preview after restarting; finishing done still says the environment is NOT created
    and offers the new preview."""
    control(browser, reset=True, wslAbsent=True)
    reload_create_idle(browser, lang)
    check(browser.wait("!document.getElementById('createForm').hidden"),
          "creating was not reachable without WSL")
    control(browser, createPreviewData={"steps": create_steps(["wsl2"]), "warnings": []})
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the platform preview never appeared")
    check(browser.wait("!document.getElementById('createPlatformOnly').hidden && "
                       "document.getElementById('createPlatformOnly').textContent === TEXTS[document.documentElement.lang].createPlatformOnly"),
          "the platform-only explanation did not show")
    platform = browser.evaluate("document.getElementById('createPlatformOnly').textContent")
    for piece in (["vista previa", "reinici"] if lang == "es" else ["preview", "restart"]):
        check(piece in platform, f"the platform-only note lacks {piece}: {platform}")
    steps = browser.evaluate("Array.from(document.querySelectorAll('#createSteps li')).map(li => li.textContent)")
    check(steps == [browser.evaluate("TEXTS[document.documentElement.lang].createStepDetails['wsl2']")],
          f"the platform-only preview has the wrong steps: {steps}")
    check(browser.evaluate("document.getElementById('createPassword').hidden && document.getElementById('createExit').hidden"),
          "a platform-only plan still shows the password and exit notes")
    # A full redraw with the same plan must not bring the general note back.
    clicked(browser, f'[data-lang="{lang}"]')
    note = browser.evaluate("document.getElementById('createCancelNotePreview').textContent")
    check(note == TEXTS(browser, "createCancelNoteWslOnly"),
          f"the platform-only cancel note is not the WSL-only one: {note}")
    for word in (["Linux", "descarga"] if lang == "es" else ["Linux", "download"]):
        check(word.lower() not in note.lower(), f"the platform-only cancel note still mentions {word}: {note}")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#createStart")
    check(browser.wait("create && create.phase === 'running'"), "the platform-only run did not start")
    check(browser.evaluate("document.getElementById('createCancelHint').textContent === TEXTS[document.documentElement.lang].createCancelNoteWslOnly"),
          "the platform-only running cancel note mentions the Linux window or a download")
    control(browser, createPhase="finished", createFinished={"run": "run-platform", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None}],
            createFreshPreviewRequired=True)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.getElementById('createResultState').textContent === TEXTS[document.documentElement.lang].createResultFresh"),
          "the fresh-preview-required result did not show")
    fresh = browser.evaluate("document.getElementById('createResultState').textContent")
    check(fresh != TEXTS(browser, "createResultDone"), "a platform-only done read as a created environment")
    check(("NO" in fresh if lang == "es" else "NOT" in fresh), f"the fresh message does not say not created: {fresh}")
    check(browser.evaluate("!document.getElementById('createFreshRow').hidden && "
                           "document.getElementById('createFreshPreview').getClientRects().length > 0"),
          "no new preview was offered")
    before = len(control_state(browser)["createPreviews"])
    clicked(browser, "#createFreshPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden && "
                       "document.getElementById('createResult').hidden"),
          "the new preview did not appear")
    previews = control_state(browser)["createPreviews"]
    check(len(previews) == before + 1, f"the fresh preview was not requested: {len(previews)} vs {before}")
    check(set(previews[-1].keys()) == {"name"}, f"the fresh preview sent more than the name: {previews[-1]}")
    check(not control_state(browser)["createFreshPreviewRequired"], "the new preview kept freshPreviewRequired")
    # Back from a finished fresh preview still says WSL is ready and the environment is not
    # created yet.
    control(browser, createPhase="finished", createFinished={"run": "run-platform", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None}],
            createFreshPreviewRequired=True)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "!document.getElementById('createFreshRow').hidden"), "the fresh result did not come back")
    clicked(browser, "#createResultBack")
    check(browser.wait("!document.getElementById('createForm').hidden && !document.getElementById('createFormNote').hidden"),
          "Back from a fresh result did not show the form note")
    note = browser.evaluate("document.getElementById('createFormNote').textContent")
    check(TEXTS(browser, "createResultFresh") in note,
          f"the form after Back does not say the environment is not created yet: {note}")
    check(("NO" in note if lang == "es" else "NOT" in note), f"the fresh form note is not emphatic: {note}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_consent_bound_and_start_sends_only_plan(browser, lang):
    """T5c 3: the tick is bound to the shown planId; changes of name or a new preview clear
    it; language and polling keep input, tick and focus; Start sends only {"planId", "lang"}."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    browser.evaluate("var n = document.getElementById('createName'); n.value = 'My-Env_1'; n.dispatchEvent(new Event('input', {bubbles: true}))")
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview never appeared")
    plan1 = control_state(browser)["createPreview"]["planId"]
    check(browser.evaluate("document.getElementById('createStart').disabled"), "Start was enabled without the tick")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the tick did not enable Start")
    # Polling does not lose the tick or the focus.
    check(browser.wait("document.activeElement && document.activeElement.id === 'createConsent'"),
          "the focus left the consent tick")
    time.sleep(1.3)
    check(browser.evaluate("document.getElementById('createConsent').checked && "
                           "!document.getElementById('createStart').disabled && "
                           "document.activeElement && document.activeElement.id === 'createConsent'"),
          "a poll redraw lost the tick or the focus")
    # Changing the language keeps the input, the tick and the plan.
    other = "en" if lang == "es" else "es"
    try:
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.wait("document.getElementById('createConsent').checked && "
                           "!document.getElementById('createStart').disabled && "
                           "!document.getElementById('createPlan').hidden && "
                           "document.getElementById('createName').value === 'My-Env_1'"),
              "the language change lost the input, the plan or the tick")
        check(browser.evaluate("createConsentFor === create.preview.planId"),
              "the consent was detached from the shown plan by the language change")
    finally:
        set_language(browser, lang)
    check(browser.wait("document.getElementById('createConsent').checked && !document.getElementById('createStart').disabled"),
          "going back to the first language lost the tick")
    previews = control_state(browser)["createPreviews"]
    check(len(previews) == 1 and previews[0] == {"name": "My-Env_1"},
          f"the preview request is not exactly the name: {previews}")
    # Changing the name clears the tick and leaves the plan, so an old plan cannot start.
    browser.evaluate("var n = document.getElementById('createName'); n.value = 'Changed-Name'; n.dispatchEvent(new Event('input', {bubbles: true}))")
    check(browser.wait("document.getElementById('createPlan').hidden && !document.getElementById('createForm').hidden && "
                       "!document.getElementById('createConsent').checked && "
                       "document.getElementById('createStart').disabled && createConsentFor === null"),
          "changing the name did not clear the consent and leave the plan")
    # A new preview has a new planId and no tick carries over.
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the second preview never appeared")
    plan2 = control_state(browser)["createPreview"]["planId"]
    check(plan2 != plan1, "a new preview reused the old plan id")
    check(browser.evaluate("!document.getElementById('createConsent').checked && "
                           "document.getElementById('createStart').disabled"),
          "the consent of the old preview survived a new preview")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the second tick did not enable Start")
    # A new preview arriving by poll also clears the tick.
    control(browser, createPreview=create_plan(name="Changed-Name", plan_id="create-plan-new-0002"))
    check(browser.wait("!document.getElementById('createConsent').checked && "
                       "document.getElementById('createStart').disabled && createConsentFor === null"),
          "a new preview from polling kept the old tick")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the fresh tick did not enable Start")
    current = control_state(browser)["createPreview"]["planId"]
    clicked(browser, "#createStart")
    check(browser.wait("create && create.phase === 'running'"), "the run did not start")
    starts = control_state(browser)["createStarts"]
    check(len(starts) == 1 and starts[0] == {"planId": current, "lang": lang},
          f"Start did not send only the shown planId and language: {starts}")
    check(set(starts[0].keys()) == {"planId", "lang"}, f"Start sent more than planId and lang: {starts[0]}")
    check("Changed-Name" not in json.dumps(starts), "the name travelled with Start")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_progress_states_waiting_elapsed_and_close(browser, lang):
    """T5c 4: each step has a word and a sign, the current action tells what to do, the
    elapsed time shows without being repeated, and a refused close is explained."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    browser.evaluate("window.__realNow = Date.now; window.__fakeNow = 1000000; Date.now = () => window.__fakeNow;")
    try:
        progress = [
            {"id": "wsl2", "state": "checked", "code": None},
            {"id": "distro", "state": "skipped", "code": None},
            {"id": "linux-user", "state": "started", "code": None},
            {"id": "wsl-conf", "state": "failed", "code": "command-failed"},
            {"id": "distro-restart", "state": "waiting", "code": "pending-restart"},
            {"id": "future-step-xyz", "state": "pending", "code": None},
        ]
        control(browser, createPhase="running", createProgress=progress,
                createCancelRequested=False, createCloseRequested=False)
        check(browser.wait("create && create.phase === 'running' && !document.getElementById('createRun').hidden"),
              "the running view did not show")
        words = TEXTS(browser, "createProgressStates")
        signs = TEXTS(browser, "createProgressSigns")
        rows = browser.evaluate("Array.from(document.querySelectorAll('#createProgress li')).map(li => "
                                "({step: li.dataset.step, state: li.dataset.state, text: li.textContent}))")
        check(len(rows) == len(progress), f"not one row per step: {rows}")
        for entry in progress:
            row = next((one for one in rows if one["step"] == entry["id"] and one["state"] == entry["state"]), None)
            check(row is not None, f"the step {entry['id']} in {entry['state']} was not drawn: {rows}")
            check(words[entry["state"]] in row["text"] and signs[entry["state"]] in row["text"],
                  f"the step {entry['id']} lacks its word or sign: {row}")
        for state in ["pending", "started", "checked", "skipped", "waiting", "failed"]:
            check(isinstance(words[state], str) and len(words[state]) > 2 and bool(signs[state]),
                  f"the state {state} lacks a word or a sign")
        check("future-step-xyz" not in body(browser), "an unknown step id reached the reader")
        check("command-failed" not in body(browser) and "pending-restart" not in body(browser),
              "a raw step code reached the reader")
        # Progress uses the short step names, without final periods or the long preview
        # explanation: a checked wsl2 step must not talk about the permission prompt.
        short_names = browser.evaluate("TEXTS[document.documentElement.lang].createStepNames")
        check(isinstance(short_names, dict), "the short step names are missing")
        for entry in progress:
            row = next(one for one in rows if one["step"] == entry["id"])
            if entry["id"] in short_names:
                check(short_names[entry["id"]] in row["text"], f"short step name missing in {row}")
            check(not short_names.get(entry["id"], "x").endswith("."), f"a short step name ends with a period: {short_names}")
        wsl2_row = next(one for one in rows if one["step"] == "wsl2")
        for word in (["administrador", "permiso", "Windows pedirá"] if lang == "es"
                     else ["administrator", "permission", "Windows asks"]):
            check(word.lower() not in wsl2_row["text"].lower(),
                  f"a checked step still explains the prompt: {wsl2_row['text']}")
        # What the user has to do now: the Linux window, the download note, then the Windows
        # prompt.
        check(browser.evaluate("document.getElementById('createNow').textContent === TEXTS[document.documentElement.lang].createNowLinuxUser"),
              "the running view does not say to use the Linux window")
        control(browser, createProgress=[{"id": "distro", "state": "started", "code": None}])
        check(browser.wait("document.getElementById('createNow').textContent === "
                           "TEXTS[document.documentElement.lang].createNowDownloading"),
              "the running view does not say the download can take several minutes")
        check(("varios minutos" if lang == "es" else "several minutes") in
              browser.evaluate("document.getElementById('createNow').textContent"),
              "the download note does not say it can take several minutes")
        control(browser, createProgress=[{"id": "wsl2", "state": "started", "code": None},
                                         {"id": "distro", "state": "pending", "code": None}])
        check(browser.wait("document.getElementById('createNow').textContent === "
                           "TEXTS[document.documentElement.lang].createNowWsl2"),
              "the running view does not say to accept the Windows prompt")
        # command-failed at wsl2 in progress is explained without claiming certainty and
        # without doubled punctuation.
        control(browser, createProgress=[{"id": "wsl2", "state": "failed", "code": "command-failed"}])
        special = browser.evaluate("TEXTS[document.documentElement.lang].createReasonWsl2CommandFailed")
        check(browser.wait("document.getElementById('createProgress').textContent.indexOf(" + repr(special.rstrip('.')) + ") !== -1"),
              "the wsl2 command-failed progress reason is not the special plain one")
        check(".." not in browser.evaluate("document.getElementById('createRun').textContent"),
              "the progress reason shows doubled punctuation")
        control(browser, createProgress=[{"id": "wsl2", "state": "waiting", "code": "pending-restart"}])
        check(browser.wait("document.getElementById('createNow').textContent === "
                           "TEXTS[document.documentElement.lang].createNowWaitingRestart"),
              "a waiting restart does not ask the user to restart Windows themselves")
        # Elapsed time: plain text, formatted, not repeated by a screen reader.
        browser.evaluate("window.__fakeNow += 95000")
        check(browser.wait("document.getElementById('createRunElapsed').textContent === "
                           "TEXTS[document.documentElement.lang].elapsed(95)", timeout=5),
              f"the elapsed time did not show: {browser.evaluate('document.getElementById(\'createRunElapsed\').textContent')}")
        check("12" not in browser.evaluate("document.getElementById('createRunElapsed').textContent"),
              "the elapsed time is not the formatted one")
        check(not browser.evaluate("document.getElementById('createRunElapsed').hasAttribute('aria-live')"),
              "the elapsed line would be repeated by a screen reader every second")
        # A refused close is explained.
        control(browser, createCloseRequested=True)
        check(browser.wait(f"!document.getElementById('createCloseWarning').hidden && "
                           f"document.getElementById('createCloseWarning').textContent === "
                           f"TEXTS[document.documentElement.lang].createCloseWarning"),
              "the close warning did not show")
        control(browser, createCloseRequested=False)
        check(browser.wait("document.getElementById('createCloseWarning').hidden"), "the close warning did not clear")
    finally:
        browser.evaluate("Date.now = window.__realNow")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_cancel_and_cancelled_end(browser, lang):
    """T5c 4-5: cancel is sent during the run, shows that it stops after this step, and a
    cancelled ending is not a success and says nothing was deleted."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview never appeared")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#createStart")
    check(browser.wait("create && create.phase === 'running'"), "the run did not start")
    control(browser, createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                                     {"id": "distro", "state": "started", "code": None}])
    check(browser.wait("!document.getElementById('createRun').hidden && !document.getElementById('createCancel').hidden"),
          "the cancel button did not show while running")
    check(browser.evaluate("document.getElementById('createCancel').textContent === TEXTS[document.documentElement.lang].createCancel"),
          "the cancel button words are wrong")
    check(browser.evaluate("document.getElementById('createCancelHint').textContent === TEXTS[document.documentElement.lang].createCancelNote"),
          "the running view does not explain that cancelling acts between steps")
    clicked(browser, "#createCancel")
    check(browser.wait("document.getElementById('createCancelAccepted').textContent === "
                       "TEXTS[document.documentElement.lang].createCancelAccepted && "
                       "!document.getElementById('createCancelAccepted').hidden"),
          "the run did not say it will stop after this step")
    check(control_state(browser)["createCancels"] == 1, "the cancel request did not arrive")
    check(control_state(browser)["createCancelBodies"] == [{}],
          f"the cancel request body is not empty: {control_state(browser)['createCancelBodies']}")
    check(browser.evaluate("!document.getElementById('createCancel').hidden"),
          "the cancel button disappeared before the run stopped")
    control(browser, createPhase="finished", createFinished={"run": "run-cancel", "state": "cancelled", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "started", "code": None}],
            createCancelRequested=False)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultStates.cancelled"),
          "the cancelled ending did not show its plain words")
    check(browser.evaluate("document.getElementById('createResultNoDelete').textContent === "
                           "TEXTS[document.documentElement.lang].createNoDelete"),
          "the cancelled ending does not say nothing was deleted")
    check(browser.evaluate("document.getElementById('createFreshRow').hidden"),
          "a cancelled ending offered a new preview")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_done_pending_restart_failed_and_unknown_codes(browser, lang):
    """T5c 5: success only when done; pending-restart asks the user to restart Windows
    themselves; any other ending says what happened in plain words, that nothing was
    deleted and where it stopped; unknown states and codes never show raw."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    # Done: success.
    control(browser, createPhase="finished", createFinished={"run": "run-done", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "checked", "code": None},
                            {"id": "linux-user", "state": "checked", "code": None},
                            {"id": "wsl-conf", "state": "checked", "code": None},
                            {"id": "distro-restart", "state": "skipped", "code": None}],
            createFreshPreviewRequired=False)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultDone"),
          "a done run did not show its success words")
    check(browser.evaluate("document.getElementById('createFreshRow').hidden"), "a done run offered a new preview")
    check(browser.evaluate("document.getElementById('createResultNoDelete').hidden || "
                           "document.getElementById('createResultNoDelete').textContent === ''"),
          "a done run showed the not-deleted note")
    # Pending restart: the user restarts Windows, never the application.
    control(browser, createFinished={"run": "run-restart", "state": "pending-restart", "code": "pending-restart"},
            createProgress=[{"id": "wsl2", "state": "waiting", "code": "pending-restart"}])
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultStates['pending-restart']"),
          "the pending-restart ending did not show its words")
    restart = browser.evaluate("document.getElementById('createResultState').textContent")
    for piece in (["reinicia Windows", "vuelve a abrir", "nunca reinicia"] if lang == "es"
                  else ["restart Windows", "open the application again", "never restarts"]):
        check(piece in restart, f"the pending-restart words lack {piece}: {restart}")
    # A failed install can also end here: the words never claim that WSL2 was installed.
    check("instalado" not in restart and "installed" not in restart, f"the restart words claim an install: {restart}")
    check("pending-restart" not in body(browser), "the raw pending-restart state reached the reader")
    check(browser.evaluate("document.getElementById('createResultNoDelete').textContent === "
                           "TEXTS[document.documentElement.lang].createNoDelete"),
          "the pending-restart ending does not say nothing was deleted")
    stopped = browser.evaluate("document.getElementById('createResultStep').textContent")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createStepNames.wsl2") in stopped and
          TEXTS(browser, "createProgressStates")["waiting"] in stopped,
          f"the step where it stopped is missing: {stopped}")
    # A failed ending: plain state and code, nothing deleted, the step where it stopped.
    control(browser, createFinished={"run": "run-fail", "state": "partial", "code": "command-failed"},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "failed", "code": "command-failed"},
                            {"id": "linux-user", "state": "pending", "code": None}])
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultStates.partial"),
          "the failed ending did not show its state words")
    check(browser.wait("document.getElementById('createResultReason').textContent === " +
                       repr(create_reason_words(browser, "command-failed"))),
          "the failed ending did not explain its code in plain words")
    check("command-failed" not in body(browser), "the raw failure code reached the reader")
    check(browser.evaluate("document.getElementById('createResultNoDelete').textContent === "
                           "TEXTS[document.documentElement.lang].createNoDelete"),
          "the failed ending does not say nothing was deleted")
    stopped = browser.evaluate("document.getElementById('createResultStep').textContent")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createStepNames.distro") in stopped and
          TEXTS(browser, "createProgressStates")["failed"] in stopped,
          f"the failed step where it stopped is missing: {stopped}")
    # Unknown code: plain fallback, never the raw code.
    control(browser, createFinished={"run": "run-unknown", "state": "partial", "code": "future-outcome-xyz"},
            createProgress=[{"id": "distro", "state": "failed", "code": "future-outcome-xyz"}])
    fallback = create_reason_words(browser, "future-outcome-xyz")
    check(isinstance(fallback, str) and len(fallback) > 10 and "future-outcome-xyz" not in fallback,
          f"an unknown outcome code has no plain fallback: {fallback!r}")
    check(browser.wait("document.getElementById('createResultReason').textContent === " + repr(fallback)),
          "the unknown outcome code did not use plain words")
    check("future-outcome-xyz" not in body(browser), "an unknown outcome code reached the reader")
    # Unknown state: generic plain words, never the raw state.
    control(browser, createFinished={"run": "run-unknown", "state": "future-state-xyz", "code": None},
            createProgress=[])
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultUnknownState"),
          "an unknown state did not get plain words")
    check("future-state-xyz" not in body(browser), "an unknown state reached the reader")
    # Error phase with an unknown code: plain fallback and a visible Back.
    control(browser, createPhase="error", createError={"code": "future-error-xyz"},
            createPreview=None, createProgress=None, createFinished=None)
    check(browser.wait("!document.getElementById('createErrorRow').hidden && "
                       "document.getElementById('createError').textContent === " + repr(create_code_words(browser, "future-error-xyz"))),
          "an unknown error code did not get plain words")
    check("future-error-xyz" not in body(browser), "an unknown error code reached the reader")
    check(browser.evaluate("!document.getElementById('createErrorBack').hidden && "
                           "document.getElementById('createErrorBack').getClientRects().length > 0"),
          "no visible Back in the creation error phase")
    clicked(browser, "#createErrorBack")
    check(browser.wait("!document.getElementById('createForm').hidden"), "Back from the creation error did not return")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_unsettled_resumable_and_journal_notices(browser, lang):
    """T5c 6-7 and unit 4: when the journal blocks a start the card stands alone (no form or
    preview); journal errors are one sentence with what to do and no delete button; resumable
    runs alone do not block and offer Continue."""
    plan = create_plan(name="Ubuntu-Test", plan_id="create-plan-notice-1")
    control(browser, reset=True, createPhase="ready", createPreview=plan,
            createUnsettled={"run": "run-abc", "distro": "Ubuntu-Test", "state": "pending-restart",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": False},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("document.querySelector('#createRuns .createUnsettled') && "
                       "document.getElementById('createForm').hidden && "
                       "document.getElementById('createPlan').hidden"),
          "the unsettled card did not stand alone")
    notice = browser.evaluate("document.querySelector('#createRuns .createUnsettled .createCardText').textContent")
    expected = browser.evaluate("TEXTS[document.documentElement.lang].createUnsettled('Ubuntu-Test') + ' ' + "
                                "TEXTS[document.documentElement.lang].createResultStates['pending-restart']")
    check(notice == expected, f"the unsettled card is not the honest plain one: {notice!r} vs {expected!r}")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createUnsettledBlock === undefined"),
          "the old cannot-continue notice is still in the texts")
    check(".." not in notice and "pending-restart" not in notice and "run-abc" not in notice,
          "the unsettled card has doubled punctuation, a raw code or an id")
    check(("ejecución" not in notice.lower() if lang == "es" else "unsettled run" not in notice.lower()),
          f"the unsettled card uses the forbidden wording: {notice}")
    labels = browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createUnsettled button')).map(b => b.textContent)")
    check(labels == [TEXTS(browser, "createContinue"), TEXTS(browser, "createCloseIt")],
          f"the unsettled card buttons are not Continue and Close it: {labels}")
    check(browser.evaluate("document.getElementById('createGo').hidden && "
                           "document.getElementById('createStart').getClientRects().length === 0"),
          "a start button was offered while an unsettled creation exists")
    # With the creation idle the blocked start still offers neither the form nor a preview.
    control(browser, createPhase="idle", createPreview=None)
    check(browser.wait("create && create.phase === 'idle' && document.querySelector('#createRuns .createUnsettled') && "
                       "document.getElementById('createForm').hidden && document.getElementById('createPlan').hidden"),
          "the journal card did not stand alone on an idle creation")
    # Journal errors: one correct sentence each, no raw code, no double period, notice alone,
    # and no button that deletes the log.
    for code in ["journal-corrupt", "journal-version", "state-not-private", "no-state-folder", "future-journal-xyz"]:
        control(browser, createPhase="ready", createPreview=plan, createUnsettled=None,
                createJournalError={"code": code})
        expected = browser.evaluate(f"createJournalSentence({code!r})")
        check(isinstance(expected, str) and expected.endswith(".") and ".." not in expected,
              f"the journal sentence for {code} is malformed: {expected!r}")
        check(code not in expected, f"the raw journal code reached its sentence: {expected}")
        check(("ejecución" not in expected.lower() and "registro de ejecuciones" not in expected.lower()
                if lang == "es" else
                "run log" not in expected.lower() and "unsettled run" not in expected.lower()),
              f"the journal sentence uses forbidden wording: {expected}")
        check(browser.wait("document.getElementById('createRuns').textContent === " + repr(expected) +
                           " && document.getElementById('createForm').hidden && document.getElementById('createPlan').hidden && "
                           "document.getElementById('createGo').hidden"),
              f"the journal-error notice for {code} did not stand alone in plain words")
        check(not browser.evaluate("!!document.querySelector('#createRuns button')"),
              f"buttons were built for the journal error {code}")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createJournalError === undefined"),
          "the old journal wrapper that could break sentences is still there")
    # Resumable runs alone do not block: the list has name, step, reason, Continue (and no
    # close), the intro explains it, and the plan and Start stay offered.
    control(browser, createJournalError=None, createPhase="ready", createPreview=plan,
            createResumable=[{"run": "run-res", "distro": "Ubuntu-Test", "state": "partial",
                              "step": "distro", "code": "command-failed"}])
    check(browser.wait("!!document.querySelector('#createRuns .createResumableItem')"),
          "the resumable entry did not show")
    intro = browser.evaluate("document.querySelector('#createRuns .createResumableIntro').textContent")
    check(intro == TEXTS(browser, "createResumableIntro"),
          f"the resumable intro sentence is wrong: {intro!r}")
    item_text = browser.evaluate("document.querySelector('#createRuns .createResumableText').textContent")
    expected_res = browser.evaluate("TEXTS[document.documentElement.lang].createResumablePartial("
                                    "'Ubuntu-Test', TEXTS[document.documentElement.lang].createStepNames.distro) + ' ' + "
                                    "createReasonWords('command-failed')")
    check(item_text == expected_res, f"the resumable entry is not the plain sentence one: {item_text!r} vs {expected_res!r}")
    check(".." not in item_text and "command-failed" not in item_text and "run-res" not in item_text,
          "the resumable entry has doubled punctuation, a raw code or an id")
    check(("ejecución" not in item_text.lower() if lang == "es" else "unsettled run" not in item_text.lower()),
          f"the resumable entry uses the forbidden wording: {item_text}")
    check(browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createResumableItem button'))"
                           ".map(b => b.textContent).join('|') === " + repr(TEXTS(browser, "createContinue"))),
          "the resumable entry has no Continue button")
    check(not browser.evaluate("!!document.querySelector('#createRuns [data-create-action=\"open-close\"]')"),
          "a resumable entry offered a close button")
    check(not browser.evaluate("document.getElementById('createPlan').hidden && "
                               "document.getElementById('createGo').hidden"),
          "the plan or Start was hidden although a resumable creation does not block it")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"),
          "Start was not offered for a resumable creation")
    control(browser, createResumable=[{"run": "run-res", "distro": "Ubuntu-Test", "state": "partial",
                                       "step": "wsl2", "code": "command-failed"}])
    check(browser.wait("document.querySelector('#createRuns .createResumableText').textContent.indexOf("
                       "TEXTS[document.documentElement.lang].createReasonWsl2CommandFailed) !== -1"),
          "a WSL2 install that did not start is not explained with the administrator permission")
    check(control_state(browser)["createNeverCalled"] == [],
          f"the page called resume or settle: {control_state(browser)['createNeverCalled']}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle' && document.getElementById('createRuns').childElementCount === 0"),
          "the notices did not clear on reset")


def c_create_language_and_redraws_keep_input_tick_focus(browser, lang):
    """T5c 7: polling redraws and a language change keep the typed name, the tick and the
    focus; labels follow the language."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    check(browser.wait("!document.getElementById('createForm').hidden"), "the form did not show")
    browser.evaluate("var n = document.getElementById('createName'); n.value = 'Keep-This-1'; "
                     "n.dispatchEvent(new Event('input', {bubbles: true})); n.focus()")
    time.sleep(1.3)
    check(browser.evaluate("document.getElementById('createName').value === 'Keep-This-1'"),
          "a poll redraw cleared the typed name")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'createName'"),
          "a poll redraw lost the focus of the name field")
    other = "en" if lang == "es" else "es"
    try:
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.wait("document.getElementById('createName').value === 'Keep-This-1' && "
                           "document.getElementById('createTitle').textContent === TEXTS[document.documentElement.lang].createTitle"),
              "the language change lost the typed name or kept the old language")
        clicked(browser, f'[data-lang="{lang}"]')
        check(browser.wait("document.getElementById('createName').value === 'Keep-This-1'"),
              "going back lost the typed name")
    finally:
        set_language(browser, lang)
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview never appeared")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled && "
                       "document.activeElement && document.activeElement.id === 'createConsent'"),
          "the consent tick did not take the focus")
    time.sleep(1.3)
    check(browser.evaluate("document.getElementById('createConsent').checked && "
                           "document.activeElement && document.activeElement.id === 'createConsent'"),
          "a poll redraw lost the tick or its focus")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_busy_is_explained_one_job_at_a_time(browser, lang):
    """T5c 7: one job at a time with backup, analysis and install; busy says so in both
    languages, and a busy refusal clears when the other work ends."""
    busy = create_code_words(browser, "busy")
    if lang == "es":
        for piece in ["copia", "análisis", "instalación", "crear"]:
            check(piece in busy or (piece == "crear" and "creación" in busy),
                  f"the busy words do not mention {piece}: {busy}")
    else:
        low = busy.lower()
        for piece in ["backup", "analysis", "install"]:
            check(piece in low, f"the busy words do not mention {piece}: {busy}")
        check("creat" in low, f"the busy words do not mention creating: {busy}")
    control(browser, reset=True, phase="planning")
    reload_create_idle(browser, lang)
    clicked(browser, "#createPreview")
    check(browser.wait("document.getElementById('createError').textContent === " + repr(busy)),
          "the busy refusal did not show with its words")
    check(browser.evaluate("document.getElementById('createPlan').hidden && !document.getElementById('createForm').hidden"),
          "a busy refusal left the form or showed a preview")
    control(browser, phase="idle")
    check(browser.wait("document.getElementById('createError').textContent === ''"),
          "the busy refusal did not clear when the backup ended")
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview did not work after the busy refusal")
    # The other direction: a creation in progress refuses a backup with the same busy words.
    control(browser, reset=True, createPhase="planning")
    reload_page(browser, lang)
    check(browser.wait("create && create.phase === 'planning'"), "the creation did not show as planning")
    clicked(browser, "#backupOpen")
    check(browser.wait("document.getElementById('backupError').textContent === " + repr(words(browser, lang, "busy"))),
          "the backup did not refuse with busy while a creation was planning")
    control(browser, reset=True)


def c_create_poll_ordering_ignores_old_responses(browser, lang):
    """T5c 7: an old state response that arrives after a newer action or state never
    overwrites it or clears a newer message."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    control(browser, holdCreateGet=True)
    limit = time.time() + 10
    while not control_state(browser)["holdCreateGetHeld"]:
        check(time.time() < limit, "no idle creation state poll was held")
        time.sleep(0.05)
    browser.evaluate("var n = document.getElementById('createName'); n.value = '- bad'; n.dispatchEvent(new Event('input', {bubbles: true}))")
    control(browser, createRefuseNext="invalid-distro-name")
    clicked(browser, "#createPreview")
    check(browser.wait("document.getElementById('createError').textContent === " +
                       repr(create_code_words(browser, "invalid-distro-name"))),
          "the refusal did not show while the old poll was held")
    control(browser, createPhase="ready", createPreview=create_plan(name="After-Hold", plan_id="create-plan-held-0001"))
    browser.evaluate("pollCreate()")
    check(browser.wait("!document.getElementById('createPlan').hidden && "
                       "create.preview && create.preview.planId === 'create-plan-held-0001'"),
          "the newer state did not show")
    control(browser, holdCreateGet=False)
    time.sleep(0.7)
    check(browser.evaluate("create && create.phase === 'ready' && create.preview && create.preview.planId === 'create-plan-held-0001'"),
          "a late old poll overwrote the newer creation state")
    check(browser.evaluate("!document.getElementById('createPlan').hidden"), "a late old poll hid the shown preview")
    check(browser.evaluate("document.getElementById('createError').textContent === ''"),
          "a late old poll brought back an old message")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_accessible_labels_live_regions_and_focus(browser, lang):
    """T5c 8: labels, aria-live used like the install section, native keyboard controls and
    a visible focus."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    check(browser.wait("!document.getElementById('createForm').hidden"), "the form did not show")
    check(browser.evaluate("document.getElementById('create').getAttribute('aria-labelledby') === 'createTitle'"),
          "the creation section has no labelled heading")
    label = browser.evaluate("document.querySelector('label[for=\"createName\"]')?.textContent")
    check(label == TEXTS(browser, "createNameLabel"), f"the name field has no label: {label!r}")
    check(browser.evaluate("document.getElementById('createName').getAttribute('aria-describedby') === 'createNameHelp'"),
          "the name field is not described by its allowed-character help")
    check(browser.evaluate("document.getElementById('createRunStatus').getAttribute('role') === 'status' && "
                           "document.getElementById('createRunStatus').getAttribute('aria-live') === 'polite' && "
                           "document.getElementById('createNow').getAttribute('aria-live') === 'polite' && "
                           "document.getElementById('createError').getAttribute('role') === 'alert' && "
                           "document.getElementById('createCloseWarning').getAttribute('role') === 'alert' && "
                           "document.getElementById('createPlanRefusal').getAttribute('role') === 'alert' && "
                           "document.getElementById('createCancelAccepted').getAttribute('aria-live') === 'polite'"),
          "the creation aria-live and alert roles do not match the install section")
    check(browser.evaluate("!document.getElementById('createRunElapsed').hasAttribute('aria-live')"),
          "the elapsed line is an aria-live region")
    check(browser.evaluate("['createPreview','createStart','createBack','createCancel'].every(id => "
                           "document.getElementById(id).tagName === 'BUTTON')"),
          "a creation control is not a native button")
    # Keyboard use and visible focus: Tab moves from the name field to the preview button,
    # which shows a visible outline.
    browser.evaluate("document.getElementById('createName').focus()")
    browser.call("Input.dispatchKeyEvent", type="keyDown", key="Tab", code="Tab", windowsVirtualKeyCode=9, nativeVirtualKeyCode=9)
    browser.call("Input.dispatchKeyEvent", type="keyUp", key="Tab", code="Tab", windowsVirtualKeyCode=9, nativeVirtualKeyCode=9)
    check(browser.wait("document.activeElement && document.activeElement.id === 'createPreview'"),
          f"Tab did not reach the preview button: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    outline = browser.evaluate("(() => { const cs = getComputedStyle(document.getElementById('createPreview')); "
                               "return [cs.outlineStyle, parseFloat(cs.outlineWidth)]; })()")
    check(outline[0] != "none" and outline[1] > 0, f"the preview button has no visible focus: {outline}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_narrow_dark_and_reduced_motion(browser, lang):
    """T5c 8: the creation section works at 420 px and 1000 px, light and dark, without
    horizontal scroll, and with reduced motion."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    check(browser.wait("!document.getElementById('createForm').hidden"), "the form did not show")
    long_name = "Ubuntu-26.04-Long-Name-For-Layout-Check-1234567890"
    control(browser, createPhase="ready", createPreview=create_plan(name=long_name, warnings=["wsl2-unproven"]))
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the preview did not show")
    colours = {}
    try:
        for scheme in ("light", "dark"):
            browser.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": scheme}])
            time.sleep(0.15)
            colours[scheme] = browser.evaluate("(() => { const cs = getComputedStyle(document.body); "
                                               "return [cs.color, cs.backgroundColor]; })()")
            for width in (1000, 420):
                browser.call("Emulation.setDeviceMetricsOverride", width=width, height=800, deviceScaleFactor=1, mobile=False)
                time.sleep(0.15)
                check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
                      f"horizontal scroll at {width} px in {scheme} (preview): "
                      f"{browser.evaluate('document.documentElement.scrollWidth')}")
        check(colours["light"] != colours["dark"], f"light and dark look the same: {colours}")
        # Running and result also fit in the narrow dark layout.
        browser.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": "dark"}])
        browser.call("Emulation.setDeviceMetricsOverride", width=420, height=800, deviceScaleFactor=1, mobile=False)
        control(browser, createPhase="running",
                createProgress=[{"id": "wsl2", "state": "started", "code": None},
                                {"id": "linux-user", "state": "waiting", "code": "pending-restart"}],
                createCancelRequested=True, createCloseRequested=True)
        check(browser.wait("!document.getElementById('createRun').hidden"), "the running view did not show")
        time.sleep(0.3)
        check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
              f"horizontal scroll at 420 px in dark (running): {browser.evaluate('document.documentElement.scrollWidth')}")
        control(browser, createPhase="finished", createFinished={"run": "run-long", "state": "partial",
                                                                 "code": "command-failed"},
                createProgress=[{"id": "distro", "state": "failed", "code": "command-failed"}],
                createCancelRequested=False, createCloseRequested=False)
        check(browser.wait("!document.getElementById('createResult').hidden"), "the result did not show")
        time.sleep(0.3)
        check(browser.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"),
              f"horizontal scroll at 420 px in dark (result): {browser.evaluate('document.documentElement.scrollWidth')}")
        # Reduced motion: nothing in the creation section animates.
        browser.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"},
                                                            {"name": "prefers-color-scheme", "value": "dark"}])
        time.sleep(0.15)
        animated = browser.evaluate("Array.from(document.querySelectorAll('#create, #create *')).filter(el => { "
                                    "const cs = getComputedStyle(el); "
                                    "return cs.animationName !== 'none' && cs.animationName !== ''; }).map(el => el.id)")
        check(animated == [], f"creation elements still animate with reduced motion: {animated}")
    finally:
        browser.call("Emulation.clearDeviceMetricsOverride")
        browser.call("Emulation.setEmulatedMedia", features=[])
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_truthful_uncertain_and_elevation_words(browser, lang):
    """Parent review 1-4: elevation ambiguity is not claimed as installed, uncertain only
    says an environment appeared for distro-unowned, and the unsettled elevation notice says
    the same truth."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    # pending-restart with elevation-ambiguous: not known whether the install finished.
    control(browser, createPhase="finished",
            createFinished={"run": "run-elev", "state": "pending-restart", "code": "elevation-ambiguous"},
            createProgress=[{"id": "wsl2", "state": "waiting", "code": "elevation-ambiguous"}])
    check(browser.wait("!document.getElementById('createResult').hidden"), "the elevation result did not show")
    headline = browser.evaluate("document.getElementById('createResultState').textContent")
    elevation_words = TEXTS(browser, "createResultElevationAmbiguous")
    check(isinstance(elevation_words, str), "the elevation-ambiguous words are missing")
    check(headline.strip() == elevation_words.strip(),
          f"the elevation-ambiguous ending is not the honest one: {headline}")
    for piece in (["No se sabe si la instalación de WSL2 terminó", "instalador de Windows puede seguir abierto",
                   "deja que termine", "reinicia Windows", "nunca reinicia"] if lang == "es" else
                  ["It is not known whether the WSL2 installation finished", "installer may still be open",
                   "let it finish", "restart Windows", "never restarts"]):
        check(piece in headline, f"the elevation-ambiguous words lack {piece}: {headline}")
    check(("WSL2 está instalado" not in headline if lang == "es" else "WSL2 is installed" not in headline),
          f"the elevation-ambiguous words claim WSL2 was installed: {headline}")
    check("elevation-ambiguous" not in body(browser), "the raw elevation code reached the reader")
    stopped = browser.evaluate("document.getElementById('createResultStep').textContent")
    short = browser.evaluate("TEXTS[document.documentElement.lang].createStepNames.wsl2")
    check(short in stopped and (short + ".") not in stopped,
          f"the stopped step is not the short name: {stopped}")
    # The first uncertain attempt ends interrupted in the backend: the same sentence.
    control(browser, createFinished={"run": "run-elev", "state": "interrupted", "code": "elevation-ambiguous"})
    check(browser.wait("create.finished && create.finished.state === 'interrupted'"), "the interrupted state did not arrive")
    check(browser.evaluate("document.getElementById('createResultState').textContent").strip() == elevation_words.strip() and
          browser.evaluate("document.getElementById('createResultReason').textContent") == "",
          "an interrupted uncertain install is not explained once with the honest sentence")
    # Unsettled with elevationUncertain true: same truth in the card.
    plan = create_plan(name="Ubuntu-Test", plan_id="create-plan-elev-1")
    control(browser, createPhase="ready", createPreview=plan, createFinished=None, createProgress=None,
            createUnsettled={"run": "run-elev", "distro": "Ubuntu-Test", "state": "pending-restart",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": True}, createResumable=[], createJournalError=None)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the unsettled elevation card did not show")
    notice = browser.evaluate("document.querySelector('#createRuns .createUnsettled .createCardText').textContent")
    expected = browser.evaluate("TEXTS[document.documentElement.lang].createUnsettled('Ubuntu-Test') + ' ' + "
                                "TEXTS[document.documentElement.lang].createResultElevationAmbiguous")
    check(notice == expected, f"the unsettled elevation card is not the honest one: {notice!r} vs {expected!r}")
    check(("WSL2 está instalado" not in notice if lang == "es" else "WSL2 is installed" not in notice),
          f"the unsettled elevation card claims WSL2 was installed: {notice}")
    check(".." not in notice, f"the unsettled elevation card has doubled punctuation: {notice}")
    # The honest elevation headline applies only to interrupted and pending-restart.
    for other_state in ["closed", "removed", "removal-incomplete", "partial", "cancelled"]:
        control(browser, createPhase="finished", createUnsettled=None,
                createFinished={"run": "run-elev", "state": other_state, "code": "elevation-ambiguous"},
                createProgress=[{"id": "wsl2", "state": "waiting", "code": "elevation-ambiguous"}])
        state_words = browser.evaluate(f"TEXTS[document.documentElement.lang].createResultStates[{other_state!r}]")
        check(browser.wait("document.getElementById('createResult').hidden === false && "
                           "document.getElementById('createResultState').textContent === " + repr(state_words)),
              f"the state {other_state} was overwritten by the elevation sentence")
        check(browser.evaluate("document.getElementById('createResultState').textContent") != elevation_words.strip(),
              f"the elevation headline was used for {other_state}")
    # command-failed at wsl2: usual cause is declining the permission, never certain.
    control(browser, createPhase="finished", createUnsettled=None,
            createFinished={"run": "run-elev", "state": "partial", "code": "command-failed"},
            createProgress=[{"id": "wsl2", "state": "failed", "code": "command-failed"}])
    wsl2_words = TEXTS(browser, "createReasonWsl2CommandFailed")
    check(isinstance(wsl2_words, str), "the wsl2 command-failed words are missing")
    check(browser.wait("document.getElementById('createResult').hidden === false && "
                       "document.getElementById('createResultReason').textContent === " + repr(wsl2_words)),
          "the wsl2 failure result did not show its special plain reason")
    reason = browser.evaluate("document.getElementById('createResultReason').textContent")
    check(reason.strip() == wsl2_words.strip(),
          f"the wsl2 command-failed reason is not the special plain one: {reason}")
    for piece in (["no inició o no terminó", "Suele pasar cuando no se acepta el permiso"] if lang == "es" else
                  ["did not start or did not finish", "usually happens when the administrator permission is not accepted"]):
        check(piece in reason, f"the wsl2 command-failed reason lacks {piece}: {reason}")
    check(".." not in browser.evaluate("document.getElementById('createResult').textContent"),
          "the wsl2 failure result has doubled punctuation")
    # uncertain: only distro-unowned says an environment appeared.
    control(browser, createFinished={"run": "run-u", "state": "uncertain", "code": "distro-unowned"},
            createProgress=[{"id": "distro", "state": "failed", "code": "distro-unowned"}])
    unowned = TEXTS(browser, "createResultUncertainUnowned")
    check(isinstance(unowned, str), "the distro-unowned uncertain words are missing")
    check(browser.wait("document.getElementById('createResultState').textContent === " + repr(unowned)),
          "the distro-unowned uncertain ending did not say an environment appeared")
    check(("Apareció un entorno" if lang == "es" else "An environment with the requested name appeared") in unowned,
          "the distro-unowned uncertain wording is not the appeared one")
    states_words = TEXTS(browser, "createResultStates")
    check(isinstance(states_words, dict) and isinstance(states_words.get("uncertain"), str),
          "the uncertain state words are missing")
    generic = states_words["uncertain"]
    check(("Apareció" not in generic if lang == "es" else "appeared" not in generic.lower()),
          f"the generic uncertain wording claims an environment appeared: {generic}")
    control(browser, createFinished={"run": "run-u", "state": "uncertain", "code": "registry-unreadable"},
            createProgress=[{"id": "distro", "state": "failed", "code": "registry-unreadable"}])
    check(browser.wait("document.getElementById('createResultState').textContent === " + repr(generic)),
          "a non-unowned uncertain ending still claims an environment appeared")
    for piece in (["No se sabe si el entorno llegó a crearse", "no se ha tocado"] if lang == "es" else
                  ["It is not known whether the environment was created", "not been touched"]):
        check(piece in generic, f"the generic uncertain wording lacks {piece}: {generic}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_codes_exist_and_words_are_clean(browser, lang):
    """Parent review 4, 6-8: no map entry for a code that does not exist, no forbidden
    wording, short step names without periods, plain sentence reasons with one period and
    every state/notice/punctuation clean."""
    problems = browser.evaluate("Object.keys(CREATE_PROBLEMS).sort()")
    expected_problems = sorted([
        "wsl2-unproven", "windows-unknown", "windows-too-old", "wsl-options-unknown", "wsl-too-old",
        "release-not-offered", "release-unknown", "internal", "wsl-unknown", "distro-exists",
        "distro-list-unknown", "registry-unreadable", "pending-restart", "platform-not-enabled",
        "virtualization-off", "platform-unproven", "distro-install-failed", "distro-missing",
    ])
    check(problems == expected_problems, f"CREATE_PROBLEMS has codes that are not preview problems or misses some: {problems}")
    reasons = browser.evaluate("Object.keys(CREATE_REASONS).sort()")
    expected_reasons = sorted([
        "command-failed", "check-failed", "guest-delivery", "guest-answer", "review",
        "elevation-ambiguous", "pending-restart", "distro-changed", "distro-unowned", "not-owned",
        "plan-changed", "plan-blocked", "authorization-stale", "still-root", "pre-existing",
        "running-distro", "not-resumable", "locked", "removal-incomplete", "registry-unreadable",
        "distro-missing", "distro-mismatch", "read-conf", "apply", "platform-not-enabled",
        "virtualization-off", "platform-unproven", "distro-install-failed",
    ])
    check(reasons == expected_reasons, f"CREATE_REASONS has codes that do not exist or misses some: {reasons}")
    for dead in ["stdin", "platform-failed", "remove-exit"]:
        check(browser.evaluate(f"CREATE_REASONS[{dead!r}] === undefined && CREATE_ERRORS[{dead!r}] === undefined"),
              f"the nonexistent code {dead} is still in the maps")
    check(browser.evaluate("CREATE_REASONS['guest-missing'] === undefined && CREATE_ERRORS['guest-missing'] !== undefined"),
          "guest-missing is not in the phase-error words")
    # Spanish never says ejecución in the creation texts/maps; English never says unsettled
    # run or run log.
    if lang == "es":
        banned = browser.evaluate("JSON.stringify([TEXTS.es, CREATE_ERRORS, CREATE_PROBLEMS, CREATE_REASONS, CREATE_JOURNAL_ERRORS])")
        check("ejecución" not in banned.lower() and "ejecucion" not in banned.lower(),
              "the Spanish creation words still say ejecución")
    else:
        banned = browser.evaluate("JSON.stringify([TEXTS.en, CREATE_ERRORS, CREATE_PROBLEMS, CREATE_REASONS, CREATE_JOURNAL_ERRORS])")
        low = banned.lower()
        check("unsettled run" not in low and "run log" not in low,
              "the English creation words still say unsettled run or run log")
    # Short step names have no final period, and the long ones only live in the preview map.
    names = browser.evaluate("TEXTS[document.documentElement.lang].createStepNames")
    details = browser.evaluate("TEXTS[document.documentElement.lang].createStepDetails")
    check(isinstance(names, dict) and isinstance(details, dict), "the short or long step names are missing")
    expected_ids = ["wsl2", "distro", "linux-user", "wsl-conf", "distro-restart"]
    check(sorted(names.keys()) == sorted(expected_ids) and sorted(details.keys()) == sorted(expected_ids),
          f"step names/details do not match the engine steps: {names} {details}")
    for step in expected_ids:
        check(not names[step].endswith(".") and len(names[step]) < 45, f"short step name is wrong: {names[step]}")
        check(len(details[step]) > len(names[step]), f"step detail is not the long explanation: {details[step]}")
    if lang == "es":
        expected_short = {"wsl2": "Instalar WSL2", "distro": "Descargar Ubuntu 26.04 LTS",
                          "linux-user": "Crear tu usuario de Linux", "wsl-conf": "Configurar el entorno",
                          "distro-restart": "Reiniciar el entorno nuevo"}
    else:
        expected_short = {"wsl2": "Install WSL2", "distro": "Download Ubuntu 26.04 LTS",
                          "linux-user": "Create your Linux user", "wsl-conf": "Configure the environment",
                          "distro-restart": "Restart the new environment"}
    check(names == expected_short, f"the short step names are not the requested ones: {names}")
    # Every reason and problem sentence ends with exactly one period (no doubled or missing).
    reasons_text = browser.evaluate("Object.values(CREATE_REASONS).map(v => v[" + ("0" if lang == "es" else "1") + "])")
    problems_text = browser.evaluate("Object.values(CREATE_PROBLEMS).map(v => v[" + ("0" if lang == "es" else "1") + "])")
    for text in reasons_text + problems_text:
        check(text.endswith(".") and ".." not in text, f"a sentence has bad punctuation: {text!r}")
    # running-distro means the application runs inside that environment.
    running = create_reason_words(browser, "running-distro")
    if lang == "es":
        check("dentro de ese entorno" in running and "aplicación" in running, f"running-distro is wrong: {running}")
    else:
        check("inside that environment" in running and "application" in running, f"running-distro is wrong: {running}")
    # removed / removal-incomplete / closed are plain and never say ejecución.
    for state in ["removed", "removal-incomplete", "closed", "partial", "cancelled", "interrupted", "uncertain"]:
        word = browser.evaluate(f"TEXTS[document.documentElement.lang].createResultStates[{state!r}]")
        check(bool(word) and word.endswith(".") and ".." not in word, f"state {state} has bad words: {word}")
    if lang == "es":
        check("ejecución" not in browser.evaluate("TEXTS.es.createResultStates.closed").lower(),
              "closed still says ejecución")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_finished_refreshes_environments_once(browser, lang):
    """Parent review 11: running -> finished refreshes the inventory once, keeps the result,
    scroll and focus, shows the new environment and changes the suggested name; never loops."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    # The page first sees the run running.
    control(browser, createPhase="running",
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "started", "code": None},
                            {"id": "linux-user", "state": "pending", "code": None}])
    check(browser.wait("create && create.phase === 'running' && !document.getElementById('createRun').hidden"),
          "the running view did not show")
    browser.evaluate("document.getElementById('createCancel').focus()")
    base_inventory = control_state(browser)["inventoryFetches"]
    base_envs = control_state(browser)["envFetches"]
    # The new environment arrives in the inventory during the finished transition, and the
    # inventory answer is held so the result can be checked while the refresh is in flight.
    control(browser, distroNames=["Example-1", HOSTILE, "Ubuntu-26.04"], holdInventoryGet=True,
            createPhase="finished", createFinished={"run": "run-refresh", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "checked", "code": None},
                            {"id": "linux-user", "state": "checked", "code": None},
                            {"id": "wsl-conf", "state": "checked", "code": None},
                            {"id": "distro-restart", "state": "skipped", "code": None}],
            createFreshPreviewRequired=False)
    limit = time.time() + 10
    while not control_state(browser)["inventoryGetHeld"]:
        check(time.time() < limit, "the inventory refresh was not requested and held")
        time.sleep(0.05)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultDone"),
          "the creation result was lost while the inventory was being read again")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'createResultState'"),
          f"the creation result lost the focus during the refresh: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    # A slow inventory must not stop the polls: a backup in progress depends on them.
    control(browser, createResumable=[{"run": "run-live", "distro": "Ubuntu-Live", "state": "partial",
                                       "step": "distro", "code": None}])
    check(browser.wait("document.getElementById('createRuns').textContent.indexOf('Ubuntu-Live') !== -1", 5),
          "the page stopped polling while the inventory was being read again")
    control(browser, createResumable=[])
    check(browser.wait("document.getElementById('createRuns').childElementCount === 0"), "the live notice stayed")
    browser.evaluate("window.scrollTo(0, 140)")
    scroll_before = browser.evaluate("window.scrollY")
    control(browser, holdInventoryGet=False)
    check(browser.wait("document.getElementById('list').textContent.indexOf('Ubuntu-26.04') !== -1 && "
                       "document.getElementById('createName').value === 'Ubuntu-26.04-2'"),
          "the refreshed inventory list or the suggested name did not update")
    check(control_state(browser)["inventoryFetches"] == base_inventory + 1,
          f"the refresh did not read the inventory exactly once: {control_state(browser)['inventoryFetches']} vs {base_inventory + 1}")
    check(control_state(browser)["envFetches"] == base_envs + 1,
          f"the refresh did not read the environments list exactly once: {control_state(browser)['envFetches']} vs {base_envs + 1}")
    check(browser.evaluate("!document.getElementById('createResult').hidden && "
                           "document.getElementById('createResultState').textContent === "
                           "TEXTS[document.documentElement.lang].createResultDone"),
          "the result disappeared after the refresh")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'createResultState'"),
          f"the refresh lost the focus: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    check(browser.evaluate("window.scrollY") == scroll_before,
          f"the refresh lost the scroll: {browser.evaluate('window.scrollY')} vs {scroll_before}")
    time.sleep(REFRESH_QUIET_SECONDS)
    check(control_state(browser)["inventoryFetches"] == base_inventory + 1,
          "the inventory refresh kept looping after the transition")
    check(control_state(browser)["envFetches"] == base_envs + 1,
          "the environments refresh kept looping after the transition")
    # A state that is finished from the first look did not transition, so it does not refresh.
    control(browser, reset=True, createPhase="finished",
            createFinished={"run": "run-first", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None}])
    reload_page(browser, lang)
    check(browser.wait("!document.getElementById('createResult').hidden"), "the first-look finished result did not show")
    base_inventory = control_state(browser)["inventoryFetches"]
    time.sleep(REFRESH_QUIET_SECONDS)
    check(control_state(browser)["inventoryFetches"] == base_inventory,
          "a run already finished on load refreshed the inventory in a loop")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_words_are_its_own(browser, lang):
    """A code the backup or the install also uses is explained with the words of creating."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    index = 0 if lang == "es" else 1
    control(browser, createPhase="error", createError={"code": "authorization-stale"})
    check(browser.wait("document.getElementById('createError').textContent !== ''"), "no refusal was shown")
    shown = browser.evaluate("document.getElementById('createError').textContent")
    check(shown == browser.evaluate(f"CREATE_REASONS['authorization-stale'][{index}]"),
          f"the creation refusal does not use its own words: {shown}")
    borrowed = browser.evaluate(
        "[CREATE_ERRORS, CREATE_REASONS, CREATE_PROBLEMS, CREATE_JOURNAL_ERRORS].flatMap((map) => Object.keys(map))"
        ".filter((code) => [createWords(code), createReasonWords(code)].some((words) =>"
        " ![CREATE_ERRORS, CREATE_REASONS, CREATE_PROBLEMS, CREATE_JOURNAL_ERRORS]"
        f".some((map) => map[code] && map[code][{index}] === words))).join(' ')")
    check(borrowed == "", f"codes explained with the words of another part: {borrowed}")


def c_create_quick_end_and_blocked_back(browser, lang):
    """A run that ends before any poll saw it running still refreshes the environments once, a
    damaged answer is not explained as a foreign request, and Back never leads nowhere."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    control(browser, createPhase="ready", createPreview=create_plan(plan_id="create-plan-quick"))
    check(browser.wait("document.getElementById('createGo').getClientRects().length > 0"), "the plan did not show")
    clicked(browser, "#createConsent")
    # An answer that is not JSON.
    browser.evaluate("window.realFetch = window.fetch; window.fetch = (path, options) => path === '/api/create/start'"
                     " ? Promise.resolve(new Response('<html>', { status: 500 })) : window.realFetch(path, options); true")
    clicked(browser, "#createStart")
    check(browser.wait("document.getElementById('createError').textContent === createWords('internal-error')"),
          "a damaged answer is not explained as an internal failure")
    # The run ends before the first poll after Start.
    fetches = control_state(browser)["inventoryFetches"]
    ended = json.dumps({"createPhase": "finished", "createProgress": [{"id": "distro", "state": "failed", "code": "command-failed"}],
                        "createFinished": {"run": "run-quick", "state": "partial", "code": "command-failed"}})
    browser.evaluate("window.fetch = async (path, options) => { if (path !== '/api/create/start') return window.realFetch(path, options);"
                     f" await window.realFetch('/__control', {{ method: 'POST', body: {json.dumps(ended)} }});"
                     " return new Response('{\"ok\":true}'); }; true")
    clicked(browser, "#createConsent")
    clicked(browser, "#createStart")
    check(browser.wait("!document.getElementById('createResult').hidden"), "the quick result did not show")
    time.sleep(REFRESH_QUIET_SECONDS)
    check(control_state(browser)["inventoryFetches"] == fetches + 1,
          f"a quick run did not refresh the environments exactly once: {control_state(browser)['inventoryFetches'] - fetches}")
    check(browser.evaluate("!document.getElementById('createResultBack').hidden"), "Back is missing")
    # While the journal blocks a new start there is no form to go back to.
    control(browser, createUnsettled={"run": "run-quick", "distro": "Ubuntu-Test", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("document.getElementById('createResultBack').hidden"), "Back leads to an empty section")
    control(browser, reset=True)
    reload_page(browser, lang)



def fake_post(path, body, token=TOKEN):
    """Posts one raw body to the fake API, for the strictness check."""
    request = urllib.request.Request(
        SERVER + path, data=body.encode("utf-8"), method="POST",
        headers={"Content-Type": "application/json", "X-Wwm-Token": token})
    return json.loads(urllib.request.urlopen(request, timeout=5).read())


def c_create_unsettled_continue_runs_to_done(browser, lang):
    """Unit 4 1 and 3: Continue from an interrupted card shows what it will do,
    sends exactly {"run", "lang"} once per click, reuses the running view (cancel, close
    warning, elapsed, focus), ends done, refreshes the inventory once and clears the card."""
    control(browser, reset=True, createPhase="idle",
            createUnsettled={"run": "run-card-1", "distro": "Ubuntu-Test", "state": "interrupted",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": False},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("document.querySelector('#createRuns .createUnsettled') && "
                       "document.getElementById('createForm').hidden"), "the unsettled card did not show alone")
    card_text = browser.evaluate("document.querySelector('#createRuns .createUnsettled .createCardText').textContent")
    expected = browser.evaluate("TEXTS[document.documentElement.lang].createUnsettled('Ubuntu-Test') + ' ' + "
                                "TEXTS[document.documentElement.lang].createResultStates.interrupted")
    check(card_text == expected, f"the interrupted card text is wrong: {card_text!r} vs {expected!r}")
    hint = browser.evaluate("document.querySelector('#createRuns .createContinueHint').textContent")
    check(hint == TEXTS(browser, "createContinueGoesOn"),
          f"Continue before the click does not say what it will do: {hint!r}")
    check("distro" not in card_text.lower() and "run-card-1" not in body(browser),
          "the card text or body leaks a raw id or says distro")
    browser.evaluate("window.__realNow = Date.now; window.__fakeNow = 1000000; Date.now = () => window.__fakeNow;")
    try:
        base_inventory = control_state(browser)["inventoryFetches"]
        # A double click sends one request only.
        browser.evaluate("var b = document.querySelector('#createRuns button[data-create-action=\"continue-unsettled\"]'); "
                         "b.focus(); b.click(); b.click(); true")
        check(browser.wait("create && create.phase === 'running' && !document.getElementById('createRun').hidden"),
              "Continue did not show the running view")
        check(browser.wait("document.activeElement && document.activeElement.id === 'createRunStatus'"),
              "Continue did not focus the running status")
        resumes = control_state(browser)["createResumes"]
        check(len(resumes) == 1 and resumes[0] == {"run": "run-card-1", "lang": lang},
              f"Continue did not send exactly one run id and language: {resumes}")
        check(browser.evaluate("document.getElementById('createCancel').getClientRects().length > 0 && "
                               "document.getElementById('createCancel').textContent === "
                               "TEXTS[document.documentElement.lang].createCancel"),
              "the running view has no Cancel button")
        check(browser.evaluate("document.getElementById('createRunElapsed').textContent === "
                               "TEXTS[document.documentElement.lang].elapsed(0)"),
              "the running view lost the elapsed time")
        clicked(browser, "#createCancel")
        check(browser.wait("document.getElementById('createCancelAccepted').textContent === "
                           "TEXTS[document.documentElement.lang].createCancelAccepted"),
              "Cancel was not accepted in the continued run")
        check(control_state(browser)["createCancelBodies"] == [{}],
              f"Cancel sent something: {control_state(browser)['createCancelBodies']}")
        control(browser, createCloseRequested=True)
        check(browser.wait("!document.getElementById('createCloseWarning').hidden"), "the close warning did not show")
        control(browser, createCloseRequested=False)
        browser.evaluate("window.__fakeNow += 95000")
        check(browser.wait("document.getElementById('createRunElapsed').textContent === "
                           "TEXTS[document.documentElement.lang].elapsed(95)"),
              "the elapsed time did not follow the continued run")
        control(browser, createPhase="finished",
                createFinished={"run": "run-card-1", "state": "done", "code": None},
                createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                                {"id": "distro", "state": "checked", "code": None},
                                {"id": "linux-user", "state": "checked", "code": None},
                                {"id": "wsl-conf", "state": "checked", "code": None},
                                {"id": "distro-restart", "state": "skipped", "code": None}],
                createUnsettled=None, createResumable=[], createCancelRequested=False, createCloseRequested=False)
        check(browser.wait("!document.getElementById('createResult').hidden && "
                           "document.getElementById('createResultState').textContent === "
                           "TEXTS[document.documentElement.lang].createResultDone"),
              "the continued run did not end done")
        check(browser.wait("document.activeElement && document.activeElement.id === 'createResultState'"),
              "the continued result lost the focus")
        check(browser.wait("document.querySelector('#createRuns .createUnsettled') === null"),
              "the card stayed after the run finished done")
        # The single inventory refresh after this run we started or continued.
        limit = time.time() + 10
        while control_state(browser)["inventoryFetches"] < base_inventory + 1 and time.time() < limit:
            time.sleep(0.05)
        check(control_state(browser)["inventoryFetches"] == base_inventory + 1,
              f"continuing did not refresh the inventory once: {control_state(browser)['inventoryFetches']} vs {base_inventory + 1}")
        time.sleep(REFRESH_QUIET_SECONDS)
        check(control_state(browser)["inventoryFetches"] == base_inventory + 1,
              "the inventory refresh looped after continuing")
    finally:
        browser.evaluate("Date.now = window.__realNow")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_close_uncertain_tick_warning_and_new_preview(browser, lang):
    """Unit 4 1 and 4: Close it opens an inline confirmation (no browser dialog), explains
    what closing means, warns prominently when the installer may still be open, binds the
    tick to the run id (kept across language, cleared by state change and refusal), settles
    once per double click, then says it was closed, nothing was deleted and offers the form."""
    plan = create_plan(name="Ubuntu-Test", plan_id="create-plan-close-1")
    control(browser, reset=True, createPhase="ready", createPreview=plan,
            createUnsettled={"run": "run-close", "distro": "Ubuntu-Test", "state": "pending-restart",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": True},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the unsettled card did not show")
    browser.evaluate("window.__dialogUsed = false; window.confirm = function () { window.__dialogUsed = true; return true; }; "
                     "window.alert = window.confirm; window.prompt = window.confirm; true")
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    check(browser.wait("!!document.querySelector('#createRuns .createSettleBox')"), "the inline confirmation did not open")
    check(not browser.evaluate("window.__dialogUsed"), "a browser dialog was used to confirm closing")
    box_text = browser.evaluate("document.querySelector('#createRuns .createSettleBox').textContent")
    for key in ["createCloseConfirmNoDelete", "createCloseConfirmStays", "createCloseConfirmNoResume",
                "createCloseElevationWarning", "createCloseConfirmTick", "createCloseConfirmGo",
                "createCloseConfirmBack"]:
        expected = TEXTS(browser, key)
        check(expected in box_text, f"the confirmation does not say {key}: {box_text!r}")
    warning = browser.evaluate("(() => { const w = document.querySelector('#createRuns .createSettleWarning'); "
                               "return w ? { role: w.getAttribute('role'), text: w.textContent, weight: parseFloat(getComputedStyle(w).fontWeight) } : null; })()")
    check(warning and warning["role"] == "alert" and warning["text"] == TEXTS(browser, "createCloseElevationWarning")
          and warning["weight"] >= 600, f"the uncertain elevation warning is not prominent: {warning}")
    check(("instalador" in warning["text"] and "otra instalación" in warning["text"]
           if lang == "es" else
           "installer" in warning["text"] and "another installation" in warning["text"]),
          f"the uncertain elevation warning lacks its plain meaning: {warning}")
    check(browser.evaluate("(() => { const t = document.querySelector('#createRuns input[data-create-tick]'); "
                           "const b = document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]'); "
                           "return t && !t.checked && b && b.disabled; })()"),
          "the confirm button was enabled without ticking the box")
    clicked(browser, '#createRuns input[data-create-tick]')
    check(browser.wait("document.querySelector('#createRuns input[data-create-tick]').checked && "
                       "!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "the tick did not enable the confirm button")
    # A language change keeps the confirmation open and the tick checked.
    other = "en" if lang == "es" else "es"
    try:
        clicked(browser, f'[data-lang="{other}"]')
        check(browser.wait("document.querySelector('#createRuns .createSettleBox') && "
                           "document.querySelector('#createRuns input[data-create-tick]').checked && "
                           "!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
              "the language change lost the open confirmation or its tick")
    finally:
        set_language(browser, lang)
    # A change of state of the same run clears the tick and keeps the confirmation open.
    control(browser, createUnsettled={"run": "run-close", "distro": "Ubuntu-Test", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": True})
    check(browser.wait("document.querySelector('#createRuns .createSettleBox') && "
                       "!document.querySelector('#createRuns input[data-create-tick]').checked && "
                       "document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "a change of state did not clear the tick")
    # A refusal clears the tick and refreshes the state (a new run appears).
    clicked(browser, '#createRuns input[data-create-tick]')
    check(browser.wait("!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "the second tick did not enable the confirm button")
    control(browser, createUnsettled={"run": "run-close-2", "distro": "Ubuntu-Other", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False},
            createRefuseNext="not-unsettled")
    clicked(browser, '#createRuns button[data-create-action="confirm-close"]')
    refused = create_code_words(browser, "not-unsettled")
    check(browser.wait("document.getElementById('createError').textContent === " + repr(refused) +
                       " && document.querySelector('#createRuns .createUnsettled .createCardText').textContent.indexOf('Ubuntu-Other') !== -1"),
          "the settle refusal was not plain or did not refresh the state")
    check(control_state(browser)["createSettles"] == [], "a refused settle was recorded as a request")
    # Close the new run: double click sends one request, then the closed notice and the form.
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    check(browser.wait("!!document.querySelector('#createRuns .createSettleBox')"), "the second confirmation did not open")
    clicked(browser, '#createRuns input[data-create-tick]')
    check(browser.wait("!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "the tick did not enable the second confirm")
    browser.evaluate("var b = document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]'); "
                     "b.focus(); b.click(); b.click(); true")
    check(browser.wait("document.getElementById('createForm').hidden === false && "
                       "!document.getElementById('createClosedNotice').hidden && "
                       "document.querySelector('#createRuns .createUnsettled') === null"),
          "closing did not say it was closed and offer the normal form")
    check(browser.evaluate("document.getElementById('createClosedNotice').textContent === "
                           "TEXTS[document.documentElement.lang].createClosedNotice"),
          "the closed notice is not the plain one")
    closed_text = browser.evaluate("document.getElementById('createClosedNotice').textContent")
    check(("No se borró nada" in closed_text if lang == "es" else "Nothing was deleted" in closed_text),
          f"the closed notice does not say nothing was deleted: {closed_text}")
    settles = control_state(browser)["createSettles"]
    check(len(settles) == 1 and settles[0] == {"run": "run-close-2", "acknowledged": True},
          f"the settle body or double click is wrong: {settles}")
    # The normal form works again with a new preview.
    previews_before = len(control_state(browser)["createPreviews"])
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden && document.getElementById('createClosedNotice').hidden"),
          "a new preview after closing did not work")
    check(len(control_state(browser)["createPreviews"]) == previews_before + 1,
          "the new preview after closing was not requested")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_needs_removal_and_no_continue(browser, lang):
    """Unit 4 1: needsRemoval says it waits to be removed and this version cannot remove it
    here, offers no Continue, and closing still follows canSettle."""
    control(browser, reset=True, createPhase="idle",
            createUnsettled={"run": "run-rem", "distro": "Ubuntu-Rem", "state": "removal-incomplete",
                             "code": None, "canResume": False, "canSettle": True, "needsRemoval": True,
                             "elevationUncertain": False},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the removal card did not show")
    card_text = browser.evaluate("document.querySelector('#createRuns .createUnsettled .createCardText').textContent")
    check(TEXTS(browser, "createNeedsRemoval") in card_text,
          f"the removal card does not say it is waiting to be removed: {card_text}")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createResultStates['removal-incomplete']") in card_text,
          f"the removal card does not say what happened: {card_text}")
    check(not browser.evaluate("!!document.querySelector('#createRuns [data-create-action=\"continue-unsettled\"]')"),
          "a Continue button was offered while the environment waits to be removed")
    check(browser.evaluate("!!document.querySelector('#createRuns [data-create-action=\"open-close\"]')"),
          "closing was not offered when canSettle is true")
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    check(browser.wait("document.querySelector('#createRuns .createSettleBox') && "
                       "!document.querySelector('#createRuns .createSettleWarning')"),
          "a normal removal confirmation showed the uncertain elevation warning")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_resumable_list_order_show_more_and_continue(browser, lang):
    """Unit 4 2 and 3: resumable creations show name, step, reason and Continue (no close),
    newest first, the first three shown and the rest behind show more; Continue sends {"run": ...}; while an
    unsettled creation exists resumable entries offer no Continue."""
    plan = create_plan(name="Ubuntu-Test", plan_id="create-plan-res-list")
    resumable = [
        {"run": "run-100", "distro": "Env-100", "state": "partial", "step": "distro", "code": "command-failed"},
        {"run": "run-200", "distro": "Env-200", "state": "cancelled", "step": "linux-user", "code": None},
        {"run": "run-300", "distro": "Env-300", "state": "partial", "step": "wsl-conf", "code": "guest-delivery"},
        {"run": "run-400", "distro": "Env-400", "state": "partial", "step": "wsl2", "code": "command-failed"},
        {"run": "run-500", "distro": "Env-500", "state": "partial", "step": "distro", "code": "future-code"},
    ]
    control(browser, reset=True, createPhase="ready", createPreview=plan,
            createUnsettled=None, createResumable=resumable, createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 3"),
          "the resumable list did not show three entries")
    intro = browser.evaluate("document.querySelector('#createRuns .createResumableIntro').textContent")
    check(intro == TEXTS(browser, "createResumableIntro"),
          f"the resumable intro is wrong: {intro!r}")
    hint = browser.evaluate("document.querySelector('#createRuns .createContinueHint')?.textContent")
    check(hint == TEXTS(browser, "createContinueGoesOn"),
          f"resumable Continue does not say what it will do before the click: {hint!r}")
    order = browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createResumableItem')).map(li => li.dataset.run)")
    check(order == ["run-500", "run-400", "run-300"], f"the resumable list is not newest first: {order}")
    first_text = browser.evaluate("document.querySelector('#createRuns .createResumableItem').textContent")
    expected_text = browser.evaluate("TEXTS[document.documentElement.lang].createResumablePartial("
                                     "'Env-500', TEXTS[document.documentElement.lang].createStepNames.distro) + ' ' + "
                                     "createReasonWords('future-code')")
    check(expected_text in first_text and TEXTS(browser, "createContinue") in first_text,
          f"a resumable entry lacks its name, step, reason or Continue: {first_text!r} vs {expected_text!r}")
    check(browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createResumableItem button')).every(b => "
                           "b.textContent === TEXTS[document.documentElement.lang].createContinue)"),
          "a resumable entry has a button other than Continue")
    check(not browser.evaluate("!!document.querySelector('#createRuns [data-create-action=\"open-close\"]')"),
          "a resumable entry offered a close button")
    more = browser.evaluate("document.querySelector('#createRuns button[data-create-action=\"toggle-resumable\"]')?.textContent")
    check(more == TEXTS(browser, "createShowMore"), f"the show more button is missing or wrong: {more!r}")
    clicked(browser, '#createRuns button[data-create-action="toggle-resumable"]')
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 5"),
          "show more did not show the rest")
    full_order = browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createResumableItem')).map(li => li.dataset.run)")
    check(full_order == ["run-500", "run-400", "run-300", "run-200", "run-100"],
          f"the full resumable list is not newest first: {full_order}")
    check("Env-200" in browser.evaluate("document.querySelectorAll('#createRuns .createResumableItem')[3].textContent"),
          "the cancelled entry name is missing")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createResumableCancelled('Env-200', "
                           "TEXTS[document.documentElement.lang].createStepNames['linux-user'])") in
          browser.evaluate("document.querySelectorAll('#createRuns .createResumableItem')[3].textContent"),
          "the cancelled entry does not say it was cancelled at its step")
    clicked(browser, '#createRuns button[data-create-action="continue-resumable"][data-run="run-500"]')
    check(browser.wait("create && create.phase === 'running' && !document.getElementById('createRun').hidden"),
          "Continue from the resumable list did not show the running view")
    resumes = control_state(browser)["createResumes"]
    check(len(resumes) == 1 and resumes[0] == {"run": "run-500", "lang": lang},
          f"resumable Continue sent the wrong body: {resumes}")
    control(browser, createPhase="finished",
            createFinished={"run": "run-500", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None},
                            {"id": "distro", "state": "checked", "code": None}],
            createResumable=[], createUnsettled=None)
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultDone"),
          "the resumable continuation did not end done")
    # While an unsettled creation exists, resumable entries offer no Continue.
    control(browser, createPhase="ready", createPreview=plan,
            createUnsettled={"run": "run-block", "distro": "Ubuntu-Block", "state": "interrupted",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": False},
            createResumable=resumable[:2])
    check(browser.wait("document.querySelector('#createRuns .createUnsettled') && "
                       "document.querySelectorAll('#createRuns .createResumableItem').length === 2"),
          "the resumable entries did not show beside the unsettled card")
    check(browser.evaluate("document.querySelectorAll('#createRuns [data-create-action=\"continue-resumable\"]').length === 0"),
          "a resumable entry offered Continue while an unsettled creation blocks")
    check(browser.evaluate("document.querySelectorAll('#createRuns [data-create-action=\"continue-unsettled\"]').length === 1"),
          "the unsettled card lost its Continue button")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_continue_refusals_and_settle_refresh(browser, lang):
    """Unit 4 3: every refusal is in plain words, refreshes the state, sends no request, and a
    settle refusal clears the tick."""
    control(browser, reset=True, createPhase="idle",
            createUnsettled={"run": "run-ref-1", "distro": "Ubuntu-Ref1", "state": "interrupted",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": False},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the refusal card did not show")
    # The first refusal shows a state refreshed by polling: a new run appears.
    control(browser, createUnsettled={"run": "run-ref-2", "distro": "Ubuntu-Ref2", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False},
            createRefuseNext="busy")
    clicked(browser, '#createRuns button[data-create-action="continue-unsettled"]')
    busy_words = create_code_words(browser, "busy")
    check(browser.wait("document.getElementById('createError').textContent === " + repr(busy_words) +
                       " && document.querySelector('#createRuns .createUnsettled .createCardText').textContent.indexOf('Ubuntu-Ref2') !== -1"),
          "a busy refusal did not show or did not refresh the card")
    for code in ["closing", "locked", "not-unsettled", "not-resumable", "acknowledgement-required", "future-refusal-xyz"]:
        control(browser, createRefuseNext=code)
        clicked(browser, '#createRuns button[data-create-action="continue-unsettled"]')
        expected = create_code_words(browser, code)
        check(browser.wait("document.getElementById('createError').textContent === " + repr(expected)),
              f"the refusal {code} did not show its plain words")
        if code in ("not-unsettled", "not-resumable", "future-refusal-xyz"):
            check(code not in body(browser), f"the raw code {code} reached the reader")
        check(control_state(browser)["createResumes"] == [],
              f"a refused Continue still recorded a request: {control_state(browser)['createResumes']}")
    check(browser.evaluate("TEXTS[document.documentElement.lang].createFallbackError === createWords('future-refusal-xyz')"),
          "an unknown refusal did not get the plain fallback")
    # Settle refusal: state changes on the same run, the refusal is plain, the tick is cleared
    # and the refreshed state (the elevation warning) shows.
    plan = create_plan(name="Ubuntu-Ref2", plan_id="create-plan-ref-settle")
    control(browser, createPhase="ready", createPreview=plan, createRefuseNext=None)
    check(browser.wait("create && create.phase === 'ready' && "
                       "!!document.querySelector('#createRuns button[data-create-action=\"open-close\"]')"),
          "the unsettled card lost its close button")
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    check(browser.wait("!!document.querySelector('#createRuns .createSettleBox')"), "the confirmation did not open")
    clicked(browser, '#createRuns input[data-create-tick]')
    check(browser.wait("!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "the tick did not enable confirm")
    control(browser, createUnsettled={"run": "run-ref-2", "distro": "Ubuntu-Ref2", "state": "pending-restart",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": True},
            createRefuseNext="locked")
    clicked(browser, '#createRuns button[data-create-action="confirm-close"]')
    locked_words = create_code_words(browser, "locked")
    check(browser.wait("document.getElementById('createError').textContent === " + repr(locked_words) +
                       " && !document.querySelector('#createRuns input[data-create-tick]').checked && "
                       "document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled && "
                       "!!document.querySelector('#createRuns .createSettleWarning')"),
          "the settle refusal was not plain, did not clear the tick or did not refresh the state")
    check(control_state(browser)["createSettles"] == [], "a refused settle was recorded")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_same_session_pending_restart_continue(browser, lang):
    """Unit 4 5 and 3: after a pending-restart in this same session the card offers Continue
    without reopening the application; continuing only checks again, can end pending-restart
    again, and later ends done with the fresh preview notice."""
    control(browser, reset=True, wslAbsent=True)
    reload_create_idle(browser, lang)
    clicked(browser, "#createPreview")
    check(browser.wait("!document.getElementById('createPlan').hidden"), "the platform preview did not show")
    clicked(browser, "#createConsent")
    check(browser.wait("!document.getElementById('createStart').disabled"), "the tick did not enable Start")
    clicked(browser, "#createStart")
    check(browser.wait("create && create.phase === 'running'"), "the platform run did not start")
    restart = {"run": "run-restart-session", "distro": "Ubuntu-26.04", "state": "pending-restart",
               "code": "pending-restart", "canResume": True, "canSettle": True, "needsRemoval": False, "elevationUncertain": False}
    control(browser, createPhase="finished",
            createFinished={"run": "run-restart-session", "state": "pending-restart", "code": "pending-restart"},
            createProgress=[{"id": "wsl2", "state": "waiting", "code": "pending-restart"}],
            createUnsettled=restart, createResumable=[])
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.querySelector('#createRuns .createUnsettled') && "
                       "!!document.querySelector('#createRuns [data-create-action=\"continue-unsettled\"]')"),
          "the pending-restart card did not appear in the same session")
    hint = browser.evaluate("document.querySelector('#createRuns .createContinueHint').textContent")
    check(hint == TEXTS(browser, "createContinueGoesOn"),
          f"pending-restart Continue does not say it checks again: {hint!r}")
    check(("pedirte el permiso de administrador" in hint if lang == "es" else "ask for the administrator permission" in hint),
          f"the restart hint hides that the creation may go on: {hint}")
    clicked(browser, '#createRuns button[data-create-action="continue-unsettled"]')
    check(browser.wait("create && create.phase === 'running' && !document.getElementById('createRun').hidden"),
          "Continue from the pending-restart card did not run")
    resumes = control_state(browser)["createResumes"]
    check(len(resumes) == 1 and resumes[0] == {"run": "run-restart-session", "lang": lang},
          f"the pending-restart Continue sent the wrong body: {resumes}")
    control(browser, createPhase="finished",
            createFinished={"run": "run-restart-session", "state": "pending-restart", "code": "pending-restart"},
            createProgress=[{"id": "wsl2", "state": "waiting", "code": "pending-restart"}],
            createUnsettled=restart, createResumable=[])
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultStates['pending-restart'] && "
                       "!!document.querySelector('#createRuns [data-create-action=\"continue-unsettled\"]')"),
          "continuing did not end pending-restart again with the card still offered")
    clicked(browser, '#createRuns button[data-create-action="continue-unsettled"]')
    check(browser.wait("create && create.phase === 'running'"), "the second Continue did not run")
    control(browser, createPhase="finished",
            createFinished={"run": "run-restart-session", "state": "done", "code": None},
            createProgress=[{"id": "wsl2", "state": "checked", "code": None}],
            createUnsettled=None, createResumable=[], createFreshPreviewRequired=True)
    check(browser.wait("document.getElementById('createResultState').textContent === "
                       "TEXTS[document.documentElement.lang].createResultFresh && "
                       "document.querySelector('#createRuns .createUnsettled') === null"),
          "the continued platform run did not end with the fresh preview notice")
    resumes = control_state(browser)["createResumes"]
    check(len(resumes) == 2 and resumes[1] == {"run": "run-restart-session", "lang": lang},
          f"the second Continue sent the wrong body: {resumes}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_focus_when_back_disappears(browser, lang):
    """N1: focus is not lost when Back disappears under an unsettled or journal block; the
    blocked error view has a visible focus target and keeps its reason visible."""
    control(browser, reset=True, createPhase="finished",
            createFinished={"run": "run-focus", "state": "partial", "code": "command-failed"},
            createProgress=[{"id": "distro", "state": "failed", "code": "command-failed"}],
            createUnsettled=None, createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("!document.getElementById('createResult').hidden && "
                       "document.getElementById('createResultBack').getClientRects().length > 0"),
          "the result did not show with a visible Back")
    browser.evaluate("document.getElementById('createResultBack').focus()")
    control(browser, createUnsettled={"run": "run-focus", "distro": "Ubuntu-Focus", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("document.getElementById('createResultBack').hidden && "
                       "document.querySelector('#createRuns .createUnsettled') && "
                       "document.activeElement && document.activeElement.id === 'createResultState' && "
                       "document.activeElement.getClientRects().length > 0"),
          f"focus was lost when the result Back disappeared: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    # Error view with an unsettled block: Back hidden, reason visible, visible focus target.
    control(browser, createPhase="error", createError={"code": "command-failed"},
            createPreview=None, createProgress=None, createFinished=None, createUnsettled=None,
            createJournalError=None)
    check(browser.wait("!document.getElementById('createErrorRow').hidden && "
                       "document.getElementById('createErrorBack').getClientRects().length > 0"),
          "the error view did not show with a visible Back")
    browser.evaluate("document.getElementById('createErrorBack').focus()")
    check(browser.wait("document.getElementById('createError').textContent === " +
                       repr(create_code_words(browser, "command-failed"))),
          "the error reason is not visible")
    control(browser, createUnsettled={"run": "run-focus", "distro": "Ubuntu-Focus", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("document.getElementById('createErrorRow').hidden && "
                       "document.getElementById('createErrorBack').getClientRects().length === 0 && "
                       "document.getElementById('createError').textContent === " +
                       repr(create_code_words(browser, "command-failed")) + " && "
                       "document.activeElement && document.activeElement.id === 'createError' && "
                       "document.activeElement.getClientRects().length > 0"),
          f"the error view blocked by an unsettled creation lost focus or its reason: {browser.evaluate('document.activeElement && document.activeElement.id')}")
    # Error view with only a journal error: same visible target and visible reason.
    control(browser, createUnsettled=None, createJournalError=None)
    check(browser.wait("!document.getElementById('createErrorRow').hidden && "
                       "document.getElementById('createErrorBack').getClientRects().length > 0"),
          "the error view did not get its Back back")
    browser.evaluate("document.getElementById('createErrorBack').focus()")
    control(browser, createJournalError={"code": "journal-corrupt"})
    check(browser.wait("document.getElementById('createErrorRow').hidden && "
                       "document.getElementById('createErrorBack').getClientRects().length === 0 && "
                       "document.getElementById('createError').textContent === " +
                       repr(create_code_words(browser, "command-failed")) + " && "
                       "document.activeElement && document.activeElement.id === 'createError' && "
                       "document.activeElement.getClientRects().length > 0"),
          "a journal block hid the error reason or lost its visible focus")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_keyboard_only_card_and_close(browser, lang):
    """Unit 4 and 8: the card, Continue and the inline close confirmation work by keyboard
    alone, with a visible focus."""
    control(browser, reset=True, createPhase="ready",
            createPreview=create_plan(name="Ubuntu-Key", plan_id="create-plan-key"),
            createUnsettled={"run": "run-key", "distro": "Ubuntu-Key", "state": "interrupted",
                             "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                             "elevationUncertain": False},
            createResumable=[], createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the keyboard card did not show")

    def key(name, code, vk, text=None):
        extra = {"text": text} if text is not None else {}
        browser.call("Input.dispatchKeyEvent", type="keyDown", key=name, code=code, windowsVirtualKeyCode=vk, nativeVirtualKeyCode=vk, **extra)
        browser.call("Input.dispatchKeyEvent", type="keyUp", key=name, code=code, windowsVirtualKeyCode=vk, nativeVirtualKeyCode=vk, **extra)

    browser.evaluate("document.querySelector('#createRuns button[data-create-action=\"continue-unsettled\"]').focus()")
    key("Tab", "Tab", 9)
    check(browser.wait("document.activeElement && document.activeElement.dataset.createAction === 'open-close'"),
          f"Tab did not reach the Close it button: {browser.evaluate('document.activeElement && document.activeElement.textContent')}")
    outline = browser.evaluate("(() => { const cs = getComputedStyle(document.activeElement); return [cs.outlineStyle, parseFloat(cs.outlineWidth)]; })()")
    check(outline[0] != "none" and outline[1] > 0, f"the Close it button has no visible focus: {outline}")
    key("Enter", "Enter", 13, "\r")
    check(browser.wait("!!document.querySelector('#createRuns .createSettleBox') && "
                       "document.activeElement && document.activeElement.dataset.createTick === 'run-key'"),
          "Enter did not open the confirmation and focus its tick")
    key(" ", "Space", 32, " ")
    check(browser.wait("document.querySelector('#createRuns input[data-create-tick]').checked && "
                       "!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "Space did not tick the close confirmation")
    key("Tab", "Tab", 9)
    check(browser.wait("document.activeElement && document.activeElement.dataset.createAction === 'confirm-close'"),
          "Tab did not reach the confirm button")
    key("Enter", "Enter", 13, "\r")
    check(browser.wait("!document.getElementById('createForm').hidden && "
                       "!document.getElementById('createClosedNotice').hidden"),
          "Enter on the confirm button did not close the creation and show the form")
    settles = control_state(browser)["createSettles"]
    check(len(settles) == 1 and settles[0] == {"run": "run-key", "acknowledged": True},
          f"the keyboard confirmation sent the wrong body: {settles}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_focus_fallback_stays_in_same_card(browser, lang):
    """L172.5: when the focused control disappears or turns disabled, the focus fallback
    stays inside the same card (its tick, else the card itself) and never lands on another
    run's button."""
    runs = [
        {"run": "run-focus-a", "distro": "Env-Focus-A", "state": "partial", "step": "distro", "code": "command-failed"},
        {"run": "run-focus-b", "distro": "Env-Focus-B", "state": "partial", "step": "distro", "code": "command-failed"},
    ]
    control(browser, reset=True, createPhase="idle", createUnsettled=None,
            createResumable=runs, createJournalError=None)
    reload_page(browser, lang)
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 2"),
          "the two resumable cards did not show")
    # The focused card disappears: no button of the remaining card may take the focus.
    browser.evaluate("document.querySelector('#createRuns button[data-create-action=\"continue-resumable\"][data-run=\"run-focus-a\"]').focus()")
    control(browser, createResumable=[runs[1]])
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 1 && "
                       "!document.querySelector('#createRuns .createResumableItem[data-run=\"run-focus-a\"]')"),
          "the focused resumable card did not disappear")
    check(browser.evaluate("document.activeElement && document.activeElement.id === 'createTitle' && "
                           "!document.activeElement.closest('#createRuns')"),
          f"a gone card did not fall back to the creation title: {browser.evaluate('document.activeElement && document.activeElement.outerHTML')}")
    # The focused card stays but its control disappears while another card offers buttons:
    # the focus stays in that card, never on the other card's button.
    control(browser, createResumable=runs)
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 2"),
          "the two resumable cards did not come back")
    browser.evaluate("document.querySelector('#createRuns button[data-create-action=\"continue-resumable\"][data-run=\"run-focus-b\"]').focus()")
    control(browser, createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled') && "
                       "!document.querySelector('#createRuns button[data-create-action=\"continue-resumable\"][data-run=\"run-focus-b\"]')"),
          "the resumable Continue did not disappear beside the unsettled card")
    where = browser.evaluate("(() => { const a = document.activeElement; return a ? { tag: a.tagName, run: a.dataset ? a.dataset.run : null, button: Boolean(a.closest && a.closest('button')), inUnsettled: Boolean(a.closest && a.closest('.createUnsettled')) } : null; })()")
    check(where is not None and where["run"] == "run-focus-b" and not where["button"] and not where["inUnsettled"],
          f"focus left the same card or landed on another run's button: {where}")
    # The card itself holds the focus now: the next redraw keeps it there.
    control(browser, createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U", "state": "pending-restart",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("create.unsettled.state === 'pending-restart' && document.querySelector('#createRuns .createContinueHint').textContent === TEXTS[lang].createContinueGoesOn"),
          "the unsettled card was not redrawn")
    where = browser.evaluate("document.activeElement.className + '|' + document.activeElement.dataset.run")
    check(where == "createResumableItem|run-focus-b", f"a redraw dropped the focus of the card itself: {where}")
    # The same for the card of the creation that blocks.
    browser.evaluate("document.querySelector('#createRuns .createUnsettled').focus(); true")
    # Only an uncertain install keeps the promise of never opening a second installer.
    control(browser, createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U", "state": "pending-restart",
                                      "code": "elevation-ambiguous", "canResume": True, "canSettle": True,
                                      "needsRemoval": False, "elevationUncertain": True})
    check(browser.wait("create.unsettled.elevationUncertain && document.querySelector('#createRuns .createContinueHint').textContent === TEXTS[lang].createContinueChecksOnly"),
          "an uncertain install does not say that no second installer is opened")
    control(browser, createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U", "state": "interrupted",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": False})
    check(browser.wait("create.unsettled.state === 'interrupted' && document.querySelector('#createRuns .createContinueHint').textContent === TEXTS[lang].createContinueGoesOn"),
          "the unsettled card was not redrawn again")
    where = browser.evaluate("document.activeElement.className + '|' + document.activeElement.dataset.run")
    check(where == "createCard createUnsettled|run-focus-u", f"a redraw dropped the focus of the unsettled card: {where}")
    # A focused confirm button that turns disabled moves to the tick of its own card.
    control(browser, createResumable=[], createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U",
                                                          "state": "interrupted", "code": None, "canResume": True,
                                                          "canSettle": True, "needsRemoval": False,
                                                          "elevationUncertain": False})
    check(browser.wait("!!document.querySelector('#createRuns button[data-create-action=\"open-close\"]')"),
          "the unsettled card lost its close button")
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    check(browser.wait("!!document.querySelector('#createRuns .createSettleBox')"), "the confirmation did not open")
    clicked(browser, '#createRuns input[data-create-tick]')
    check(browser.wait("!document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled"),
          "the tick did not enable the confirm button")
    browser.evaluate("document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').focus()")
    control(browser, createUnsettled={"run": "run-focus-u", "distro": "Env-Focus-U", "state": "pending-restart",
                                      "code": None, "canResume": True, "canSettle": True, "needsRemoval": False,
                                      "elevationUncertain": True})
    check(browser.wait("document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]').disabled && "
                       "document.activeElement && document.activeElement.dataset && document.activeElement.dataset.createTick === 'run-focus-u'"),
          f"a disabled confirm did not fall back to its own tick: {browser.evaluate('document.activeElement && document.activeElement.outerHTML')}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_fake_strict_like_backend(browser, lang):
    """The fake refuses wrong bodies, duplicate keys, wrong run ids, acknowledged other than
    true, and resuming a non-blocking creation while another blocks, like the backend."""
    control(browser, reset=True, createPhase="idle",
            createUnsettled={"run": "run-block", "distro": "Ubuntu-Block", "state": "removal-incomplete",
                             "code": None, "canResume": False, "canSettle": True, "needsRemoval": True,
                             "elevationUncertain": False},
            createResumable=[{"run": "run-other", "distro": "Env-Other", "state": "partial",
                              "step": "distro", "code": "command-failed"}],
            createJournalError=None)
    reload_create_idle(browser, lang)
    cases = [
        ("/api/create/resume", "{}", "invalid-request"),
        ("/api/create/resume", '{"run":1,"lang":"es"}', "invalid-request"),
        ("/api/create/resume", '{"run":"run-block","lang":"es","extra":1}', "invalid-request"),
        ("/api/create/resume", '{"run":"run-block","lang":"es","run":"run-other"}', "invalid-request"),
        ("/api/create/resume", '{"run":"run-block","lang":"es","lang":"en"}', "invalid-request"),
        ("/api/create/resume", '{"run":"run-block"}', "invalid-request"),
        ("/api/create/resume", '{"run":"run-block","lang":"fr"}', "bad-language"),
        ("/api/create/resume", '{"run":"run-block","lang":"es"} trailing', "invalid-request"),
        ("/api/create/resume", '{"run":"run-other","lang":"es"}', "not-unsettled"),
        ("/api/create/resume", '{"run":"run-block","lang":"es"}', "not-resumable"),
        ("/api/create/settle", "{}", "invalid-request"),
        ("/api/create/settle", '{"run":"run-block"}', "acknowledgement-required"),
        ("/api/create/settle", '{"run":"run-block","acknowledged":false}', "acknowledgement-required"),
        ("/api/create/settle", '{"run":"run-block","acknowledged":"true"}', "invalid-request"),
        ("/api/create/settle", '{"run":"run-block","acknowledged":true,"extra":1}', "invalid-request"),
        ("/api/create/settle", '{"run":"run-block","run":"run-block","acknowledged":true}', "invalid-request"),
        ("/api/create/settle", '{"run":"run-block","acknowledged":true,"acknowledged":true}', "invalid-request"),
        ("/api/create/settle", '{"run":"run-wrong","acknowledged":true}', "not-unsettled"),
        ("/api/create/preview", '{"name":"A","name":"B"}', "invalid-request"),
        ("/api/create/start", '{"planId":"a","planId":"b","lang":"es"}', "invalid-request"),
        ("/api/create/start", '{"planId":"a"}', "invalid-request"),
        ("/api/create/start", '{"planId":"a","lang":"fr"}', "bad-language"),
        ("/api/create/start", '{"planId":"a","lang":"es","lang":"en"}', "invalid-request"),
        ("/api/create/start", '{"planId":"a","lang":"es","extra":1}', "invalid-request"),
    ]
    for path, raw, expected in cases:
        answer = fake_post(path, raw)
        check(answer.get("ok") is False and answer.get("code") == expected,
              f"{path} {raw!r} answered {answer}, expected {expected}")
    state = control_state(browser)
    check(state["createResumes"] == [] and state["createSettles"] == [],
          "a refused request was recorded as accepted")
    check(state["createUnsettled"] and state["createUnsettled"]["run"] == "run-block",
          "a refused request changed the unsettled state")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_card_details(browser, lang):
    """The confirm button looks disabled until the tick, a warning that appears later clears
    the tick, every Continue names its environment, and a refused Continue keeps the form."""
    base = {"run": "run-detail", "distro": "Ubuntu-Test", "state": "interrupted", "code": None, "canResume": True,
            "canSettle": True, "needsRemoval": False, "elevationUncertain": False}
    control(browser, reset=True, createUnsettled=base)
    reload_page(browser, lang)
    check(browser.wait("!!document.querySelector('#createRuns .createUnsettled')"), "the card did not show")
    check("Ubuntu-Test" in (browser.evaluate("document.querySelector('#createRuns .createUnsettled').getAttribute('aria-label')") or ""),
          "the card has no name for a screen reader")
    clicked(browser, '#createRuns button[data-create-action="open-close"]')
    confirm = "document.querySelector('#createRuns button[data-create-action=\"confirm-close\"]')"
    check(browser.wait(f"!!{confirm}"), "the confirmation did not open")
    check(browser.evaluate(f"parseFloat(getComputedStyle({confirm}).opacity)") < 1, "the disabled confirm button looks enabled")
    clicked(browser, "#createRuns input[data-create-tick]")
    check(browser.wait(f"!{confirm}.disabled && parseFloat(getComputedStyle({confirm}).opacity) === 1"),
          "the enabled confirm button looks disabled")
    control(browser, createUnsettled=dict(base, elevationUncertain=True))
    check(browser.wait("!!document.querySelector('#createRuns .createSettleWarning')"), "the warning did not show")
    check(browser.evaluate(f"{confirm}.disabled && !document.querySelector('#createRuns input[data-create-tick]').checked"),
          "the tick given before the installer warning was kept")
    # Keyboard focus moves to the tick when the focused confirm button turns disabled.
    clicked(browser, "#createRuns input[data-create-tick]")
    check(browser.wait(f"!{confirm}.disabled"), "the tick did not enable the confirm button")
    browser.evaluate(f"{confirm}.focus(); true")
    control(browser, createUnsettled=dict(base, state="uncertain"))
    check(browser.wait(f"{confirm} && {confirm}.disabled"), "the change of state did not clear the tick")
    check(browser.evaluate("Boolean(document.activeElement && document.activeElement.dataset.createTick)"),
          "the keyboard focus was lost when the confirm button turned disabled")
    # The engine never adopts an environment it cannot claim: Continue must not promise to go on.
    hint = browser.evaluate("document.querySelector('#createRuns .createContinueHint').textContent")
    for part in (["vuelve a comprobar", "no lo toca y no sigue"] if lang == "es" else ["checks again", "does not touch it and stops"]):
        check(part in hint, f"the Continue hint does not say {part!r}: {hint}")
    # A focused show-more button that is no longer needed leaves the keyboard on the title.
    many = [{"run": f"run-m{i}", "distro": f"Lab-{i}", "state": "partial", "step": "distro", "code": None} for i in range(4)]
    control(browser, reset=True, createResumable=many)
    reload_page(browser, lang)
    toggle = "document.querySelector('#createRuns button[data-create-action=\"toggle-resumable\"]')"
    check(browser.wait(f"!!{toggle}"), "the show-more button did not show")
    browser.evaluate(f"{toggle}.focus(); true")
    control(browser, createResumable=many[:3])
    check(browser.wait(f"!{toggle}"), "the show-more button did not leave")
    check(browser.evaluate("document.activeElement.id") == "createTitle", "the keyboard focus was lost with the show-more button")
    # Back on the form after an old result, a refused Continue must not bring that result back.
    control(browser, reset=True, createPhase="finished", createProgress=[],
            createFinished={"run": "run-old", "state": "partial", "code": "command-failed"},
            createResumable=[{"run": f"run-{name}", "distro": name, "state": "partial", "step": "distro", "code": None}
                             for name in ("Lab-1", "Lab-2")])
    reload_page(browser, lang)
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem button').length === 2"), "the list did not show")
    names = browser.evaluate("Array.from(document.querySelectorAll('#createRuns .createResumableItem button')).map((b) => b.getAttribute('aria-label')).join('|')")
    word = TEXTS(browser, "createContinue")
    check(names == f"{word}: Lab-2|{word}: Lab-1", f"the Continue buttons do not name their environment: {names}")
    clicked(browser, "#createResultBack")
    check(browser.wait("document.getElementById('createForm').getClientRects().length > 0"), "the form did not show")
    control(browser, createRefuseNext="locked")
    clicked(browser, '#createRuns button[data-create-action="continue-resumable"]')
    check(browser.wait("document.getElementById('createError').textContent === createWords('locked')"), "the refusal did not show")
    check(browser.evaluate("document.getElementById('createForm').getClientRects().length > 0 && document.getElementById('createResult').hidden"),
          "a refused Continue brought an old result back")
    control(browser, reset=True)
    reload_page(browser, lang)



# --- New WSL2 platform results (T4 / P8) ---------------------------------------
# Fake shapes here match the real backend: preview app/src/create_ui.rs:134-186,
# progress/finished/unsettled/resumable app/src/create_ui.rs:1302-1405
# (unsettled fields at 1349-1373 include `code`).


NEW_PLATFORM_CODES = [
    "platform-not-enabled", "virtualization-off", "platform-unproven",
    "distro-install-failed", "distro-missing",
]

LIVE_PLACES = {
    "platform-not-enabled": ("partial", [{"id": "wsl2", "state": "failed", "code": "platform-not-enabled"}]),
    "virtualization-off": ("partial", [{"id": "wsl2", "state": "failed", "code": "virtualization-off"}]),
    "platform-unproven": ("pending-restart", [{"id": "wsl2", "state": "waiting", "code": "platform-unproven"}]),
    "distro-install-failed": ("partial", [{"id": "distro", "state": "failed", "code": "distro-install-failed"}]),
    "distro-missing": ("partial", [{"id": "distro", "state": "failed", "code": "distro-missing"}]),
}


def new_code_pieces(lang, code):
    """The plain meaning each new code must carry: cause and what to do."""
    if lang == "es":
        return {
            "platform-not-enabled": ["falta activar una parte de Windows", "WSL2", "entornos", "Plataforma de máquina virtual", "vuelve a intentarlo"],
            "virtualization-off": ["virtualización", "desactivada", "Reinicia Windows", "BIOS", "UEFI"],
            "platform-unproven": ["No se pudo confirmar", "WSL2", "arrancar", "vuelve a comprobarlo"],
            "distro-install-failed": ["El entorno no llegó a crearse", "No se borró nada", "intentarlo otra vez"],
            "distro-missing": ["existía", "ya no está"],
        }[code]
    return {
        "platform-not-enabled": ["a part of Windows is not turned on", "WSL2", "environments", "Virtual Machine Platform", "try again"],
        "virtualization-off": ["Virtualization is off", "Restart Windows", "BIOS", "UEFI settings"],
        "platform-unproven": ["could not be confirmed", "WSL2", "start", "check again"],
        "distro-install-failed": ["environment was not created", "Nothing you already had was deleted", "try again"],
        "distro-missing": ["existed", "gone"],
    }[code]


def c_create_start_page_says_installed_not_ready(browser, lang):
    """P8: with WSL answering and no environments the start page says WSL is installed,
    never "listo"/"ready", and still points to creating one below."""
    control(browser, reset=True, noDistros=True)
    reload_page(browser, lang)
    expected = TEXTS(browser, "nextEmpty")
    check(browser.wait("document.getElementById('next').textContent === " + repr(expected)),
          "the no-environments start sentence did not show")
    text = browser.evaluate("document.getElementById('next').textContent")
    if lang == "es":
        check("WSL está instalado" in text, f"the start page does not say WSL is installed: {text}")
        check("listo" not in text.lower(), f"the start page still says ready: {text}")
        check("aquí abajo" in text.lower(), f"the start page does not point below: {text}")
        check("WSL está listo" not in body(browser), "the start page still says WSL está listo")
    else:
        check("WSL is installed" in text, f"the start page does not say WSL is installed: {text}")
        check("ready" not in text.lower(), f"the start page still says ready: {text}")
        check("below" in text.lower(), f"the start page does not point below: {text}")
        check("WSL is ready" not in body(browser), "the start page still says WSL is ready")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("document.getElementById('next').textContent === TEXTS[document.documentElement.lang].nextSome"),
          "the start page did not return to its normal state")


def c_create_new_codes_in_live_result_and_preview(browser, lang):
    """T4/P8: every new code has its own plain cause and action in both languages, shows in
    the live result and as a preview blocker (plus pending-restart), and pending-restart as
    a partial failure tells the user to restart without promising a run is waiting."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    fallback_reason = create_reason_words(browser, "future-platform-xyz")
    fallback_problem = create_problem_words(browser, "future-platform-xyz")
    for code in NEW_PLATFORM_CODES:
        reason = create_reason_words(browser, code)
        problem = create_problem_words(browser, code)
        check(isinstance(reason, str) and reason.endswith(".") and ".." not in reason,
              f"{code} has no plain reason sentence: {reason!r}")
        check(isinstance(problem, str) and problem.endswith(".") and ".." not in problem,
              f"{code} has no plain preview sentence: {problem!r}")
        check(reason != fallback_reason and problem != fallback_problem,
              f"{code} falls back to the unknown-code sentence")
        for text in (reason, problem):
            check(code not in text, f"the raw code {code} reached its words: {text}")
            if lang == "es":
                for bad in ("distro", "ejecución", "ejecucion", "run"):
                    check(bad not in text.lower(), f"the Spanish words for {code} say {bad}: {text}")
            else:
                for bad in ("distro", "execution"):
                    check(bad not in text.lower(), f"the English words for {code} say {bad}: {text}")
        for piece in new_code_pieces(lang, code):
            check(piece in reason, f"the reason for {code} lacks {piece!r}: {reason}")
            check(piece in problem, f"the preview words for {code} lack {piece!r}: {problem}")
        # Live result: each code appears with its state and step, never raw.
        state, progress = LIVE_PLACES[code]
        control(browser, createPhase="finished", createPreview=None, createUnsettled=None,
                createResumable=[], createJournalError=None, createFreshPreviewRequired=False,
                createFinished={"run": f"run-{code}", "state": state, "code": code},
                createProgress=progress)
        check(browser.wait("create && create.phase === 'finished' && create.finished && "
                           "create.finished.code === " + repr(code) + " && "
                           "!document.getElementById('createResult').hidden"),
              f"the live result for {code} did not show")
        result_text = browser.evaluate("document.getElementById('createResult').textContent")
        check(reason in result_text, f"the live result for {code} lacks its reason: {result_text!r}")
        check(code not in result_text and code not in body(browser),
              f"the raw code {code} reached the live result")
        if state == "partial":
            check(browser.evaluate("document.getElementById('createResultState').textContent") ==
                  browser.evaluate("TEXTS[document.documentElement.lang].createResultStates.partial"),
                  f"the partial live result for {code} lost its state words")
            check(browser.evaluate("document.getElementById('createResultReason').textContent") == reason,
                  f"the partial live result for {code} lost its reason sentence")
        # Preview blocker: plain reason, no Start, never the raw code.
        plan = create_plan(name="Ubuntu-Test", blocked=True, problems=[code],
                           plan_id=f"create-plan-preview-{code}")
        control(browser, createPhase="ready", createPreview=plan, createFinished=None,
                createProgress=None, createUnsettled=None, createResumable=[],
                createJournalError=None, createFreshPreviewRequired=False)
        check(browser.wait("!document.getElementById('createPlan').hidden && "
                           "document.getElementById('createPlanRefusal').textContent === " + repr(problem)),
              f"the blocked preview for {code} did not show its plain reason")
        check(browser.evaluate("document.getElementById('createGo').hidden && "
                               "document.getElementById('createStart').getClientRects().length === 0"),
              f"the blocked preview for {code} offered Start")
        check(code not in body(browser), f"the raw preview code {code} reached the reader")
    # pending-restart is also a preview blocker and says WSL is installed, to restart and
    # reopen the application.
    pending_words = create_problem_words(browser, "pending-restart")
    pending_problem_pieces = (["WSL está instalado", "reinici", "vuelve a abrir"] if lang == "es"
                              else ["WSL is installed", "restart", "open the application again"])
    for piece in pending_problem_pieces:
        check(piece in pending_words, f"the pending-restart preview words lack {piece!r}: {pending_words}")
    for piece in (["WSL está instalado"] if lang == "es" else ["WSL is installed"]):
        check(piece in pending_words, f"the pending-restart preview words lack {piece!r}: {pending_words}")
    plan = create_plan(name="Ubuntu-Test", blocked=True, problems=["pending-restart"],
                       plan_id="create-plan-preview-pending-restart")
    control(browser, createPhase="ready", createPreview=plan, createFinished=None,
            createProgress=None, createUnsettled=None, createResumable=[],
            createJournalError=None, createFreshPreviewRequired=False)
    check(browser.wait("!document.getElementById('createPlan').hidden && "
                       "document.getElementById('createPlanRefusal').textContent === " + repr(pending_words)),
          "the pending-restart preview blocker did not show its plain words")
    check("pending-restart" not in body(browser), "the raw pending-restart code reached the preview")
    # A partial run with problem code pending-restart tells the user to restart and does not
    # promise that a run is waiting.
    partial_reason = create_reason_words(browser, "pending-restart")
    restart_word = "reinici" if lang == "es" else "restart"
    check(restart_word in partial_reason.lower(),
          f"the pending-restart reason does not tell the user to restart: {partial_reason}")
    for bad in (["en espera", "esperando"] if lang == "es" else ["waiting"]):
        check(bad not in partial_reason.lower(),
              f"the pending-restart reason promises a waiting run: {partial_reason}")
    control(browser, createPhase="finished", createPreview=None, createUnsettled=None,
            createResumable=[], createJournalError=None, createFreshPreviewRequired=False,
            createFinished={"run": "run-partial-restart", "state": "partial", "code": "pending-restart"},
            createProgress=[{"id": "wsl2", "state": "failed", "code": "pending-restart"}])
    check(browser.wait("create && create.phase === 'finished' && create.finished && "
                       "create.finished.code === 'pending-restart' && !document.getElementById('createResult').hidden"),
          "the partial pending-restart result did not show")
    check(browser.evaluate("document.getElementById('createResultState').textContent") ==
          browser.evaluate("TEXTS[document.documentElement.lang].createResultStates.partial") and
          browser.evaluate("document.getElementById('createResultReason').textContent") == partial_reason,
          "a partial pending-restart result lost its state or its restart reason")
    result_text = browser.evaluate("document.getElementById('createResult').textContent")
    check(restart_word in result_text.lower(), f"the partial pending-restart result does not say restart: {result_text}")
    for bad in (["en espera", "esperando"] if lang == "es" else ["waiting"]):
        check(bad not in result_text.lower(),
              f"the partial pending-restart result promises a waiting run: {result_text}")
    for claim in (["WSL2 está instalado"] if lang == "es" else ["WSL2 is installed"]):
        check(claim not in result_text, f"a partial pending-restart result claims the pending state: {result_text}")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


def c_create_new_codes_in_cards_and_headlines(browser, lang):
    """T4/P8: new codes show plainly in the resumable and unfinished cards where they can
    appear; a pending-restart state whose problem is virtualization-off or platform-unproven
    shows the cause, not only a restart headline or note."""
    control(browser, reset=True)
    reload_create_idle(browser, lang)
    # Resumable (partial) cards: the codes the engine records when a run stops partial.
    resumable_codes = [
        ("pending-restart", "wsl2"), ("platform-not-enabled", "wsl2"),
        ("virtualization-off", "wsl2"), ("distro-install-failed", "distro"),
        ("distro-missing", "distro"),
    ]
    resumable = [
        {"run": f"run-new-{index}", "distro": f"Env-New-{index}", "state": "partial",
         "step": step, "code": code}
        for index, (code, step) in enumerate(resumable_codes)
    ]
    control(browser, createPhase="idle", createPreview=None, createUnsettled=None,
            createResumable=resumable, createJournalError=None, createFinished=None,
            createProgress=None)
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 3"),
          "the resumable cards with the new codes did not show")
    clicked(browser, '#createRuns button[data-create-action="toggle-resumable"]')
    check(browser.wait("document.querySelectorAll('#createRuns .createResumableItem').length === 5"),
          "show more did not show every new-code resumable card")
    for index, (code, step) in enumerate(resumable_codes):
        item = browser.evaluate(
            "(() => { const li = document.querySelector('#createRuns .createResumableItem[data-run=\"run-new-" + str(index) + "\"]');"
            " return li ? li.textContent : null; })()")
        expected = create_reason_words(browser, code)
        check(item is not None and expected in item,
              f"the resumable card for {code} lacks its reason: {item!r} vs {expected!r}")
        check(code not in item, f"the raw code {code} reached its resumable card")
        if code == "pending-restart":
            restart_word = "reinici" if lang == "es" else "restart"
            check(restart_word in item.lower(), f"the pending-restart resumable card does not say restart: {item}")
            for bad in (["en espera", "esperando"] if lang == "es" else ["waiting"]):
                check(bad not in item.lower(), f"the pending-restart resumable card promises a waiting run: {item}")
    # Unsettled (pending-restart) cards: pending-restart keeps its restart words; the two
    # caused cases show their cause and never only a restart note.
    unsettled_cases = [
        ("pending-restart", TEXTS(browser, "createResultStates")["pending-restart"]),
        ("virtualization-off", create_reason_words(browser, "virtualization-off")),
        ("platform-unproven", create_reason_words(browser, "platform-unproven")),
    ]
    for code, expected_sentence in unsettled_cases:
        unsettled = {"run": f"run-unsettled-{code}", "distro": "Env-Pending", "state": "pending-restart",
                     "code": code, "canResume": True, "canSettle": True, "needsRemoval": False,
                     "elevationUncertain": False}
        control(browser, createPhase="idle", createPreview=None, createResumable=[],
                createJournalError=None, createFinished=None, createProgress=None,
                createUnsettled=unsettled)
        check(browser.wait("!!document.querySelector('#createRuns .createUnsettled') && "
                           "create.unsettled && create.unsettled.code === " + repr(code)),
              f"the unfinished card for {code} did not show")
        card_text = browser.evaluate("document.querySelector('#createRuns .createUnsettled .createCardText').textContent")
        expected = browser.evaluate("TEXTS[document.documentElement.lang].createUnsettled('Env-Pending') + ' ' + " + repr(expected_sentence))
        check(card_text == expected, f"the unfinished card for {code} is not the plain one: {card_text!r} vs {expected!r}")
        check(code not in card_text and ".." not in card_text,
              f"the unfinished card for {code} has a raw code or doubled punctuation: {card_text}")
        if code in ("virtualization-off", "platform-unproven"):
            for piece in new_code_pieces(lang, code):
                check(piece in card_text, f"the unfinished card for {code} lacks {piece!r}: {card_text}")
            generic = browser.evaluate("TEXTS[document.documentElement.lang].createResultStates['pending-restart']")
            check(generic not in card_text,
                  f"the unfinished card for {code} only says to restart: {card_text}")
    # Live result headlines: pending-restart state with those two problem codes shows the
    # cause in the headline, never only the restart-only pending-restart sentence.
    for code in ("virtualization-off", "platform-unproven"):
        control(browser, createPhase="finished", createPreview=None, createUnsettled=None,
                createResumable=[], createJournalError=None, createFreshPreviewRequired=False,
                createFinished={"run": f"run-headline-{code}", "state": "pending-restart", "code": code},
                createProgress=[{"id": "wsl2", "state": "waiting", "code": code}])
        check(browser.wait("create && create.phase === 'finished' && create.finished && "
                           "create.finished.code === " + repr(code) + " && "
                           "!document.getElementById('createResult').hidden"),
              f"the pending-restart result for {code} did not show")
        headline = browser.evaluate("document.getElementById('createResultState').textContent")
        reason_text = browser.evaluate("document.getElementById('createResultReason').textContent")
        combined = headline + " " + reason_text
        marker = "virtualizaci" if (lang == "es" and code == "virtualization-off") else (
            "virtualization" if lang == "en" and code == "virtualization-off" else (
                "No se pudo confirmar" if lang == "es" else "could not be confirmed"))
        check(marker.lower() in headline.lower(), f"the pending-restart headline for {code} hides the cause: {headline!r}")
        for piece in new_code_pieces(lang, code):
            check(piece in combined, f"the pending-restart result for {code} lacks {piece!r}: {combined!r}")
        generic = browser.evaluate("TEXTS[document.documentElement.lang].createResultStates['pending-restart']")
        check(headline != generic and generic not in headline,
              f"the pending-restart headline for {code} only says to restart: {headline!r}")
        check(code not in combined, f"the raw code {code} reached the pending-restart result")
    # While waiting on a step with either cause, the current note also shows the cause and
    # never asks for the administrator permission.
    for code in ("virtualization-off", "platform-unproven"):
        control(browser, createPhase="running", createPreview=None, createUnsettled=None,
                createResumable=[], createJournalError=None, createFinished=None,
                createProgress=[{"id": "wsl2", "state": "waiting", "code": code}])
        expected_now = create_reason_words(browser, code)
        check(browser.wait("create && create.phase === 'running' && "
                           "document.getElementById('createNow').textContent === " + repr(expected_now)),
              f"the running note for {code} does not show the cause")
        run_text = browser.evaluate("document.getElementById('createRun').textContent")
        for piece in new_code_pieces(lang, code):
            check(piece in run_text, f"the running view for {code} lacks {piece!r}: {run_text}")
        for wrong in (["administrador"] if lang == "es" else ["administrator"]):
            check(wrong not in browser.evaluate("document.getElementById('createNow').textContent").lower(),
                  f"the running note for {code} still asks for admin permission")
        check(code not in run_text, f"the raw code {code} reached the running view")
    control(browser, reset=True)
    clicked(browser, "#again")
    check(browser.wait("create && create.phase === 'idle'"), "the page did not go back to idle")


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
    (c_install_offered_by_the_missing_tools, "install offered by the missing tools"),
    (c_install_preview_words_and_counts, "install preview words and counts"),
    (c_install_consent_terminal_and_start, "install consent, terminal and start"),
    (c_install_close_refused_and_elapsed, "install close refused and elapsed"),
    (c_install_consent_bound_and_requests_recover, "install consent bound and requests recover"),
    (c_install_engine_refusals_say_no_button, "install engine refusals say and hide the button"),
    (c_install_result_states, "install result states"),
    (c_install_420_and_focus, "install at 420 px and focus"),
    (c_install_refused_plan_and_error_have_visible_back, "install refused plan and error have visible Back"),
    (c_install_preview_matches_engine_refusals, "install preview refusals match the engine"),
    (c_install_discards_preview_on_analysis_change, "install discards preview on analysis change"),
    (c_install_tools_deselection_and_disabled_style, "install tools deselection and disabled style"),
    (c_install_wording_is_natural, "install wording is natural"),
    (c_install_counts_fixture_and_mixed_null, "install counts fixture and mixed null"),
    (c_install_no_tools_ticked_disables_preview, "install no tools ticked disables preview"),
    (c_create_reachable_name_and_no_auto_preview, "create reachable, name suggestion and no auto preview"),
    (c_create_name_validation_and_preview_request, "create invalid name and preview request body"),
    (c_create_preview_steps_warnings_explanations_and_blocked, "create preview steps, warnings, explanations and blocked"),
    (c_create_platform_only_preview_and_done, "create platform-only preview and done"),
    (c_create_consent_bound_and_start_sends_only_plan, "create consent bound to planId and Start sends planId and lang"),
    (c_create_progress_states_waiting_elapsed_and_close, "create progress states, waiting, elapsed and close"),
    (c_create_cancel_and_cancelled_end, "create cancel and cancelled end"),
    (c_create_done_pending_restart_failed_and_unknown_codes, "create done, pending-restart, failed and unknown codes"),
    (c_create_unsettled_resumable_and_journal_notices, "create unsettled, resumable and journal notices"),
    (c_create_language_and_redraws_keep_input_tick_focus, "create language and redraws keep input, tick and focus"),
    (c_create_busy_is_explained_one_job_at_a_time, "create busy explained one job at a time"),
    (c_create_poll_ordering_ignores_old_responses, "create poll ordering ignores old responses"),
    (c_create_accessible_labels_live_regions_and_focus, "create accessible labels, live regions and focus"),
    (c_create_narrow_dark_and_reduced_motion, "create narrow, dark and reduced motion layout"),
    (c_create_truthful_uncertain_and_elevation_words, "create truthful uncertain and elevation words"),
    (c_create_codes_exist_and_words_are_clean, "create codes exist and words are clean"),
    (c_create_finished_refreshes_environments_once, "create finished refreshes environments once"),
    (c_create_words_are_its_own, "create explains every code with its own words"),
    (c_create_quick_end_and_blocked_back, "create quick end, damaged answer and blocked Back"),
    (c_create_unsettled_continue_runs_to_done, "create Continue from interrupted card runs to done"),
    (c_create_close_uncertain_tick_warning_and_new_preview, "create close confirmation, tick, warning and new preview"),
    (c_create_needs_removal_and_no_continue, "create needsRemoval says so and offers no Continue"),
    (c_create_resumable_list_order_show_more_and_continue, "create resumable list order, show more and Continue"),
    (c_create_continue_refusals_and_settle_refresh, "create Continue and settle refusals are plain and refresh"),
    (c_create_same_session_pending_restart_continue, "create same-session pending-restart Continue"),
    (c_create_focus_when_back_disappears, "create focus kept when Back disappears under a block"),
    (c_create_focus_fallback_stays_in_same_card, "create focus fallback stays in the same card"),
    (c_create_keyboard_only_card_and_close, "create card and close confirmation by keyboard alone"),
    (c_create_fake_strict_like_backend, "create fake refuses wrong bodies and duplicate keys"),
    (c_create_card_details, "create card details: disabled look, late warning, names and refused Continue"),
    (c_create_start_page_says_installed_not_ready, "create start page says WSL is installed, not ready"),
    (c_create_new_codes_in_live_result_and_preview, "create new WSL2 codes in live result and preview"),
    (c_create_new_codes_in_cards_and_headlines, "create new WSL2 codes in cards and truthful headlines"),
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
