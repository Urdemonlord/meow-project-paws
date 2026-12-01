"""Paws Phase 19 sandbox verification: routine watcher (D1).

Server is started by this script itself (scratch DB + scratch port,
stopped afterwards). Hermes executor stays OFF (no mock needed).
Routine seeding for due times and the pol11 rule goes through the
scratch SQLite file while the server is stopped (test-side seeding,
NOT a production backdoor: the server never reads due times from
anywhere but its own store). The stale-push check goes through the
real POST /api/state path.

Phases:
  A. UI: create routine A (60 min) + floor rejection (10 min).
  B. UI: create routine B, 9x POST /api/routines/:id/failure
     (Phase 20: the "Simulasikan kegagalan" button is gone from
     the UI; the endpoint stays for API/test use).
     Stop, delete pol11 + set A/B due in the past, restart.
     B must auto-off on its 10th failure (policy refusal); A
     records 1 refusal and advances its due time. Routines page
     shows "Dimatikan otomatis" for B.
  C. Stop, restore pol11 + set A due in the past, restart.
     A must run through the policy gateway (Permitted, pol11)
     and create a task (title = routine name, body = description)
     in the first project + a linked queue item (runner None),
     reset its failure count, advance its due time, and log the
     run. A second tick must NOT fire it again.
  D. Stale push: POST the pre-run snapshot (due in the past, no
     task). The merge must keep the server due time + task +
     queue item.
  E. Cap: stop, insert 20 enabled routines due in the past,
     restart. The first 20 enabled routines run (A already ran,
     so 19 new tasks); the 21st is skipped with no failure and
     an advanced due time. A must not re-fire.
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

BASE = "http://127.0.0.1:8190"
DB = "/tmp/paws_p19_verify.db"
PASSWORD = "paws-p19-verify"
RUNNER_TOKEN = "p19-runner-token"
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
    env["PAWS_PORT"] = "8190"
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
        stdout=open("/tmp/paws_p19_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8190), "paws-server did not listen"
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


def post_state(page, snap):
    return page.evaluate(
        """async (snap) => {
            const r = await fetch('/api/state', {
                method: 'POST',
                headers: {'Content-Type': 'application/json'},
                body: JSON.stringify(snap),
            });
            return {status: r.status, body: await r.json()};
        }""",
        snap,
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


def sql_seed(fn):
    con = sqlite3.connect(DB)
    try:
        fn(con)
        con.commit()
    finally:
        con.close()


def ensure_logged_in(page):
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    if "Kata sandi" in body and "Masuk" in body:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
    body = text(page)
    assert "Dashboard" in body or "Selamat" in body, f"not logged in: {body[:300]}"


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


def create_routine_ui(page, name, minutes):
    page.goto(BASE + "/routines", wait_until="networkidle")
    page.wait_for_timeout(1000)
    page.fill("input[placeholder='Nama routine']", name)
    page.fill("input[placeholder='Menit']", str(minutes))
    page.click("button:has-text('Tambah routine')")
    page.wait_for_timeout(1200)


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

            # ---- Phase A: create A, floor rejection ----
            create_routine_ui(page, "Cek harian p19", 60)
            snap = get_state(page)
            routine_a = routine_by_name(snap, "Cek harian p19")
            check("A: routine created via UI",
                  routine_a is not None and routine_a.get("enabled") is True,
                  json.dumps(routine_a))
            # The watcher (poll 2s) may already have initialised
            # the due time by the time this check runs; either
            # way it must be unset or in the future, never due.
            check("A: due time unset or in the future, no early run",
                  routine_a is not None
                  and (routine_a.get("next_due_epoch") is None
                       or routine_a.get("next_due_epoch", 0) > time.time())
                  and not any(t.get("title") == "Cek harian p19"
                              for t in snap.get("tasks", [])),
                  json.dumps(routine_a))
            create_routine_ui(page, "Terlalu cepat p19", 10)
            body = text(page)
            check("floor: 10-minute routine rejected in UI",
                  "minimal 15 menit" in body)
            snap = get_state(page)
            check("floor: rejected routine not in store",
                  routine_by_name(snap, "Terlalu cepat p19") is None)

            # ---- Phase B: create B, 9 simulated failures ----
            create_routine_ui(page, "Rutin gagal p19", 60)
            snap = get_state(page)
            routine_b = routine_by_name(snap, "Rutin gagal p19")
            check("B: routine created via UI", routine_b is not None)
            # Phase 20: the "Simulasikan kegagalan" button is gone
            # from the UI; the endpoint stays for API/test use, so
            # the 9 failures go through it (same-origin fetch with
            # the session cookie, reason "timeout").
            for _ in range(9):
                ok = page.evaluate(
                    """async (id) => {
                        const r = await fetch(`/api/routines/${id}/failure`, {
                            method: 'POST',
                            headers: {'Content-Type': 'application/json'},
                            body: JSON.stringify({reason: 'timeout'}),
                        });
                        return r.ok;
                    }""",
                    routine_b["id"],
                )
                assert ok, "failure endpoint failed"
                page.wait_for_timeout(200)
            snap = wait_for(
                page, "B failure count 9",
                lambda s: (routine_by_name(s, "Rutin gagal p19") or {})
                .get("failure_count") == 9)
            routine_b = routine_by_name(snap, "Rutin gagal p19")
            check("B: 9 failures recorded, still enabled",
                  routine_b.get("failure_count") == 9
                  and routine_b.get("enabled") is True,
                  json.dumps(routine_b))
            routine_a = routine_by_name(snap, "Cek harian p19")

            # Stop, delete pol11, set A + B due in the past, restart.
            stop(proc)
            proc = None
            past = int(time.time()) - 120

            def seed_b(con):
                con.execute("DELETE FROM policy_rules WHERE id = 'pol11'")
                con.execute(
                    "UPDATE routines SET next_due_epoch = ? WHERE id IN (?, ?)",
                    (past, routine_a["id"], routine_b["id"]))

            sql_seed(seed_b)
            proc = start_server()
            ensure_logged_in(page)
            snap = wait_for(
                page, "B auto-off after 10th failure",
                lambda s: (lambda r: r is not None and r.get("enabled") is False
                           and r.get("failure_count") == 10)
                (routine_by_name(s, "Rutin gagal p19")))
            routine_b = routine_by_name(snap, "Rutin gagal p19")
            check("B: auto-off after 10 failures (policy refusal)",
                  routine_b.get("enabled") is False
                  and routine_b.get("failure_count") == 10,
                  json.dumps(routine_b))
            routine_a = routine_by_name(snap, "Cek harian p19")
            check("A: 1 policy refusal recorded, due advanced",
                  routine_a.get("failure_count") == 1
                  and routine_a.get("next_due_epoch", 0) > time.time()
                  and "tidak ada aturan" in (routine_a.get("last_failure") or ""),
                  json.dumps(routine_a))
            check("A: no task created from a refused run",
                  not any(t.get("title") == "Cek harian p19"
                          for t in snap.get("tasks", [])))
            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("B: auto-off badge visible on Routines page",
                  "Dimatikan otomatis setelah 10 kegagalan beruntun" in text(page))
            page.screenshot(path="verify/paws-p19-routines.png")

            # ---- Phase C: restore pol11, A due in the past ----
            stop(proc)
            proc = None

            def seed_c(con):
                con.execute(
                    "INSERT OR IGNORE INTO policy_rules "
                    "(id, name, tool, intent, agent, initiator, project, "
                    "pattern, effect, always_allow) VALUES "
                    "('pol11', 'Routine boleh buat task', 'create_task', "
                    "NULL, NULL, 'Routine', NULL, NULL, 'Allow', 0)")
                con.execute(
                    "UPDATE routines SET next_due_epoch = ? WHERE id = ?",
                    (int(time.time()) - 120, routine_a["id"]))

            sql_seed(seed_c)
            proc = start_server()
            ensure_logged_in(page)
            snap = wait_for(
                page, "A task created",
                lambda s: any(t.get("title") == "Cek harian p19"
                            for t in s.get("tasks", [])))
            task = next(t for t in snap["tasks"] if t["title"] == "Cek harian p19")
            project = snap["projects"][0]
            check("C: task title from routine name, first project",
                  task.get("project_id") == project["id"],
                  json.dumps(task))
            check("C: task body from routine description",
                  "Routine baru." in (task.get("description") or "")
                  and "routine Cek harian p19" in (task.get("description") or ""),
                  task.get("description"))
            check("C: task assigned to the routine agent",
                  task.get("assignee") == "Task Agent")
            queue = [q for q in snap.get("queue_items", [])
                     if q.get("task_id") == task["id"]]
            check("C: queue item linked to the task, runner None",
                  len(queue) == 1 and queue[0].get("runner") is None,
                  json.dumps(queue))
            audit = [a for a in snap.get("policy_audit", [])
                     if a.get("tool") == "create_task"
                     and a.get("initiator") == "Routine"]
            # Phase B left two Refused rows in the audit history;
            # the run that matters is the latest one: Permitted
            # via pol11.
            check("C: policy audit Permitted via pol11, initiator Routine",
                  any(a.get("decision") == "Permitted"
                      and a.get("rule_id") == "pol11" for a in audit)
                  and audit[-1].get("decision") == "Permitted"
                  and audit[-1].get("rule_id") == "pol11",
                  json.dumps(audit))
            routine_a = routine_by_name(snap, "Cek harian p19")
            check("C: failure count reset, last run fresh, due advanced",
                  routine_a.get("failure_count") == 0
                  and routine_a.get("last_run") == "baru saja"
                  and routine_a.get("next_due_epoch", 0) > time.time()
                  and "WIB" in (routine_a.get("next_run") or ""),
                  json.dumps(routine_a))
            check("C: activity log records the run",
                  any("Routine Cek harian p19 jalan" in (e.get("text") or "")
                      for e in snap.get("activity_events", [])))
            page.wait_for_timeout(5000)
            snap2 = get_state(page)
            check("C: no double fire on the next tick",
                  sum(1 for t in snap2.get("tasks", [])
                      if t.get("title") == "Cek harian p19") == 1)

            # ---- Phase D: stale push must not rewind the run ----
            stale = json.loads(json.dumps(snap2))
            row_a = next(r for r in stale["routines"]
                         if r["id"] == routine_a["id"])
            row_a["next_due_epoch"] = int(time.time()) - 120
            row_a["last_run"] = "Belum pernah"
            row_a["next_run"] = "Berikutnya"
            row_a["failure_count"] = 0
            stale["tasks"] = [t for t in stale["tasks"]
                              if t["id"] != task["id"]]
            stale["queue_items"] = [q for q in stale["queue_items"]
                                    if q.get("task_id") != task["id"]]
            res = post_state(page, stale)
            check("D: stale push accepted (200)", res["status"] == 200,
                  json.dumps(res)[:300])
            snap3 = get_state(page)
            routine_a3 = routine_by_name(snap3, "Cek harian p19")
            check("D: server due time survives the stale push",
                  routine_a3.get("next_due_epoch", 0) > time.time(),
                  json.dumps(routine_a3))
            check("D: server task survives the stale push",
                  any(t.get("id") == task["id"]
                      for t in snap3.get("tasks", [])))
            check("D: server queue item survives the stale push",
                  any(q.get("task_id") == task["id"]
                      for q in snap3.get("queue_items", [])))
            snap_after = wait_for(
                page, "A still not due after stale push",
                lambda s: (routine_by_name(s, "Cek harian p19") or {})
                .get("next_due_epoch", 0) > time.time())
            check("D: routine does not re-fire after the stale push",
                  sum(1 for t in snap_after.get("tasks", [])
                      if t.get("title") == "Cek harian p19") == 1)

            # ---- Phase E: execution-time cap (21 enabled) ----
            stop(proc)
            proc = None

            def seed_e(con):
                for i in range(1, 21):
                    con.execute(
                        "INSERT INTO routines (id, name, description, agent, "
                        "initials, schedule, last_run, next_run, enabled, "
                        "schedule_minutes, failure_count, last_failure, "
                        "diagnosis, next_due_epoch) VALUES "
                        "(?, ?, 'Routine cap.', 'Task Agent', 'TA', "
                        "'Setiap 60 menit', 'Belum pernah', 'Berikutnya', "
                        "1, 60, 0, NULL, NULL, ?)",
                        (f"r-cap-{i}", f"Rutin cap {i}", int(time.time()) - 120))

            sql_seed(seed_e)
            proc = start_server()
            ensure_logged_in(page)
            snap = wait_for(
                page, "19 cap tasks created",
                lambda s: sum(1 for t in s.get("tasks", [])
                              if (t.get("title") or "").startswith("Rutin cap ")) >= 19,
                timeout=120)
            cap_tasks = [t for t in snap.get("tasks", [])
                         if (t.get("title") or "").startswith("Rutin cap ")]
            check("E: 19 of 20 cap routines ran (first 20 enabled)",
                  len(cap_tasks) == 19, f"found {len(cap_tasks)}")
            check("E: 21st routine (Rutin cap 20) has no task",
                  not any(t.get("title") == "Rutin cap 20"
                          for t in snap.get("tasks", [])))
            cap20 = routine_by_name(snap, "Rutin cap 20")
            check("E: 21st routine skipped without failure, due advanced",
                  cap20 is not None and cap20.get("failure_count") == 0
                  and cap20.get("next_due_epoch", 0) > time.time(),
                  json.dumps(cap20))
            check("E: A did not re-fire",
                  sum(1 for t in snap.get("tasks", [])
                      if t.get("title") == "Cek harian p19") == 1)
            check("E: B stayed off",
                  (routine_by_name(snap, "Rutin gagal p19") or {})
                  .get("enabled") is False)

            page.goto(BASE + "/routines", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("routines page renders with 22 routines",
                  "Rutin cap 20" in text(page) and "Cek harian p19" in text(page))
            browser.close()
    finally:
        stop(proc)

    print()
    failed = [r for r in results if not r[1]]
    print(f"page errors: {page_errors}")
    print(f"console errors: {console_errors}")
    print(f"RESULT: {len(results) - len(failed)}/{len(results)} passed, "
          f"{len(failed)} failed")
    if page_errors or console_errors:
        print("RESULT: FAILED on page/console errors")
        sys.exit(1)
    if failed:
        sys.exit(1)
    print("RESULT: ALL PASSED")


if __name__ == "__main__":
    main()
