"""Paws Phase 20 sandbox verification: Policy form (D3), routine
watcher toggle, re-enable reset, stale last_error, dev controls
removed.

Server is started by this script itself (scratch DB + scratch port
8191, stopped afterwards). Hermes executor stays OFF (no mock
needed for item 4: the Runner API is driven directly with the
runner token). Routine due times are seeded through the scratch
SQLite file while the server is stopped (test-side seeding, NOT a
production backdoor).

Phases:
  1. Dev controls gone: Routines has no "Simulasikan kegagalan"
     / "Catat berhasil", Approvals has no "UJI GATEWAY", Room has
     no "Buat kartu progres (simulasi run)".
  2. Policy form (D3): add a rule via the form (Routine may
     send_mail), it appears in the list and one audit row is
     written; empty name is refused with the server's message
     and adds nothing; edit it to Deny; delete it (two-step);
     each change leaves an audit row.
  3. last_error: claim a task as mus, report Failed -> status
     shows the error; claim again, report Result -> status
     shows last_error null.
  4. Watcher toggle: Settings shows the switch ON by default.
     A routine due in the past runs while ON (task created).
     Switch OFF, restart (persistence), routine due in the past
     does NOT run. Switch ON again, it runs.
  5. Re-enable reset: 10 failures through the endpoint auto-off
     a routine; re-enabling it from the UI resets failure_count
     to 0 and clears last_failure/diagnosis; one more failure
     only counts to 1 and leaves it enabled.
  Zero page/console errors throughout.
"""
import json
import os
import sqlite3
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

BASE = "http://127.0.0.1:8191"
DB = "/tmp/paws_p20_verify.db"
PASSWORD = "paws-p20-verify"
RUNNER_TOKEN = "p20-runner-token"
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
    env["PAWS_PORT"] = "8191"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p20_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8191), "paws-server did not listen"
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


def runner_get(page, path):
    return page.evaluate(
        """async (path) => {
            const r = await fetch(path, {headers: {Authorization: 'Bearer """ + RUNNER_TOKEN + """'}});
            return {status: r.status, body: await r.json()};
        }""",
        path,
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


def post_routine_failure(page, routine_id, reason="timeout"):
    return page.evaluate(
        """async ([id, reason]) => {
            const r = await fetch(`/api/routines/${id}/failure`, {
                method: 'POST',
                headers: {'Content-Type': 'application/json'},
                body: JSON.stringify({reason}),
            });
            return r.ok;
        }""",
        [routine_id, reason],
    )


def wait_for(page, desc, fn, timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(1)
    raise AssertionError(f"timeout waiting for {desc}")


def routine_by_name(snap, name):
    return next((r for r in snap.get("routines", [])
                 if r.get("name") == name), None)


def rule_by_name(snap, name):
    return next((r for r in snap.get("policy_rules", [])
                 if r.get("name") == name), None)


def sql_seed(fn):
    con = sqlite3.connect(DB)
    try:
        fn(con)
        con.commit()
    finally:
        con.close()


def ensure_logged_in(page):
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    if "Kata sandi" in body and "Masuk" in body:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
    body = text(page)
    assert "Dashboard" in body or "Selamat" in body, f"not logged in: {body[:300]}"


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


def create_routine_ui(page, name, minutes):
    page.goto(BASE + "/routines", wait_until="networkidle")
    page.wait_for_timeout(1000)
    page.fill("input[placeholder='Nama routine']", name)
    page.fill("input[placeholder='Menit']", str(minutes))
    page.click("button:has-text('Tambah routine')")
    page.wait_for_timeout(1200)


def watcher_switch_checked(page):
    # PawsSwitch renders a native checkbox input inside the
    # toggle row; read its checked state from the DOM.
    return page.evaluate(
        """() => {
            const row = [...document.querySelectorAll('.toggle-row')]
                .find(el => el.textContent.includes('Routine watcher jalan'));
            if (!row) return null;
            const input = row.querySelector('input[type=checkbox], [role=switch]');
            if (!input) return null;
            return input.checked !== undefined ? input.checked
                : input.getAttribute('aria-checked') === 'true';
        }"""
    )


def set_watcher_switch(page, want):
    # Click the switch itself (not the label text) until the
    # DOM state matches. The Settings effect persists the flip
    # through the snapshot push, so also wait until the SERVER
    # reports the new value: the push is async, and stopping
    # the server mid-push loses the flip (seen once in a p20
    # run: the switch showed OFF but the DB still had 1).
    for _ in range(3):
        current = watcher_switch_checked(page)
        if current is None:
            raise AssertionError("watcher switch not found")
        if current == want:
            break
        page.evaluate(
            """() => {
                const row = [...document.querySelectorAll('.toggle-row')]
                    .find(el => el.textContent.includes('Routine watcher jalan'));
                const input = row.querySelector('input[type=checkbox], [role=switch]');
                input.click();
            }"""
        )
        page.wait_for_timeout(1500)
    else:
        raise AssertionError(f"watcher switch did not become {want}")
    deadline = time.time() + 15
    while time.time() < deadline:
        snap = get_state(page)
        if snap.get("settings", {}).get("routine_watcher_enabled") == want:
            return
        time.sleep(0.5)
    raise AssertionError(f"server never confirmed watcher={want}")


def ensure_room(page):
    # Fresh DBs have no seed projects (Phase 10); create one
    # through the Dashboard like a real user would.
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
    return project, rooms[0]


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
                # 400 is the deliberate empty-name validation in
                # phase 2 (the form POST is refused by the server).
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)

            # ---- Phase 1: dev controls gone ----
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("routines: no Simulasikan kegagalan button",
                  "Simulasikan kegagalan" not in body)
            check("routines: no Catat berhasil button",
                  "Catat berhasil" not in body)
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("approvals: no UJI GATEWAY section",
                  "UJI GATEWAY" not in body)
            snap = get_state(page)
            project, room = ensure_room(page)
            page.goto(BASE + f"/project/{project['id']}/room/{room['id']}",
                      wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("room: no Buat kartu progres button",
                  "Buat kartu progres" not in body)
            check("room: progress cards section still present",
                  "Kartu progres" in body)

            # ---- Phase 2: Policy form (D3) ----
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("policy: form present",
                  count(page, "input[placeholder^='Nama aturan']") == 1
                  and count(page, "button:has-text('Tambah aturan')") == 1)
            page.fill("input[placeholder='Nama aturan, mis. Routine boleh kirim email']",
                      "P20 routine boleh kirim")
            page.fill("input[placeholder='Tool, mis. send_mail']", "send_mail")
            page.locator("select[aria-label='Pemicu']").select_option("Routine")
            page.click("button:has-text('Tambah aturan')")
            snap = wait_for(
                page, "rule appears",
                lambda s: rule_by_name(s, "P20 routine boleh kirim") is not None)
            rule = rule_by_name(snap, "P20 routine boleh kirim")
            check("policy: rule added via form",
                  rule is not None
                  and rule.get("tool") == "send_mail"
                  and rule.get("initiator") == "Routine"
                  and rule.get("effect") == "Allow",
                  json.dumps(rule))
            page.wait_for_timeout(1200)
            body = text(page)
            check("policy: new rule row visible in UI",
                  "P20 routine boleh kirim" in body)
            snap = get_state(page)
            audit = [a for a in snap.get("policy_audit", [])
                     if a.get("tool") == "policy_rule"
                     and "Tambah aturan" in (a.get("command") or "")]
            check("policy: add written to audit log",
                  len(audit) >= 1, json.dumps(audit[-1] if audit else None))
            page.screenshot(path="verify/paws-p20-approvals.png")

            # Validation: empty name is refused, nothing added.
            page.fill("input[placeholder='Tool, mis. send_mail']", "send_mail")
            page.click("button:has-text('Tambah aturan')")
            page.wait_for_timeout(1200)
            body = text(page)
            check("policy: empty name refused with message",
                  "Nama aturan wajib diisi" in body)
            snap = get_state(page)
            # pol1 already denies send_mail for Routine, so the
            # new Allow makes two matching rules; deny still wins
            # at the gateway (fail-closed), the form only records
            # the Allow. The refused add must not add a third.
            check("policy: refused add adds no rule",
                  len([r for r in snap.get("policy_rules", [])
                       if r.get("tool") == "send_mail"
                       and r.get("initiator") == "Routine"]) == 2)

            # Edit: flip it to Deny.
            page.locator(".list-row:has-text('P20 routine boleh kirim')") \
                .locator("button:has-text('Ubah')").click()
            page.wait_for_timeout(800)
            check("policy: edit fills the form",
                  page.locator(
                      "input[placeholder='Nama aturan, mis. Routine boleh kirim email']"
                  ).input_value() == "P20 routine boleh kirim")
            page.locator("select[aria-label='Effect']").select_option("Deny")
            page.click("button:has-text('Simpan perubahan')")
            snap = wait_for(
                page, "rule flipped to Deny",
                lambda s: (rule_by_name(s, "P20 routine boleh kirim") or {})
                .get("effect") == "Deny")
            rule = rule_by_name(snap, "P20 routine boleh kirim")
            check("policy: edit to Deny persisted",
                  rule is not None and rule.get("effect") == "Deny",
                  json.dumps(rule))
            snap = get_state(page)
            audit = [a for a in snap.get("policy_audit", [])
                     if a.get("tool") == "policy_rule"
                     and "Ubah aturan" in (a.get("command") or "")]
            check("policy: edit written to audit log",
                  len(audit) >= 1, json.dumps(audit[-1] if audit else None))

            # Delete: two-step, then gone + audited.
            page.locator(".list-row:has-text('P20 routine boleh kirim')") \
                .locator("button:has-text('Hapus')").click()
            page.wait_for_timeout(600)
            check("policy: delete asks confirmation first",
                  count(page, "button:has-text('Yakin hapus?')") == 1)
            page.locator("button:has-text('Yakin hapus?')").click()
            snap = wait_for(
                page, "rule deleted",
                lambda s: rule_by_name(s, "P20 routine boleh kirim") is None)
            check("policy: rule deleted via form", True)
            snap = get_state(page)
            audit = [a for a in snap.get("policy_audit", [])
                     if a.get("tool") == "policy_rule"
                     and "Hapus aturan" in (a.get("command") or "")]
            check("policy: delete written to audit log",
                  len(audit) >= 1, json.dumps(audit[-1] if audit else None))

            # ---- Phase 3: last_error cleared on success ----
            page.goto(BASE + "/tasks", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='Mau dikerjakan apa?']",
                      "Tugas runner p20")
            page.click("button:has-text('Serahkan')")
            page.wait_for_timeout(1500)
            snap = get_state(page)
            queued = next((q for q in snap.get("queue_items", [])
                           if q.get("title") == "Tugas runner p20"), None)
            assert queued is not None, "queue item missing"
            claim = runner_post(page, "/api/runner/claim",
                                {"queue_id": queued["id"], "runner": "mus"})
            check("runner: mus claim succeeds",
                  claim["status"] == 200, json.dumps(claim))
            fail = runner_post(page, "/api/runner/report",
                               {"queue_id": queued["id"], "runner": "mus",
                                "outcome": "failed",
                                "summary": "FreeUsageLimitError",
                                "detail": "429 dari provider."})
            check("runner: mus report failed succeeds",
                  fail["status"] == 200, json.dumps(fail))
            status = runner_get(page, "/api/runner/status")
            mus = next((r for r in status["body"].get("runners", [])
                        if r.get("runner") == "mus"), {})
            check("runner: last_error recorded after failure",
                  mus.get("last_error") == "FreeUsageLimitError",
                  json.dumps(mus))
            claim = runner_post(page, "/api/runner/claim",
                                {"queue_id": queued["id"], "runner": "mus"})
            check("runner: mus re-claim succeeds",
                  claim["status"] == 200, json.dumps(claim))
            report = runner_post(page, "/api/runner/report",
                                 {"queue_id": queued["id"], "runner": "mus",
                                  "outcome": "result",
                                  "summary": "Selesai.",
                                  "detail": ""})
            check("runner: mus report result succeeds",
                  report["status"] == 200, json.dumps(report))
            status = runner_get(page, "/api/runner/status")
            mus = next((r for r in status["body"].get("runners", [])
                        if r.get("runner") == "mus"), {})
            check("runner: last_error cleared after success",
                  mus.get("last_error") is None, json.dumps(mus))
            snap = get_state(page)
            task = next((t for t in snap.get("tasks", [])
                         if t.get("title") == "Tugas runner p20"), {})
            check("runner: task Done after success",
                  task.get("status") == "Done", json.dumps(task))

            # ---- Phase 4: watcher toggle ----
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("watcher: toggle present in Settings",
                  "Routine watcher jalan" in body)
            check("watcher: toggle ON by default",
                  watcher_switch_checked(page) is True)
            page.screenshot(path="verify/paws-p20-settings.png")
            create_routine_ui(page, "Cek watcher p20", 60)
            snap = get_state(page)
            routine_w = routine_by_name(snap, "Cek watcher p20")
            check("watcher: routine created", routine_w is not None)
            # ON: due in the past -> task created on next tick.
            stop(proc)
            proc = None

            def seed_w(con):
                con.execute(
                    "UPDATE routines SET next_due_epoch = ? WHERE id = ?",
                    (int(time.time()) - 120, routine_w["id"]))

            sql_seed(seed_w)
            proc = start_server()
            ensure_logged_in(page)
            snap = wait_for(
                page, "watcher ON runs due routine",
                lambda s: any(t.get("title") == "Cek watcher p20"
                            for t in s.get("tasks", [])))
            check("watcher: ON runs due routine (task created)", True)
            # OFF: switch off in Settings, restart (persistence),
            # due in the past again -> no new task.
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            set_watcher_switch(page, False)
            check("watcher: switch flips OFF",
                  watcher_switch_checked(page) is False)
            stop(proc)
            proc = None

            def seed_w2(con):
                con.execute(
                    "UPDATE routines SET next_due_epoch = ? WHERE id = ?",
                    (int(time.time()) - 120, routine_w["id"]))

            sql_seed(seed_w2)
            proc = start_server()
            ensure_logged_in(page)
            snap = get_state(page)
            check("watcher: server still OFF right after restart",
                  snap.get("settings", {}).get("routine_watcher_enabled") is False,
                  json.dumps(snap.get("settings")))
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("watcher: OFF persists across restart",
                  watcher_switch_checked(page) is False)
            snap = get_state(page)
            tasks_before = [t for t in snap.get("tasks", [])
                            if t.get("title") == "Cek watcher p20"]
            page.wait_for_timeout(8000)
            snap = get_state(page)
            tasks_after = [t for t in snap.get("tasks", [])
                           if t.get("title") == "Cek watcher p20"]
            check("watcher: OFF runs nothing",
                  len(tasks_after) == len(tasks_before),
                  f"before={len(tasks_before)} after={len(tasks_after)}")
            # ON again: it runs.
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            set_watcher_switch(page, True)
            check("watcher: switch flips ON again",
                  watcher_switch_checked(page) is True)
            snap = wait_for(
                page, "watcher ON again runs due routine",
                lambda s: len([t for t in s.get("tasks", [])
                               if t.get("title") == "Cek watcher p20"])
                > len(tasks_after))
            check("watcher: ON again runs due routine", True)

            # ---- Phase 5: re-enable resets the failure record ----
            create_routine_ui(page, "Rutin gagal p20", 60)
            snap = get_state(page)
            routine_f = routine_by_name(snap, "Rutin gagal p20")
            check("reset: routine created", routine_f is not None)
            for _ in range(10):
                assert post_routine_failure(page, routine_f["id"]), \
                    "failure endpoint failed"
                page.wait_for_timeout(200)
            snap = wait_for(
                page, "routine auto-off after 10 failures",
                lambda s: (lambda r: r is not None and r.get("enabled") is False
                           and r.get("failure_count") == 10)
                (routine_by_name(s, "Rutin gagal p20")))
            routine_f = routine_by_name(snap, "Rutin gagal p20")
            check("reset: auto-off after 10 failures",
                  routine_f.get("enabled") is False
                  and routine_f.get("failure_count") == 10,
                  json.dumps(routine_f))
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("reset: auto-off badge visible",
                  "Dimatikan otomatis setelah 10 kegagalan beruntun" in body)
            check("reset: badge mentions counter reset",
                  "penghitung kegagalan direset ke 0" in body)
            page.locator(
                "input[aria-label='Aktifkan routine Rutin gagal p20']"
            ).check()
            snap = wait_for(
                page, "re-enable resets failure record",
                lambda s: (lambda r: r is not None and r.get("enabled") is True
                           and r.get("failure_count") == 0
                           and r.get("last_failure") is None
                           and r.get("diagnosis") is None)
                (routine_by_name(s, "Rutin gagal p20")))
            routine_f = routine_by_name(snap, "Rutin gagal p20")
            check("reset: re-enable resets count + reason + diagnosis",
                  routine_f.get("failure_count") == 0
                  and routine_f.get("last_failure") is None
                  and routine_f.get("diagnosis") is None
                  and routine_f.get("enabled") is True,
                  json.dumps(routine_f))
            assert post_routine_failure(page, routine_f["id"]), \
                "failure endpoint failed"
            snap = wait_for(
                page, "one failure after reset",
                lambda s: (routine_by_name(s, "Rutin gagal p20") or {})
                .get("failure_count") == 1)
            routine_f = routine_by_name(snap, "Rutin gagal p20")
            check("reset: one failure after reset counts to 1, stays on",
                  routine_f.get("failure_count") == 1
                  and routine_f.get("enabled") is True,
                  json.dumps(routine_f))

            browser.close()
    finally:
        stop(proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} passed, "
          f"{len(failed)} failed")
    if page_errors:
        print(f"PAGE ERRORS ({len(page_errors)}):")
        for e in page_errors[:10]:
            print("  " + e)
    if console_errors:
        print(f"CONSOLE ERRORS ({len(console_errors)}):")
        for e in console_errors[:10]:
            print("  " + e)
    if failed or page_errors or console_errors:
        sys.exit(1)


if __name__ == "__main__":
    main()
