"""Paws Phase 17 sandbox verification: @mention routing to runners.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards). Hermes is a LOCAL MOCK
(mock-hermes-p14.py on 127.0.0.1:8899, NOT 8898 which another
project's serve.py uses), never the real Hermes at
127.0.0.1:8642, and the key is fake, never the real
API_SERVER_KEY. No network beyond 127.0.0.1.

  Phase A (Hermes executor off):
    (1) "@mus buatkan task cek antrean" -> task + queue item
        runner mus + mus reply naming title + id.
    (2) "@mus woi mus" (the live 25 Nov case) -> task "Woi" +
        queue item runner mus + mus reply; intent
        ambiguous/done, NOT handed to Hermes.
    (3) "@musik perbaiki bug login" -> task, queue item
        runner None (word boundary: @musik is not @mus).
    (4) "@mus" alone -> mus acknowledgement in Room, NO task.
    (5) "@Code Agent buatkan task audit keamanan" -> task
        assignee Code Agent, queue runner None.
    (6) "@mus @Code Agent perbaiki halaman login" -> task
        assignee Code Agent AND queue runner mus (specialist
        overrides the Task Agent default; mus routes).
  Phase B (Hermes executor on, mock):
    (7) "@meow lanjut kerja" -> Meow reply from the mock, NO
        task (one chat call).
    (8) "@meow @mus lanjut kerja" -> first mention wins:
        Meow reply, NO task (second chat call).
    (9) "@mus @meow lanjut kerja" -> task "Lanjut kerja" +
        queue runner mus + mus reply; NO new mock chat call.
    (10) "@mus apa itu Paws?" -> task "Apa itu Paws" +
        queue runner mus + mus reply; NO new mock chat call.
    (11) "oke lanjut kerja" (no mention) -> Meow reply from
        the mock, NO task (unchanged behaviour).
  Phase C (claim enforcement, Runner API):
    (12) the mus-routed queue item from (10): claim as hermes
        -> 409 (WrongRunner), item stays Queued; claim as mus
        -> 200 ok, runner mus, item Running.

Checks: setup/login, task/queue/reply/intent effects in the
snapshot, /api/chat/intents records, mock receipts, claim
API answers, zero page/console errors.
"""
import json
import os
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

BASE = "http://127.0.0.1:8188"
DB = "/tmp/paws_p17_verify.db"
PASSWORD = "verify-p17-fake-password"
RUNNER_TOKEN = "test-runner-token-p17"
FAKE_HERMES_KEY = "fake-hermes-key-1234567890"
MOCK_PORT = 8899
MOCK_URL = f"http://127.0.0.1:{MOCK_PORT}"
CALLS_FILE = "/tmp/p17_mock_calls.jsonl"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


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


def start_server(with_hermes=False):
    env = dict(os.environ)
    env["PAWS_PORT"] = "8188"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_HERMES_POLL_SECS"] = "10"
    env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    env.pop("PAWS_TELEGRAM_BOT_TOKEN", None)
    env.pop("PAWS_TELEGRAM_API_BASE", None)
    env.pop("IRIS_MAILBOX_ID", None)
    env.pop("SEBARIN_API_KEY", None)
    env.pop("PAWS_HERMES_API_KEY", None)
    env.pop("PAWS_HERMES_API_URL", None)
    if with_hermes:
        env["PAWS_HERMES_API_URL"] = MOCK_URL
        env["PAWS_HERMES_API_KEY"] = FAKE_HERMES_KEY
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p17_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8188), "paws-server did not listen"
    return proc


def stop(proc):
    if proc is not None:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


def get_state(page):
    return page.evaluate(
        "async () => { const r = await fetch('/api/state'); return await r.json(); }"
    )


def get_intents(page):
    return page.evaluate(
        "async () => { const r = await fetch('/api/chat/intents'); return await r.json(); }"
    )


def wait_for(page, desc, fn, timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(1)
    raise AssertionError(f"timeout waiting for {desc}")


def find_task(snap, title):
    return next((t for t in snap.get("tasks", []) if t.get("title") == title), None)


def queue_for_task(snap, task_id):
    return next((q for q in snap.get("queue_items", []) if q.get("task_id") == task_id), None)


def room_messages(snap, room_id):
    return [m for m in snap.get("messages", []) if m.get("room_id") == room_id]


def mock_calls():
    if not os.path.exists(CALLS_FILE):
        return []
    with open(CALLS_FILE) as f:
        return [json.loads(line) for line in f if line.strip()]


def chat_calls():
    def _user_text(call):
        for m in call.get("body", {}).get("messages", []):
            if m.get("role") == "user":
                return m.get("content", "")
        return ""
    return [c for c in mock_calls()
            if c.get("path") == "/v1/chat/completions"
            and "Pesan Arya:" in _user_text(c)]


def runner_claim(queue_id, runner):
    req = urllib.request.Request(
        BASE + "/api/runner/claim",
        data=json.dumps({"queue_id": queue_id, "runner": runner}).encode(),
        headers={"Content-Type": "application/json",
                 "Authorization": "Bearer " + RUNNER_TOKEN},
        method="POST")
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            return r.status, json.load(r)
    except urllib.error.HTTPError as e:
        return e.code, json.load(e)


def login_if_needed(page):
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    if "Masuk" in body and page.locator("input[placeholder='Kata sandi']").count() > 0:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
    return page.inner_text("body")


def setup_once(page):
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("setup page shown", "Buat kata sandi founder" in body)
    page.fill("input[placeholder='Kata sandi']", PASSWORD)
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("setup logs in to shell", "Dashboard" in body or "Selamat" in body)
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")


def ensure_room(page):
    snap = get_state(page)
    projects = snap.get("projects", [])
    if projects:
        project = projects[0]
        rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
        if rooms:
            return project, rooms[0]
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    page.click("button:has-text('Room baru')")
    page.wait_for_timeout(1500)
    snap = get_state(page)
    project = snap.get("projects", [])[0]
    rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
    check("room created via Dashboard", len(rooms) == 1, json.dumps(rooms))
    return project, rooms[0]


def room_url(project, room):
    return BASE + f"/project/{project['id']}/room/{room['id']}"


def send_chat(page, project, room, text):
    page.goto(room_url(project, room), wait_until="networkidle")
    page.wait_for_timeout(1000)
    page.fill("input[placeholder='Tulis pesan...']", text)
    page.click("button:has-text('Kirim')")
    page.wait_for_timeout(800)


def agent_reply_after(snap, room_id, sender, after_text):
    msgs = room_messages(snap, room_id)
    return [m for m in msgs
            if m.get("sender") == sender and after_text in m.get("text", "")]


def intent_for(intents, message_text=None):
    # Intents carry no message text; match by order is fragile,
    # so callers pass the message id they captured instead.
    return intents


def main():
    if os.path.exists(DB):
        os.remove(DB)
    if os.path.exists(CALLS_FILE):
        os.remove(CALLS_FILE)
    mock = None
    proc = None
    try:
        mock = subprocess.Popen(
            [sys.executable, "verify/mock-hermes-p14.py", str(MOCK_PORT)],
            env={**os.environ,
                 "MOCK_HERMES_KEY": FAKE_HERMES_KEY,
                 "MOCK_HERMES_CALLS": CALLS_FILE},
            stdout=open("/tmp/p17_mock.log", "ab"),
            stderr=subprocess.STDOUT,
        )
        assert wait_port(MOCK_PORT), "mock Hermes did not listen"
        check("mock Hermes p14 listens on loopback 8899", True)

        # ---- Phase A: Hermes executor off ----
        proc = start_server(with_hermes=False)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))

            def on_console(msg):
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            check("chat intents endpoint answers",
                  isinstance(get_intents(page), list))

            # (1) @mus clear task command -> runner mus
            send_chat(page, project, room, "@mus buatkan task cek antrean")
            snap = wait_for(
                page, "task Cek antrean created",
                lambda s: find_task(s, "Cek antrean") is not None,
                timeout=60)
            task = find_task(snap, "Cek antrean")
            check("@mus task created", task is not None, json.dumps(task))
            if task:
                q = queue_for_task(snap, task["id"])
                check("@mus task queue routed to mus",
                      q is not None and q.get("runner") == "mus",
                      json.dumps(q))
            snap = wait_for(
                page, "mus reply in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "mus", "Cek antrean")) == 1,
                timeout=60)
            check("mus reply names the @mus task",
                  len(agent_reply_after(snap, room["id"], "mus",
                                        "Cek antrean")) == 1)

            # (2) "@mus woi mus" (live case) -> task "Woi", runner mus
            send_chat(page, project, room, "@mus woi mus")
            snap = wait_for(
                page, "task Woi created",
                lambda s: find_task(s, "Woi") is not None,
                timeout=60)
            task2 = find_task(snap, "Woi")
            check("@mus woi mus creates task Woi", task2 is not None)
            if task2:
                q = queue_for_task(snap, task2["id"])
                check("@mus woi mus queue routed to mus",
                      q is not None and q.get("runner") == "mus",
                      json.dumps(q))
                check("@mus woi mus reply is from mus",
                      len(agent_reply_after(snap, room["id"], "mus",
                                            "Woi")) >= 1)
            intents = get_intents(page)
            rec = next((r for r in intents
                        if r.get("intent") == "ambiguous"
                        and r.get("task_id") == (task2 or {}).get("id")), None)
            check("@mus woi mus intent recorded ambiguous/done",
                  rec is not None and rec.get("status") == "done",
                  json.dumps(rec))

            # (3) @musik is not @mus: normal unrouted task
            send_chat(page, project, room, "@musik perbaiki bug login")
            snap = wait_for(
                page, "task Perbaiki bug login created",
                lambda s: find_task(s, "Perbaiki bug login") is not None,
                timeout=60)
            task3 = find_task(snap, "Perbaiki bug login")
            check("@musik task created", task3 is not None)
            if task3:
                q = queue_for_task(snap, task3["id"])
                check("@musik queue is unrouted (not mus)",
                      q is not None and q.get("runner") is None,
                      json.dumps(q))

            # (4) bare "@mus" -> acknowledgement, no task
            before = len(get_state(page).get("tasks", []))
            send_chat(page, project, room, "@mus")
            snap = wait_for(
                page, "mus acknowledgement in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "mus", "aku di sini")) >= 1,
                timeout=60)
            check("bare @mus acknowledged by mus",
                  len(agent_reply_after(snap, room["id"], "mus",
                                        "aku di sini")) >= 1)
            check("bare @mus creates no task",
                  len(get_state(page).get("tasks", [])) == before,
                  f"tasks before={before}")

            # (5) specialist mention -> that agent assignee
            send_chat(page, project, room,
                      "@Code Agent buatkan task audit keamanan")
            snap = wait_for(
                page, "task Audit keamanan created",
                lambda s: find_task(s, "Audit keamanan") is not None,
                timeout=60)
            task5 = find_task(snap, "Audit keamanan")
            check("@Code Agent task created", task5 is not None)
            if task5:
                check("@Code Agent task assignee is Code Agent",
                      task5.get("assignee") == "Code Agent",
                      json.dumps(task5))
                q = queue_for_task(snap, task5["id"])
                check("@Code Agent task unrouted (Hermes off)",
                      q is not None and q.get("runner") is None,
                      json.dumps(q))

            # (6) @mus + specialist: specialist assignee, mus runner
            send_chat(page, project, room,
                      "@mus @Code Agent perbaiki halaman login")
            snap = wait_for(
                page, "task Perbaiki halaman login created",
                lambda s: find_task(s, "Perbaiki halaman login") is not None,
                timeout=60)
            task6 = find_task(snap, "Perbaiki halaman login")
            check("@mus @Code Agent task created", task6 is not None)
            if task6:
                check("@mus @Code Agent assignee is Code Agent",
                      task6.get("assignee") == "Code Agent",
                      json.dumps(task6))
                q = queue_for_task(snap, task6["id"])
                check("@mus @Code Agent queue routed to mus",
                      q is not None and q.get("runner") == "mus",
                      json.dumps(q))
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase B: Hermes executor on (mock) ----
        proc = start_server(with_hermes=True)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            snap = get_state(page)
            project = snap.get("projects", [])[0]
            rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
            room = rooms[0]

            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            # Phase 18: Start/Stop is a PawsSwitch now, not a button.
            page.locator(".list-row:has-text('Eksekutor Hermes') [role='switch']").click()
            page.wait_for_timeout(2000)
            status = page.evaluate(
                "async () => { const r = await fetch('/api/runner/status');"
                " return await r.json(); }")
            check("hermes executor enabled after Start",
                  status.get("hermes", {}).get("enabled") is True,
                  json.dumps(status))

            # (7) @meow ambiguous -> Meow reply, no task
            tasks_before = len(get_state(page).get("tasks", []))
            send_chat(page, project, room, "@meow lanjut kerja")
            snap = wait_for(
                page, "Meow answer in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "Meow", "belum jelas")) >= 1,
                timeout=90)
            check("@meow ambiguous gets Meow reply",
                  len(agent_reply_after(snap, room["id"], "Meow",
                                        "belum jelas")) >= 1)
            check("@meow ambiguous creates no task",
                  len(get_state(page).get("tasks", [])) == tasks_before)
            check("mock received 1 chat call after @meow",
                  len(chat_calls()) == 1, f"calls={len(chat_calls())}")

            # (8) first mention wins: @meow first -> Hermes
            send_chat(page, project, room, "@meow @mus lanjut kerja")
            snap = wait_for(
                page, "second Meow answer in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "Meow", "belum jelas")) >= 2,
                timeout=90)
            check("@meow @mus goes to Hermes (first mention wins)",
                  len(agent_reply_after(snap, room["id"], "Meow",
                                        "belum jelas")) >= 2)
            check("@meow @mus creates no task",
                  len(get_state(page).get("tasks", [])) == tasks_before)
            check("mock received 2 chat calls after @meow @mus",
                  len(chat_calls()) == 2, f"calls={len(chat_calls())}")

            # (9) first mention wins: @mus first -> mus task, no call
            send_chat(page, project, room, "@mus @meow lanjut kerja")
            snap = wait_for(
                page, "task Lanjut kerja created",
                lambda s: find_task(s, "Lanjut kerja") is not None,
                timeout=60)
            task9 = find_task(snap, "Lanjut kerja")
            check("@mus @meow creates task Lanjut kerja", task9 is not None)
            if task9:
                q = queue_for_task(snap, task9["id"])
                check("@mus @meow queue routed to mus",
                      q is not None and q.get("runner") == "mus",
                      json.dumps(q))
            check("mock got no new chat call for @mus @meow",
                  len(chat_calls()) == 2, f"calls={len(chat_calls())}")

            # (10) @mus question -> mus task, no mock call
            send_chat(page, project, room, "@mus apa itu Paws?")
            snap = wait_for(
                page, "task Apa itu Paws created",
                lambda s: find_task(s, "Apa itu Paws") is not None,
                timeout=60)
            task10 = find_task(snap, "Apa itu Paws")
            check("@mus question creates task", task10 is not None)
            if task10:
                q = queue_for_task(snap, task10["id"])
                check("@mus question queue routed to mus",
                      q is not None and q.get("runner") == "mus",
                      json.dumps(q))
            check("mock got no new chat call for @mus question",
                  len(chat_calls()) == 2, f"calls={len(chat_calls())}")
            page.screenshot(path="verify/paws-p17-room.png")

            # (11) no mention -> unchanged: Hermes answers
            send_chat(page, project, room, "oke lanjut kerja")
            snap = wait_for(
                page, "third Meow answer in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "Meow", "belum jelas")) >= 3,
                timeout=90)
            check("no-mention ambiguous still goes to Hermes",
                  len(agent_reply_after(snap, room["id"], "Meow",
                                        "belum jelas")) >= 3)
            check("no-mention ambiguous creates no task",
                  len(get_state(page).get("tasks", []))
                  == tasks_before + 2,
                  f"tasks={len(get_state(page).get('tasks', []))}")
            check("mock received 3rd chat call for no-mention",
                  len(chat_calls()) == 3, f"calls={len(chat_calls())}")

            # (12) claim enforcement on the mus-routed item (10)
            snap = get_state(page)
            task10 = find_task(snap, "Apa itu Paws")
            q10 = queue_for_task(snap, task10["id"]) if task10 else None
            check("mus-routed queue item found for claim test",
                  q10 is not None, json.dumps(q10))
            if q10:
                status_code, body = runner_claim(q10["id"], "hermes")
                check("Hermes cannot claim a mus-routed item (409)",
                      status_code == 409, f"{status_code} {json.dumps(body)}")
                snap = get_state(page)
                q10_after = queue_for_task(snap, task10["id"])
                check("item stays Queued after failed Hermes claim",
                      q10_after is not None
                      and q10_after.get("status") == "Queued",
                      json.dumps(q10_after))
                status_code, body = runner_claim(q10["id"], "mus")
                check("mus can claim its routed item (200)",
                      status_code == 200 and body.get("ok") is True,
                      f"{status_code} {json.dumps(body)}")
                if status_code == 200:
                    check("claim receipt names mus",
                          body.get("runner") == "mus", json.dumps(body))
                snap = get_state(page)
                q10_after = queue_for_task(snap, task10["id"])
                check("item Running after mus claim",
                      q10_after is not None
                      and q10_after.get("status") == "Running",
                      json.dumps(q10_after))
            browser.close()

        check("zero page errors", not page_errors, "; ".join(page_errors[:3]))
        check("zero console errors", not console_errors, "; ".join(console_errors[:3]))
    finally:
        stop(proc)
        if mock is not None:
            mock.terminate()
            try:
                mock.wait(timeout=5)
            except subprocess.TimeoutExpired:
                mock.kill()

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
