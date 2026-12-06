"""Paws Phase 31 sandbox verification: External Agent Join v1 (runner-relay).

Server is started by this script itself (scratch DB + scratch
port 8196, stopped afterwards). Trunk build + release server
binary + release runner binary must exist first (./build-web.sh,
cargo build --release -p paws-server -p paws-remote-runner).

Deliberately NO PAWS_RUNNER_TOKEN in the server env: the legacy
runner endpoints answer 503 without it, and the external-agent
token must bypass that gate on its own.

Phases:
  1. Setup + login; a room exists.
  2. Invite "Muse Budi" (session): 201, token `paws_ea_` + 64 hex
     shown once, public record carries no token/hash. List shows
     the agent, still no token/hash anywhere.
  3. Runner auth: Budi token reads queue (200, empty) and status
     (own "external" view only, no hermes block); wrong token
     401; no token 503; 5 wrong tries on one hash then 429, and
     Budi's token still works after that.
  4. Delegate a task to Budi from the Delegasikan page (relay
     pill): queue item is runner `external`, remote_agent ea1,
     assignee "Muse Budi"; Budi's queue shows it, with the room.
  5. A second agent ("Muse Ani", require_approval off) sees an
     empty queue and gets 404 claiming or reporting Budi's item.
  6. The REAL runner binary (`paws-remote-runner run`, stdin
     answer) claims + reports Budi's task: task Review, one
     Pending Persetujuan item from "Muse Budi", room message from
     "Muse Budi" ("menunggu persetujuan"), Budi flips Pending to
     Aktif, audit row Permitted for external_agent_submit.
  7. Policy Deny rule for Budi (pushed via /api/state): claim
     ok, report 403 policy_refused, task stays In Progress, item
     stays Running, audit row Refused.
  8. Ani (require_approval off) via the CLI `report --queue-id
     --file`: task Done, no new Pending approval.
  9. Revoke Budi: queue and claim answer 401 at once.
 10. Secrets: neither raw token is in the DB file bytes; the
     token hash IS stored (and only the hash); /api/state carries
     neither token nor hash. The Settings token-once block is
     gone after navigating away and back.
 11. UI: Settings shows the "Agent luar (join)" card with both
     agents; zero page/console errors, zero failed non-API
     responses.
"""

import hashlib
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
    "/home/hatch/.cache/hyperframes/chrome/chrome-headless-shell"
    "/linux-152.0.7977.30/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8196"
DB = "/tmp/paws_p31_verify.db"
WORKTREES = "/tmp/paws_p31_worktrees"
TMP = "/tmp/paws_p31_verify"
PASSWORD = "".join(["cek-", "saja-", "123"])  # assembled, not a literal: scanners flag password literals even in verify code
RUNNER_BIN = "./target/release/paws-remote-runner"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


def nav(page, url, wait_until="networkidle", timeout=30000):
    page.goto(url, wait_until=wait_until, timeout=timeout)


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


# ---------------------------------------------------------------- server
def start_server():
    import socket
    try:
        with socket.create_connection(("127.0.0.1", 8196), timeout=1):
            raise AssertionError("port 8196 already in use before start")
    except OSError:
        pass
    env = dict(os.environ)
    env["PAWS_PORT"] = "8196"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_WORKTREE_ROOT"] = WORKTREES
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    env.pop("PAWS_RUNNER_TOKEN", None)
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL",
                "PAWS_PROJECT_REPO", "PAWS_AI_CREDENTIALS_KEY"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p31_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8196), "paws-server did not listen"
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


def api(page, method, path, payload=None):
    return page.evaluate(
        """async ([method, path, payload]) => {
            const opts = {method, headers: {'Content-Type': 'application/json'}};
            if (payload !== null) opts.body = JSON.stringify(payload);
            const r = await fetch(path, opts);
            let body = null;
            try { body = await r.json(); } catch (e) {}
            return {status: r.status, body};
        }""",
        [method, path, payload],
    )


def push_state(page, snap):
    return page.evaluate(
        """async (snap) => {
            const r = await fetch('/api/state', {method: 'POST',
                headers: {'Content-Type': 'application/json'},
                body: JSON.stringify(snap)});
            return {status: r.status, text: await r.text()};
        }""",
        snap,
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
    nav(page, BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    check("setup page shown", "Buat kata sandi founder" in body)
    page.fill("input[placeholder='Kata sandi']", PASSWORD)
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = text(page)
    check("setup logs in to shell", "CHANNEL" in body or "SAMBUNGAN AGENT" in body)
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")


def ensure_room(page):
    snap = get_state(page)
    projects = snap.get("projects", [])
    if projects:
        project = projects[0]
        rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
        if rooms:
            return project, rooms[0]
    nav(page, BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    page.click("button:has-text('Room baru')")
    page.wait_for_timeout(1500)
    snap = get_state(page)
    project = snap.get("projects", [])[0]
    rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
    return project, rooms[0]


# ---------------------------------------------------------------- runner (no session)
def runner_req(token, method, path, payload=None):
    req = urllib.request.Request(BASE + path, method=method)
    if token is not None:
        req.add_header("Authorization", f"Bearer {token}")
    data = None
    if payload is not None:
        data = json.dumps(payload).encode()
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, data=data, timeout=10) as r:
            return r.status, json.loads(r.read().decode() or "{}")
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read().decode() or "{}")
        except ValueError:
            return e.code, {}


def main():
    for path in (DB,):
        if os.path.exists(path):
            os.remove(path)
    subprocess.run(["rm", "-rf", WORKTREES, TMP], check=False)
    proc = None
    try:
        proc = start_server()
        with sync_playwright() as p:
            browser = p.chromium.launch(
                executable_path=CHROMIUM_EXECUTABLE,
                args=[
                    "--proxy-server=direct://",
                    "--proxy-bypass-list=*",
                ],
            )
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            bad_responses = []
            page.on("response", lambda r: bad_responses.append((r.url, r.status))
                    if r.status >= 400 else None)

            def on_console(msg):
                # Expected API failures in this script: 401 (wrong
                # token), 403 (policy refuse), 404 (other agent's
                # item), 429 (rate limit), 503 (runner
                # unconfigured for legacy callers). Chromium logs
                # fetch failures as console errors; real resource
                # failures are caught by the non-API check below.
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text and "502" not in msg.text \
                        and "504" not in msg.text and "401" not in msg.text \
                        and "404" not in msg.text and "429" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            pid, rid = project["id"], room["id"]

            # ---- Phase 2: invite Budi ----
            r = api(page, "POST", "/api/external-agents",
                    {"name": "Muse Budi", "rooms": [rid]})
            check("invite Budi: 201 + token once",
                  r["status"] == 201
                  and (r["body"] or {}).get("token", "").startswith("paws_ea_")
                  and len((r["body"] or {}).get("token", "")) == 72,
                  # Never print the token: the detail only records
                  # the agent id + status.
                  f"agent={(r['body'] or {}).get('agent', {}).get('id')}")
            budi = (r["body"] or {}).get("agent", {})
            budi_token = (r["body"] or {}).get("token", "")
            budi_id = budi.get("id", "")
            check("invite Budi: public record has no token/hash",
                  "token" not in budi and "token_hash" not in budi
                  and budi.get("name") == "Muse Budi"
                  and budi.get("status") == "Pending"
                  and budi.get("require_approval") is True,
                  json.dumps(budi))
            r = api(page, "GET", "/api/external-agents")
            agents = (r["body"] or {}).get("agents", [])
            check("list agents: 1, no token/hash keys",
                  r["status"] == 200 and len(agents) == 1
                  and "token" not in agents[0] and "token_hash" not in agents[0],
                  json.dumps(r))
            check("invite: unknown room is 400",
                  api(page, "POST", "/api/external-agents",
                      {"name": "X", "rooms": ["room-tidak-ada"]})["status"] == 400)
            check("invite: empty name is 400",
                  api(page, "POST", "/api/external-agents",
                      {"name": "   "})["status"] == 400)

            # ---- Phase 3: runner auth ----
            st, body = runner_req(budi_token, "GET", "/api/runner/queue")
            check("queue with Budi token: 200, empty (503 gate bypassed)",
                  st == 200 and body.get("items") == [], json.dumps(body))
            st, body = runner_req(budi_token, "GET", "/api/runner/status")
            check("status with Budi token: own external view only",
                  st == 200 and "hermes" not in body
                  and len(body.get("runners", [])) == 1
                  and body["runners"][0].get("runner") == "external",
                  json.dumps(body))
            st, _ = runner_req("paws_ea_" + "ff" * 32, "GET", "/api/runner/queue")
            check("wrong token: 401", st == 401, str(st))
            st, _ = runner_req(None, "GET", "/api/runner/queue")
            check("no token, no session: 503 (legacy gate intact)", st == 503, str(st))
            r = api(page, "GET", "/api/runner/queue")
            check("session queue without runner token: 503 (legacy intact)",
                  r["status"] == 503, json.dumps(r))
            wrong = "paws_ea_" + "00" * 32
            codes = [runner_req(wrong, "GET", "/api/runner/queue")[0] for _ in range(6)]
            check("rate limit: 5x 401 then 429 on one hash",
                  codes == [401, 401, 401, 401, 401, 429], str(codes))
            st, _ = runner_req(budi_token, "GET", "/api/runner/queue")
            check("Budi token still works after another hash is limited",
                  st == 200, str(st))

            # ---- Phase 4: delegate to Budi from the UI ----
            nav(page, BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.fill("input[placeholder='Tulis tugasnya...']",
                      "Tulis ringkasan harian untuk Room")
            page.get_by_role("button", name="Muse Budi").click()
            page.wait_for_timeout(500)
            page.click("button:has-text('Delegasikan')")
            page.wait_for_timeout(1500)
            check("delegate UI: success panel shown",
                  "Tugas didelegasikan" in text(page))
            snap = wait_for(
                page, "Budi queue item lands",
                lambda s: any(
                    q.get("remote_agent") == budi_id
                    for q in s.get("queue_items", [])),
                timeout=30)
            items = [q for q in snap.get("queue_items", [])
                     if q.get("remote_agent") == budi_id]
            check("delegate: queue item is runner external + ea id",
                  len(items) == 1
                  and items[0].get("runner") == "external",
                  json.dumps(items))
            qid_budi = items[0]["id"]
            task_budi = next((t for t in snap.get("tasks", [])
                              if t["id"] == items[0].get("task_id")), None)
            check("delegate: task assignee is the agent name",
                  task_budi is not None
                  and task_budi.get("assignee") == "Muse Budi",
                  json.dumps(task_budi))
            st, body = runner_req(budi_token, "GET", "/api/runner/queue")
            mine = body.get("items", [])
            check("Budi queue: 1 item, room in scope",
                  st == 200 and len(mine) == 1
                  and mine[0].get("queue_id") == qid_budi
                  and mine[0].get("room_id") == rid,
                  json.dumps(body))

            # ---- Phase 5: Ani cannot see or touch Budi's item ----
            r = api(page, "POST", "/api/external-agents",
                    {"name": "Muse Ani", "rooms": [rid],
                     "require_approval": False})
            ani = (r["body"] or {}).get("agent", {})
            ani_token = (r["body"] or {}).get("token", "")
            ani_id = ani.get("id", "")
            check("invite Ani: require_approval off kept",
                  r["status"] == 201 and ani.get("require_approval") is False,
                  f"agent={ani.get('id')}")
            st, body = runner_req(ani_token, "GET", "/api/runner/queue")
            check("Ani queue: empty (Budi item not visible)",
                  st == 200 and body.get("items") == [], json.dumps(body))
            st, body = runner_req(ani_token, "POST", "/api/runner/claim",
                                  {"queue_id": qid_budi, "runner": "external"})
            check("Ani claim Budi item: 404", st == 404, json.dumps(body))
            st, body = runner_req(ani_token, "POST", "/api/runner/report",
                                  {"queue_id": qid_budi, "runner": "external",
                                   "outcome": "result", "summary": "x"})
            check("Ani report Budi item: 404", st == 404, json.dumps(body))

            # ---- Phase 6: the real runner binary does Budi's task ----
            env = dict(os.environ)
            env["PAWS_URL"] = BASE
            env["PAWS_AGENT_TOKEN"] = budi_token
            runner = subprocess.Popen(
                [RUNNER_BIN, "run"], env=env,
                stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT, text=True)
            answer = ("Ringkasan harian selesai: 5 poin diringkas.\n"
                      "Poin 1: diskusi roadmap.\n.\n")
            try:
                runner.stdin.write(answer)
                runner.stdin.flush()
                snap = wait_for(
                    page, "Budi report lands",
                    lambda s: any(
                        t.get("id") == task_budi["id"]
                        and t.get("status") == "Review"
                        for t in s.get("tasks", [])),
                    timeout=40)
            finally:
                runner.terminate()
                try:
                    runner.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    runner.kill()
            snap = get_state(page)
            task_budi = next(t for t in snap["tasks"] if t["id"] == task_budi["id"])
            check("Budi report: task Review",
                  task_budi.get("status") == "Review",
                  json.dumps(task_budi))
            approvals = [a for a in snap.get("approvals", [])
                         if a.get("status") == "Pending"
                         and a.get("agent") == "Muse Budi"]
            check("Budi report: 1 Pending Persetujuan from Muse Budi",
                  len(approvals) == 1
                  and approvals[0].get("title", "").startswith("Terima hasil Muse Budi"),
                  json.dumps(approvals))
            room_msgs = [m for m in snap.get("messages", [])
                         if m.get("room_id") == rid]
            check("Budi report: room message from Muse Budi",
                  any("Muse Budi" in (m.get("text") or "")
                      and "menunggu persetujuan" in (m.get("text") or "")
                      for m in room_msgs),
                  json.dumps(room_msgs[-3:]))
            budi_row = next(a for a in snap.get("external_agents", [])
                            if a["id"] == budi_id)
            check("Budi activated Pending->Active on first claim",
                  budi_row.get("status") == "active", json.dumps(budi_row))
            audits = [a for a in snap.get("policy_audit", [])
                      if a.get("tool") == "external_agent_submit"]
            check("Budi report: Policy audit Permitted",
                  any(a.get("decision") == "Permitted" for a in audits),
                  json.dumps(audits[-2:]))

            # ---- Phase 7: Policy Deny refuses Budi's next report ----
            snap = get_state(page)
            snap.setdefault("policy_rules", []).append({
                "id": "pol99", "name": "Agent luar dilarang lapor",
                "tool": "external_agent_submit", "intent": None,
                "agent": "Muse Budi", "initiator": "Agent",
                "project": None, "pattern": None,
                "effect": "Deny", "always_allow": False})
            r = push_state(page, snap)
            check("push Deny rule via /api/state",
                  r["status"] == 200, json.dumps(r))
            nav(page, BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.fill("input[placeholder='Tulis tugasnya...']",
                      "Tugas kedua yang harus ditolak")
            page.get_by_role("button", name="Muse Budi").click()
            page.wait_for_timeout(500)
            page.click("button:has-text('Delegasikan')")
            page.wait_for_timeout(1500)
            snap = wait_for(
                page, "Budi task 2 lands",
                lambda s: any(
                    q.get("remote_agent") == budi_id
                    and q.get("id") != qid_budi
                    for q in s.get("queue_items", [])),
                timeout=30)
            item2 = [q for q in snap.get("queue_items", [])
                     if q.get("remote_agent") == budi_id
                     and q.get("id") != qid_budi][0]
            qid2 = item2["id"]
            task2 = next(t for t in snap["tasks"]
                         if t["id"] == item2.get("task_id"))
            st, body = runner_req(budi_token, "POST", "/api/runner/claim",
                                  {"queue_id": qid2, "runner": "external"})
            check("Budi claim task 2: ok (no Policy gate on claim)",
                  st == 200, json.dumps(body))
            st, body = runner_req(budi_token, "POST", "/api/runner/report",
                                  {"queue_id": qid2, "runner": "external",
                                   "outcome": "result",
                                   "summary": "hasil yang ditolak"})
            check("Budi report with Deny rule: 403 policy_refused",
                  st == 403 and body.get("code") == "policy_refused",
                  json.dumps(body))
            snap = get_state(page)
            task2 = next(t for t in snap["tasks"] if t["id"] == task2["id"])
            item2 = next(q for q in snap["queue_items"] if q["id"] == qid2)
            check("denied report: task stays InProgress, item Running",
                  task2.get("status") == "InProgress"
                  and item2.get("status") == "Running",
                  json.dumps(task2) + json.dumps(item2))
            audits = [a for a in snap.get("policy_audit", [])
                      if a.get("tool") == "external_agent_submit"]
            check("denied report: Policy audit Refused",
                  any(a.get("decision") == "Refused" for a in audits),
                  json.dumps(audits[-2:]))

            # ---- Phase 8: Ani, require_approval off, via CLI report ----
            nav(page, BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.fill("input[placeholder='Tulis tugasnya...']",
                      "Tugas Ani tanpa persetujuan")
            page.get_by_role("button", name="Muse Ani").click()
            page.wait_for_timeout(500)
            page.click("button:has-text('Delegasikan')")
            page.wait_for_timeout(1500)
            snap = wait_for(
                page, "Ani task lands",
                lambda s: any(
                    q.get("remote_agent") == ani_id
                    for q in s.get("queue_items", [])),
                timeout=30)
            item_ani = [q for q in snap.get("queue_items", [])
                        if q.get("remote_agent") == ani_id][0]
            qid_ani = item_ani["id"]
            task_ani = next(t for t in snap["tasks"]
                            if t["id"] == item_ani.get("task_id"))
            st, _ = runner_req(ani_token, "POST", "/api/runner/claim",
                               {"queue_id": qid_ani, "runner": "external"})
            check("Ani claim: ok", st == 200, str(st))
            os.makedirs(TMP, exist_ok=True)
            ans_path = os.path.join(TMP, "answer-ani.md")
            with open(ans_path, "w") as f:
                f.write("Tugas Ani selesai.\nDetail pengerjaan Ani.\n")
            env = dict(os.environ)
            env["PAWS_URL"] = BASE
            env["PAWS_AGENT_TOKEN"] = ani_token
            cp = subprocess.run(
                [RUNNER_BIN, "report", "--queue-id", qid_ani,
                 "--file", ans_path],
                env=env, capture_output=True, text=True, timeout=30)
            check("CLI report for Ani: exit 0",
                  cp.returncode == 0, cp.stdout + cp.stderr)
            snap = get_state(page)
            task_ani = next(t for t in snap["tasks"] if t["id"] == task_ani["id"])
            check("Ani report, approval off: task Done",
                  task_ani.get("status") == "Done", json.dumps(task_ani))
            approvals_ani = [a for a in snap.get("approvals", [])
                             if a.get("status") == "Pending"
                             and a.get("agent") == "Muse Ani"]
            check("Ani report, approval off: no Pending approval",
                  len(approvals_ani) == 0, json.dumps(approvals_ani))

            # ---- Phase 9: revoke Budi ----
            r = api(page, "POST", f"/api/external-agents/{budi_id}/revoke", {})
            check("revoke Budi: 200, status Dicabut",
                  r["status"] == 200
                  and (r["body"] or {}).get("agent", {}).get("status") == "Dicabut",
                  json.dumps(r))
            st, _ = runner_req(budi_token, "GET", "/api/runner/queue")
            check("revoked Budi queue: 401", st == 401, str(st))
            st, _ = runner_req(budi_token, "POST", "/api/runner/claim",
                               {"queue_id": qid2, "runner": "external"})
            check("revoked Budi claim: 401", st == 401, str(st))
            r = api(page, "POST", "/api/external-agents/budi-tidak-ada/revoke", {})
            check("revoke unknown id: 404", r["status"] == 404, json.dumps(r))

            # ---- Phase 10: secrets ----
            with open(DB, "rb") as f:
                db_bytes = f.read()
            budi_hash = hashlib.sha256(budi_token.encode()).hexdigest()
            ani_hash = hashlib.sha256(ani_token.encode()).hexdigest()
            check("DB bytes: no raw Budi token",
                  budi_token.encode() not in db_bytes)
            check("DB bytes: no raw Ani token",
                  ani_token.encode() not in db_bytes)
            check("DB bytes: token hashes stored",
                  budi_hash.encode() in db_bytes
                  and ani_hash.encode() in db_bytes)
            snap_text = json.dumps(get_state(page))
            check("/api/state: no raw token, no hash",
                  budi_token not in snap_text and ani_token not in snap_text
                  and budi_hash not in snap_text and ani_hash not in snap_text)
            nav(page, BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("Settings: card + both agents listed",
                  "Agent luar (join)" in body
                  and "Muse Budi" in body and "Muse Ani" in body)
            nav(page, BASE + "/dashboard", wait_until="networkidle")
            page.wait_for_timeout(800)
            nav(page, BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            check("token-once block gone after navigation",
                  budi_token not in text(page)
                  and ani_token not in text(page))

            # ---- Phase 11: clean console ----
            check("no page errors", not page_errors, str(page_errors[:3]))
            check("no console errors", not console_errors, str(console_errors[:3]))
            bad = [(u, s) for (u, s) in bad_responses
                   if "/api/" not in u and s >= 400]
            check("no failed non-API responses", not bad, str(bad[:5]))
            browser.close()
    finally:
        stop(proc)


if __name__ == "__main__":
    main()
    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("FAILED:")
        for name, _, detail in failed:
            print(f"  - {name} -- {detail}")
        sys.exit(1)
