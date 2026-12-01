"""Deterministic repro for Phase 16 defect 1: a stale tab push deletes a
server-created board task.

Mechanism under test (see the push effect in crates/paws-app/src/app.rs):
the effect snapshots the store and spawns an async POST /api/state; nothing
serialises, cancels, or supersedes that POST. If a server-side creation
(inbound A2A send) lands between the effect's serialisation and the POST's
arrival, the stale POST overwrites the server snapshot, and
Snapshot::merge_server_created does not protect `tasks`, so the board task
is deleted while its queue item + a2a row survive (they are unioned).

The natural race is timing-sensitive (~100 ms window, loopback POSTs are
fast), so this script widens it deterministically: the tab's POST
/api/state is delayed 600 ms in a fetch wrapper (a slow tab / slow
network), a store mutation fires the push, and the A2A send is issued
inside the delay window. Pre-fix the task vanishes; post-fix it must
survive (server-linked tasks are preserved by the merge).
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
DB = os.path.join(TMP, "p16_debug_delayed.db")
LOG = os.path.join(TMP, "p16_debug_delayed_server.log")
PASSWORD = "debug-pw-16"
A2A_TOKEN = "debug-a2a-token-16"

# Delay every tab POST /api/state by 600 ms: the push body is fixed
# when the effect runs, but the request only reaches the server after
# the delay, so an A2A send issued in between must still win.
WRAP_FETCH = """
window.__paws_push_log = [];
const _fetch = window.fetch.bind(window);
window.fetch = async (...args) => {
  let url = args[0], opts = args[1];
  let urlStr = (url instanceof Request) ? url.url : String(url);
  let method = (opts && opts.method) || (url instanceof Request ? url.method : 'GET');
  if (urlStr.includes('/api/state') && method === 'POST') {
    let bodyText = (opts && opts.body) || null;
    if (!bodyText && url instanceof Request) {
      try { bodyText = await url.clone().text(); } catch (e) {}
    }
    let taskIds = [];
    try { taskIds = (JSON.parse(bodyText).tasks || []).map(t => t.id); } catch (e) {}
    window.__paws_push_log.push({t: Date.now(), push_tasks: taskIds, delayed: true});
    await new Promise(r => setTimeout(r, 600));
  }
  return _fetch(...args);
};
"""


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


def db_tasks():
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
    ok = False
    try:
        assert wait_port(8191), "server did not listen"
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page()
            page.add_init_script(WRAP_FETCH)
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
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
            page.wait_for_timeout(1500)
            print("DB before race:", db_tasks(), flush=True)
            # Fire the stale push: a store mutation (New Room) makes
            # the push effect serialise the pre-task snapshot; the
            # wrapper holds the POST 600 ms.
            page.click("button:has-text('New Room')")
            page.wait_for_timeout(100)
            # Inside the delay window: the server creates the task.
            status, body = http("POST", BASE + "/message:send",
                                {"tenant": "task-agent",
                                 "message": {"messageId": "m-delayed-1", "role": "ROLE_USER",
                                             "parts": [{"text": "Tugas race tertunda."}]},
                                 "configuration": {"returnImmediately": True}},
                                {"A2A-Version": "1.0",
                                 "Authorization": f"Bearer {A2A_TOKEN}"})
            print("send:", status, body["task"]["id"], flush=True)
            print("DB right after send:", db_tasks(), flush=True)
            page.wait_for_timeout(3000)
            rows = db_tasks()
            print("DB after delayed push landed:", rows, flush=True)
            print("tab push log:", page.evaluate("window.__paws_push_log"), flush=True)
            ok = any("race tertunda" in t for _, t in rows)
            print("RESULT:", "TASK SURVIVED" if ok else "TASK DELETED (defect reproduced)",
                  flush=True)
            browser.close()
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
