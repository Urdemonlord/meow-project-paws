"""Focused repro for the Phase 16 verify finding: a board task created
by an inbound A2A send vanishes from the DB while a browser tab sits
idle on the Dashboard.

Everything (DB + server log) lives under .verify-tmp/ in the repo so
the evidence survives across exec calls (/tmp does not persist here).
Run: PYTHONPATH=... python3.12 verify/p16-debug-stale-push.py
"""
import json
import os
import sqlite3
import subprocess
import sys
import time
import urllib.request
import urllib.error

from playwright.sync_api import sync_playwright

CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/ms-playwright/chromium_headless_shell-1248"
    "/chrome-headless-shell-linux64/chrome-headless-shell")

TMP = os.path.join(os.path.dirname(__file__), "..", ".verify-tmp")
os.makedirs(TMP, exist_ok=True)
BASE = "http://127.0.0.1:8191"
DB = os.path.join(TMP, "p16_debug.db")
LOG = os.path.join(TMP, "p16_debug_server.log")
PASSWORD = "debug-pw-16"
A2A_TOKEN = "debug-a2a-token-16"


def http(method, url, body=None, headers=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            raw = r.read().decode()
            return r.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw)
        except ValueError:
            return e.code, raw


def tasks_in_db():
    c = sqlite3.connect(DB)
    rows = c.execute("select id, title from tasks order by rowid").fetchall()
    c.close()
    return rows


def wait_port(port, timeout=15):
    import socket
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                return True
        except OSError:
            time.sleep(0.3)
    return False


def main():
    for f in (DB, LOG):
        if os.path.exists(f):
            os.remove(f)
    env = dict(os.environ)
    env.update({"PAWS_PORT": "8191", "PAWS_DB_PATH": DB,
                "PAWS_A2A_TOKEN": A2A_TOKEN, "PAWS_CHAT_POLL_SECS": "2"})
    for k in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_HERMES_API_KEY", "SEBARIN_API_KEY"):
        env.pop(k, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"], env=env,
        stdout=open(LOG, "ab"), stderr=subprocess.STDOUT)
    try:
        assert wait_port(8191), "server did not listen"
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page()
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
            print("logged in, SSE:", page.evaluate("window.__paws_sse_connected"))
            # Toggle ON + policy rule via the browser (same as verify).
            page.evaluate(
                """async () => {
                    await fetch('/api/a2a/toggle', {method: 'POST',
                        headers: {'Content-Type': 'application/json'},
                        body: JSON.stringify({enabled: true})});
                    const snap = await (await fetch('/api/state')).json();
                    snap.policy_rules.push({id: 'pol10', name: 'A2A boleh',
                        tool: 'a2a_delegate', intent: null, agent: null,
                        initiator: 'Agent', project: null, pattern: null,
                        effect: 'Allow', always_allow: true});
                    await fetch('/api/state', {method: 'POST',
                        headers: {'Content-Type': 'application/json'},
                        body: JSON.stringify(snap)});
                }""")
            page.wait_for_timeout(1000)
            print("tasks before send:", tasks_in_db())
            # Inbound send via plain HTTP (no browser involvement).
            status, body = http("POST", BASE + "/message:send",
                                {"tenant": "task-agent",
                                 "message": {"messageId": "m-dbg-1", "role": "ROLE_USER",
                                             "parts": [{"text": "Tugas repro stale push."}]},
                                 "configuration": {"returnImmediately": True}},
                                {"A2A-Version": "1.0",
                                 "Authorization": f"Bearer {A2A_TOKEN}"})
            print("send:", status, json.dumps(body.get("task", {}).get("status", {})))
            print("tasks right after send:", tasks_in_db())
            for i in range(15):
                time.sleep(1)
                rows = tasks_in_db()
                print(f"t+{i + 1}s tasks:", rows)
                if not any("repro stale push" in t for _, t in rows):
                    print("TASK VANISHED at t+%ds" % (i + 1))
                    break
            browser.close()
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
    print("--- server log (broadcast lines) ---")
    with open(LOG, errors="replace") as f:
        for line in f:
            if "broadcast" in line or "A2A server" in line:
                print(line.rstrip())


if __name__ == "__main__":
    main()
