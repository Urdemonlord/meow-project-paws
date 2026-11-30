"""Paws Phase 15 sandbox verification: FigCraft v19 simplification.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards). No Hermes, no Telegram, no network
beyond 127.0.0.1. Nothing touches the live server or live DB.

Checks (v19 removals + kept behaviour):
  Chrome: sidebar has no tagline, no sidebar search box, no
    footer card; topbar has no bell badge (bell itself stays);
    hamburger hidden at desktop width; shell footer one line.
  Dashboard: no KPI strip; hero search opens the palette;
    subtitle counts open focus tasks live; 5 quick actions.
  Board: no Activity panel; kanban columns 260px wide; filter
    + sort + New Task still work; Timeline/Calendar/Table tabs
    switch.
  Directory: no org-chart strip, no "DEFINISI 3 LAPIS", no
    "Pemilik tunggal"; 6 agent cards.
  Agent profile: no "Lihat log", no AGENT badge, no "Laporan"
    panel; 8 CopilotKit surfaces + "Ruang kerja (Computer)".
  Room: no "Todo thread", no "Log aktivitas", no "Pesan
    disematkan" panel; Activity + Context stay; chat-to-task
    creates a task with a one-action notice ("Lihat di Board")
    and exactly one mus reply (Phase 14 behaviour intact).
  Settings: no "Mode gelap" row, theme pills Terang/Gelap/
    Sistem present, no "Plugin marketplace", seed cleanup zone.
  Routines/Skills: no "Cara kerja" panel; guardrails + lists.
  Approvals: the "tidak ada yang jalan otomatis" sentence
    appears exactly once (intro, not duplicated in a footer).
Checks: setup/login, zero page/console errors.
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

BASE = "http://127.0.0.1:8188"
DB = "/tmp/paws_p15_verify.db"
PASSWORD = "paws-p15-test"
RUNNER_TOKEN = "paws-p15-runner-token-fake-0000000000000000"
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
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p15_server.log", "ab"),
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


def text(page):
    return page.inner_text("body")


def count(page, selector):
    return page.locator(selector).count()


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

            # ---- Chrome (Dashboard) ----
            page.goto(BASE + "/dashboard", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("sidebar: no tagline", "Workspace, CoPilot, Knowledge" not in body)
            check("sidebar: no search box", count(page, ".sidebar-search") == 0)
            check("sidebar: no footer card", count(page, ".sidebar-footer") == 0)
            check("sidebar: nav Dashboard present", count(page, ".sidebar-nav a[href='/']") >= 1)
            check("topbar: no bell badge", count(page, ".bell-badge") == 0)
            check("topbar: bell present", count(page, ".bell") >= 1)
            check("topbar: hamburger hidden on desktop",
                  not page.locator(".hamburger").is_visible())
            check("shell footer one line", "Paws v1.0, Build better, together." in body)

            # ---- Dashboard ----
            check("dashboard: no KPI strip", count(page, ".kpi-strip") == 0)
            check("dashboard: hero search present", count(page, ".hero-search") == 1)
            page.click(".hero-search")
            page.wait_for_timeout(600)
            check("dashboard: hero search opens palette",
                  page.locator("[aria-label='Command palette']").is_visible())
            page.keyboard.press("Escape")
            page.wait_for_timeout(400)
            hero_box = page.locator(".hero-search").bounding_box()
            hero_txt = page.locator(".hero-search-text").bounding_box()
            check("dashboard: hero search text left-aligned",
                  hero_txt["x"] - hero_box["x"] < 60,
                  f"text x={hero_txt['x']}, box x={hero_box['x']}")
            check("dashboard: subtitle counts live (0 open on fresh DB)",
                  "Ringkasan harimu" in text(page) and "0 hal butuh kamu" in text(page))
            check("dashboard: 5 quick actions", count(page, ".quick-actions button") == 5)
            check("dashboard: empty state honest",
                  "Workspace masih kosong" in text(page))
            page.screenshot(path="verify/paws-p15-dashboard.png")

            # ---- Board ----
            # Dashboard "New Task" creates the task immediately and
            # navigates to the board (no form on the Dashboard).
            page.click("button:has-text('Task baru')")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            project = snap.get("projects", [])[0]
            check("board: New Task creates task",
                  any(t.get("title") == "Task baru" for t in snap.get("tasks", [])))
            page.goto(BASE + f"/project/{project['id']}/board", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("board: no Activity panel",
                  count(page, "h2:has-text('Activity')") == 0)
            # Fixed 260px columns at wide viewports (v19); below
            # that they shrink (minmax) instead of clipping the
            # 4th column off-screen.
            page.set_viewport_size({"width": 1440, "height": 900})
            page.wait_for_timeout(600)
            check("board: kanban columns 260px at 1440w",
                  abs(page.locator(".kanban-col").first.bounding_box()["width"] - 260) < 2,
                  str(page.locator(".kanban-col").first.bounding_box()))
            page.set_viewport_size({"width": 1280, "height": 800})
            page.wait_for_timeout(600)
            check("board: no horizontal overflow at 1280w",
                  page.evaluate("document.documentElement.scrollWidth <= window.innerWidth"))
            check("board: filter + sort present",
                  count(page, "input[placeholder='Cari task...']") == 1
                  and count(page, "[aria-label='Urutkan']") == 1)
            # Filter still works: type a title that matches nothing.
            page.fill("input[placeholder='Cari task...']", "zzz-tidak-ada")
            page.wait_for_timeout(600)
            # "Task baru" also labels the page button, so count
            # occurrences: 1 = button only, >= 2 = button + task.
            check("board: filter narrows to empty",
                  text(page).count("Task baru") == 1)
            page.fill("input[placeholder='Cari task...']", "")
            page.wait_for_timeout(600)
            check("board: filter cleared restores task",
                  text(page).count("Task baru") >= 2)
            # The five views switch. Calendar only shows dated
            # tasks (Phase 11 behaviour: undated "Task baru" has
            # no due date), so the Calendar check is the month
            # grid, not the task title.
            for view_name in ["Timeline", "Table", "List"]:
                page.click(f"button:has-text('{view_name}')")
                page.wait_for_timeout(500)
                check(f"board: {view_name} view shows task",
                      text(page).count("Task baru") >= 2)
            page.click("button:has-text('Calendar')")
            page.wait_for_timeout(500)
            check("board: Calendar view renders month grid",
                  "November 2026" in text(page))
            page.click("button:has-text('Board')")
            page.wait_for_timeout(500)
            page.screenshot(path="verify/paws-p15-board.png")

            # ---- Agent Directory ----
            page.goto(BASE + "/agents", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("directory: no org-chart strip", "Struktur tim" not in body)
            check("directory: no DEFINISI 3 LAPIS", "DEFINISI 3 LAPIS" not in body)
            check("directory: no Pemilik tunggal", "Pemilik tunggal" not in body)
            check("directory: 6 agent cards", count(page, ".agent-card") == 6,
                  f"got {count(page, '.agent-card')}")
            check("directory: FIFO queue still shown", "ANTREAN FIFO" in body)
            page.screenshot(path="verify/paws-p15-agents.png")

            # ---- Agent profile ----
            page.goto(BASE + "/agents/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("profile: no Lihat log button", "Lihat log" not in body)
            check("profile: no AGENT badge",
                  count(page, ".badge:text-is('AGENT')") == 0)
            check("profile: no Laporan panel", "Laporan" not in body)
            check("profile: 8 surfaces present",
                  all(s in body for s in ["Conversations", "Routines", "Memory", "Skills",
                                          "Apps", "Computer", "Approvals", "Activity"]))
            check("profile: Ruang kerja kept", "Ruang kerja (Computer)" in body)
            check("profile: Aktif badge kept", "Aktif" in body)
            page.screenshot(path="verify/paws-p15-profile.png")

            # ---- Room ----
            project, room = ensure_room(page)
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("room: no Todo thread panel", "Todo thread" not in body)
            check("room: no Log aktivitas panel", "Log aktivitas" not in body)
            check("room: no pinned panel", "Pesan disematkan" not in body)
            check("room: Activity kept", "Activity" in body)
            check("room: composer present",
                  count(page, "input[placeholder='Tulis pesan...']") == 1)
            # Chat-to-task still works (Phase 14 behaviour).
            page.fill("input[placeholder='Tulis pesan...']",
                      "buatkan task perbaiki landing Kirana besok")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(6000)
            snap = get_state(page)
            tasks = [t for t in snap.get("tasks", [])
                     if "landing Kirana" in t.get("title", "")]
            check("room: chat creates task", len(tasks) == 1, json.dumps(tasks))
            if tasks:
                check("room: task due tomorrow", tasks[0].get("due") == due_tomorrow(),
                      str(tasks[0].get("due")))
            msgs = [m for m in snap.get("messages", []) if m.get("room_id") == room["id"]]
            mus = [m for m in msgs if m.get("sender") == "mus"]
            check("room: exactly one mus reply", len(mus) == 1, f"got {len(mus)}")
            # The one-action task notice comes from the local
            # "Jadikan task" action (the Phase 14 watcher creates
            # the task server-side without a local notice).
            page.locator("button:has-text('Jadikan task')").first.click()
            page.wait_for_timeout(800)
            body = text(page)
            check("room: task notice one action (Lihat di Board)",
                  "Lihat di Board" in body and "Task dibuat di Board" in body)
            check("room: task notice has no Selesai button",
                  count(page, ".phase-note button:has-text('Selesai')") == 0)
            page.screenshot(path="verify/paws-p15-room.png")

            # ---- Settings ----
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("settings: no Mode gelap row", "Mode gelap" not in body)
            check("settings: theme pills present",
                  all(t in body for t in ["Terang", "Gelap", "Sistem"]))
            check("settings: no Plugin marketplace", "Plugin marketplace" not in body)
            check("settings: seed cleanup kept", "Bersihkan data contoh" in body)
            check("settings: integrations kept",
                  "IRIS" in body and "Sebarin" in body and "Zapsend" in body)
            page.screenshot(path="verify/paws-p15-settings.png")

            # ---- Routines / Skills ----
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1000)
            body = text(page)
            check("routines: no Cara kerja panel", "Cara kerja" not in body)
            check("routines: guardrails kept", "Guardrail routine" in body)
            page.goto(BASE + "/skills", wait_until="networkidle")
            page.wait_for_timeout(1000)
            body = text(page)
            check("skills: no Cara kerja panel", "Cara kerja" not in body)
            check("skills: skill list kept", "Teruji" in body or "Baru" in body)

            # ---- Approvals ----
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1000)
            body = text(page)
            check("approvals: risk sentence not duplicated",
                  body.count("tidak ada yang jalan otomatis") == 1,
                  f"count={body.count('tidak ada yang jalan otomatis')}")
            check("approvals: policy gateway kept", "Policy gateway" in body)

            # ---- Delegate ----
            page.goto(BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1000)
            body = text(page)
            check("delegate: composer kept",
                  count(page, "input[placeholder='Tulis tugasnya...']") == 1)
            check("delegate: owners kept", "Pemilik tugas" in body)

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
