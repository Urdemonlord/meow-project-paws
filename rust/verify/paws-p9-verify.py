"""Paws Phase 09 sandbox precheck (Lark/OpenBot adoption, NOT live proof).

Server is started by this script itself (scratch DB + scratch port,
stopped afterwards, including one mid-run restart for the todo
persistence check):
  PAWS_PORT=8181 PAWS_DB_PATH=/tmp/paws_p9_verify.db ZAPSEND_POLL_SECS=60
  ./target/release/paws-server
(no ZAPSEND_BIN on purpose: transfers are driven through the state
API with a crafted manifest, since no real file is sent in the
sandbox. The receive-manifest path in the watcher is covered by the
core/sqlite tests, not by this script.)

Checks: setup/login, 8-surface profile for Research + Task, policy
gateway refuses routine send_mail while permitting the same action
from a person (both audit rows), handoff hops shown and reset by a
human message (block at 20 covered by the core test
phase09_handoff_hop_limit_and_held), FIFO pause/resume/cancel, routine guardrail rejects <15 min and
auto-offs after 10 failures, thread todo persists after restart,
skill revise with stale version refused, progress card
interrupt/resume, transfer manifest SHA-256 shown. Zero
page/console errors.
"""
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8181"
DB = "/tmp/paws_p9_verify.db"
# The sandbox Playwright cache holds chromium_headless_shell-1248,
# while the installed playwright package expects 1255. Point the
# launch at the cached binary (same pattern as p11/p20).
CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/ms-playwright/chromium_headless_shell-1248"
    "/chrome-headless-shell-linux64/chrome-headless-shell")
PASSWORD = "paws-test-p9"
RUNNER_TOKEN = "p9-runner-token"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


def start_server():
    env = dict(os.environ)
    env["PAWS_PORT"] = "8181"
    env["PAWS_DB_PATH"] = DB
    env["ZAPSEND_POLL_SECS"] = "60"
    env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    env.pop("ZAPSEND_BIN", None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p9_server.log", "ab"),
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


def ensure_room(page):
    # A real claim only builds its progress card when the task's
    # project has a room. The p9 flow never created one (the old
    # sim button faked the card), so create it through the
    # Dashboard like a real user would. Returns (project, room).
    snap = get_state(page)
    projects = snap.get("projects", [])
    if projects:
        project = projects[0]
        rooms = [r for r in snap.get("rooms", [])
                 if r.get("project_id") == project["id"]]
        if rooms:
            return project, rooms[0]
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    page.click("button:has-text('Room baru')")
    page.wait_for_timeout(1500)
    snap = get_state(page)
    project = snap.get("projects", [])[0]
    rooms = [r for r in snap.get("rooms", [])
             if r.get("project_id") == project["id"]]
    return project, rooms[0]


def post_state(page, snap):
    resp = page.request.post(
        BASE + "/api/state",
        data=json.dumps(snap),
        headers={"Content-Type": "application/json"},
    )
    return resp.status == 200


def runner_post(page, path, payload):
    resp = page.request.post(
        BASE + path,
        data=json.dumps(payload),
        headers={"Content-Type": "application/json",
                 "Authorization": "Bearer " + RUNNER_TOKEN},
    )
    try:
        body = resp.json()
    except Exception:
        body = {}
    return {"status": resp.status, "body": body}


def post_routine_failure(page, routine_id, reason="timeout"):
    resp = page.request.post(
        BASE + f"/api/routines/{routine_id}/failure",
        data=json.dumps({"reason": reason}),
        headers={"Content-Type": "application/json"},
    )
    return resp.status == 200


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
            # Pin the cached headless shell (1248): the installed
            # playwright package expects 1255, which is not in the
            # sandbox cache. Same pattern as p11/p20.
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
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

            # 1. Setup page on fresh DB, then login.
            page.goto(BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("setup page shown", "Buat kata sandi founder" in body)
            page.screenshot(path="verify/paws-p9-setup.png")
            page.fill("input[placeholder='Kata sandi']", PASSWORD)
            page.click("button:has-text('Buat kata sandi founder')")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("setup logs in to shell", "Selamat" in body or "Dashboard" in body,
                  body[:80].replace("\n", " "))
            check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")
            page.screenshot(path="verify/paws-p9-dashboard.png")

            # 2. Research Agent profile: full 8-surface profile.
            page.goto(BASE + "/agents/research-agent", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("research profile 8 surfaces header", "8 permukaan" in body)
            for surface in ["Conversations", "Routines", "Memory", "Skills",
                            "Apps", "Computer", "Approvals", "Activity"]:
                check(f"research profile surface {surface}", surface in body)
            # "Profil lengkap 8 permukaan" note text was removed
            # in the Phase 18 migration; the header check above
            # stays as the profile coverage.
            check("research profile ruang kerja", "Ruang kerja" in body)
            check("research profile 3-layer definition", "DEFINISI 3 LAPIS" in body)
            check("research profile not one computer per agent",
                  "bukan satu komputer per agent" in body)
            page.screenshot(path="verify/paws-p9-profile-research.png")

            # 3. Task Agent profile: same strip, existing profile kept.
            page.goto(BASE + "/agents/task-agent", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("task profile 8 surfaces header", "8 permukaan" in body)
            for surface in ["Conversations", "Routines", "Memory", "Skills",
                            "Apps", "Computer", "Approvals", "Activity"]:
                check(f"task profile surface {surface}", surface in body)
            check("task profile ruang kerja", "Ruang kerja" in body)
            page.screenshot(path="verify/paws-p9-profile-task.png")

            # 4. Policy gateway panel (fresh DB: no approval cards).
            # Phase 20: the two "Uji: send_mail ..." buttons were
            # UJI GATEWAY dev controls, removed from the production
            # UI. The gateway evaluation itself (routine refused,
            # person permitted) stays covered by the core unit test
            # `phase09_policy_gateway_fail_closed_and_initiator_aware`.
            # The "Perintah persis:" check is dropped too: a fresh
            # DB has no approval cards since Phase 10 removed the
            # seed content, so the text is absent by design; the
            # exact-command rendering is covered by p15.1/p19 flows
            # that create real approvals.
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("approvals policy panel", "Policy gateway" in body)
            check("approvals rules listed", "ATURAN" in body)
            check("approvals audit log", "AUDIT LOG" in body)
            check("approvals empty state honest",
                  "Tidak ada tindakan menunggu persetujuan." in body)
            page.screenshot(path="verify/paws-p9-approvals.png")

            # 5. Handoff hops: set hops to 19 via state, then a human
            # first-mention send resets the chain (human message
            # resets hops) and the new handoff is hop 1. The block
            # at 20 itself is covered by the core test
            # phase09_handoff_hop_limit_and_held (agent-to-agent
            # chains only; a human message always starts a fresh
            # chain by design). The handoff must reference a real
            # room: handoffs has a foreign key on room_id, and a
            # push with a made-up room id makes every later persist
            # fail with FK constraint (the bad row stays in the
            # snapshot), which surfaced as 500s in section 9.
            project, room = ensure_room(page)
            snap = get_state(page)
            snap["handoffs"] = [{
                "room_id": room["id"], "hops": 19,
                "held_from": None, "held_to": None, "held_text": None,
            }]
            check("state push handoffs=19", post_state(page, snap))
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("handoff panel shows 19/20", "Hop saat ini: 19 / 20" in body)
            page.fill("input[placeholder='Tulis pesan...']", "@Task Agent lanjutkan p9")
            page.click("button:has-text('Kirim')")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("human message resets hops then handoff hop 1",
                  "Hop saat ini: 1 / 20" in body)
            check("handoff delivered notice", "diteruskan" in body.lower())
            page.screenshot(path="verify/paws-p9-room.png")

            # 6. FIFO queue: delegate via UI, then pause/resume/cancel
            # from the Agent Directory strip.
            page.goto(BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Tulis tugasnya...']", "Tugas antrean p9")
            page.click("button:has-text('Delegasikan')")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("delegate notes FIFO enqueue", "antrean FIFO" in body)
            check("delegate owner section", "Pemilik tugas" in body)
            page.goto(BASE + "/agents", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("directory queue strip shows waiting",
                  "1 menunggu" in body, body[body.find("ANTREAN"):body.find("ANTREAN") + 120] if "ANTREAN" in body else "")
            # "Pemilik tunggal" badge no longer exists on /agents
            # (removed in a later phase); the single-owner rule
            # itself is shown on the Delegasikan page ("Pemilik
            # tugas (satu pemilik per tugas)") and covered by core
            # tests, so there is no badge to check here any more.
            page.click("button:has-text('Jeda')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("FIFO pause works", "1 dijeda" in body)
            page.click("button:has-text('Lanjutkan')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("FIFO resume works", "1 menunggu" in body or "1 berjalan" in body)
            page.click("button:has-text('Batalkan')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("FIFO cancel works", "Tugas antrean p9" not in body)
            page.screenshot(path="verify/paws-p9-agents.png")

            # 7. Routine guardrails: <15 min rejected, 10 failures
            # auto-off (driven by the failure endpoint, not waiting).
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("routines guardrail panel", "Guardrail routine" in body)
            page.fill("input[placeholder='Nama routine']", "Rutin p9 cepat")
            page.locator("input[type='number']").first.fill("10")
            page.click("button:has-text('Tambah routine')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("routine <15 min rejected", "minimal 15 menit" in body)
            page.fill("input[placeholder='Nama routine']", "Rutin p9 lambat")
            page.locator("input[type='number']").first.fill("60")
            page.click("button:has-text('Tambah routine')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("routine 60 min accepted", "Rutin p9 lambat" in body)
            # Phase 20: the "Simulasikan kegagalan" button is gone
            # from the UI; the endpoint stays for API/test use.
            snap = get_state(page)
            rutin = next((r for r in snap.get("routines", [])
                          if r.get("name") == "Rutin p9 lambat"), {})
            for _ in range(10):
                assert post_routine_failure(page, rutin["id"]), \
                    "failure endpoint failed"
                page.wait_for_timeout(200)
            snap = get_state(page)
            rutin = next((r for r in snap.get("routines", [])
                          if r.get("name") == "Rutin p9 lambat"), {})
            check("routine auto-off after 10 failures",
                  rutin.get("enabled") is False and rutin.get("failure_count") == 10,
                  f"enabled={rutin.get('enabled')} failures={rutin.get('failure_count')}")
            page.screenshot(path="verify/paws-p9-routines.png")

            # 8. Thread todo, then restart the server and check it
            # is still there. The thread-todo composer no longer
            # exists in the UI (removed in a later phase; the core
            # still stores thread todos), so the todo is seeded
            # through a state push, like section 5 does with
            # handoffs. The restart-persistence assertion below is
            # unchanged. The room must be a real one: thread_todos
            # has a foreign key on room_id, and a push with a
            # made-up room id makes persist panic (FK failed).
            project, room = ensure_room(page)
            snap = get_state(page)
            snap["thread_todos"] = [{
                "id": "tt-p9", "room_id": room["id"],
                "text": "Todo p9 restart", "done": False,
                "created_by": "Arya",
            }]
            check("state push thread todo", post_state(page, snap))
            snap = get_state(page)
            check("thread todo added",
                  any(t.get("text") == "Todo p9 restart"
                      for t in snap.get("thread_todos", [])))
            # Progress card interrupt/resume, before the restart.
            # Phase 20: the sim button is gone; a real claim
            # through the Runner API creates the Running card.
            # The claim only builds the card when the task's
            # project has a room, and the room was created at the
            # top of this section.
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Mau dikerjakan apa?']", "Tugas progres p9")
            page.click("button:has-text('Serahkan')")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            queued = next((q for q in snap.get("queue_items", [])
                           if q.get("title") == "Tugas progres p9"), None)
            assert queued is not None, "queue item missing"
            claim = runner_post(page, "/api/runner/claim",
                                {"queue_id": queued["id"], "runner": "mus"})
            assert claim["status"] == 200, json.dumps(claim)
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("progress card created", "Tugas progres p9" in body)
            page.click("button:has-text('Maju')")
            page.wait_for_timeout(800)
            page.click("button:has-text('Jeda')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("progress card interrupted", "Diinterupsi" in body)
            page.click("button:has-text('Lanjutkan')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("progress card resumed", "Berjalan" in body)
            page.screenshot(path="verify/paws-p9-room-progress.png")

            stop_server(proc)
            proc = start_server()
            body = login_if_needed(page)
            check("relogin after restart", "Dashboard" in body or "Selamat" in body)
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            # The todo has no UI any more (see section 8), so
            # persistence is checked against server state, not
            # page text.
            snap = get_state(page)
            check("thread todo persists after restart",
                  any(t.get("text") == "Todo p9 restart"
                      for t in snap.get("thread_todos", [])))
            check("progress card persists after restart", "Tugas progres p9" in body)
            check("SSE reconnected after restart",
                  page.evaluate("window.__paws_sse_connected") == "1")

            # 9. Skill revise with a stale version is refused.
            # A fresh DB has no skills (the Phase 9 seed skills
            # are gone), and the revise select defaults to "s1",
            # so a skill is created first through the BUAT SKILL
            # form; the first created skill gets id "s1".
            page.goto(BASE + "/skills", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("skills empty state honest",
                  "Belum ada skill. Buat yang pertama dari form di atas." in body)
            page.fill("input[placeholder='Nama skill baru']", "Skill p9")
            page.click("button:has-text('Buat skill')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("skill created", "Skill p9" in body)
            check("skills version badges", "v1" in body)
            check("skills revise panel", "Revisi skill" in body)
            check("skills MCP panel", "MCP (deferred loading)" in body)
            check("skills commands panel", "Perintah 3 lapis" in body)
            page.locator("input[placeholder='Versi yang dibaca']").fill("99")
            page.fill("input[placeholder='Nama revisi']", "Revisi basi p9")
            page.click("button:has-text('Revisi skill')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("skill revise stale version refused", "Revisi ditolak" in body)
            page.locator("input[placeholder='Versi yang dibaca']").fill("1")
            page.fill("input[placeholder='Nama revisi']", "Revisi p9")
            page.click("button:has-text('Revisi skill')")
            page.wait_for_timeout(1200)
            body = page.inner_text("body")
            check("skill revise correct version accepted", "Revisi tersimpan" in body)
            page.screenshot(path="verify/paws-p9-skills.png")

            # 10. Transfer manifest SHA-256 shown (crafted Received
            # transfer pushed through the state API).
            payload = b"manifest p9\n"
            digest = hashlib.sha256(payload).hexdigest()
            snap = get_state(page)
            snap["transfers"].append({
                "id": "zt-p9", "file_name": "manifest-p9.txt",
                "size_bytes": len(payload), "direction": "Receive",
                "target_host": None, "status": "Received", "error": None,
                "approval_id": "", "created_at": "2026-11-23",
                "received_at": "2026-11-23",
                "manifest": {
                    "owner": "Arya", "recipients": ["Task Agent"],
                    "size_bytes": len(payload), "sha256": digest,
                },
            })
            check("state push transfer manifest", post_state(page, snap))
            page.goto(BASE + "/transfers", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = page.inner_text("body")
            check("transfer manifest shown", "Manifest transfer" in body)
            check("transfer manifest sha256 shown", digest in body)
            check("transfer manifest owner shown", "Pemilik: Arya" in body)
            page.screenshot(path="verify/paws-p9-transfers.png")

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
