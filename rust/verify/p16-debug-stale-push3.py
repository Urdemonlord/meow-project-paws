"""Repro step 3: wrap window.fetch in the tab to log every POST
/api/state push (task ids in the body, timestamp), then run the same
server-section sequence and correlate pushes with DB deletions.
"""
import json
import os
import sqlite3
import subprocess
import sys
import threading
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
DB = os.path.join(TMP, "p16_debug3.db")
LOG = os.path.join(TMP, "p16_debug3_server.log")
PASSWORD = "debug-pw-16"
RUNNER_TOKEN = "debug-runner-token-16"
A2A_TOKEN = "debug-a2a-token-16"

WRAP_FETCH = """
window.__paws_push_log = [];
const _fetch = window.fetch.bind(window);
window.fetch = async (...args) => {
  // The app (gloo-net) calls fetch with a Request object, not
  // (string, opts): read url/method/body off the Request.
  let url = args[0], opts = args[1];
  let urlStr = (url instanceof Request) ? url.url : String(url);
  let method = (opts && opts.method) || (url instanceof Request ? url.method : 'GET');
  let bodyText = (opts && opts.body) || null;
  if (!bodyText && url instanceof Request && method === 'POST') {
    try { bodyText = await url.clone().text(); } catch (e) {}
  }
  const res = await _fetch(...args);
  if (urlStr.includes('/api/state') && method === 'POST') {
    let taskIds = [];
    try {
      const snap = JSON.parse(bodyText);
      taskIds = (snap.tasks || []).map(t => t.id + ':' + t.status);
    } catch (e) {}
    window.__paws_push_log.push({t: Date.now(), push_tasks: taskIds});
  }
  if (urlStr.includes('/api/state') && method === 'GET') {
    const clone = res.clone();
    clone.text().then(text => {
      try {
        const snap = JSON.parse(text);
        window.__paws_push_log.push({t: Date.now(), get_tasks: (snap.tasks || []).map(t => t.id)});
      } catch (e) {}
    });
  }
  return res;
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
    rows = c.execute("select id, title, status from tasks order by rowid").fetchall()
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
                "PAWS_RUNNER_TOKEN": RUNNER_TOKEN, "PAWS_A2A_TOKEN": A2A_TOKEN,
                "PAWS_CHAT_POLL_SECS": "2", "PAWS_A2A_CLIENT_POLL_SECS": "2"})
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
            # add_init_script: the setup/login flow reloads the page,
            # which would wipe a wrapper installed with evaluate.
            page.add_init_script(WRAP_FETCH)
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(800)
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
            page.click("button:has-text('New Room')")
            page.wait_for_timeout(1500)

            def api_fetch(method, path, body=None):
                return page.evaluate(
                    """async ([method, path, body]) => {
                        const r = await fetch(path, {method,
                            headers: {'Content-Type': 'application/json'},
                            body: body === null ? undefined : JSON.stringify(body)});
                        return {status: r.status};
                    }""", [method, path, body])

            def get_state():
                return page.evaluate(
                    "async () => { const r = await fetch('/api/state'); return await r.json(); }")

            t0 = time.time()
            api_fetch("POST", "/api/a2a/toggle", {"enabled": True})
            snap = get_state()
            snap["policy_rules"].append(
                {"id": "pol10", "name": "A2A boleh", "tool": "a2a_delegate",
                 "intent": None, "agent": None, "initiator": "Agent",
                 "project": None, "pattern": None, "effect": "Allow",
                 "always_allow": True})
            api_fetch("POST", "/api/state", snap)
            page.wait_for_timeout(1000)
            print(f"[{time.time()-t0:.1f}s] DB tasks:", db_tasks(), flush=True)
            for i, title in enumerate(["Tugas debug A.", "Tugas debug B.", "Tugas debug C."]):
                st, b = http("POST", BASE + "/message:send",
                             {"tenant": "task-agent",
                              "message": {"messageId": f"m-dbg-{i}", "role": "ROLE_USER",
                                          "parts": [{"text": title}]},
                              "configuration": {"returnImmediately": True}},
                             {"A2A-Version": "1.0",
                              "Authorization": f"Bearer {A2A_TOKEN}"})
                print(f"[{time.time()-t0:.1f}s] send {title!r} -> {st} {b['task']['id']}",
                      "DB:", db_tasks(), flush=True)
                page.wait_for_timeout(3000)
                print(f"[{time.time()-t0:.1f}s] DB after 3s:", db_tasks(), flush=True)
            log = page.evaluate("window.__paws_push_log")
            print("--- tab /api/state traffic (t relative to first entry) ---")
            base = log[0]["t"] if log else 0
            for e in log:
                print(f"  +{(e['t']-base)/1000:.1f}s", e)
            browser.close()
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    main()
