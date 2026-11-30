"""Paws Phase 13 sandbox verification: dual external runners (mus + Hermes).

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards, including one mid-run restart for the
persistence check). Hermes is a LOCAL MOCK (mock-hermes.py on
127.0.0.1:8898), never the real Hermes at 127.0.0.1:8642, and the
key is fake, never the real API_SERVER_KEY. mus is the test
harness itself (labelled as such), calling the same Runner API a
real mus would call. No network beyond 127.0.0.1.

  Phase A (no runner token): /api/runner/status answers 503 and
    Settings shows Agent Runner "Belum dikonfigurasi".
  Phase B (mus flow): delegate a task via the UI with runner
    mus, claim it as mus via the Runner API (Bearer test token),
    progress card appears live in the room (SSE, no reload),
    report result -> Room message from mus, task Done, queue
    Done, run Completed; all of it survives a restart.
  Phase C (Hermes flow): enable the Hermes executor via the
    Settings Start button, delegate a task routed to Hermes,
    the mock returns the canned result -> task Done, Room
    message from Meow, progress card Done, mock received the
    chat call with the task prompt.
  Phase D (double-claim): delegate an unrouted task, mus
    claims, Hermes claim -> 409 already_claimed; mus reports
    failed -> queue back to Queued, task back to Todo; Hermes
    can then claim it.
  Phase E (lease expiry): server with PAWS_RUNNER_LEASE_SECS=5;
    mus claims, after ~7s the queue shows the item requeued,
    Hermes claim succeeds.

Checks: setup/login, Settings rows, runner endpoints in both
auth states, claim atomicity, progress + SSE, report effects,
mock receipt, lease requeue, restart persistence, zero
page/console errors.
"""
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

BASE = "http://127.0.0.1:8185"
DB = "/tmp/paws_p13_verify.db"
PASSWORD = "verify-p13-fake-password"
RUNNER_TOKEN = "test-runner-token-p13"
FAKE_HERMES_KEY = "fake-hermes-key-1234567890"
MOCK_PORT = 8898
MOCK_URL = f"http://127.0.0.1:{MOCK_PORT}"
CALLS_FILE = "/tmp/p13_mock_calls.jsonl"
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


def start_server(with_token, with_hermes=False, lease_secs=None):
    env = dict(os.environ)
    env["PAWS_PORT"] = "8185"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_HERMES_POLL_SECS"] = "10"
    env.pop("PAWS_TELEGRAM_BOT_TOKEN", None)
    env.pop("PAWS_TELEGRAM_API_BASE", None)
    env.pop("IRIS_MAILBOX_ID", None)
    env.pop("SEBARIN_API_KEY", None)
    env.pop("PAWS_RUNNER_TOKEN", None)
    env.pop("PAWS_HERMES_API_KEY", None)
    env.pop("PAWS_HERMES_API_URL", None)
    env.pop("PAWS_RUNNER_LEASE_SECS", None)
    if with_token:
        env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    if with_hermes:
        env["PAWS_HERMES_API_URL"] = MOCK_URL
        env["PAWS_HERMES_API_KEY"] = FAKE_HERMES_KEY
    if lease_secs is not None:
        env["PAWS_RUNNER_LEASE_SECS"] = str(lease_secs)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p13_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8185), "paws-server did not listen"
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


def runner_get(page, path, token=True):
    return page.evaluate(
        """async ([path, token]) => {
            const r = await fetch(path, {headers: token ? {Authorization: 'Bearer """ + RUNNER_TOKEN + """'} : {}});
            return {status: r.status, body: await r.json()};
        }""",
        [path, token],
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


def wait_for(page, desc, fn, timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(2)
    raise AssertionError(f"timeout waiting for {desc}: {desc}")


def find_task(snap, title):
    return next((t for t in snap.get("tasks", []) if t.get("title") == title), None)


def queue_for_task(snap, task_id):
    return next((q for q in snap.get("queue_items", []) if q.get("task_id") == task_id), None)


def queue_by_title(snap, title):
    return next((q for q in snap.get("queue_items", []) if q.get("title") == title), None)


def room_messages(snap, room_id):
    return [m for m in snap.get("messages", []) if m.get("room_id") == room_id]


def cards_for_room(snap, room_id):
    return [c for c in snap.get("progress_cards", []) if c.get("room_id") == room_id]


def mock_calls():
    if not os.path.exists(CALLS_FILE):
        return []
    with open(CALLS_FILE) as f:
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
    """The first project needs a room, or a claim has nowhere to
    put its progress card. A fresh DB has no projects at all, so
    use the Dashboard "New Room" button, which creates a project
    when there is none."""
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


def delegate_via_ui(page, title, runner_label):
    page.goto(BASE + "/delegate", wait_until="networkidle")
    page.wait_for_timeout(1200)
    page.fill("input[placeholder='Tulis tugasnya...']", title)
    if runner_label:
        page.click(f"button:has-text('{runner_label}')")
        page.wait_for_timeout(300)
    page.click("button:has-text('Delegasikan')")
    page.wait_for_timeout(1500)
    snap = get_state(page)
    task = find_task(snap, title)
    check(f"task delegated via UI ({title})", task is not None)
    return task


def main():
    if os.path.exists(DB):
        os.remove(DB)
    if os.path.exists(CALLS_FILE):
        os.remove(CALLS_FILE)
    mock = None
    proc = None
    try:
        mock = subprocess.Popen(
            [sys.executable, "verify/mock-hermes.py", str(MOCK_PORT)],
            env={**os.environ,
                 "MOCK_HERMES_KEY": FAKE_HERMES_KEY,
                 "MOCK_HERMES_CALLS": CALLS_FILE},
            stdout=open("/tmp/p13_mock.log", "ab"),
            stderr=subprocess.STDOUT,
        )
        assert wait_port(MOCK_PORT), "mock Hermes did not listen"
        check("mock Hermes listens on loopback", True)

        # ---- Phase A: no runner token ----
        proc = start_server(with_token=False)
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

            status = runner_get(page, "/api/runner/status", token=False)
            check("runner status 503 without token",
                  status["status"] == 503, json.dumps(status))
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("Settings shows Agent Runner card", "Agent Runner" in body)
            check("Settings shows Belum dikonfigurasi for Runner",
                  "Belum dikonfigurasi" in body)
            check("Settings shows mus row", "mus" in body)
            check("Settings shows Hermes row", "Hermes (Meow)" in body)
            page.screenshot(path="verify/paws-p13-settings-no-token.png")
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase B: mus flow ----
        proc = start_server(with_token=True)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            project, room = ensure_room(page)

            status = runner_get(page, "/api/runner/status")
            check("runner status 200 with token",
                  status["status"] == 200, json.dumps(status))
            check("status lists mus + hermes",
                  len(status["body"].get("runners", [])) == 2, json.dumps(status["body"]))
            check("status reports token configured",
                  status["body"].get("runner_token_configured") is True)
            check("hermes executor off by default",
                  status["body"].get("hermes", {}).get("enabled") is False)

            task = delegate_via_ui(page, "Tugas runner mus", "mus")
            task_id = task["id"]
            snap = get_state(page)
            q = queue_for_task(snap, task_id)
            check("queue item linked to task", q is not None, json.dumps(q))
            if q:
                check("queue item routed to mus",
                      q.get("runner") == "mus", json.dumps(q))

            # Open the room BEFORE the claim: the progress card
            # must appear live via SSE, with no reload.
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            claim = runner_post(page, "/api/runner/claim",
                                {"queue_id": q["id"], "runner": "mus"})
            check("mus claim succeeds",
                  claim["status"] == 200, json.dumps(claim))
            check("claim receipt carries lease",
                  claim["body"].get("lease_until", 0) > 0, json.dumps(claim["body"]))
            check("claim receipt carries progress card",
                  claim["body"].get("progress_card_id") is not None,
                  json.dumps(claim["body"]))
            page.wait_for_timeout(2000)
            snap = get_state(page)
            cards = cards_for_room(snap, room["id"])
            check("progress card appears in room after claim",
                  len(cards) == 1, json.dumps(cards))
            if cards:
                check("progress card first step In Progress",
                      cards[0].get("steps", [{}])[0].get("state") == "InProgress",
                      json.dumps(cards[0]))
            body = page.inner_text("body")
            check("room page shows progress card live (SSE, no reload)",
                  "Tugas runner mus" in body or "Mulai" in body, body[:600])
            page.screenshot(path="verify/paws-p13-room-mus-claim.png")

            prog = runner_post(page, "/api/runner/progress",
                               {"queue_id": q["id"], "runner": "mus", "step": "Kerjakan"})
            check("mus progress update succeeds",
                  prog["status"] == 200, json.dumps(prog))

            report = runner_post(page, "/api/runner/report",
                                 {"queue_id": q["id"], "runner": "mus",
                                  "outcome": "result",
                                  "summary": "Ringkasan kerja mus.",
                                  "detail": "Detail hasil kerja mus (test harness)."})
            check("mus report succeeds",
                  report["status"] == 200, json.dumps(report))
            snap = wait_for(
                page, "task Done after mus report",
                lambda s: (find_task(s, "Tugas runner mus") or {}).get("status") == "Done",
                timeout=30)
            task_after = find_task(snap, "Tugas runner mus")
            check("task Done after mus report",
                  task_after.get("status") == "Done", json.dumps(task_after))
            q_after = queue_for_task(snap, task_id)
            check("queue Done after mus report",
                  q_after.get("status") == "Done", json.dumps(q_after))
            msgs = room_messages(snap, room["id"])
            mus_msgs = [m for m in msgs if m.get("sender") == "mus"]
            check("Room message from mus recorded",
                  len(mus_msgs) == 1, json.dumps([m.get("text") for m in msgs]))
            if mus_msgs:
                check("Room message carries summary",
                      "Ringkasan kerja mus." in mus_msgs[0].get("text", ""))
            runs = [r for r in snap.get("runner_runs", []) if r.get("queue_id") == q["id"]]
            check("run recorded Completed",
                  len(runs) == 1 and runs[0].get("status") == "Completed",
                  json.dumps(runs))
            cards = cards_for_room(snap, room["id"])
            check("progress card all steps Done after report",
                  bool(cards) and all(s.get("state") == "Done" for s in cards[0].get("steps", [])),
                  json.dumps(cards))
            page.screenshot(path="verify/paws-p13-room-mus-done.png")
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase B2: restart, mus result persists ----
        proc = start_server(with_token=True)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            snap = get_state(page)
            task_after = find_task(snap, "Tugas runner mus")
            check("task still Done after restart",
                  task_after is not None and task_after.get("status") == "Done",
                  json.dumps(task_after))
            runs = [r for r in snap.get("runner_runs", [])
                    if r.get("summary") == "Ringkasan kerja mus."]
            check("run still Completed after restart",
                  len(runs) == 1 and runs[0].get("status") == "Completed",
                  json.dumps(runs))
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase C: Hermes flow (mock) ----
        proc = start_server(with_token=True, with_hermes=True)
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

            # Enable the executor from Settings (real Start button).
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("Settings shows Hermes executor Mati before start",
                  "Mati" in body)
            # Phase 18: Start/Stop is a PawsSwitch now, not a button.
            page.locator(".list-row:has-text('Eksekutor Hermes') [role='switch']").click()
            page.wait_for_timeout(2000)
            status = runner_get(page, "/api/runner/status")
            check("hermes executor enabled after Start",
                  status["body"].get("hermes", {}).get("enabled") is True,
                  json.dumps(status["body"]))
            check("hermes executor configured with mock key",
                  status["body"].get("hermes", {}).get("configured") is True)
            page.screenshot(path="verify/paws-p13-settings-hermes.png")

            calls_before = len(mock_calls())
            task = delegate_via_ui(page, "Tugas runner hermes", "Hermes (Meow)")
            task_id = task["id"]
            snap = wait_for(
                page, "task Done by Hermes executor",
                lambda s: (find_task(s, "Tugas runner hermes") or {}).get("status") == "Done",
                timeout=120)
            task_after = find_task(snap, "Tugas runner hermes")
            check("task Done after Hermes run",
                  task_after.get("status") == "Done", json.dumps(task_after))
            msgs = room_messages(snap, room["id"])
            meow_msgs = [m for m in msgs if m.get("sender") == "Meow"]
            check("Room message from Meow recorded",
                  len(meow_msgs) == 1, json.dumps([m.get("text") for m in msgs]))
            if meow_msgs:
                check("Room message carries mock summary",
                      "Ringkasan hasil kerja Hermes." in meow_msgs[0].get("text", ""))
            calls = mock_calls()[calls_before:]
            chat_calls = [c for c in calls if c.get("path") == "/v1/chat/completions"]
            check("mock Hermes received the chat call",
                  len(chat_calls) == 1, json.dumps(calls))
            if chat_calls:
                prompt_text = json.dumps(chat_calls[0].get("body", {}))
                check("chat prompt carries the task title",
                      "Tugas runner hermes" in prompt_text, prompt_text[:400])
                check("chat prompt carries honesty instructions",
                      "jangan karang" in prompt_text.lower() or "jangan mengarang" in prompt_text.lower(),
                      prompt_text[:400])
            q_after = queue_for_task(snap, task_id)
            check("queue Done after Hermes run",
                  q_after is not None and q_after.get("status") == "Done",
                  json.dumps(q_after))
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.screenshot(path="verify/paws-p13-room-hermes.png")
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase D: double-claim ----
        proc = start_server(with_token=True)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            task = delegate_via_ui(page, "Tugas klaim ganda", None)
            task_id = task["id"]
            snap = get_state(page)
            q = queue_for_task(snap, task_id)
            check("unrouted queue item", q is not None and q.get("runner") is None,
                  json.dumps(q))
            claim_mus = runner_post(page, "/api/runner/claim",
                                    {"queue_id": q["id"], "runner": "mus"})
            check("mus claims unrouted item", claim_mus["status"] == 200,
                  json.dumps(claim_mus))
            claim_hermes = runner_post(page, "/api/runner/claim",
                                       {"queue_id": q["id"], "runner": "hermes"})
            check("second claim rejected 409",
                  claim_hermes["status"] == 409, json.dumps(claim_hermes))
            check("second claim error is already_claimed",
                  claim_hermes["body"].get("code") == "already_claimed",
                  json.dumps(claim_hermes["body"]))
            wrong_report = runner_post(page, "/api/runner/report",
                                       {"queue_id": q["id"], "runner": "hermes",
                                        "outcome": "result", "summary": "Bukan pemilik."})
            check("report by non-owner rejected 403",
                  wrong_report["status"] == 403, json.dumps(wrong_report))
            fail = runner_post(page, "/api/runner/report",
                               {"queue_id": q["id"], "runner": "mus",
                                "outcome": "failed",
                                "summary": "Gagal sengaja untuk tes.",
                                "detail": "Tes double-claim."})
            check("mus failed report succeeds", fail["status"] == 200, json.dumps(fail))
            snap = wait_for(
                page, "queue back to Queued after failed report",
                lambda s: (queue_for_task(s, task_id) or {}).get("status") == "Queued",
                timeout=30)
            check("queue back to Queued after failed report",
                  queue_for_task(snap, task_id).get("status") == "Queued")
            check("task back to Todo after failed report",
                  find_task(snap, "Tugas klaim ganda").get("status") == "Todo")
            claim_hermes2 = runner_post(page, "/api/runner/claim",
                                        {"queue_id": q["id"], "runner": "hermes"})
            check("hermes can claim after failed report",
                  claim_hermes2["status"] == 200, json.dumps(claim_hermes2))
            browser.close()
        stop(proc)
        proc = None

        # ---- Phase E: lease expiry ----
        proc = start_server(with_token=True, lease_secs=5)
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("console", on_console)
            login_if_needed(page)
            task = delegate_via_ui(page, "Tugas lease habis", None)
            task_id = task["id"]
            snap = get_state(page)
            q = queue_for_task(snap, task_id)
            claim_mus = runner_post(page, "/api/runner/claim",
                                    {"queue_id": q["id"], "runner": "mus"})
            check("mus claims lease test item", claim_mus["status"] == 200,
                  json.dumps(claim_mus))
            time.sleep(7)  # lease 5s expires; next queue read reaps it
            queue = runner_get(page, "/api/runner/queue")
            check("queue read reaps expired lease",
                  q["id"] in (queue["body"].get("requeued") or []),
                  json.dumps(queue["body"]))
            snap = get_state(page)
            check("item back to Queued after lease expiry",
                  queue_for_task(snap, task_id).get("status") == "Queued")
            claim_hermes = runner_post(page, "/api/runner/claim",
                                       {"queue_id": q["id"], "runner": "hermes"})
            check("hermes claims after lease expiry",
                  claim_hermes["status"] == 200, json.dumps(claim_hermes))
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
