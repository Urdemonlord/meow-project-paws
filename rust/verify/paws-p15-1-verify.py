"""Paws Phase 15.1 sandbox verification: Tasks page + Channel 1:1.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards). No Hermes, no Telegram, no network
beyond 127.0.0.1. Nothing touches the live server or live DB.

Checks:
  Tasks: nav item; headline + composer on a fresh DB; three
    groups with live counts and honest empty states; composer
    delegates a task (Menunggu grows, queue item Queued in
    state); a second task to another agent; a Running progress
    card lands in Sedang jalan with "0 dari 3 langkah"; a
    sensitive chat task lands in Butuh kamu (approval Pending +
    task Review) with a Tinjau link.
  Channel: /channel/task-agent creates room channel-task-agent
    in state; roster of 6 agents; composer; "hai" gets exactly
    one mus reply in the channel; a chat-to-task command in the
    channel creates a task due tomorrow; channel messages do not
    leak into the project room.
  Links: profile "Buka channel 1:1", Directory "Channel 1:1"
    buttons, Room "Inbox agent" rows link to /channel/<id>.
  Setup/login, zero page/console errors.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/ms-playwright/chromium_headless_shell-1248"
    "/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8189"
DB = "/tmp/paws_p15_1_verify.db"
PASSWORD = "verify-fake-pw-15-1"
RUNNER_TOKEN = "verify-fake-runner-token-15-1"
results = []
page_errors = []
console_errors = []

MONTHS_ID = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun",
             "Jul", "Agu", "Sep", "Okt", "Nov", "Des"]


def due_tomorrow():
    # Was a hardcoded "25 Nov 2026" (written 24 Nov); compute it
    # so the script does not go stale the next day.
    import datetime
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


def start_server():
    env = dict(os.environ)
    env["PAWS_PORT"] = "8189"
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
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p15_1_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8189), "paws-server did not listen"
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


def runner_post(page, path, payload):
    return page.evaluate(
        """async ([path, payload]) => {
            const r = await fetch(path, {method: 'POST',
                headers: {'Content-Type': 'application/json',
                          'Authorization': 'Bearer """ + RUNNER_TOKEN + """'},
                body: JSON.stringify(payload)});
            return {status: r.status, body: await r.json()};
        }""",
        [path, payload],
    )


def text(page):
    return page.inner_text("body")


def count(page, selector):
    return page.locator(selector).count()


def setup_once(page):
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    check("setup page shown", "Buat kata sandi founder" in body)
    page.fill("input[placeholder='Kata sandi']", PASSWORD)
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = text(page)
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
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    page.click("button:has-text('Room baru')")
    page.wait_for_timeout(1500)
    snap = get_state(page)
    project = snap.get("projects", [])[0]
    rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
    check("room created via Dashboard", len(rooms) == 1, json.dumps(rooms))
    return project, rooms[0]


def main():
    if os.path.exists(DB):
        os.remove(DB)
    proc = None
    try:
        proc = start_server()
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            context = browser.new_context(viewport={"width": 1280, "height": 800})
            page = context.new_page()
            page.on("pageerror", lambda e: page_errors.append(str(e)))

            def on_console(msg):
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)

            # ---- Tasks: nav + empty state ----
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("sidebar: Tasks nav present",
                  count(page, ".sidebar-nav a[href='/tasks']") >= 1)
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("tasks: headline", "Serahkan kerjanya." in body
                  and "Kembali untuk jawabannya." in body)
            check("tasks: composer present",
                  count(page, "input[placeholder='Mau dikerjakan apa?']") == 1)
            check("tasks: Serahkan button",
                  count(page, "button:has-text('Serahkan')") == 1)
            check("tasks: empty groups honest",
                  "Semua sudah diputuskan, tidak ada yang menunggu." in body
                  and "Tidak ada yang sedang berjalan saat ini." in body
                  and "Tidak ada yang menunggu giliran saat ini." in body)
            check("tasks: empty counts 0",
                  "Butuh kamu · 0" in body and "Sedang jalan · 0" in body
                  and "Menunggu · 0" in body)
            check("tasks: 3 group cards", count(page, ".tasks-grid .card") == 3)
            page.screenshot(path="verify/paws-p15-1-tasks-empty.png")

            # ---- Tasks: composer delegates (Task Agent, default) ----
            page.fill("input[placeholder='Mau dikerjakan apa?']",
                      "Perbaiki landing Kirana")
            page.click("button:has-text('Serahkan')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("tasks: composer done notice",
                  "Perbaiki landing Kirana" in body and "Lihat di Board" in body)
            check("tasks: Menunggu grows to 1", "Menunggu · 1" in body)
            snap = get_state(page)
            queued = [q for q in snap.get("queue_items", [])
                      if q.get("title") == "Perbaiki landing Kirana"]
            check("tasks: queue item Queued in state",
                  len(queued) == 1 and queued[0].get("status") == "Queued",
                  json.dumps(queued))
            check("tasks: task created in state",
                  any(t.get("title") == "Perbaiki landing Kirana"
                      for t in snap.get("tasks", [])))

            # ---- Tasks: second task to Research Agent ----
            page.fill("input[placeholder='Mau dikerjakan apa?']",
                      "Riset stack frontend Rust")
            page.click("button:has-text('Research Agent')")
            page.wait_for_timeout(400)
            page.click("button:has-text('Serahkan')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("tasks: Menunggu grows to 2", "Menunggu · 2" in body)
            snap = get_state(page)
            check("tasks: second queue item routed to Research Agent",
                  any(q.get("title") == "Riset stack frontend Rust"
                      and q.get("agent") == "Research Agent"
                      for q in snap.get("queue_items", [])))

            # ---- Tasks: Sedang jalan via a Running progress card ----
            # Phase 20: the "Buat kartu progres (simulasi run)"
            # button is gone from the UI. A real claim through the
            # Runner API creates the same Running progress card
            # (3 steps, first In Progress), which is what the
            # Tasks page shows under "Sedang jalan". The claim only
            # builds the card when the task's project has a room,
            # so the room is created first (as the original script
            # did before the progress-card section).
            project, room = ensure_room(page)
            snap = get_state(page)
            queued = next((q for q in snap.get("queue_items", [])
                           if q.get("title") == "Perbaiki landing Kirana"), None)
            assert queued is not None, "queue item missing"
            claim = runner_post(page, "/api/runner/claim",
                                {"queue_id": queued["id"], "runner": "mus"})
            check("mus claim succeeds",
                  claim["status"] == 200, json.dumps(claim))
            page.wait_for_timeout(1200)
            snap = get_state(page)
            running_cards = [c for c in snap.get("progress_cards", [])
                             if c.get("state") == "Running"]
            check("tasks: progress card Running in state",
                  len(running_cards) == 1, json.dumps(running_cards))
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            # Phase 20: a real claim moves the queue item to
            # Running too, so "Sedang jalan" shows TWO rows for
            # the same work (the Running queue item + the Running
            # card). The old sim button only made the card, so
            # the count was 1. The card row is what this check is
            # about ("0 dari 3 langkah" + "Lihat progres").
            check("tasks: Sedang jalan shows progress card",
                  "Sedang jalan · 2" in body and "0 dari 3 langkah" in body
                  and "Lihat progres" in body)

            # ---- Tasks: Butuh kamu via a sensitive chat task ----
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Tulis pesan...']",
                      "buatkan task kirim email ke klien besok")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(6000)
            snap = get_state(page)
            approvals = [a for a in snap.get("approvals", [])
                         if a.get("status") == "Pending"]
            review_tasks = [t for t in snap.get("tasks", [])
                            if t.get("status") == "Review"]
            check("tasks: sensitive chat creates Pending approval",
                  len(approvals) >= 1, json.dumps(approvals))
            check("tasks: sensitive chat creates Review task",
                  len(review_tasks) == 1, json.dumps(review_tasks))
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("tasks: Butuh kamu shows approval + review task",
                  "Butuh kamu · 2" in body, body[:400])
            check("tasks: Tinjau action present",
                  count(page, "a:has-text('Tinjau')") >= 1)
            page.screenshot(path="verify/paws-p15-1-tasks-filled.png")

            # ---- Channel: room created, roster, composer ----
            page.goto(BASE + "/channel/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("channel: header", "Channel — Task Agent" in body)
            check("channel: roster 6 agents",
                  all(a in body for a in ["Task Agent", "Research Agent",
                                          "Code Agent", "Knowledge Agent",
                                          "Project Manager Agent", "QA Agent"]))
            check("channel: composer present",
                  count(page, "input[placeholder='Ketik pesan untuk Task Agent...']") == 1)
            check("channel: empty state honest",
                  "Belum ada pesan di channel ini." in body)
            snap = get_state(page)
            channel_rooms = [r for r in snap.get("rooms", [])
                             if r.get("id") == "channel-task-agent"]
            check("channel: room channel-task-agent in state",
                  len(channel_rooms) == 1, json.dumps(channel_rooms))
            room_before = [m for m in snap.get("messages", [])
                           if m.get("room_id") == room["id"]]
            check("channel: no messages leak check baseline",
                  len(room_before) >= 1, f"room msgs={len(room_before)}")

            # ---- Channel: "hai" gets exactly one mus reply ----
            page.fill("input[placeholder='Ketik pesan untuk Task Agent...']", "hai")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(6000)
            snap = get_state(page)
            ch_msgs = [m for m in snap.get("messages", [])
                       if m.get("room_id") == "channel-task-agent"]
            mus = [m for m in ch_msgs if m.get("sender") == "mus"]
            check("channel: exactly one mus reply to hai",
                  len(mus) == 1, f"got {len(mus)}: {json.dumps(ch_msgs)}")
            check("channel: Arya message recorded",
                  any(m.get("sender") == "Arya" and m.get("text") == "hai"
                      for m in ch_msgs))

            # ---- Channel: chat-to-task creates a task ----
            page.fill("input[placeholder='Ketik pesan untuk Task Agent...']",
                      "buatkan task rapikan halaman Kirana besok")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(6000)
            snap = get_state(page)
            tasks = [t for t in snap.get("tasks", [])
                     if "rapikan halaman kirana" in t.get("title", "").lower()]
            check("channel: chat creates task", len(tasks) == 1, json.dumps(tasks))
            if tasks:
                check("channel: task due tomorrow",
                      tasks[0].get("due") == due_tomorrow(),
                      str(tasks[0].get("due")))
            ch_msgs = [m for m in snap.get("messages", [])
                       if m.get("room_id") == "channel-task-agent"]
            mus = [m for m in ch_msgs if m.get("sender") == "mus"]
            check("channel: exactly two mus replies total",
                  len(mus) == 2, f"got {len(mus)}")
            room_after = [m for m in snap.get("messages", [])
                          if m.get("room_id") == room["id"]]
            check("channel: no leak into project room",
                  len(room_after) == len(room_before),
                  f"before={len(room_before)} after={len(room_after)}")
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            # Phase 20: the real claim moved q1 Queued -> Running,
            # so Menunggu holds q2 + the channel task's queue item
            # (2), not 3 as in the sim-button flow where q1 stayed
            # Queued.
            check("tasks: Menunggu grows to 2 after channel task",
                  "Menunggu · 2" in text(page))
            page.goto(BASE + "/channel/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.screenshot(path="verify/paws-p15-1-channel.png")

            # ---- Links into the channel ----
            page.goto(BASE + "/agents/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("profile: Buka channel 1:1 button",
                  count(page, "a:has-text('Buka channel 1:1')") == 1)
            page.click("a:has-text('Buka channel 1:1')")
            page.wait_for_timeout(1200)
            check("profile: channel link lands on channel",
                  "/channel/task-agent" in page.url, page.url)
            page.goto(BASE + "/agents", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("directory: 6 Channel 1:1 buttons",
                  count(page, "a:has-text('Channel 1:1')") == 6,
                  f"got {count(page, 'a:has-text(\"Channel 1:1\")')}")
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("room: Inbox agent rows link to channels",
                  count(page, "a[href^='/channel/']") >= 6,
                  f"got {count(page, 'a[href^=\"/channel/\"]')}")
            page.goto(BASE + "/channel/no-such-agent", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("channel: unknown agent page",
                  "Channel tidak ditemukan" in text(page))

            check("zero page errors", len(page_errors) == 0, "; ".join(page_errors[:3]))
            check("zero console errors", len(console_errors) == 0,
                  "; ".join(console_errors[:3]))
            browser.close()
    finally:
        stop(proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} passed, "
          f"{len(failed)} failed")
    if failed:
        for name, _, detail in failed:
            print("FAILED:", name, detail)
        sys.exit(1)


if __name__ == "__main__":
    main()
