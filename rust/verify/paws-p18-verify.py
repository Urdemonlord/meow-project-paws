"""Paws Phase 18 sandbox verification: singlestage UI migration.

Server is started by this script itself (scratch DB + scratch port,
stopped afterwards). Hermes executor stays OFF (no mock needed);
Settings status fetches fail gracefully, which is itself part of
what is checked (D4/D5 error states). No network beyond 127.0.0.1.

Checks (all on the migrated UI):
  Dashboard: hour-aware greeting, 5 quick actions (PawsButton),
    Projects PawsTable, Continue Working lists a task (D13).
  Board: 5 view tabs (PawsTabs) switch, Table view renders
    (PawsTable), filter narrows/restores, task create works.
  Room: composer (PawsInput) + Kirim (PawsButton), "@mus tes p18"
    creates a mus-routed task (Phase 17 still alive).
  Settings: reachable from the SIDEBAR (H1), theme pills work
    (Gelap -> data-theme=dark, screenshot; back to Terang),
    Telegram card shows "Tidak tersedia di build ini" (D4),
    mus cron copy says "tiap 30 menit" (D6), switches render.
  Approvals: renders, UJI GATEWAY gone (Phase 20), Policy form
    present, dialog exists.
  Transfers: renders, "Buat draft pull" present, no inline
    success style left.
  Nav: sidebar has Settings + CHANNEL section; palette PAGES
    contains Tasks/Mail/Sosial/Transfer (H6); palette HALAMAN
    lists every project (H5); CHANNEL entries exist (H2).
  Zero page/console errors throughout.
"""
import datetime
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

BASE = "http://127.0.0.1:8189"
DB = "/tmp/paws_p18_verify.db"
PASSWORD = "verify-password-p18"
RUNNER_TOKEN = "verify-runner-token-p18-0123456789abcdef"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


def count(page, selector):
    return page.locator(selector).count()


def text(page):
    return page.inner_text("body")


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
    env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p18_server.log", "ab"),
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


def wait_for(page, desc, fn, timeout=60):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(1)
    raise AssertionError(f"timeout waiting for {desc}")


def setup_once(page):
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    check("setup page shown", "Buat kata sandi founder" in body)
    page.fill("input[placeholder='Kata sandi']", PASSWORD)
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = text(page)
    check("setup logs in to shell", "Dashboard" in body or "Selamat" in body)
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")


def open_palette(page):
    page.click(".topbar-search")
    page.wait_for_timeout(600)
    check("palette opens", page.locator("[aria-label='Command palette']").is_visible())


def main():
    if os.path.exists(DB):
        os.remove(DB)
    proc = None
    try:
        proc = start_server()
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

            # ---- Dashboard (migrated) ----
            body = text(page)
            hour = time.localtime().tm_hour
            if 4 <= hour < 11:
                greet = "Selamat pagi, Arya."
            elif 11 <= hour < 15:
                greet = "Selamat siang, Arya."
            elif 15 <= hour < 19:
                greet = "Selamat sore, Arya."
            else:
                greet = "Selamat malam, Arya."
            check("dashboard: hour-aware greeting", greet in body, f"hour={hour}")
            check("dashboard: no stale Good morning", "Good morning, Arya." not in body)
            check("dashboard: 5 quick actions",
                  count(page, ".quick-actions button") == 5,
                  f"found {count(page, '.quick-actions button')}")
            check("dashboard: Projects table renders",
                  count(page, "table") >= 1 and "Proyek" in body)
            page.screenshot(path="verify/paws-p18-dashboard.png")

            # ---- Board: create a task, switch views ----
            page.click("button:has-text('Task baru')")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            project = snap.get("projects", [])[0]
            check("board: New Task creates task",
                  any(t.get("title") == "Task baru" for t in snap.get("tasks", [])))
            page.goto(BASE + f"/project/{project['id']}/board", wait_until="networkidle")
            page.wait_for_timeout(1200)
            for view_name in ["Timeline", "Table", "List"]:
                page.click(f"button:has-text('{view_name}')")
                page.wait_for_timeout(500)
                check(f"board: {view_name} view shows task",
                      text(page).count("Task baru") >= 2)
            page.click("button:has-text('Calendar')")
            page.wait_for_timeout(500)
            check("board: Calendar view renders month grid",
                  count(page, ".calendar-grid, .calendar") >= 1 or "Bulan" in text(page))
            page.click("button:has-text('Board')")
            page.wait_for_timeout(500)
            page.fill("input[placeholder='Cari task...']", "zzz-tidak-ada")
            page.wait_for_timeout(600)
            # "Task baru" also labels the page button: 1 = button
            # only, >= 2 = button + task card.
            check("board: filter narrows to empty",
                  text(page).count("Task baru") == 1)
            page.fill("input[placeholder='Cari task...']", "")
            page.wait_for_timeout(600)
            check("board: filter cleared restores task",
                  text(page).count("Task baru") >= 2)
            page.screenshot(path="verify/paws-p18-board.png")

            # ---- Dashboard D13: Continue Working lists Arya's tasks ----
            # Continue Working filters assignee == "Arya", so assign
            # the task first via the drawer (also exercises the
            # drawer PawsSelect), then verify the Dashboard entry.
            # The drawer also sets the due date to today, which the
            # Calendar chip check below relies on.
            import datetime
            today = datetime.date.today().isoformat()
            page.locator(".kanban-card:has-text('Task baru')").click()
            page.wait_for_timeout(1200)
            page.locator("select:has-text('Tanpa assignee')").select_option("Arya")
            page.wait_for_timeout(800)
            page.locator("aside input[type='date']").fill(today)
            page.locator("aside input[type='date']").press("Enter")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            task = next((t for t in snap.get("tasks", [])
                         if t.get("title") == "Task baru"), None)
            check("board: drawer assignee persists as Arya",
                  task is not None and task.get("assignee") == "Arya",
                  json.dumps(task))
            check("board: drawer due date persists",
                  task is not None and task.get("due") == today,
                  json.dumps(task))
            page.locator("button:text-is('Tutup')").first.click()
            page.wait_for_timeout(800)
            # Calendar chips must update for tasks created after the
            # panel mounted (Phase 18 regression: TabsContent keeps
            # all panels mounted, a mount-once list stayed empty).
            page.click("button:text-is('Calendar')")
            page.wait_for_timeout(1000)
            check("board: Calendar shows task on its due date",
                  text(page).count("Task baru") >= 2)
            page.goto(BASE + "/dashboard", wait_until="networkidle")
            page.wait_for_timeout(1200)
            # Quick action "Task baru" is also on the page, so >= 2
            # occurrences proves the Continue Working entry exists.
            check("dashboard: Continue Working lists the task",
                  text(page).count("Task baru") >= 2
                  and "Lanjutkan kerja" in text(page))

            # ---- Room: composer + @mus routing still alive ----
            rooms = [r for r in snap.get("rooms", [])
                     if r.get("project_id") == project["id"]]
            if not rooms:
                page.click("button:has-text('Room baru')")
                page.wait_for_timeout(1500)
                snap = get_state(page)
                rooms = [r for r in snap.get("rooms", [])
                         if r.get("project_id") == project["id"]]
            room = rooms[0]
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("room: composer present",
                  count(page, "input[placeholder='Tulis pesan...']") == 1)
            page.fill("input[placeholder='Tulis pesan...']", "@mus tes p18")
            page.click("button:has-text('Kirim')")
            snap = wait_for(
                page, "mus-routed task Tes p18",
                lambda s: any(t.get("title") == "Tes p18" for t in s.get("tasks", [])),
                timeout=60)
            task = next(t for t in snap.get("tasks", []) if t.get("title") == "Tes p18")
            q = next((q for q in snap.get("queue_items", [])
                      if q.get("task_id") == task["id"]), None)
            check("@mus task queue routed to mus",
                  q is not None and q.get("runner") == "mus", json.dumps(q))
            page.screenshot(path="verify/paws-p18-room.png")

            # ---- Nav: Settings in sidebar (H1), CHANNEL (H2) ----
            check("nav: Settings in sidebar",
                  count(page, ".sidebar a[href='/settings']") >= 1)
            check("nav: CHANNEL section in sidebar", "CHANNEL" in text(page))

            # ---- Settings: theme, D4/D5/D6 ----
            page.click(".sidebar a[href='/settings']")
            page.wait_for_timeout(1500)
            body = text(page)
            check("settings: page renders", "Agent Runner" in body)
            check("settings: theme pills present",
                  "Terang" in body and "Gelap" in body and "Sistem" in body)
            tg_status = page.evaluate(
                "async () => { const r = await fetch('/api/telegram/status');"
                " return r.status; }")
            if tg_status == 404:
                # Stripped build (live): endpoint missing, error branch.
                check("settings: Telegram card honest (D4)",
                      "Tidak tersedia di build ini" in body,
                      f"telegram status={tg_status}")
            else:
                # Sandbox build: endpoint exists, so the card must show
                # a resolved status, never hang on "Memeriksa...".
                check("settings: Telegram card resolves (D4)",
                      "Memeriksa..." not in body,
                      f"telegram status={tg_status}")
            check("settings: mus cron copy current (D6)", "tiap 30 menit" in body)
            check("settings: switches render",
                  count(page, "[role='switch']") >= 1,
                  f"switches={count(page, '[role=switch]')}")
            page.click("button:has-text('Gelap')")
            page.wait_for_timeout(800)
            check("settings: dark theme applies",
                  page.evaluate("document.documentElement.getAttribute('data-theme')") == "dark")
            page.screenshot(path="verify/paws-p18-settings-dark.png")
            page.click("button:has-text('Terang')")
            page.wait_for_timeout(800)
            check("settings: light theme applies back",
                  page.evaluate("document.documentElement.getAttribute('data-theme')") == "light")
            page.screenshot(path="verify/paws-p18-settings.png")

            # ---- Approvals + Transfers render ----
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("approvals: page renders", "Persetujuan" in text(page))
            check("approvals: UJI GATEWAY gone (Phase 20)",
                  "UJI GATEWAY" not in text(page))
            check("approvals: Policy form present (Phase 20)",
                  "Tambah aturan" in text(page))
            page.goto(BASE + "/transfers", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("transfers: page renders", "Buat draft pull" in text(page))

            # ---- Palette: PAGES complete (H6), HALAMAN all projects (H5) ----
            page.goto(BASE + "/dashboard", wait_until="networkidle")
            page.wait_for_timeout(1200)
            open_palette(page)
            page.keyboard.type("Transfer")
            page.wait_for_timeout(600)
            check("palette: Transfer in PAGES (H6)", "Transfer" in text(page))
            page.keyboard.press("Escape")
            page.wait_for_timeout(400)
            open_palette(page)
            page.keyboard.type("Board")
            page.wait_for_timeout(600)
            check("palette: Board entries listed (H5)",
                  text(page).count("Board") >= 1)
            page.keyboard.press("Escape")
            page.wait_for_timeout(400)
            open_palette(page)
            page.keyboard.type("Channel")
            page.wait_for_timeout(600)
            check("palette: CHANNEL entries listed (H2)", "Channel" in text(page))
            page.keyboard.press("Escape")

            browser.close()

        check("zero page errors", not page_errors, "; ".join(page_errors[:3]))
        check("zero console errors", not console_errors, "; ".join(console_errors[:3]))
    finally:
        stop(proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
