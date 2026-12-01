"""Paws Phase 16 (A2A) sandbox verification: inbound server + outbound client.

Server is started by this script itself (scratch DB + scratch
port, stopped afterwards), plus a loopback mock EXTERNAL A2A server
(verify/mock-a2a-server.py on 127.0.0.1:8901). No Hermes, no
Telegram, no network beyond 127.0.0.1. Nothing touches the live
server or live DB. Port 8898 is NOT used (another project's
serve.py owns it) and is never killed.

STRUCTURE (re-verify 25 Nov 2026, after the Defect 1 fix in
`Snapshot::merge_server_created`): the SERVER section now runs
WITH a browser tab open and logged in, the way a real user would
have it. The tab is opened right after the HTTP login, stays
open through the whole server section, and is closed before the
client section opens its own browser. The tab logs in with plain
asserts (no check() calls), so the 88-check count is unchanged;
its page/console errors feed the same lists the client section's
zero-error checks read. Pre-fix this layout lost server-created
board tasks to stale tab pushes; post-fix the merge preserves
server-linked tasks, so the tab must NOT lose any task here.

Checks:
  Server: agent card (name/version/skills/interfaces/tenant/
    securitySchemes); message/send without token -> 401, wrong
    token -> 401 (both with the toggle ON: the gate answers 503
    before auth when the toggle is off); token + toggle OFF ->
    503; toggle ON but no Policy allow rule -> TASK_STATE_REJECTED
    and NO board task; allow rule added via GET/POST /api/state
    (the Approvals Policy tab has NO add-rule form, and its
    per-approval "Selalu izinkan" creates a Person-scoped rule,
    which cannot match initiator Agent); send (returnImmediately)
    -> SUBMITTED/WORKING with id + contextId; tasks/get;
    message/stream SSE (Task, statusUpdate, artifactUpdate, final
    Task) while the queue item is claimed + reported via the
    Runner API; blocking send completes with the runner flow in
    flight; cancel -> CANCELED; unknown id -> TaskNotFoundError
    (-32001 RPC / 404 REST); unknown method -> -32601; bad
    A2A-Version -> -32009; extended card -> -32004; GET /tasks
    lists tasks; INPUT_REQUIRED via a mus report with
    needs_approval (approval ap-run<N>, agent mus, task Review),
    rejected approval -> follow-up answers FAILED.
  Client: Settings A2A card (token badge, toggle off/on round
    trip, invalid card URL -> 400 shown in the card); register
    the mock via its card URL (name/skills/endpoint shown);
    Delegasikan to the mock (remote group) -> queue item runner
    a2a + task created, mock receives message:send, Paws task
    Done with the mock artifact text in the Room; input-required
    mode -> Persetujuan ap-run<N> agent a2a + task Review + no
    auto-answer, approve in the UI -> watcher resumes with
    "Lanjutkan." and the task completes; fail mode -> task Failed
    with the remote error text, no fake result; a second mock
    remote with streaming:false proves the GET-polling fallback
    (no subscribe attempted, task Done via GET /tasks/{id}).
  Zero page/console errors.
"""

import json
import os
import subprocess
import sys
import threading
import time
import urllib.request
import urllib.error

from playwright.sync_api import sync_playwright

CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/ms-playwright/chromium_headless_shell-1248"
    "/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8190"
DB = "/tmp/paws_p16_verify.db"
MOCK_PORT = 8901
MOCK_URL = f"http://127.0.0.1:{MOCK_PORT}"
MOCK_CALLS = "/tmp/p16_mock_calls.jsonl"
PASSWORD = "verify-fake-pw-16"
RUNNER_TOKEN = "verify-fake-runner-token-16"
A2A_TOKEN = "verify-fake-a2a-token-16"
results = []
page_errors = []
console_errors = []
SESSION_COOKIE = None


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""), flush=True)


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


def start_mock():
    proc = subprocess.Popen(
        [sys.executable, "verify/mock-a2a-server.py", str(MOCK_PORT)],
        stdout=open("/tmp/paws_p16_mock.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(MOCK_PORT), "mock-a2a did not listen"
    return proc


def start_server():
    env = dict(os.environ)
    env["PAWS_PORT"] = "8190"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_HERMES_POLL_SECS"] = "10"
    env["PAWS_RUNNER_TOKEN"] = RUNNER_TOKEN
    env["PAWS_A2A_TOKEN"] = A2A_TOKEN
    env["PAWS_A2A_CLIENT_POLL_SECS"] = "2"
    env.pop("PAWS_TELEGRAM_BOT_TOKEN", None)
    env.pop("PAWS_TELEGRAM_API_BASE", None)
    env.pop("IRIS_MAILBOX_ID", None)
    env.pop("SEBARIN_API_KEY", None)
    env.pop("PAWS_HERMES_API_KEY", None)
    env.pop("PAWS_HERMES_API_URL", None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p16_server.log", "ab"),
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


# ---------------------------------------------------------------- HTTP helpers

def http(method, url, body=None, headers=None, timeout=30):
    """Returns (status, parsed-or-raw body, response headers)."""
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read().decode()
            try:
                return r.status, json.loads(raw) if raw else None, r.headers
            except ValueError:
                return r.status, raw, r.headers
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw), e.headers
        except ValueError:
            return e.code, raw, e.headers
    except Exception as e:  # noqa: BLE001 - report as a failed call
        return 0, str(e), {}


def session_headers():
    return {"Cookie": SESSION_COOKIE} if SESSION_COOKIE else {}


def login_http():
    """Setup (first run) or login over plain HTTP; keeps the
    paws_session cookie for the session-authed calls below."""
    global SESSION_COOKIE
    status, body, _ = http("GET", BASE + "/api/setup/status")
    assert status == 200, f"setup status {status}: {body}"
    if body.get("needs_setup"):
        status, body, headers = http("POST", BASE + "/api/setup",
                                     {"password": PASSWORD, "username": "Arya"})
        assert status == 200, f"setup {status}: {body}"
        cookie = headers.get("Set-Cookie", "")
    else:
        status, body, headers = http("POST", BASE + "/api/login",
                                     {"username": "Arya", "password": PASSWORD})
        assert status == 200, f"login {status}: {body}"
        cookie = headers.get("Set-Cookie", "")
    assert "paws_session=" in cookie, f"no session cookie: {cookie!r}"
    SESSION_COOKIE = cookie.split(";", 1)[0]
    return True


def mgmt(method, path, body=None):
    return http(method, BASE + path, body, session_headers())


def get_state():
    status, snap, _ = http("GET", BASE + "/api/state", None, session_headers())
    assert status == 200, f"GET /api/state {status}: {snap}"
    return snap


def post_state(snap):
    return http("POST", BASE + "/api/state", snap, session_headers())


def runner_post(path, payload):
    return http("POST", BASE + path, payload,
                {"Authorization": f"Bearer {RUNNER_TOKEN}"})


def a2a_headers(token=A2A_TOKEN, version="1.0"):
    h = {"A2A-Version": version}
    if token is not None:
        h["Authorization"] = f"Bearer {token}"
    return h


def rpc(method, params, token=A2A_TOKEN, version="1.0", rpc_id="req-1"):
    status, body, _ = http("POST", BASE + "/a2a/rpc",
                           {"jsonrpc": "2.0", "id": rpc_id, "method": method,
                            "params": params},
                           a2a_headers(token, version))
    return status, body


def send_msg(text, immediate=True, token=A2A_TOKEN, version="1.0", tenant="task-agent",
             task_id=None, message_id="m-verify-1"):
    message = {"messageId": message_id, "role": "ROLE_USER",
               "parts": [{"text": text}]}
    if task_id:
        message["taskId"] = task_id
    return http("POST", BASE + "/message:send",
                {"tenant": tenant, "message": message,
                 "configuration": {"returnImmediately": immediate}},
                a2a_headers(token, version))


def get_task_rest(task_id, token=A2A_TOKEN):
    return http("GET", BASE + f"/tasks/{task_id}", None, a2a_headers(token))


def get_task_rpc(task_id, token=A2A_TOKEN):
    return rpc("GetTask", {"id": task_id}, token=token)


def wait_for(desc, fn, timeout=60, step=1.0):
    deadline = time.time() + timeout
    last = None
    while time.time() < deadline:
        last = fn()
        if last:
            return last
        time.sleep(step)
    raise AssertionError(f"timeout waiting for: {desc} (last={last!r})")


def mock_calls():
    if not os.path.exists(MOCK_CALLS):
        return []
    with open(MOCK_CALLS) as f:
        return [json.loads(line) for line in f if line.strip()]


def claim_and_report(queue_id, summary, detail="", needs_approval=None):
    status, claim, _ = runner_post(
        "/api/runner/claim", {"queue_id": queue_id, "runner": "mus"})
    if status != 200:
        return (status, claim), (0, None)
    payload = {"queue_id": queue_id, "runner": "mus", "outcome": "result",
               "summary": summary, "detail": detail}
    if needs_approval:
        payload["needs_approval"] = needs_approval
    status, report, _ = runner_post("/api/runner/report", payload)
    return (200, claim), (status, report)


def queue_id_for_task(task_id):
    snap = get_state()
    items = [q for q in snap.get("queue_items", [])
             if q.get("task_id") == task_id]
    return items[0]["id"] if items else None


# ---------------------------------------------------------------- browser helpers

def text(page):
    return page.inner_text("body")


def count(page, selector):
    return page.locator(selector).count()


def login_ui(page):
    page.goto(BASE + "/dashboard", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    check("login page shown", "Masuk ke Paws" in body)
    page.fill("input[placeholder='Kata sandi']", PASSWORD)
    page.click("button:has-text('Masuk')")
    page.wait_for_timeout(1500)
    body = text(page)
    check("login leads to shell", "Dashboard" in body or "Selamat" in body)
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")


def ensure_room(page):
    snap = get_state()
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
    snap = get_state()
    project = snap.get("projects", [])[0]
    rooms = [r for r in snap.get("rooms", []) if r.get("project_id") == project["id"]]
    check("room created via Dashboard", len(rooms) == 1, json.dumps(rooms))
    return project, rooms[0]


def delegate_to_remote(page, title, remote_name="Mock Remote"):
    page.goto(BASE + "/delegate", wait_until="networkidle")
    page.wait_for_timeout(1200)
    # :text-is, not :has-text: "Mock Remote Poll" also contains
    # "Mock Remote" as a substring.
    page.click(f"button:text-is('{remote_name}')")
    page.wait_for_timeout(400)
    page.fill("input[placeholder='Tulis tugasnya...']", title)
    page.click("button:has-text('Delegasikan')")
    page.wait_for_timeout(1500)


def main():
    if os.path.exists(DB):
        os.remove(DB)
    if os.path.exists(MOCK_CALLS):
        os.remove(MOCK_CALLS)
    mock_proc = None
    proc = None
    try:
        mock_proc = start_mock()
        proc = start_server()
        login_http()
        check("setup+login over HTTP, session cookie kept", SESSION_COOKIE is not None)

        # Re-verify: open a logged-in tab NOW and keep it open
        # through the whole server section (Defect 1 fix under
        # test). Plain asserts only, no check() calls, so the
        # 88-check count is unchanged.
        early_pw = sync_playwright().start()
        early_browser = early_pw.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
        early_ctx = early_browser.new_context(viewport={"width": 1280, "height": 800})
        early_page = early_ctx.new_page()
        early_page.on("pageerror", lambda e: page_errors.append(str(e)))

        def _early_console(msg):
            if msg.type == "error" and "503" not in msg.text \
                    and "409" not in msg.text and "403" not in msg.text \
                    and "400" not in msg.text \
                    and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                console_errors.append(msg.text)

        early_page.on("console", _early_console)
        early_page.goto(BASE + "/dashboard", wait_until="networkidle")
        early_page.wait_for_timeout(1200)
        assert "Masuk ke Paws" in text(early_page), "early tab: login page not shown"
        early_page.fill("input[placeholder='Kata sandi']", PASSWORD)
        early_page.click("button:has-text('Masuk')")
        early_page.wait_for_timeout(1500)
        assert "Dashboard" in text(early_page) or "Selamat" in text(early_page), \
            "early tab: login did not reach shell"

        # ================= SERVER: card =================
        status, card, _ = http("GET", BASE + "/.well-known/agent-card.json")
        check("server: card served", status == 200 and card.get("name") == "Paws",
              f"http={status} name={card.get('name') if isinstance(card, dict) else card}")
        check("server: card version 0.1.0", card.get("version") == "0.1.0")
        check("server: card 6 skills",
              len(card.get("skills", [])) == 6, json.dumps(card.get("skills", []))[:300])
        check("server: card 12 interfaces",
              len(card.get("supportedInterfaces", [])) == 12)
        tenants = sorted({i.get("tenant") for i in card.get("supportedInterfaces", [])})
        check("server: card tenants are agent ids",
              tenants == ["code-agent", "knowledge-agent", "pm-agent",
                          "qa-agent", "research-agent", "task-agent"],
              json.dumps(tenants))
        check("server: card securitySchemes a2aBearer",
              "a2aBearer" in (card.get("securitySchemes") or {}))
        check("server: card streaming true, push false, extended false",
              card.get("capabilities", {}).get("streaming") is True
              and card.get("capabilities", {}).get("pushNotifications") is False
              and card.get("capabilities", {}).get("extendedAgentCard") is False)

        # ================= SERVER: auth + gate =================
        # The gate (503) answers BEFORE auth, so the 401 checks
        # need the toggle ON first.
        status, st, _ = mgmt("GET", "/api/a2a/status")
        check("server: status API token configured, toggle off",
              status == 200 and st.get("a2a_token_configured") is True
              and st.get("enabled") is False, json.dumps(st))
        status, body, _ = mgmt("POST", "/api/a2a/toggle", {"enabled": True})
        check("server: toggle ON via management API",
              status == 200 and body.get("enabled") is True, json.dumps(body))
        status, body, _ = send_msg("tes tanpa token", token=None)
        check("server: send without token -> 401", status == 401, f"http={status} {body}")
        status, body, _ = send_msg("tes token salah", token="salah-salah")
        check("server: send with wrong token -> 401", status == 401, f"http={status}")
        status, body, _ = mgmt("POST", "/api/a2a/toggle", {"enabled": False})
        check("server: toggle OFF via management API",
              status == 200 and body.get("enabled") is False, json.dumps(body))
        status, body, _ = send_msg("tes toggle mati", token=A2A_TOKEN)
        check("server: send with token but toggle OFF -> 503",
              status == 503 and "disabled" in json.dumps(body),
              f"http={status} {body}")
        status, body, _ = mgmt("POST", "/api/a2a/toggle", {"enabled": True})
        check("server: toggle ON again", status == 200 and body.get("enabled") is True)

        # ================= SERVER: policy refusal =================
        snap_before = get_state()
        tasks_before = len(snap_before.get("tasks", []))
        queue_before = len(snap_before.get("queue_items", []))
        status, body, _ = send_msg("Buatkan ringkasan rapat.", message_id="m-reject-1")
        check("server: send, no Policy rule -> REJECTED",
              status == 200
              and body.get("task", {}).get("status", {}).get("state") == "TASK_STATE_REJECTED",
              f"http={status} {json.dumps(body)[:300]}")
        snap = get_state()
        check("server: REJECTED creates no board task",
              len(snap.get("tasks", [])) == tasks_before, json.dumps(snap.get("tasks", [])))
        check("server: REJECTED creates no queue item",
              len(snap.get("queue_items", [])) == queue_before)
        rejected_id = body["task"]["id"]

        # ================= SERVER: add the Policy allow rule =================
        # No add-rule form exists in the Approvals Policy tab, and
        # its per-approval "Selalu izinkan" makes a Person-scoped
        # rule (cannot match initiator Agent), so the rule goes in
        # through the existing GET/POST /api/state path.
        snap = get_state()
        rule = {"id": "pol10", "name": "A2A boleh", "tool": "a2a_delegate",
                "intent": None, "agent": None, "initiator": "Agent",
                "project": None, "pattern": None, "effect": "Allow",
                "always_allow": True}
        snap.setdefault("policy_rules", []).append(rule)
        status, pushed, _ = post_state(snap)
        check("server: policy rule pushed via /api/state",
              status == 200, f"http={status} {json.dumps(pushed)[:200]}")
        snap = get_state()
        check("server: rule pol10 present in state",
              any(r.get("id") == "pol10" and r.get("tool") == "a2a_delegate"
                  and r.get("initiator") == "Agent" and r.get("effect") == "Allow"
                  for r in snap.get("policy_rules", [])),
              json.dumps(snap.get("policy_rules", [])))

        # ================= SERVER: immediate send + get =================
        status, body, _ = send_msg("Buatkan ringkasan rapat kedua.",
                                   message_id="m-send-1")
        task1 = body.get("task", {})
        check("server: send immediate -> SUBMITTED/WORKING with id + contextId",
              status == 200
              and task1.get("status", {}).get("state") in ("TASK_STATE_SUBMITTED", "TASK_STATE_WORKING")
              and task1.get("id", "").startswith("a2a-")
              and bool(task1.get("contextId")),
              f"http={status} {json.dumps(body)[:300]}")
        task1_id = task1["id"]
        status, got, _ = get_task_rest(task1_id)
        check("server: tasks/get returns the task",
              status == 200 and got.get("id") == task1_id
              and got.get("status", {}).get("state") in ("TASK_STATE_SUBMITTED", "TASK_STATE_WORKING"),
              f"http={status} {json.dumps(got)[:200]}")
        status, listed, _ = http("GET", BASE + "/tasks", None, a2a_headers())
        check("server: GET /tasks lists tasks",
              status == 200 and any(t.get("id") == task1_id for t in listed.get("tasks", []))
              and any(t.get("id") == rejected_id for t in listed.get("tasks", [])),
              f"http={status} total={listed.get('totalSize') if isinstance(listed, dict) else listed}")

        # ================= SERVER: streaming send =================
        stream_frames = []

        def read_stream():
            req = urllib.request.Request(
                BASE + "/message:stream",
                data=json.dumps({
                    "tenant": "task-agent",
                    "message": {"messageId": "m-stream-1", "role": "ROLE_USER",
                                "parts": [{"text": "Tulis laporan streaming."}]},
                    "configuration": {"returnImmediately": True}}).encode(),
                method="POST")
            req.add_header("Content-Type", "application/json")
            req.add_header("A2A-Version", "1.0")
            req.add_header("Authorization", f"Bearer {A2A_TOKEN}")
            try:
                with urllib.request.urlopen(req, timeout=30) as r:
                    for line in r:
                        line = line.decode().strip()
                        if line.startswith("data:"):
                            stream_frames.append(json.loads(line[5:].strip()))
            except Exception as e:  # noqa: BLE001
                stream_frames.append({"_error": str(e)})

        stream_thread = threading.Thread(target=read_stream, daemon=True)
        stream_thread.start()
        time.sleep(2)
        stream_task = wait_for(
            "stream task id",
            lambda: next((f["task"]["id"] for f in stream_frames if "task" in f), None),
            timeout=15)
        # The stream task's board task, found by title (never by
        # list position: the list order is not a contract).
        snap = get_state()
        stream_board = next(t for t in snap["tasks"]
                            if t.get("title", "").startswith("Tulis laporan streaming"))
        qid = queue_id_for_task(stream_board["id"])
        check("server: stream task created a queue item", qid is not None,
              json.dumps(stream_board))
        (c_status, claim), (r_status, report) = claim_and_report(
            qid, "Ringkasan streaming selesai.")
        check("server: stream claim ok", c_status == 200, json.dumps(claim))
        check("server: stream report ok", r_status == 200, json.dumps(report))
        stream_thread.join(timeout=20)
        kinds = [next(iter(f)) for f in stream_frames if not f.get("_error")]
        check("server: stream delivers Task first",
              kinds and kinds[0] == "task", json.dumps(kinds))
        check("server: stream delivers statusUpdate frames",
              "statusUpdate" in kinds, json.dumps(kinds))
        check("server: stream delivers artifactUpdate with summary",
              any("artifactUpdate" in f
                  and "Ringkasan streaming selesai." in json.dumps(f.get("artifactUpdate", {}))
                  for f in stream_frames), json.dumps(stream_frames)[:500])
        final = [f["task"] for f in stream_frames if "task" in f][-1]
        check("server: stream final task COMPLETED",
              final.get("status", {}).get("state") == "TASK_STATE_COMPLETED",
              json.dumps(final)[:300])

        # ================= SERVER: blocking send =================
        blocking_result = {}

        def blocking_send():
            blocking_result["status"], blocking_result["body"], _ = send_msg(
                "Tulis laporan blocking.", immediate=False, message_id="m-block-1")

        block_thread = threading.Thread(target=blocking_send, daemon=True)
        block_thread.start()
        time.sleep(1.5)
        snap = get_state()
        block_board = next(t for t in snap["tasks"]
                           if t.get("title", "").startswith("Tulis laporan blocking"))
        block_qid = queue_id_for_task(block_board["id"])
        (c_status, claim), (r_status, report) = claim_and_report(
            block_qid, "Hasil blocking selesai.")
        check("server: blocking claim ok", c_status == 200, json.dumps(claim))
        check("server: blocking report ok", r_status == 200, json.dumps(report))
        block_thread.join(timeout=30)
        block_task = blocking_result.get("body", {}).get("task", {})
        check("server: blocking send completes with artifact",
              blocking_result.get("status") == 200
              and block_task.get("status", {}).get("state") == "TASK_STATE_COMPLETED"
              and "Hasil blocking selesai." in json.dumps(block_task.get("artifacts", [])),
              f"{blocking_result.get('status')} {json.dumps(block_task)[:300]}")

        # ================= SERVER: cancel + errors =================
        status, body, _ = send_msg("Tugas yang akan dibatalkan.", message_id="m-cancel-1")
        cancel_id = body["task"]["id"]
        status, body, _ = http("POST", BASE + f"/tasks/{cancel_id}:cancel", {},
                               a2a_headers())
        check("server: tasks/cancel -> CANCELED",
              status == 200 and body.get("status", {}).get("state") == "TASK_STATE_CANCELED",
              f"http={status} {json.dumps(body)[:200]}")
        status, body, _ = get_task_rest("a2a-tidak-ada")
        check("server: tasks/get unknown -> 404 TASK_NOT_FOUND",
              status == 404
              and body.get("error", {}).get("details", [{}])[0].get("reason") == "TASK_NOT_FOUND",
              f"http={status} {json.dumps(body)[:300]}")
        status, body = get_task_rpc("a2a-tidak-ada")
        check("server: RPC GetTask unknown -> -32001",
              body.get("error", {}).get("code") == -32001, json.dumps(body)[:200])
        status, body = rpc("Nope", {})
        check("server: RPC unknown method -> -32601",
              body.get("error", {}).get("code") == -32601, json.dumps(body)[:200])
        status, body = rpc("GetTask", {"id": "x"}, version="0.3")
        check("server: RPC bad A2A-Version -> -32009",
              body.get("error", {}).get("code") == -32009, json.dumps(body)[:200])
        status, body = rpc("GetExtendedAgentCard", {})
        check("server: RPC GetExtendedAgentCard -> -32004",
              body.get("error", {}).get("code") == -32004, json.dumps(body)[:200])
        status, body, _ = http("GET", BASE + "/extendedAgentCard", None, a2a_headers())
        check("server: REST /extendedAgentCard -> 400 UNSUPPORTED_OPERATION",
              status == 400
              and body.get("error", {}).get("details", [{}])[0].get("reason") == "UNSUPPORTED_OPERATION",
              f"http={status} {json.dumps(body)[:200]}")

        # ================= SERVER: INPUT_REQUIRED + rejected approval =================
        status, body, _ = send_msg("Siapkan draf email sensitif.", message_id="m-input-1")
        input_id = body["task"]["id"]
        snap = get_state()
        input_board = next(t for t in snap["tasks"]
                           if t.get("title", "").startswith("Siapkan draf email"))
        input_qid = queue_id_for_task(input_board["id"])
        (c_status, claim), (r_status, report) = claim_and_report(
            input_qid, "Draf email siap.",
            needs_approval={"title": "Kirim email ringkasan",
                            "command": "kirim email ringkasan",
                            "reason": "Aksi sensitif."})
        check("server: input-required claim ok", c_status == 200, json.dumps(claim))
        check("server: input-required report ok", r_status == 200, json.dumps(report))
        status, got, _ = get_task_rest(input_id)
        check("server: INPUT_REQUIRED after mus report with approval",
              got.get("status", {}).get("state") == "TASK_STATE_INPUT_REQUIRED"
              and "Kirim email ringkasan" in json.dumps(got.get("status", {}).get("message", {})),
              json.dumps(got)[:400])
        snap = get_state()
        ap = next((a for a in snap.get("approvals", []) if a.get("status") == "Pending"), None)
        check("server: approval ap-run<N>, agent mus, task Review",
              ap is not None and ap["id"].startswith("ap-run")
              and ap.get("agent") == "mus"
              and any(t.get("id") == input_board["id"] and t.get("status") == "Review"
                      for t in snap.get("tasks", [])),
              json.dumps(ap)[:300] if ap else "no pending approval")
        # Reject the approval. The UI Tolak button is covered by
        # the client section's approve path (same decide path, the
        # other direction); here the decision goes through the
        # state push. Only `status` is read by the A2A follow-up
        # path (the decided label decide_approval writes is a
        # display string).
        ap_id = ap["id"]
        snap = get_state()
        for a in snap.get("approvals", []):
            if a.get("id") == ap_id:
                a["status"] = "Rejected"
                a["decided"] = "baru saja"
        status, pushed, _ = post_state(snap)
        check("server: approval rejected via state push",
              status == 200, f"http={status}")
        snap = get_state()
        check("server: approval Rejected in state",
              any(a.get("id") == ap_id and a.get("status") == "Rejected"
                  for a in snap.get("approvals", [])), ap_id)
        status, body = rpc("SendMessage", {
            "tenant": "task-agent",
            "message": {"messageId": "m-input-2", "role": "ROLE_USER",
                        "taskId": input_id, "parts": [{"text": "Lanjutkan."}]},
            "configuration": {"returnImmediately": True}}, rpc_id="req-input-2")
        check("server: follow-up after rejection -> FAILED",
              body.get("result", {}).get("task", {}).get("status", {}).get("state") == "TASK_STATE_FAILED",
              json.dumps(body)[:300])

        # Server section done with the tab open: close the early
        # tab before the client section opens its own browser.
        early_browser.close()
        early_pw.stop()

        # ================= CLIENT (browser from here on) =================
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROMIUM_EXECUTABLE)
            context = browser.new_context(viewport={"width": 1280, "height": 800})
            page = context.new_page()
            page.on("pageerror", lambda e: page_errors.append(str(e)))

            def on_console(msg):
                # 400 is the intentional invalid-card POST the
                # verify itself provokes (checked separately above);
                # 503/409/403 are expected error responses too.
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            login_ui(page)
            project, room = ensure_room(page)

            # ---- Settings A2A card ----
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("client: Settings A2A card present",
                  "Agent A2A" in body and "Server A2A" in body)
            check("client: Settings token badge Terkonfigurasi",
                  "Terkonfigurasi" in body)
            check("client: Settings server badge Jalan (toggle ON)",
                  "Jalan" in body)
            # The A2A card sits below the fold: scroll it into view
            # so the screenshot actually shows it.
            page.locator("h2:text-is('Agent A2A')").scroll_into_view_if_needed()
            page.wait_for_timeout(600)
            page.screenshot(path="verify/paws-p16-settings-a2a.png")
            # Toggle off/on round trip in the UI. Phase 18: the
            # Start/Stop control is a PawsSwitch now; scope the click
            # to the A2A card's switch.
            # Phase 18: PawsCard is a singlestage <div>, not <section class="card">.
            a2a_card = page.locator(".singlestage-card", has_text="Agent A2A").first
            a2a_card.locator("[role='switch']").click()
            page.wait_for_timeout(1200)
            check("client: toggle off via UI shows Mati",
                  "Mati" in text(page))
            status, _, _ = send_msg("tes toggle mati lagi", token=A2A_TOKEN)
            check("client: send while toggle off -> 503",
                  status == 503, f"http={status}")
            a2a_card.locator("[role='switch']").click()
            page.wait_for_timeout(1200)
            check("client: toggle on via UI shows Jalan",
                  "Jalan" in text(page))
            # Invalid card URL -> 400 shown in the card.
            page.fill("input[placeholder='URL Agent Card']",
                      f"{MOCK_URL}/bukan-card")
            page.click("button:has-text('Tambah agent')")
            page.wait_for_timeout(2000)
            check("client: invalid card URL shows 400 error in card",
                  "404" in text(page) or "tidak bisa dijangkau" in text(page)
                  or "tidak valid" in text(page), text(page)[-800:])
            # Register the mock via its card URL.
            page.fill("input[placeholder='URL Agent Card']",
                      f"{MOCK_URL}/.well-known/agent-card.json")
            page.click("button:has-text('Tambah agent')")
            page.wait_for_timeout(2000)
            body = text(page)
            check("client: mock remote appears with name + endpoint",
                  "Mock Remote" in body and MOCK_URL in body, body[-600:])
            check("client: mock remote skills shown",
                  "Meringkas" in body and "Menulis" in body)
            snap = get_state()
            remotes = snap.get("remote_agents", [])
            check("client: remote stored in state (HTTP+JSON endpoint)",
                  len(remotes) == 1 and remotes[0].get("endpoint_url") == MOCK_URL
                  and remotes[0].get("protocol_binding") == "HTTP+JSON",
                  json.dumps(remotes))
            remote_id = remotes[0]["id"]

            # ---- Delegasikan: normal mode ----
            page.goto(BASE + "/delegate", wait_until="networkidle")
            page.wait_for_timeout(1200)
            check("client: Delegasikan shows remote group",
                  "Agent A2A eksternal" in text(page)
                  and count(page, "button:has-text('Mock Remote')") == 1)
            page.screenshot(path="verify/paws-p16-delegate-remote.png")
            delegate_to_remote(page, "Ringkasan mock A2A normal")
            body = text(page)
            check("client: delegate done notice names Mock Remote",
                  "Mock Remote" in body and "Ringkasan mock A2A normal" in body)
            snap = get_state()
            q = next((x for x in snap.get("queue_items", [])
                      if x.get("title") == "Ringkasan mock A2A normal"), None)
            check("client: queue item runner a2a + remote_agent set",
                  q is not None and q.get("runner") == "a2a"
                  and q.get("remote_agent") == remote_id, json.dumps(q))
            wait_for("mock receives message:send",
                     lambda: any(c["method"] == "POST" and c["path"] == "/message:send"
                                 for c in mock_calls()), timeout=20)
            check("client: mock received message:send from Paws",
                  any(c["method"] == "POST" and c["path"] == "/message:send"
                      for c in mock_calls()))
            check("client: mock send carried A2A-Version 1.0",
                  any(c.get("a2a_version") == "1.0" for c in mock_calls()
                      if c["path"] == "/message:send"))
            done_task = wait_for(
                "normal task Done",
                lambda: next((t for t in get_state().get("tasks", [])
                              if t.get("title") == "Ringkasan mock A2A normal"
                              and t.get("status") == "Done"), None),
                timeout=60)
            check("client: normal remote task Done", done_task is not None)
            snap = get_state()
            check("client: Room got the mock artifact text",
                  any(m.get("room_id") == room["id"]
                      and "Hasil mock A2A: Ringkasan mock A2A normal." in m.get("text", "")
                      for m in snap.get("messages", [])),
                  json.dumps([m for m in snap.get("messages", [])
                              if m.get("room_id") == room["id"]][-3:]))
            check("client: mock subscribe attempted (SSE first, polling fallback)",
                  any(c["method"] == "POST" and ":subscribe" in c["path"]
                      for c in mock_calls()),
                  json.dumps([c["path"] for c in mock_calls()][:20]))
            # NOTE: in this streaming run the subscribe delivered
            # the terminal state directly, so no GET poll was
            # needed. The GET-polling fallback is proven E2E by
            # the polling-only remote at the end of the script.

            # ---- Delegasikan: input-required mode ----
            delegate_to_remote(page, "Tanya mock A2A input-required")
            ap_a2a = wait_for(
                "a2a approval Pending",
                lambda: next((a for a in get_state().get("approvals", [])
                              if a.get("status") == "Pending"
                              and a.get("agent") == "a2a"), None),
                timeout=60)
            check("client: input-required creates Persetujuan ap-run<N> agent a2a",
                  ap_a2a is not None and ap_a2a["id"].startswith("ap-run"),
                  json.dumps(ap_a2a) if ap_a2a else "none")
            snap = get_state()
            ir_task = next(t for t in snap.get("tasks", [])
                           if t.get("title") == "Tanya mock A2A input-required")
            check("client: input-required task Review",
                  ir_task.get("status") == "Review", json.dumps(ir_task))
            check("client: input-required sends no auto-answer",
                  not any("Hasil lanjutan mock" in m.get("text", "")
                          for m in snap.get("messages", [])))
            snap = get_state()
            row = next((r for r in snap.get("a2a_tasks", [])
                        if r.get("direction") == "out"
                        and r.get("paws_task_id") == ir_task["id"]), None)
            check("client: outbound row state input-required",
                  row is not None and row.get("state") == "input-required",
                  json.dumps(row) if row else "no row")
            # Approve in the UI; the watcher resumes with "Lanjutkan."
            page.goto(BASE + "/approvals", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Setujui')")
            page.wait_for_timeout(800)
            page.click("button:has-text('Ya, setujui')")
            page.wait_for_timeout(1500)
            wait_for("mock receives Lanjutkan follow-up",
                     lambda: any(c["method"] == "POST" and c["path"] == "/message:send"
                                 and "Lanjutkan." in json.dumps(c.get("body", {}))
                                 for c in mock_calls()), timeout=60)
            check("client: watcher sent follow-up Lanjutkan. to mock",
                  any(c["method"] == "POST" and c["path"] == "/message:send"
                      and "Lanjutkan." in json.dumps(c.get("body", {}))
                      for c in mock_calls()))
            wait_for("resumed task Done",
                     lambda: next((t for t in get_state().get("tasks", [])
                                   if t.get("id") == ir_task["id"]
                                   and t.get("status") == "Done"), None),
                     timeout=60)
            check("client: approved input-required task completes",
                  True)
            snap = get_state()
            check("client: Room got the resumed mock result",
                  any("Hasil lanjutan mock setelah persetujuan." in m.get("text", "")
                      for m in snap.get("messages", [])))

            # ---- Delegasikan: fail mode ----
            delegate_to_remote(page, "Laporan mock A2A fail-mode")
            failed_run = wait_for(
                "fail run recorded",
                lambda: next((r for r in get_state().get("runner_runs", [])
                              if r.get("status") == "Failed"
                              and "kuota habis" in (r.get("summary", "") or "")), None),
                timeout=60)
            check("client: fail mode run Failed with remote error text",
                  failed_run is not None, json.dumps(failed_run) if failed_run else "none")
            snap = get_state()
            fail_task = next(t for t in snap.get("tasks", [])
                             if t.get("title") == "Laporan mock A2A fail-mode")
            check("client: fail mode task NOT Done (Todo, retryable)",
                  fail_task.get("status") == "Todo", json.dumps(fail_task))
            check("client: fail mode posts no fake result",
                  not any("Hasil mock A2A: Laporan mock A2A fail-mode" in m.get("text", "")
                          for m in snap.get("messages", [])))
            check("client: fail mode Room message carries the remote error",
                  any("Remote mock gagal: kuota habis." in m.get("text", "")
                      for m in snap.get("messages", [])))

            # ---- Delegasikan: polling-only remote (streaming false) ----
            # The streaming runs above completed via SSE subscribe,
            # so the GET-polling fallback needs its own remote:
            # same mock, card with streaming false.
            subs_before = len([c for c in mock_calls()
                               if c["method"] == "POST" and ":subscribe" in c["path"]])
            page.goto(BASE + "/settings", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.fill("input[placeholder='URL Agent Card']",
                      f"{MOCK_URL}/.well-known/agent-card.json?streaming=false")
            page.click("button:has-text('Tambah agent')")
            page.wait_for_timeout(2000)
            check("client: polling remote appears",
                  "Mock Remote Poll" in text(page))
            snap = get_state()
            poll_remote = next((r for r in snap.get("remote_agents", [])
                                if r.get("name") == "Mock Remote Poll"), None)
            check("client: polling remote stored",
                  poll_remote is not None, json.dumps(poll_remote) if poll_remote else "none")
            delegate_to_remote(page, "Ringkasan mock poll A2A normal",
                               remote_name="Mock Remote Poll")
            wait_for("mock receives GET task poll",
                     lambda: any(c["method"] == "GET"
                                 and c["path"].startswith("/tasks/")
                                 for c in mock_calls()), timeout=30)
            check("client: polling remote followed via GET /tasks/{id}",
                  any(c["method"] == "GET" and c["path"].startswith("/tasks/")
                      for c in mock_calls()))
            subs_after = len([c for c in mock_calls()
                              if c["method"] == "POST" and ":subscribe" in c["path"]])
            check("client: polling remote never attempted subscribe",
                  subs_after == subs_before,
                  f"before={subs_before} after={subs_after}")
            wait_for("poll task Done",
                     lambda: next((t for t in get_state().get("tasks", [])
                                   if t.get("title") == "Ringkasan mock poll A2A normal"
                                   and t.get("status") == "Done"), None),
                     timeout=60)
            check("client: polling remote task Done", True)
            snap = get_state()
            check("client: Room got the polled mock artifact text",
                  any("Hasil mock A2A: Ringkasan mock poll A2A normal." in m.get("text", "")
                      for m in snap.get("messages", [])))

            check("zero page errors", len(page_errors) == 0, "; ".join(page_errors[:3]))
            check("zero console errors", len(console_errors) == 0,
                  "; ".join(console_errors[:3]))
            browser.close()
    finally:
        stop(proc)
        stop(mock_proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} passed, "
          f"{len(failed)} failed")
    if failed:
        for name, _, detail in failed:
            print("FAILED:", name, detail)
        sys.exit(1)


if __name__ == "__main__":
    main()
