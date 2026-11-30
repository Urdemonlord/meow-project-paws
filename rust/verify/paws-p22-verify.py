"""Paws Phase 22 sandbox verification: real turn execution.

Server is started by this script itself (scratch DB + scratch
port 8193, scratch worktrees, stopped afterwards). Fake ACP
turn agents in a temp dir, scratch git repo with one commit.
Trunk build + release server binary must exist first
(./build-web.sh, cargo build --release -p paws-server).
PAWS_TURN_TIMEOUT_SECS=5 for this server: the slow fake
sleeps 2 s per turn (long enough to watch progress stream),
the hang fake is killed at 5 s.

Phases:
  1. Setup + login; room via the dashboard (same as p21).
  2. Fake turn connection tests Connected via the form.
  3. Repo thread via API; chat-only thread shows the honest
     "belum ada repo" note instead of the turn form.
  4. UI run: type a prompt, click "Jalankan turn", watch the
     streamed progress text appear (SSE turn.progress), the
     "Turn N sedang berjalan" note, then turn 1 lands
     PendingReview with a REAL diff (hasil.txt, +1 -0) and
     the prompt stored verbatim. Approve it in the UI; the
     same Approvals item is decided.
  5. API guards: empty prompt 400, over-long prompt 400,
     NotLoggedIn agent 409, chat-only thread 409, double
     start 409 (one 200 + one 409), hang agent 504 with no
     turn recorded and the guard cleared (a fast turn works
     right after on the same thread).
  6. Zero page/console errors throughout.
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
    "/home/hatch/.cache/hyperframes/chrome/chrome-headless-shell"
    "/linux-152.0.7977.30/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8193"
DB = "/tmp/paws_p22_verify.db"
WORKTREES = "/tmp/paws_p22_worktrees"
TMP = "/tmp/paws_p22_verify"
PASSWORD = "test-password-123"
results = []
page_errors = []
console_errors = []


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))


def nav(page, url, wait_until="networkidle", timeout=30000):
    page.goto(url, wait_until=wait_until, timeout=timeout)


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
    import socket
    try:
        with socket.create_connection(("127.0.0.1", 8193), timeout=1):
            raise AssertionError("port 8193 already in use before start")
    except OSError:
        pass
    env = dict(os.environ)
    env["PAWS_PORT"] = "8193"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_WORKTREE_ROOT"] = WORKTREES
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    env["PAWS_TURN_TIMEOUT_SECS"] = "5"
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL",
                "PAWS_PROJECT_REPO"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p22_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8193), "paws-server did not listen"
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


def wait_for(page, desc, fn, timeout=60):
    deadline = time.time() + timeout
    while time.time() < deadline:
        snap = get_state(page)
        if fn(snap):
            return snap
        time.sleep(1)
    raise AssertionError(f"timeout waiting for {desc}")


def ensure_logged_in(page):
    nav(page, BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = text(page)
    if "Kata sandi" in body and "Masuk" in body:
        page.fill("input[placeholder='Kata sandi']", PASSWORD)
        page.click("button:has-text('Masuk')")
        page.wait_for_timeout(1500)
    body = text(page)
    assert "CHANNEL" in body or "SAMBUNGAN AGENT" in body, f"not logged in: {body[:300]}"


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


def git(args, cwd):
    out = subprocess.run(["git"] + args, cwd=cwd, capture_output=True, text=True)
    assert out.returncode == 0, f"git {args}: {out.stderr}"
    return out.stdout.strip()


def scratch_repo():
    repo = os.path.join(TMP, "repo")
    os.makedirs(repo, exist_ok=True)
    git(["init", "-b", "main"], repo)
    with open(os.path.join(repo, "a.txt"), "w") as f:
        f.write("satu\n")
    git(["add", "-A"], repo)
    git(["-c", "user.name=T", "-c", "user.email=t@t", "commit", "-m", "awal"], repo)
    return repo


def fake_turn_script(path, sleep_secs):
    # Streams a chunk, sleeps (so progress is watchable),
    # appends one line to hasil.txt in the session cwd, streams
    # a second chunk, ends the turn.
    with open(path, "w") as f:
        f.write(f"""#!/usr/bin/env python3
import json, os, sys, time
if "--version" in sys.argv:
    print("fake-acp-turn 1.2.3")
    sys.exit(0)
cwd = None
for line in sys.stdin:
    try:
        req = json.loads(line)
    except Exception:
        continue
    rid = req.get("id")
    method = req.get("method")
    if method == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1}}}}), flush=True)
    elif method == "session/new":
        cwd = req.get("params", {{}}).get("cwd")
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": "sess-1"}}}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "sess-1", "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "Menulis hasil... "}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "sess-1", "update": {{"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Tulis hasil.txt", "kind": "edit", "status": "in_progress"}}}}}}), flush=True)
        time.sleep({sleep_secs})
        with open(os.path.join(cwd, "hasil.txt"), "a") as fh:
            fh.write(f"baris {{time.time()}}\\n")
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "sess-1", "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "selesai."}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn"}}}}), flush=True)
""")
    os.chmod(path, 0o755)
    return path


def fake_hang_script(path):
    with open(path, "w") as f:
        f.write("""#!/usr/bin/env python3
import json, sys, time
if "--version" in sys.argv:
    print("fake-acp-hang 1.2.3")
    sys.exit(0)
for line in sys.stdin:
    try:
        req = json.loads(line)
    except Exception:
        continue
    rid = req.get("id")
    method = req.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "sess-1"}}), flush=True)
    elif method == "session/prompt":
        time.sleep(120)
""")
    os.chmod(path, 0o755)
    return path


def add_connected(page, name, cli_path):
    nav(page, BASE + "/agents/connections/new", wait_until="networkidle")
    page.wait_for_timeout(1000)
    page.fill("#conn-name", name)
    page.fill("#conn-cli", cli_path)
    page.click("button:has-text('Uji sambungan')")
    page.wait_for_timeout(6000)
    body = text(page)
    assert "Tersambung" in body, f"{name} did not connect: {body[:400]}"
    snap = wait_for(page, f"{name} Connected",
                    lambda s: any(c.get("status") == "Connected"
                                and c.get("name") == name
                                for c in s.get("agent_connections", [])))
    return next(c for c in snap["agent_connections"] if c["name"] == name)


def main():
    for path in (DB,):
        if os.path.exists(path):
            os.remove(path)
    subprocess.run(["rm", "-rf", WORKTREES, TMP], check=False)
    os.makedirs(TMP, exist_ok=True)
    fake_turn = fake_turn_script(os.path.join(TMP, "fake-acp-turn"), 2)
    fake_slow = fake_turn_script(os.path.join(TMP, "fake-acp-slow"), 2)
    fake_hang = fake_hang_script(os.path.join(TMP, "fake-acp-hang"))
    repo = scratch_repo()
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

            def on_console(msg):
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text and "502" not in msg.text \
                        and "504" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            pid, rid = project["id"], room["id"]

            # ---- Phase 2: fake turn connection ----
            conn = add_connected(page, "Fake Turn", fake_turn)
            check("conn: fake turn tests Connected", conn["status"] == "Connected")
            check("shell: no token banner (kept clean)",
                  "Paws tidak menjual token" not in text(page))

            # ---- Phase 3: threads ----
            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake-turn", "title": "Kerja turn",
                "repo_path": repo})
            assert r["status"] == 200, f"create repo thread: {r}"
            th = r["body"]["id"]
            check("thread: repo thread worktree created",
                  r["body"]["repo_linked"] is True
                  and r["body"]["worktree_path"] is not None, json.dumps(r["body"]))

            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake-turn", "title": "Obrolan saja"})
            th_chat = r["body"]["id"]
            nav(page, BASE + f"/threads/{th_chat}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: chat-only thread shows no-repo note, no form",
                  "belum ada repo yang ditautkan" in body
                  and count(page, ".slack-turn-prompt") == 0, body[:400])

            # ---- Phase 4: UI run, streamed progress, real diff ----
            nav(page, BASE + f"/threads/{th}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: TURN BARU form present",
                  "TURN BARU" in body and count(page, ".slack-turn-prompt") == 1)
            check("diff: run button present", "Jalankan turn" in body)
            page.fill(".slack-turn-prompt", "Tambahkan hasil.txt")
            page.click("button:has-text('Jalankan turn')")
            # Progress streams while the agent works (2 s sleep).
            try:
                page.wait_for_selector(".slack-turn-progress", timeout=5000)
                prog = page.inner_text(".slack-turn-progress")
                # The paragraph shows the latest streamed event:
                # either a message chunk ("Menulis...") or the
                # tool call that follows it.
                check("turn: progress streams live via SSE",
                      "Menulis" in prog or "Tool:" in prog, prog)
            except Exception as e:
                check("turn: progress streams live via SSE", False, str(e))
            page.wait_for_timeout(1000)
            page.screenshot(path="verify/paws-p22-turn-progress.png")
            snap = wait_for(page, "turn 1 PendingReview",
                            lambda s: any(t.get("thread_id") == th
                                        and t.get("n") == 1
                                        and t.get("status") == "PendingReview"
                                        for t in s.get("thread_turns", [])),
                            timeout=30)
            turn = next(t for t in snap["thread_turns"]
                        if t.get("thread_id") == th and t.get("n") == 1)
            check("turn: recorded PendingReview with real diff",
                  turn["files_changed"] == 1 and turn["added"] == 1
                  and turn["removed"] == 0, json.dumps(turn))
            check("turn: prompt stored verbatim",
                  turn.get("prompt") == "Tambahkan hasil.txt", json.dumps(turn))
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: shows hasil.txt in the turn diff",
                  "hasil.txt" in body, body[:600])
            check("diff: prompt shown on the turn",
                  "Tambahkan hasil.txt" in body)
            check("diff: running note cleared after finish",
                  "sedang berjalan" not in body)
            page.screenshot(path="verify/paws-p22-diff.png")

            # Approve in the UI; the same Approvals item decides.
            page.click("button:has-text('Setujui')")
            snap = wait_for(page, "turn approved",
                            lambda s: any(t.get("thread_id") == th
                                        and t.get("n") == 1
                                        and t.get("status") == "Approved"
                                        for t in s.get("thread_turns", [])))
            item = next(a for a in snap["approvals"]
                        if a["id"] == f"ap-thread-{th}-1")
            check("diff: same Approvals item decided",
                  item["status"] == "Approved", json.dumps(item))

            # ---- Phase 5: API guards ----
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "   "})
            check("guard: empty prompt 400",
                  r["status"] == 400, json.dumps(r))
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "x" * 20001})
            check("guard: over-long prompt 400",
                  r["status"] == 400, json.dumps(r))
            r = api(page, "POST", f"/api/threads/{th_chat}/turns", {"prompt": "Kerja"})
            check("guard: chat-only thread 409",
                  r["status"] == 409
                  and "belum ada repo" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "x" * 20000})
            check("guard: exactly 20000 chars accepted (not 400)",
                  r["status"] in (200, 409), json.dumps(r))
            # The 20000-char prompt above may have started a real
            # turn (slow fake sleeps 2 s); wait for it to land so
            # later checks see a settled thread.
            wait_for(page, "turn 2 lands",
                     lambda s: any(t.get("thread_id") == th and t.get("n") == 2
                             for t in s.get("thread_turns", [])),
                     timeout=30)

            # NotLoggedIn agent (never probed) cannot run.
            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "claude-code", "title": "Claude saja",
                "repo_path": repo})
            th_claude = r["body"]["id"]
            r = api(page, "POST", f"/api/threads/{th_claude}/turns", {"prompt": "Kerja"})
            check("guard: NotLoggedIn agent 409",
                  r["status"] == 409
                  and "belum tersambung" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))

            # Double start: two concurrent POSTs, one 200 + one 409.
            add_connected(page, "Fake Slow", fake_slow)
            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake-slow", "title": "Kerja lambat",
                "repo_path": repo})
            th_slow = r["body"]["id"]
            codes = page.evaluate(
                """async ([path, payload]) => {
                    const [a, b] = await Promise.all([
                        fetch(path, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(payload)}),
                        fetch(path, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(payload)}),
                    ]);
                    return [a.status, b.status];
                }""",
                [f"/api/threads/{th_slow}/turns", {"prompt": "Lambat"}],
            )
            check("guard: double start one 200 + one 409",
                  sorted(codes) == [200, 409], json.dumps(codes))
            wait_for(page, "slow turn lands",
                     lambda s: any(t.get("thread_id") == th_slow and t.get("n") == 1
                             for t in s.get("thread_turns", [])),
                     timeout=30)

            # Hang agent: 504, no turn, guard cleared, fast turn works.
            add_connected(page, "Fake Hang", fake_hang)
            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake-hang", "title": "Kerja gantung",
                "repo_path": repo})
            th_hang = r["body"]["id"]
            t0 = time.time()
            r = api(page, "POST", f"/api/threads/{th_hang}/turns", {"prompt": "Kerja"})
            dt = time.time() - t0
            check("guard: hang agent 504 in ~5 s, not 120 s",
                  r["status"] == 504 and dt < 30, f"{r} in {dt:.1f}s")
            snap = get_state(page)
            th_hang_state = next(t for t in snap["agent_threads"] if t["id"] == th_hang)
            check("guard: timeout records no turn and clears guard",
                  th_hang_state["turn_count"] == 0
                  and th_hang_state.get("running_turn") is None,
                  json.dumps(th_hang_state))
            r = api(page, "POST", f"/api/threads/{th_hang}/handoff",
                    {"agent_id": "custom:fake-turn"})
            assert r["status"] == 200, f"handoff: {r}"
            r = api(page, "POST", f"/api/threads/{th_hang}/turns",
                    {"prompt": "Kerja sesudah timeout"})
            check("guard: fast turn works after timeout",
                  r["status"] == 200, json.dumps(r))

            # ---- Errors ----
            check("zero page errors", len(page_errors) == 0, json.dumps(page_errors[:3]))
            check("zero console errors", len(console_errors) == 0,
                  json.dumps(console_errors[:3]))

            failed = [r for r in results if not r[1]]
            print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
            if failed:
                print("FAILED:")
                for name, _, detail in failed:
                    print(f"  - {name} {detail}")
            sys.exit(1 if failed else 0)
    finally:
        stop(proc)


if __name__ == "__main__":
    main()
