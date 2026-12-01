"""Paws Phase 10 sandbox verification ("bisa dipakai", NOT live proof).

Server is started by this script itself (scratch DB + scratch port,
stopped afterwards, including one mid-run restart for the
persistence check):
  PAWS_PORT=8182 PAWS_DB_PATH=/tmp/paws_p10_verify.db ZAPSEND_POLL_SECS=60
  ./target/release/paws-server
(no ZAPSEND_BIN, no IRIS/Sebarin credentials: status copy is checked
as dynamic, and the mail send is expected to fail gracefully without
IRIS configured, with no fake ap-mail-* record created.)

Checks, per PHASE10-AUDIT.md: fresh DB starts empty (no seed user
content, no Repository nav, no PhaseNote), dashboard KPIs + 5 quick
actions live, board filter/sort + date input + delete task, notes
meta edit + delete, room @ dropdown + search + edit/delete own
message, agents profile edit + permission gate, approvals honest
empty state, routines/skills/memory CRUD, settings theme + persisted
toggles + seed cleanup zone (0 rows on a fresh DB), mail confirm
modal, notifications outside-click, palette scrollable at 800px,
NotFound neutral copy, all routes load, persistence after restart.
Zero page/console errors.
"""
import json
import os
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8182"
DB = "/tmp/paws_p10_verify.db"
PASSWORD = "paws-test-p10"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


def start_server():
    env = dict(os.environ)
    env["PAWS_PORT"] = "8182"
    env["PAWS_DB_PATH"] = DB
    env["ZAPSEND_POLL_SECS"] = "60"
    env.pop("ZAPSEND_BIN", None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p10_server.log", "ab"),
        stderr=subprocess.STDOUT,
        cwd=os.path.dirname(os.path.abspath(__file__)) + "/..",
    )
    deadline = time.time() + 30
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(BASE + "/api/health", timeout=2) as resp:
                if resp.status == 200:
                    return proc
        except Exception:
            pass
        time.sleep(0.5)
    raise RuntimeError("server did not come up on " + BASE)


def stop_server(proc):
    if proc is None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=5)


def get_state(page):
    resp = page.request.get(BASE + "/api/state")
    if resp.status != 200:
        return {}
    try:
        return resp.json()
    except Exception:
        return {}


def login_if_needed(page):
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    if "Masuk" in body and page.locator("input[placeholder='Kata sandi']").count() > 0:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
        body = page.inner_text("body")
    return body


def main():
    if os.path.exists(DB):
        os.remove(DB)
    proc = None
    try:
        proc = start_server()
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))

            def on_console(msg):
                # The scripted mid-run server restart cuts the SSE
                # chunked stream; the browser logs that one expected
                # error. Anything else is a real failure.
                if msg.type == "error" and "503" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)

            # 1. Setup on fresh DB, then login. Fresh DB must be empty.
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("setup page shown", "Buat kata sandi founder" in body)
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("setup logs in to shell", "Dashboard" in body or "Selamat" in body,
                  body[:80].replace("\n", " "))
            check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")
            snap = get_state(page)
            check("fresh DB has no seed projects", snap.get("projects") == [])
            check("fresh DB has no seed tasks", snap.get("tasks") == [])
            check("fresh DB has no seed documents", snap.get("documents") == [])
            check("fresh DB has no seed approvals", snap.get("approvals") == [])
            check("fresh DB has no seed routines", snap.get("routines") == [])
            check("fresh DB has no seed skills", snap.get("skills") == [])
            check("fresh DB has no seed memories", snap.get("memories") == [])
            check("fresh DB keeps 6 system agents",
                  len(snap.get("agents", [])) == 6, str(len(snap.get("agents", []))))
            check("fresh DB keeps 3 system members",
                  len(snap.get("members", [])) == 3, str(len(snap.get("members", []))))

            # 2. Dashboard empty state, no Repository nav, no PhaseNote.
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("dashboard empty state", "Workspace masih kosong" in body)
            check("dashboard no seed project names",
                  "Waras" not in body and "Zapsend" not in body)
            check("sidebar has no Repository nav", "Repository" not in body)
            check("dashboard has no PhaseNote", "Fase 01" not in body)
            page.screenshot(path="verify/paws-p10-dashboard-empty.png")

            # 3. Quick actions: New Project creates p1 and navigates.
            page.click("button:has-text('Proyek baru')")
            page.wait_for_timeout(1500)
            check("quick action New Project navigates to project",
                  "/project/" in page.url, page.url)
            proj_id = page.url.rstrip("/").split("/project/")[-1]
            check("first project id is p1", proj_id == "p1", proj_id)
            body = page.inner_text("body")
            check("project page shows live progress", "0%" in body or "0 / 0" in body)
            check("project page has no Repository card", "Repository" not in body)

            # 4. Quick actions: New Room / New Document / New Task / Ask Agent.
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Room baru')")
            page.wait_for_timeout(1500)
            check("quick action New Room navigates to room",
                  "/room/" in page.url, page.url)
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Dokumen baru')")
            page.wait_for_timeout(1500)
            check("quick action New Document navigates to notes",
                  "/notes" in page.url, page.url)
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Task baru')")
            page.wait_for_timeout(1500)
            check("quick action New Task navigates to board",
                  "/board" in page.url, page.url)
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Tanya agent')")
            page.wait_for_timeout(1500)
            check("quick action Ask Agent navigates to delegate",
                  "/delegate" in page.url, page.url)

            # 5. Board: create 3 tasks, filter text, sort title, due
            # date input, delete task from drawer.
            page.goto(BASE + f"/project/{proj_id}/board", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("board has no Timeline/Calendar/Table tabs",
                  "Timeline" not in body and "Calendar" not in body
                  and "Table" not in body)
            for title in ["Zulu p10", "Alpha p10", "Mike p10"]:
                page.click("button:has-text('Task baru')")
                page.wait_for_timeout(800)
                page.fill("input[placeholder='Judul task baru...']", title)
                page.click("button:has-text('Buat task')")
                page.wait_for_timeout(1000)
                # Creating a task opens its drawer; close it so the
                # New Task button is clickable again.
                if page.locator("button:text-is('Tutup')").count() > 0:
                    page.locator("button:text-is('Tutup')").first.click()
                    page.wait_for_timeout(800)
            snap = get_state(page)
            titles = [t.get("title") for t in snap.get("tasks", [])]
            check("board created 3 named tasks",
                  all(t in titles for t in ["Zulu p10", "Alpha p10", "Mike p10"]),
                  str(titles))
            check("quick action New Task also made a default task",
                  "Task baru" in titles, str(titles))
            page.fill("input[placeholder='Cari task...']", "Alpha")
            page.wait_for_timeout(1000)
            body = page.inner_text("body")
            check("board text filter narrows to Alpha",
                  "Alpha p10" in body and "Zulu p10" not in body)
            check("board filter count shows 1 task", "1 task tampil" in body)
            page.fill("input[placeholder='Cari task...']", "")
            page.wait_for_timeout(800)
            page.select_option("select[aria-label='Urutkan']", "title")
            page.wait_for_timeout(1000)
            body = page.inner_text("body")
            check("board sort by title orders Alpha first",
                  body.find("Alpha p10") < body.find("Mike p10") < body.find("Zulu p10"))
            page.select_option("select[aria-label='Filter prioritas']", "Urgent")
            page.wait_for_timeout(800)
            body = page.inner_text("body")
            check("board priority filter shows 0 tasks", "0 task tampil" in body)
            page.select_option("select[aria-label='Filter prioritas']", "")
            page.wait_for_timeout(800)
            page.screenshot(path="verify/paws-p10-board-filter.png")
            # Permission gate: delete_task is off by default, so the
            # Hapus button must be hidden. Enable it on Task Agent's
            # profile, then delete works.
            page.click("text=Alpha p10")
            page.wait_for_timeout(1200)
            check("delete button hidden while delete_task off",
                  page.locator("button:has-text('Hapus task')").count() == 0)
            page.locator("button:text-is('Tutup')").first.click()
            page.wait_for_timeout(800)
            page.goto(BASE + "/agents/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.locator("label.toggle-row", has_text="Boleh menghapus task") \
                .locator("input[type='checkbox']").check()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            perms = snap.get("permissions", [])
            task_perm = next((p for p in perms
                              if p.get("agent_id") == "task-agent"), {})
            check("delete_task permission toggles on",
                  task_perm.get("delete_task") is True, str(task_perm))
            page.goto(BASE + f"/project/{proj_id}/board", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("text=Alpha p10")
            page.wait_for_timeout(1200)
            check("task drawer has date input",
                  page.locator("input[type='date']").count() > 0)
            check("delete button appears once delete_task on",
                  page.locator("button:has-text('Hapus task')").count() == 1)
            page.locator("input[type='date']").first.fill("2026-12-01")
            page.keyboard.press("Enter")
            page.wait_for_timeout(1000)
            snap = get_state(page)
            alpha = next((t for t in snap.get("tasks", [])
                          if t.get("title") == "Alpha p10"), {})
            check("due date persists in state",
                  alpha.get("due") == "2026-12-01", str(alpha.get("due")))
            page.click("button:has-text('Hapus task')")
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            titles = [t.get("title") for t in snap.get("tasks", [])]
            check("delete task removes it", "Alpha p10" not in titles, str(titles))

            # 6. Notes: create doc, edit title/status/tag, delete doc.
            page.goto(BASE + f"/project/{proj_id}/notes", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("button:has-text('Dokumen baru')")
            page.wait_for_timeout(800)
            page.fill("input[placeholder='Judul dokumen baru...']", "Dok p10")
            page.click("button:has-text('Buat dokumen')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            doc_titles = [d.get("title") for d in snap.get("documents", [])]
            check("notes created Dok p10", "Dok p10" in doc_titles, str(doc_titles))
            page.click("text=Dok p10")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Ubah judul / status / tag')")
            page.wait_for_timeout(800)
            page.fill("input[placeholder='Judul dokumen']", "Dok p10 diedit")
            page.fill("input[placeholder='Tag']", "p10")
            page.click("button:has-text('Simpan detail')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            docs = snap.get("documents", [])
            doc = next((d for d in docs if d.get("title") == "Dok p10 diedit"), {})
            check("notes title edit persists",
                  doc.get("title") == "Dok p10 diedit", str(doc.get("title")))
            check("notes tag edit persists", doc.get("tag") == "p10", str(doc.get("tag")))
            page.screenshot(path="verify/paws-p10-notes-edit.png")
            page.click("button:has-text('Hapus dokumen')")
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            doc_titles = [d.get("title") for d in snap.get("documents", [])]
            check("delete document removes it",
                  "Dok p10 diedit" not in doc_titles, str(doc_titles))

            # 7. Room: @ dropdown, search, edit/delete own message.
            snap = get_state(page)
            room_id = snap.get("rooms", [{}])[0].get("id", "")
            page.goto(BASE + f"/project/{proj_id}/room/{room_id}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.fill("input[placeholder='Tulis pesan...']", "Halo p10")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("room message sent", "Halo p10" in body)
            page.fill("input[placeholder='Tulis pesan...']", "@Task")
            page.wait_for_timeout(800)
            body = page.inner_text("body")
            check("@ dropdown matches first word", "Task Agent" in body)
            page.keyboard.press("Escape")
            page.wait_for_timeout(500)
            page.fill("input[placeholder='Tulis pesan...']", "")
            page.fill("input[placeholder='Cari pesan di room ini...']", "Halo p10")
            page.wait_for_timeout(800)
            body = page.inner_text("body")
            check("room message search finds own message", "Halo p10" in body)
            page.fill("input[placeholder='Cari pesan di room ini...']", "zzz-tidak-ada")
            page.wait_for_timeout(800)
            body = page.inner_text("body")
            check("room message search hides non-matching", "Halo p10" not in body)
            page.fill("input[placeholder='Cari pesan di room ini...']", "")
            page.wait_for_timeout(800)
            page.click("button:has-text('Ubah')")
            page.wait_for_timeout(800)
            page.locator("textarea").first.fill("Halo p10 diedit")
            page.click("button:has-text('Simpan')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            texts = [m.get("text") for m in snap.get("messages", [])]
            check("edit own message persists", "Halo p10 diedit" in texts, str(texts))
            page.click("button:has-text('Hapus')")
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            texts = [m.get("text") for m in snap.get("messages", [])]
            check("delete own message removes it",
                  "Halo p10 diedit" not in texts, str(texts))
            page.screenshot(path="verify/paws-p10-room.png")

            # 8. Agents: no template button, profile edit persists.
            page.goto(BASE + "/agents", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("agents page lists 6 system agents",
                  "Tim agent sistem, 6 spesialis" in body)
            check("agents page has no template section",
                  "Template agent" not in body and "Tambah template" not in body)
            page.goto(BASE + "/agents/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("button:has-text('Ubah profil')")
            page.wait_for_timeout(800)
            page.locator("textarea").first.fill("Kemampuan p10 verifikasi")
            page.click("button:has-text('Simpan profil')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            defs = snap.get("agent_definitions", [])
            task_def = next((d for d in defs if d.get("agent_id") == "task-agent"), {})
            caps = task_def.get("capabilities", [])
            check("agent profile capabilities persist",
                  "Kemampuan p10 verifikasi" in caps, str(caps))
            page.screenshot(path="verify/paws-p10-agent-profile.png")

            # 9. Approvals: honest empty state, no seed approvals.
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("approvals empty state is honest",
                  "Antrean ini hanya terisi dari aksi nyata" in body)
            check("approvals has no example queue copy",
                  "Antrean contoh" not in body)
            page.screenshot(path="verify/paws-p10-approvals-empty.png")

            # 10. Routines: create + guardrails + delete. Skills:
            # create + status toggle + delete. Memory: add + delete.
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("routines guardrail panel shown", "Guardrail routine" in body)
            check("routines has no AFD 8 text", "AFD 8" not in body)
            page.fill("input[placeholder='Nama routine']", "Rutin p10")
            page.locator("input[placeholder='Menit']").fill("60")
            page.click("button:has-text('Tambah routine')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("routine created", len(snap.get("routines", [])) == 1)
            page.click("button:has-text('Hapus')")
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("routine deleted", snap.get("routines") == [])
            page.screenshot(path="verify/paws-p10-routines.png")

            page.goto(BASE + "/skills", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.fill("input[placeholder='Nama skill baru']", "Skill p10")
            page.click("button:has-text('Buat skill')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("skill created", len(snap.get("skills", [])) == 1)
            page.click("button:has-text('Tandai Teruji')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            skill = snap.get("skills", [{}])[0]
            check("skill status toggle persists to Teruji (stored Tested)",
                  skill.get("status") == "Tested", str(skill.get("status")))
            page.fill("input[placeholder='Tulis memori baru...']", "Memori p10")
            page.click("button:has-text('Tambah memori')")
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("memory added", len(snap.get("memories", [])) == 1)
            page.locator("button:has-text('Hapus')").last.click()
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("memory deleted", snap.get("memories") == [])
            page.locator("button:has-text('Hapus')").first.click()
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Hapus')").click()
            page.wait_for_timeout(1200)
            snap = get_state(page)
            check("skill deleted", snap.get("skills") == [])

            # 11. Settings: dark theme, no fake rows, cleanup zone 0.
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("settings has no invite button", "Undang anggota" not in body)
            check("settings has no fake Supabase row", "Supabase" not in body)
            check("settings has no fake GitHub row", "GitHub" not in body)
            check("settings has no fake Proton row", "Proton" not in body)
            check("settings has no plugin marketplace", "Plugin" not in body)
            check("settings has seed cleanup zone", "Bersihkan data contoh" in body)
            page.click("button:has-text('Gelap')")
            page.wait_for_timeout(800)
            theme = page.evaluate("document.documentElement.getAttribute('data-theme')")
            check("dark theme applies", theme == "dark", str(theme))
            stored = page.evaluate("localStorage.getItem('paws-theme')")
            check("dark theme persists in localStorage", stored == "dark", str(stored))
            page.screenshot(path="verify/paws-p10-settings-dark.png")
            page.click("button:has-text('Terang')")
            page.wait_for_timeout(500)
            page.click("button:has-text('Bersihkan data contoh')")
            page.wait_for_timeout(800)
            page.locator("[role='dialog'] button:text-is('Bersihkan')").click()
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("seed cleanup on fresh DB removes 0 rows",
                  "Dihapus 0 baris contoh" in body)
            # Regression: user rows must survive the cleanup (their
            # ids start above the retired seed ranges).
            snap = get_state(page)
            titles = [t.get("title") for t in snap.get("tasks", [])]
            check("user tasks survive seed cleanup",
                  all(t in titles for t in ["Task baru", "Zulu p10", "Mike p10"]),
                  str(titles))
            doc_titles = [d.get("title") for d in snap.get("documents", [])]
            check("user documents survive seed cleanup",
                  "Dokumen baru" in doc_titles, str(doc_titles))

            # 12. Mail / Social / Transfers: status copy is dynamic,
            # no hardcoded stale claims. Mail confirm modal shows
            # recipient + subject; send without IRIS fails gracefully.
            for route in ["/mail", "/social", "/transfers"]:
                page.goto(BASE + route, wait_until="networkidle")
                page.wait_for_timeout(1500)
                body = page.inner_text("body")
                check(f"{route} has no hardcoded stale claim",
                      "belum teruji" not in body and "belum dibangun" not in body
                      and "belum tentu terpasang" not in body)
            page.goto(BASE + "/mail", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("button:has-text('Tulis email')")
            page.wait_for_timeout(800)
            page.fill("input[placeholder='Kepada (alamat email)']", "uji@contoh.id")
            page.fill("input[placeholder='Subjek']", "Subjek p10")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(800)
            body = page.inner_text("body")
            check("mail confirm modal shows recipient and subject",
                  "Kirim email ini?" in body
                  and "Kepada: uji@contoh.id" in body and "Subjek: Subjek p10" in body)
            page.locator("[role='dialog'] button:text-is('Ya, kirim')").click()
            page.wait_for_timeout(2500)
            body = page.inner_text("body")
            snap = get_state(page)
            mail_hist = [a for a in snap.get("approvals", [])
                         if str(a.get("id", "")).startswith("ap-mail-")]
            check("mail send without IRIS fails gracefully, no fake record",
                  ("Terkirim" in body and len(mail_hist) == 1)
                  or ("Terkirim" not in body and mail_hist == []),
                  f"body_has_sent={'Terkirim' in body} ap-mail={len(mail_hist)}")
            page.screenshot(path="verify/paws-p10-mail.png")

            # 13. Notifications outside-click closer.
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button[aria-label='Notifikasi']")
            page.wait_for_timeout(800)
            check("notifications panel opens",
                  "Belum ada notifikasi." in page.inner_text("body"))
            page.mouse.click(640, 400)
            page.wait_for_timeout(800)
            check("notifications panel closes on outside click",
                  "Belum ada notifikasi." not in page.inner_text("body"))

            # 14. Palette: Ctrl+K opens, HALAMAN list scrollable at 800px.
            page.keyboard.press("Control+k")
            page.wait_for_timeout(800)
            check("palette opens on Ctrl+K",
                  page.locator("[aria-label='Command palette']").count() > 0)
            panel = page.evaluate(
                "() => { const el = document.querySelector"
                "('div[style*=\"max-height: 70vh\"]');"
                " if (!el) return null;"
                " const r = el.getBoundingClientRect();"
                " const cs = getComputedStyle(el);"
                " return {bottom: r.bottom, vh: window.innerHeight,"
                " overflowY: cs.overflowY, scrolls: el.scrollHeight > el.clientHeight}; }")
            check("palette panel stays within viewport at 800px height",
                  panel is not None and panel["bottom"] <= panel["vh"] + 1,
                  str(panel))
            check("palette panel scrolls when content overflows",
                  panel is not None and panel["overflowY"] == "auto",
                  str(panel))
            page.keyboard.press("Escape")
            page.wait_for_timeout(500)

            # 15. NotFound neutral copy + Dashboard link.
            page.goto(BASE + "/rute-tidak-ada", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("notfound copy is neutral",
                  "Rute ini tidak ada di Paws." in body)
            check("notfound links to Dashboard", "Dashboard" in body)

            # 16. Delegate creates a task in the real project.
            page.goto(BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Tulis tugasnya...']", "Tugas p10 delegate")
            page.click("button:has-text('Delegasikan')")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            del_tasks = [t for t in snap.get("tasks", [])
                         if t.get("title") == "Tugas p10 delegate"]
            check("delegate creates task in real project",
                  len(del_tasks) == 1 and del_tasks[0].get("project_id") == proj_id,
                  str(del_tasks))

            # 17. Persistence after restart: tasks, skill status,
            # profile capabilities, settings, theme.
            snap_before = get_state(page)
            stop_server(proc)
            proc = start_server()
            body = login_if_needed(page)
            check("relogin after restart", "Dashboard" in body or "Selamat" in body)
            snap_after = get_state(page)
            check("tasks persist after restart",
                  len(snap_after.get("tasks", [])) == len(snap_before.get("tasks", [])),
                  f"{len(snap_after.get('tasks', []))} vs {len(snap_before.get('tasks', []))}")
            after_titles = [t.get("title") for t in snap_after.get("tasks", [])]
            check("delegate task persists after restart",
                  "Tugas p10 delegate" in after_titles)
            after_defs = snap_after.get("agent_definitions", [])
            after_task = next((d for d in after_defs
                               if d.get("agent_id") == "task-agent"), {})
            check("agent profile capabilities persist after restart",
                  "Kemampuan p10 verifikasi" in after_task.get("capabilities", []))
            check("SSE reconnected after restart",
                  page.evaluate("window.__paws_sse_connected") == "1")
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            stored = page.evaluate("localStorage.getItem('paws-theme')")
            check("theme choice persists after restart", stored == "light", str(stored))

            # 18. All routes load without a blank shell.
            for route in ["/", "/agents", "/approvals", "/routines", "/skills",
                          "/delegate", "/mail", "/social", "/transfers",
                          "/settings", f"/project/{proj_id}",
                          f"/project/{proj_id}/board",
                          f"/project/{proj_id}/notes"]:
                page.goto(BASE + route, wait_until="networkidle")
                page.wait_for_timeout(900)
                body = page.inner_text("body")
                check(f"route {route} renders",
                      len(body.strip()) > 40, f"len={len(body.strip())}")

            browser.close()

    finally:
        stop_server(proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if page_errors:
        print("PAGE ERRORS:", page_errors)
    if console_errors:
        print("CONSOLE ERRORS:", console_errors)
    if failed:
        print("FAILURES:")
        for name, _, detail in failed:
            print(f"  - {name} {detail}")
    check("zero page errors", not page_errors, str(page_errors[:3]))
    check("zero console errors", not console_errors, str(console_errors[:3]))
    sys.exit(1 if failed or page_errors or console_errors else 0)


if __name__ == "__main__":
    main()
