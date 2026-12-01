"""Paws Phase 14.1 sandbox verification: reply-loop fix.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards). No Hermes, no Telegram, no network
beyond 127.0.0.1. Nothing touches the live server or live DB.

The live bug (24 Nov 2026): a tab running the pre-Phase-14
build pushed a whole snapshot without `chat_intents`; the
server replaced the stored snapshot with it, the dedupe record
vanished, and the chat watcher answered the same message again
on the next tick. 22 duplicate replies in the live Room
(greeting 10x, clarification 9x, answer 3x); the loop stopped
only when the tab went to background.

Checks:
  (1) "hai" gets exactly one mus greeting reply + one intent.
  (2) An old-build push (no `snapshot_version`, no
      `chat_intents`, reply message removed, counters rewound)
      is refused with 409 and writes nothing: intent + reply
      still there afterwards.
  (3) A same-version stale push with `chat_intents` /
      `queue_items` / runner collections emptied is accepted
      (200) but the merge restores the server records.
  (4) After both stale pushes, several watcher ticks pass with
      still exactly one reply per message: no second task, no
      second reply.
  (5) Two tabs (new build + simulated old build): the old
      tab's push is 409, the new tab still shows one reply
      each after a reload, and no duplicate appears.
  (6) Runner merge: a claimed queue item survives a stale
      push that empties `runner_claims` / `progress_cards`.
Checks: setup/login, snapshot + /api/chat/intents effects,
zero page/console errors (409 responses are expected here
and filtered out of the console-error count, like 401/403).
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

BASE = "http://127.0.0.1:8187"
DB = "/tmp/paws_p14_1_verify.db"
PASSWORD = "test-founder-password-14-1"
RUNNER_TOKEN = "test-runner-token-14-1-00000000000000000000000000"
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


def start_server():
    env = dict(os.environ)
    env["PAWS_PORT"] = "8187"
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
        stdout=open("/tmp/paws_p14_1_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8187), "paws-server did not listen"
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


def post_state(page, snap):
    return page.evaluate(
        """async (snap) => {
            const r = await fetch('/api/state', {method: 'POST',
                headers: {'Content-Type': 'application/json'},
                body: JSON.stringify(snap)});
            const text = await r.text();
            let body;
            try { body = JSON.parse(text); } catch (e) { body = {raw: text}; }
            return {status: r.status, body: body};
        }""",
        snap)


def wait_for(page, desc, fn, timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(1)
    raise AssertionError(f"timeout waiting for {desc}")


def room_messages(snap, room_id):
    return [m for m in snap.get("messages", []) if m.get("room_id") == room_id]


def agent_replies(snap, room_id, sender, needle):
    return [m for m in room_messages(snap, room_id)
            if m.get("sender") == sender and needle in m.get("text", "")]


def setup_once(page):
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


def room_url(project, room):
    return BASE + f"/project/{project['id']}/room/{room['id']}"


def send_chat(page, project, room, text):
    page.goto(room_url(project, room), wait_until="networkidle")
    page.wait_for_timeout(1000)
    page.fill("input[placeholder='Tulis pesan...']", text)
    page.click("button:has-text('Kirim')")
    page.wait_for_timeout(800)


def main():
    if os.path.exists(DB):
        os.remove(DB)
    proc = None
    try:
        proc = start_server()
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            # One explicit context: both tabs share the session
            # cookie, the way two real tabs do.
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
            project, room = ensure_room(page)
            snap = get_state(page)
            # Phase 19 bumped SNAPSHOT_VERSION 1 -> 2 (field-wise
            # routine merge); the current build must carry 2.
            check("snapshot carries version 2",
                  snap.get("snapshot_version") == 2,
                  f"snapshot_version={snap.get('snapshot_version')}")

            # (1) "hai" -> exactly one greeting reply + one intent.
            send_chat(page, project, room, "hai")
            snap = wait_for(
                page, "mus greeting in Room",
                lambda s: len(agent_replies(
                    s, room["id"], "mus", "Hai Arya")) == 1,
                timeout=60)
            check("hai gets exactly one greeting reply",
                  len(agent_replies(snap, room["id"], "mus", "Hai Arya")) == 1)
            intents = get_intents(page)
            check("one greeting intent recorded",
                  len([r for r in intents if r.get("intent") == "greeting"]) == 1,
                  json.dumps(intents))
            reply_id = agent_replies(
                snap, room["id"], "mus", "Hai Arya")[0]["id"]

            # (2) Old-build push: no snapshot_version, no
            # chat_intents, reply removed, counters rewound.
            # Must be 409 and must write nothing.
            snap = get_state(page)
            old = dict(snap)
            old.pop("snapshot_version", None)
            old["chat_intents"] = []
            old["messages"] = [m for m in snap.get("messages", [])
                               if m.get("id") != reply_id]
            old["next_message_num"] = 4
            res = post_state(page, old)
            check("old-build push refused with 409",
                  res["status"] == 409, json.dumps(res))
            check("409 body names the stale snapshot",
                  res.get("body", {}).get("stale_snapshot") is True,
                  json.dumps(res.get("body")))
            snap = get_state(page)
            check("409 wrote nothing: intent still there",
                  len([r for r in snap.get("chat_intents", [])
                       if r.get("intent") == "greeting"]) == 1,
                  json.dumps(snap.get("chat_intents")))
            check("409 wrote nothing: reply still there",
                  any(m.get("id") == reply_id
                      for m in room_messages(snap, room["id"])),
                  f"messages={len(room_messages(snap, room['id']))}")
            check("409 wrote nothing: counter not rewound",
                  snap.get("next_message_num", 0) > 4,
                  f"next_message_num={snap.get('next_message_num')}")

            # A task command, so there is a queue item + runner
            # state to merge in the next step.
            send_chat(page, project, room,
                      "buatkan task cek antrean")
            snap = wait_for(
                page, "task Cek antrean created",
                lambda s: any(t.get("title") == "Cek antrean"
                          for t in s.get("tasks", [])),
                timeout=60)
            task = next(t for t in snap["tasks"]
                        if t.get("title") == "Cek antrean")
            snap = wait_for(
                page, "mus reply naming the task",
                lambda s: len(agent_replies(
                    s, room["id"], "mus", "Cek antrean")) == 1,
                timeout=60)
            check("task reply is exactly one",
                  len(agent_replies(snap, room["id"], "mus", "Cek antrean")) == 1)
            intents_before = len(get_intents(page))
            # Message ids covered by intents now: the merge must
            # not lose any of them (the total can still grow by
            # one while the watcher records the reply as Ignored).
            intents_before_ids = [r["message_id"] for r in get_intents(page)]
            queue_before = len(snap.get("queue_items", []))
            check("queue item exists for the task", queue_before >= 1,
                  json.dumps(snap.get("queue_items")))

            # (3) Same-version stale push with the server
            # collections emptied: 200, merge restores them.
            snap = get_state(page)
            stale = dict(snap)
            stale["chat_intents"] = []
            stale["queue_items"] = []
            stale["runner_claims"] = []
            stale["runner_runs"] = []
            stale["progress_cards"] = []
            stale["policy_audit"] = []
            res = post_state(page, stale)
            check("same-version stale push accepted (200)",
                  res["status"] == 200, json.dumps(res))
            snap = get_state(page)
            check("merge restores chat_intents",
                  set(intents_before_ids) <= {
                      r["message_id"] for r in snap.get("chat_intents", [])},
                  f"intents after={snap.get('chat_intents')}")
            check("merge restores queue_items",
                  len(snap.get("queue_items", [])) == queue_before,
                  f"queue {len(snap.get('queue_items', []))} != {queue_before}")

            # (4) Several watcher ticks: still one reply each.
            # Every agent reply also gains its own Ignored
            # record (Phase 14 behaviour), so the count that
            # must not grow is the non-ignored intents.
            time.sleep(10)
            snap = get_state(page)
            check("no second greeting after ticks",
                  len(agent_replies(snap, room["id"], "mus", "Hai Arya")) == 1,
                  f"replies={len(agent_replies(snap, room['id'], 'mus', 'Hai Arya'))}")
            check("no second task reply after ticks",
                  len(agent_replies(snap, room["id"], "mus", "Cek antrean")) == 1)
            check("no duplicate task created",
                  len([t for t in snap.get("tasks", [])
                       if t.get("title") == "Cek antrean"]) == 1)
            intents_now = get_intents(page)
            real_now = [r for r in intents_now if r.get("intent") != "ignored"]
            check("no extra real intents after ticks",
                  len(real_now) == 2,
                  f"real intents={len(real_now)}: {json.dumps(real_now)}")
            check("agent replies recorded Ignored",
                  any(r.get("intent") == "ignored" for r in intents_now))

            # (5) Two tabs: new build tab + simulated old tab.
            # Same browser context (shared session cookie), the
            # way two real tabs behave; browser.new_page() would
            # make a fresh context with no login.
            page2 = context.new_page()
            page2.on("pageerror", lambda e: page_errors.append(str(e)))
            page2.on("console", on_console)
            page2.goto(room_url(project, room), wait_until="networkidle")
            page2.wait_for_timeout(1500)
            snap2 = get_state(page2)
            old2 = dict(snap2)
            old2.pop("snapshot_version", None)
            old2["chat_intents"] = []
            old2["messages"] = [m for m in snap2.get("messages", [])
                                if m.get("id") != reply_id]
            res2 = post_state(page2, old2)
            check("old tab push refused with 409 (two-tab)",
                  res2["status"] == 409, json.dumps(res2))
            page2.reload(wait_until="networkidle")
            page2.wait_for_timeout(1500)
            time.sleep(6)
            snap = get_state(page)
            check("new tab still shows one greeting after old-tab 409",
                  len(agent_replies(snap, room["id"], "mus", "Hai Arya")) == 1)
            check("new tab still shows one task reply after old-tab 409",
                  len(agent_replies(snap, room["id"], "mus", "Cek antrean")) == 1)
            snap2 = get_state(page2)
            check("old tab after reload shows one greeting",
                  len(agent_replies(snap2, room["id"], "mus", "Hai Arya")) == 1)
            page.screenshot(path="verify/paws-p14-1-room.png")

            # (6) Runner merge: claim the queue item, then a
            # stale push that empties runner collections.
            snap = get_state(page)
            qid = next(q["id"] for q in snap.get("queue_items", [])
                       if q.get("task_id") == task["id"])
            claimed = page.evaluate(
                """async (qid) => {
                    const r = await fetch('/api/runner/claim', {method: 'POST',
                        headers: {'Content-Type': 'application/json',
                                  'Authorization': 'Bearer """ + RUNNER_TOKEN + """'},
                        body: JSON.stringify({queue_id: qid, runner: 'mus'})});
                    return r.status;
                }""",
                qid)
            check("runner claim accepted", claimed == 200,
                  f"claim status={claimed}")
            snap = get_state(page)
            check("claim recorded", len(snap.get("runner_claims", [])) >= 1,
                  json.dumps(snap.get("runner_claims")))
            cards_before = len(snap.get("progress_cards", []))
            stale = dict(snap)
            stale["runner_claims"] = []
            stale["runner_runs"] = []
            stale["progress_cards"] = []
            stale["queue_items"] = []
            res = post_state(page, stale)
            check("stale runner push accepted (200)",
                  res["status"] == 200, json.dumps(res))
            snap = get_state(page)
            check("merge restores runner_claims",
                  len(snap.get("runner_claims", [])) >= 1,
                  json.dumps(snap.get("runner_claims")))
            check("merge restores progress_cards",
                  len(snap.get("progress_cards", [])) == cards_before,
                  f"cards {len(snap.get('progress_cards', []))} != {cards_before}")
            check("merge restores queue_items (runner)",
                  any(q.get("id") == qid for q in snap.get("queue_items", [])))

            browser.close()
    finally:
        stop(proc)
    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if page_errors:
        print(f"PAGE ERRORS ({len(page_errors)}):")
        for e in page_errors:
            print("  " + e)
    if console_errors:
        print(f"CONSOLE ERRORS ({len(console_errors)}):")
        for e in console_errors:
            print("  " + e)
    if failed:
        print("FAILED:")
        for name, _, detail in failed:
            print(f"  - {name} -- {detail}")
        sys.exit(1)
    if page_errors or console_errors:
        sys.exit(1)
    print("OK")


if __name__ == "__main__":
    main()
