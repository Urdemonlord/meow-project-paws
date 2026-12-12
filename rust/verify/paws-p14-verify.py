"""Paws Phase 14 sandbox verification: UX chat-to-task in Room.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards, including one mid-run restart for the
persistence check). Hermes is a LOCAL MOCK
(mock-hermes-p14.py on 127.0.0.1:8898), never the real Hermes
at 127.0.0.1:8642, and the key is fake, never the real
API_SERVER_KEY. No network beyond 127.0.0.1.

  Phase A (Hermes executor off): Room messages typed by Arya
    in the UI composer:
    (1) "buatkan task perbaiki landing Kirana besok" -> task on
        the Board with due tomorrow + mus reply in Room naming
        title + task id + queue item (Otomatis).
    (2) "buatkan yang itu dong" -> mus clarification in Room,
        NO new task.
    (3) "hai" -> mus greeting + offer, NO new task.
    (4) "@Code Agent buatkan task perbaiki bug login" -> task
        with assignee Code Agent.
    (5) an agent message ("mus" via /api/state) with a task
        command -> NOTHING (no task, no reply).
    (6) "buatkan task kirim email ke klien besok" -> task in
        Review + Pending Persetujuan, NO queue item.
  Phase B (Hermes executor on, mock): the same Room, via the
    Settings Start button:
    (7) "apa itu Paws?" -> Meow reply from the mock, NO task.
    (8) "yang itu, halaman Kirana" -> mock answers TASK: ->
        task "Rapikan halaman Kirana" created, Meow reply naming
        it, queue routed to Hermes.
  Phase C (restart): intents + tasks survive; sending the
    scenario (1) text again as a NEW message creates a second
    task (dedupe is per message id, not per text).

Checks: setup/login, task/queue/reply/approval effects in the
snapshot, /api/chat/intents records, mock receipts, restart
persistence, zero page/console errors.
"""
import datetime
import json
import os
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

# The sandbox Playwright cache holds chromium_headless_shell-1248,
# while the installed playwright package expects 1255. Point the
# launcher at the cached shell explicitly (env override allowed).
CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/ms-playwright/chromium_headless_shell-1248"
    "/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8186"
DB = "/tmp/paws_p14_verify.db"
PASSWORD = "verify-p14-fake-password"
RUNNER_TOKEN = "test-runner-token-p14"
FAKE_HERMES_KEY = "fake-hermes-key-1234567890"
MOCK_PORT = 8898
MOCK_URL = f"http://127.0.0.1:{MOCK_PORT}"
CALLS_FILE = "/tmp/p14_mock_calls.jsonl"
results = []
page_errors = []
console_errors = []

MONTHS_ID = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun",
             "Jul", "Agu", "Sep", "Okt", "Nov", "Des"]


def due_tomorrow():
    d = datetime.date.today() + datetime.timedelta(days=1)
    return f"{d.day} {MONTHS_ID[d.month - 1]} {d.year}"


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
    env["PAWS_PORT"] = "8186"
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
        stdout=open("/tmp/paws_p14_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8186), "paws-server did not listen"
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


def find_tasks(snap, title):
    return [t for t in snap.get("tasks", []) if t.get("title") == title]


def queue_for_task(snap, task_id):
    return next((q for q in snap.get("queue_items", []) if q.get("task_id") == task_id), None)


def room_messages(snap, room_id):
    return [m for m in snap.get("messages", []) if m.get("room_id") == room_id]


def mock_calls():
    if not os.path.exists(CALLS_FILE):
        return []
    with open(CALLS_FILE) as f:
        return [json.loads(line) for line in f if line.strip()]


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
            stdout=open("/tmp/p14_mock.log", "ab"),
            stderr=subprocess.STDOUT,
        )
        assert wait_port(MOCK_PORT), "mock Hermes did not listen"
        check("mock Hermes p14 listens on loopback", True)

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

            # (1) clear task command with due tomorrow
            expected_due = due_tomorrow()
            send_chat(page, project, room,
                      "buatkan task perbaiki landing Kirana besok")
            snap = wait_for(
                page, "task Perbaiki landing Kirana created",
                lambda s: find_task(s, "Perbaiki landing Kirana") is not None,
                timeout=60)
            task = find_task(snap, "Perbaiki landing Kirana")
            check("task created from chat", task is not None, json.dumps(task))
            if task:
                check("task due is tomorrow",
                      task.get("due") == expected_due,
                      f"due={task.get('due')} expected={expected_due}")
                check("task assignee defaults to Task Agent",
                      task.get("assignee") == "Task Agent", json.dumps(task))
                check("task linked to the room",
                      task.get("related_room") == room["id"], json.dumps(task))
                q = queue_for_task(snap, task["id"])
                check("queue item linked to task",
                      q is not None, json.dumps(q))
                if q:
                    check("queue item unrouted (Otomatis, Hermes off)",
                          q.get("runner") is None, json.dumps(q))
            snap = wait_for(
                page, "mus reply in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "mus", "Perbaiki landing Kirana")) == 1,
                timeout=60)
            replies = agent_reply_after(snap, room["id"], "mus",
                                        "Perbaiki landing Kirana")
            check("mus reply names the task title", len(replies) == 1,
                  json.dumps([m.get("text") for m in replies]))
            if replies and task:
                check("mus reply names the task id",
                      task["id"] in replies[0].get("text", ""),
                      replies[0].get("text", ""))
            intents = get_intents(page)
            rec = next((r for r in intents
                        if r.get("intent") == "create_task"
                        and r.get("task_id") == (task or {}).get("id")), None)
            check("chat intent recorded done/create_task",
                  rec is not None and rec.get("status") == "done",
                  json.dumps(rec))
            page.screenshot(path="verify/paws-p14-room-task.png")

            # Board shows the task.
            page.goto(BASE + f"/project/{project['id']}/board",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("Board shows the chat-created task",
                  "Perbaiki landing Kirana" in body, body[:500])
            page.screenshot(path="verify/paws-p14-board.png")

            # (2) ambiguous -> clarification, no task
            before = len(get_state(page).get("tasks", []))
            send_chat(page, project, room, "buatkan yang itu dong")
            snap = wait_for(
                page, "mus clarification in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "mus", "Belum nangkep")) >= 1,
                timeout=60)
            check("ambiguous message gets clarification",
                  len(agent_reply_after(snap, room["id"], "mus",
                                        "Belum nangkep")) >= 1)
            check("ambiguous message creates no task",
                  len(get_state(page).get("tasks", [])) == before,
                  f"tasks before={before}")

            # (3) greeting -> greeting, no task
            send_chat(page, project, room, "hai")
            snap = wait_for(
                page, "mus greeting in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "mus", "Hai Arya")) >= 1,
                timeout=60)
            check("hai gets greeting + offer, no task",
                  len(get_state(page).get("tasks", [])) == before
                  and len(agent_reply_after(snap, room["id"], "mus",
                                            "Hai Arya")) >= 1)

            # (4) @mention agent -> that agent assignee
            send_chat(page, project, room,
                      "@Code Agent buatkan task perbaiki bug login")
            snap = wait_for(
                page, "task Perbaiki bug login created",
                lambda s: find_task(s, "Perbaiki bug login") is not None,
                timeout=60)
            task2 = find_task(snap, "Perbaiki bug login")
            check("@Code Agent task created", task2 is not None)
            if task2:
                check("@Code Agent task assignee is Code Agent",
                      task2.get("assignee") == "Code Agent",
                      json.dumps(task2))

            # (5) agent message never triggers
            snap = get_state(page)
            tasks_before = len(snap.get("tasks", []))
            msgs_before = len(room_messages(snap, room["id"]))
            injected = dict(snap)
            injected["messages"] = list(snap.get("messages", [])) + [{
                "id": "m999", "room_id": room["id"], "sender": "mus",
                "sender_color": "#0B7285", "is_agent": True,
                "text": "buatkan task palsu dari agent", "time": "baru saja",
                "reply_to": None, "pinned": False, "saved": False,
            }]
            page.evaluate(
                """async (snap) => {
                    const r = await fetch('/api/state', {method: 'POST',
                        headers: {'Content-Type': 'application/json'},
                        body: JSON.stringify(snap)});
                    return r.status;
                }""",
                injected)
            time.sleep(6)
            snap = get_state(page)
            check("agent message creates no task",
                  len(snap.get("tasks", [])) == tasks_before)
            check("agent message gets no reply",
                  len(room_messages(snap, room["id"])) == msgs_before + 1,
                  f"messages {msgs_before} -> {len(room_messages(snap, room['id']))}")

            # (6) sensitive action -> Review + approval, no queue
            send_chat(page, project, room,
                      "buatkan task kirim email ke klien besok")
            snap = wait_for(
                page, "sensitive task created",
                lambda s: find_task(s, "Kirim email ke klien") is not None,
                timeout=60)
            task3 = find_task(snap, "Kirim email ke klien")
            check("sensitive task created", task3 is not None)
            if task3:
                check("sensitive task is Review",
                      task3.get("status") == "Review", json.dumps(task3))
                check("sensitive task has no queue item",
                      queue_for_task(snap, task3["id"]) is None)
                ap = next((a for a in snap.get("approvals", [])
                           if a.get("id") == f"ap-chat-{task3['id']}"
                           or "Kirim email ke klien" in a.get("title", "")), None)
                check("sensitive task has Pending approval",
                      ap is not None and ap.get("status") == "Pending",
                      json.dumps(ap))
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

            # (7) general question -> Meow plain answer, no task
            tasks_before = len(get_state(page).get("tasks", []))
            calls_before = len(mock_calls())
            send_chat(page, project, room, "apa itu Paws?")
            snap = wait_for(
                page, "Meow answer in Room",
                lambda s: len(agent_reply_after(
                    s, room["id"], "Meow", "belum jelas")) >= 1,
                timeout=90)
            check("Hermes question gets Meow reply",
                  len(agent_reply_after(snap, room["id"], "Meow",
                                        "belum jelas")) >= 1)
            check("Hermes question creates no task",
                  len(get_state(page).get("tasks", [])) == tasks_before)
            calls = mock_calls()[calls_before:]
            # Only interpretation calls (user content carries
            # "Pesan Arya:"): the Hermes executor may also run a
            # queued task through the same endpoint, which is a
            # different call and must not be counted here.
            def _user_text(call):
                for m in call.get("body", {}).get("messages", []):
                    if m.get("role") == "user":
                        return m.get("content", "")
                return ""
            chat_calls = [c for c in calls
                          if c.get("path") == "/v1/chat/completions"
                          and "Pesan Arya:" in _user_text(c)]
            check("mock Hermes received the chat call",
                  len(chat_calls) == 1, json.dumps(calls))
            if chat_calls:
                prompt_text = json.dumps(chat_calls[0].get("body", {}))
                check("chat prompt carries the Room message",
                      "apa itu Paws?" in prompt_text, prompt_text[:400])

            # (8) ambiguous with TASK: answer -> task created
            send_chat(page, project, room, "yang itu, halaman Kirana")
            snap = wait_for(
                page, "task Rapikan halaman Kirana created",
                lambda s: find_task(s, "Rapikan halaman Kirana") is not None,
                timeout=90)
            task4 = find_task(snap, "Rapikan halaman Kirana")
            check("Hermes TASK answer creates the task",
                  task4 is not None, json.dumps(task4))
            if task4:
                q = queue_for_task(snap, task4["id"])
                check("Hermes task queue routed to Hermes",
                      q is not None and q.get("runner") == "hermes",
                      json.dumps(q))
                replies = agent_reply_after(snap, room["id"], "Meow",
                                            "Rapikan halaman Kirana")
                check("Meow reply names the Hermes task",
                      len(replies) == 1,
                      json.dumps([m.get("text") for m in replies]))
            page.goto(room_url(project, room), wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.screenshot(path="verify/paws-p14-room-hermes.png")
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase C: restart, intents + tasks survive ----
        proc = start_server(with_hermes=False)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            snap = get_state(page)
            check("task survives restart",
                  find_task(snap, "Perbaiki landing Kirana") is not None)
            check("chat intents survive restart",
                  len(snap.get("chat_intents", [])) >= 6,
                  f"intents={len(snap.get('chat_intents', []))}")
            # Same text again as a NEW message -> a second task
            # (dedupe is per message id, not per text).
            project = snap.get("projects", [])[0]
            rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
            room = rooms[0]
            send_chat(page, project, room,
                      "buatkan task perbaiki landing Kirana besok")
            snap = wait_for(
                page, "second task with same text created",
                lambda s: len(find_tasks(s, "Perbaiki landing Kirana")) == 2,
                timeout=60)
            check("same text as new message creates a second task",
                  len(find_tasks(snap, "Perbaiki landing Kirana")) == 2)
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
