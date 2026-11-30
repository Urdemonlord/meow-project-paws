"""Repro step 2: mirror the p16 verify SERVER section exactly (toggle,
rule, send, stream send, blocking send, cancel, input send) with a
DB snapshot after every step, to find which step deletes a board task.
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
DB = os.path.join(TMP, "p16_debug2.db")
LOG = os.path.join(TMP, "p16_debug2_server.log")
PASSWORD = "debug-pw-16"
RUNNER_TOKEN = "debug-runner-token-16"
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


def db_tasks():
    c = sqlite3.connect(DB)
    rows = c.execute("select id, title, status from tasks order by rowid").fetchall()
    q = c.execute("select id, title, status from queue_items order by rowid").fetchall()
    c.close()
    return rows, q


def show(step):
    t, q = db_tasks()
    print(f"[{step}] tasks={t} queue={[(x[0], x[2]) for x in q]}", flush=True)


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


def a2a_h():
    return {"A2A-Version": "1.0", "Authorization": f"Bearer {A2A_TOKEN}"}


def send(text, immediate=True, mid="m1"):
    return http("POST", BASE + "/message:send",
                {"tenant": "task-agent",
                 "message": {"messageId": mid, "role": "ROLE_USER",
                             "parts": [{"text": text}]},
                 "configuration": {"returnImmediately": immediate}}, a2a_h())


def main():
    for f in (DB, LOG):
        if os.path.exists(f):
            os.remove(f)
    env = dict(os.environ)
    env.update({"PAWS_PORT": "8191", "PAWS_DB_PATH": DB,
                "PAWS_RUNNER_TOKEN": RUNNER_TOKEN, "PAWS_A2A_TOKEN": A2A_TOKEN,
                "PAWS_CHAT_POLL_SECS": "2", "PAWS_HERMES_POLL_SECS": "10",
                "PAWS_A2A_CLIENT_POLL_SECS": "2"})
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
            # ensure a room exists (like the verify).
            page.click("button:has-text('New Room')")
            page.wait_for_timeout(1500)
            show("after setup+room")

            def api_fetch(method, path, body=None):
                return page.evaluate(
                    """async ([method, path, body]) => {
                        const r = await fetch(path, {method,
                            headers: {'Content-Type': 'application/json'},
                            body: body === null ? undefined : JSON.stringify(body)});
                        return {status: r.status, text: (await r.text()).slice(0, 200)};
                    }""", [method, path, body])

            def get_state():
                return page.evaluate(
                    "async () => { const r = await fetch('/api/state'); return await r.json(); }")

            def runner_post(path, payload):
                return page.evaluate(
                    """async ([path, payload]) => {
                        const r = await fetch(path, {method: 'POST',
                            headers: {'Content-Type': 'application/json',
                                      'Authorization': 'Bearer """ + RUNNER_TOKEN + """'},
                            body: JSON.stringify(payload)});
                        return {status: r.status, body: await r.json()};
                    }""", [path, payload])

            api_fetch("POST", "/api/a2a/toggle", {"enabled": True})
            snap = get_state()
            snap["policy_rules"].append(
                {"id": "pol10", "name": "A2A boleh", "tool": "a2a_delegate",
                 "intent": None, "agent": None, "initiator": "Agent",
                 "project": None, "pattern": None, "effect": "Allow",
                 "always_allow": True})
            api_fetch("POST", "/api/state", snap)
            page.wait_for_timeout(1000)
            show("after rule push")

            st, b = send("Buatkan ringkasan rapat kedua.", mid="m-send-1")
            print("send task1:", st, b["task"]["id"], b["task"]["status"]["state"])
            show("after send task1")
            snap = get_state()
            print("browser sees tasks:", [(t["id"], t["title"]) for t in snap.get("tasks", [])])

            # ---- stream send (the step after which the verify saw t13, not the stream task)
            frames = []

            def read_stream():
                req = urllib.request.Request(
                    BASE + "/message:stream",
                    data=json.dumps({
                        "tenant": "task-agent",
                        "message": {"messageId": "m-stream-1", "role": "ROLE_USER",
                                    "parts": [{"text": "Tulis laporan streaming."}]},
                        "configuration": {"returnImmediately": True}}).encode(),
                    method="POST")
                req.add_header("Content-Type", "application/json")
                req.add_header("A2A-Version", "1.0")
                req.add_header("Authorization", f"Bearer {A2A_TOKEN}")
                try:
                    with urllib.request.urlopen(req, timeout=30) as r:
                        for line in r:
                            line = line.decode().strip()
                            if line.startswith("data:"):
                                frames.append(json.loads(line[5:].strip()))
                except Exception as e:  # noqa: BLE001
                    frames.append({"_error": str(e)})

            th = threading.Thread(target=read_stream, daemon=True)
            th.start()
            page.wait_for_timeout(2000)
            print("stream frames so far:", [list(f) for f in frames])
            show("after stream send (+2s)")
            snap = get_state()
            print("browser sees tasks:", [(t["id"], t["title"]) for t in snap.get("tasks", [])])
            print("browser sees queue:", [(q["id"], q.get("task_id")) for q in snap.get("queue_items", [])])
            # Claim + report the STREAM task's queue item (found by title, like the fixed verify will).
            snap = get_state()
            stream_board = next(t for t in snap["tasks"] if t["title"].startswith("Tulis laporan streaming"))
            qid = next(q["id"] for q in snap["queue_items"] if q.get("task_id") == stream_board["id"])
            print("claiming stream queue:", qid)
            print("claim:", runner_post("/api/runner/claim", {"queue_id": qid, "runner": "mus"}))
            print("report:", runner_post("/api/runner/report",
                                         {"queue_id": qid, "runner": "mus", "outcome": "result",
                                          "summary": "Ringkasan streaming selesai.", "detail": ""}))
            show("after stream claim+report")
            th.join(timeout=20)
            print("stream frames:", [list(f) for f in frames])
            show("after stream join")

            # ---- blocking send
            res = {}

            def blocking():
                res["r"] = send("Tulis laporan blocking.", immediate=False, mid="m-block-1")

            bt = threading.Thread(target=blocking, daemon=True)
            bt.start()
            page.wait_for_timeout(1500)
            show("after blocking send (+1.5s)")
            snap = get_state()
            bb = next(t for t in snap["tasks"] if t["title"].startswith("Tulis laporan blocking"))
            bq = next(q["id"] for q in snap["queue_items"] if q.get("task_id") == bb["id"])
            runner_post("/api/runner/claim", {"queue_id": bq, "runner": "mus"})
            runner_post("/api/runner/report",
                        {"queue_id": bq, "runner": "mus", "outcome": "result",
                         "summary": "Hasil blocking selesai.", "detail": ""})
            bt.join(timeout=30)
            print("blocking result:", res["r"][0], res["r"][1]["task"]["status"]["state"])
            show("after blocking claim+report")

            # ---- cancel + input sends
            st, b = send("Tugas yang akan dibatalkan.", mid="m-cancel-1")
            cid = b["task"]["id"]
            http("POST", BASE + f"/tasks/{cid}:cancel", {}, a2a_h())
            show("after cancel")
            st, b = send("Siapkan draf email sensitif.", mid="m-input-1")
            print("input send:", st, b["task"]["id"])
            show("after input send")
            snap = get_state()
            print("browser sees tasks:", [(t["id"], t["title"]) for t in snap.get("tasks", [])])
            browser.close()
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
    print("--- broadcast lines ---")
    with open(LOG, errors="replace") as f:
        for line in f:
            if "broadcast" in line:
                print(line.rstrip()[-140:])


if __name__ == "__main__":
    main()
