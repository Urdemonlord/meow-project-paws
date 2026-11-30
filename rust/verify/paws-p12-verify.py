"""Paws Phase 12 (A21) sandbox verification: Telegram adapter.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards, including one mid-run restart for the
offset/relay persistence check). Telegram is a LOCAL MOCK
(mock-telegram.py on 127.0.0.1:8899), never api.telegram.org,
and the token is the fake "000000000:FAKE..." string, never the
real bot token. No network beyond 127.0.0.1.

  Phase A (no token): Settings shows Telegram "Belum
    dikonfigurasi" + the handover warning; /api/telegram/status
    answers configured:false.
  Phase B (fake token + mock): the watcher long-polls the mock,
    the allowed DM (7890561449) becomes room "Telegram:
    haryaafendi" with the inbound message, the stranger chat
    (999888777) gets no room and is counted denied, the status
    endpoint answers configured:true with the cached bot
    username, a reply Arya writes in the room is relayed back
    to the mock via sendMessage, and after a restart nothing is
    processed or sent twice.

Checks: setup/login, Settings rows + warning, status endpoint
in both phases, room render + sender mark, outbound relay
captured by the mock, no duplicates after restart, zero
page/console errors.
"""
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8184"
DB = "/tmp/paws_p12_verify.db"
PASSWORD = "verifikasi-p12-aman"
FAKE_TOKEN = "000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE"
MOCK_PORT = 8899
MOCK_URL = f"http://127.0.0.1:{MOCK_PORT}"
SENT_FILE = "/tmp/p12_mock_sent.jsonl"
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


def start_server(with_token):
    env = dict(os.environ)
    env["PAWS_PORT"] = "8184"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_TELEGRAM_POLL_SECS"] = "5"
    env.pop("PAWS_TELEGRAM_BOT_TOKEN", None)
    env.pop("PAWS_TELEGRAM_API_BASE", None)
    env.pop("IRIS_MAILBOX_ID", None)
    env.pop("SEBARIN_API_KEY", None)
    if with_token:
        env["PAWS_TELEGRAM_BOT_TOKEN"] = FAKE_TOKEN
        env["PAWS_TELEGRAM_API_BASE"] = MOCK_URL
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p12_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8184), "paws-server did not listen"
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


def get_telegram_status(page):
    return page.evaluate(
        "async () => { const r = await fetch('/api/telegram/status'); return await r.json(); }"
    )


def wait_for(page, desc, fn, timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(2)
    raise AssertionError(f"timeout waiting for {desc}")


def telegram_room(snap):
    projects = [p for p in snap.get("projects", []) if p.get("name") == "Telegram"]
    if not projects:
        return None, None
    rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == projects[0]["id"]]
    room = next((r for r in rooms if r.get("name") == "Telegram: haryaafendi"), None)
    return projects[0], room


def sent_messages():
    if not os.path.exists(SENT_FILE):
        return []
    with open(SENT_FILE) as f:
        return [json.loads(line) for line in f if line.strip()]


def login_if_needed(page):
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    if "Masuk" in body and page.locator("input[placeholder='Kata sandi']").count() > 0:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
    return page.inner_text("body")


def main():
    if os.path.exists(DB):
        os.remove(DB)
    if os.path.exists(SENT_FILE):
        os.remove(SENT_FILE)
    mock = None
    proc = None
    try:
        mock = subprocess.Popen(
            [sys.executable, "verify/mock-telegram.py", str(MOCK_PORT)],
            env={**os.environ,
                 "MOCK_TELEGRAM_TOKEN": FAKE_TOKEN,
                 "MOCK_TELEGRAM_SENT": SENT_FILE},
            stdout=open("/tmp/p12_mock.log", "ab"),
            stderr=subprocess.STDOUT,
        )
        assert wait_port(MOCK_PORT), "mock Telegram did not listen"
        check("mock Telegram listens on loopback", True)

        # ---- Phase A: no token ----
        proc = start_server(with_token=False)
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))

            def on_console(msg):
                if msg.type == "error" and "503" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)

            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("setup page shown", "Buat kata sandi founder" in body)
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("setup logs in to shell", "Dashboard" in body or "Selamat" in body)
            check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")

            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("Settings shows Telegram row", "Telegram (@aleistermbot)" in body, body[:400])
            check("Settings shows Belum dikonfigurasi for Telegram",
                  "Belum dikonfigurasi" in body)
            check("Settings shows handover warning",
                  "hanya boleh satu consumer" in body)
            check("Settings shows same-bot note",
                  "Bot yang sama dengan Hermes" in body)
            status = get_telegram_status(page)
            check("status unconfigured without token",
                  status.get("configured") is False, json.dumps(status))
            check("status reports no bot username without token",
                  status.get("bot_username") is None)
            page.screenshot(path="verify/paws-p12-settings-no-token.png")
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase B: fake token + mock Telegram ----
        proc = start_server(with_token=True)
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)

            snap = wait_for(
                page, "Telegram room from mock update",
                lambda s: telegram_room(s)[1] is not None, timeout=90)
            project, room = telegram_room(snap)
            check("Telegram project created", project is not None)
            check("room Telegram: haryaafendi created", room is not None, json.dumps(room))
            messages = [m for m in snap.get("messages", []) if m.get("room_id") == room["id"]]
            check("inbound message recorded in room", len(messages) == 1, json.dumps(messages))
            if messages:
                check("inbound sender marked as Telegram",
                      messages[0].get("sender") == "haryaafendi (Telegram)",
                      messages[0].get("sender", ""))
                check("inbound text kept verbatim",
                      messages[0].get("text") == "Halo dari Telegram, ini pesan diskusi simulasi.")
            # The stranger's message must NOT create a room.
            rooms = [r.get("name") for r in snap.get("rooms", [])]
            check("stranger chat gets no room",
                  not any("spammer" in (r or "") for r in rooms), ", ".join(rooms))

            status = get_telegram_status(page)
            check("status configured with fake token",
                  status.get("configured") is True, json.dumps(status))
            check("status caches bot username from mock getMe",
                  status.get("bot_username") == "aleistermbot", json.dumps(status))
            check("status reachable after mock poll",
                  status.get("reachable") is True, json.dumps(status))
            check("status counts 1 linked chat",
                  status.get("linked_chats") == 1, json.dumps(status))
            check("status counts 1 denied chat",
                  status.get("denied_chats") == 1, json.dumps(status))
            check("status last_update_id past the batch",
                  (status.get("last_update_id") or 0) >= 103, json.dumps(status))
            check("status never leaks the token",
                  FAKE_TOKEN not in json.dumps(status))

            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("room page shows inbound message",
                  "Halo dari Telegram, ini pesan diskusi simulasi." in body)
            check("room page shows Telegram sender mark",
                  "haryaafendi (Telegram)" in body)
            page.screenshot(path="verify/paws-p12-room-telegram.png")

            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("Settings shows Telegram Terhubung with mock",
                  "Terhubung" in body)
            check("Settings shows linked chat count",
                  "Chat terhubung: 1" in body)
            page.screenshot(path="verify/paws-p12-settings-telegram.png")

            # Reply in the room; the watcher must relay it to the
            # mock via sendMessage (and only that message).
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Tulis pesan...']",
                      "Siap, diskusi lanjut di sini.")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(1500)
            deadline = time.time() + 60
            relayed = []
            while time.time() < deadline:
                relayed = [s for s in sent_messages()
                           if s.get("text") == "Siap, diskusi lanjut di sini."]
                if relayed:
                    break
                time.sleep(2)
            check("Arya reply relayed to Telegram via mock",
                  len(relayed) == 1, json.dumps(sent_messages()))
            check("relay went to the allowed DM chat",
                  bool(relayed) and relayed[0].get("chat_id") == 7890561449,
                  json.dumps(relayed))
            check("inbound message was NOT sent back",
                  not any(s.get("text", "").startswith("Halo dari Telegram")
                          for s in sent_messages()))
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase C: restart, nothing processed or sent twice ----
        proc = start_server(with_token=True)
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            snap = wait_for(
                page, "room survives restart",
                lambda s: telegram_room(s)[1] is not None, timeout=60)
            _, room = telegram_room(snap)
            messages = [m for m in snap.get("messages", []) if m.get("room_id") == room["id"]]
            check("no duplicate inbound after restart",
                  len(messages) == 2,  # 1 inbound + 1 Arya reply
                  json.dumps([m.get("text") for m in messages]))
            status = get_telegram_status(page)
            check("offset survives restart",
                  (status.get("last_update_id") or 0) >= 103, json.dumps(status))
            check("link survives restart",
                  status.get("linked_chats") == 1, json.dumps(status))
            time.sleep(12)  # two poll cycles: the relay must stay quiet
            check("no duplicate relay after restart",
                  len(sent_messages()) == 1, json.dumps(sent_messages()))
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
