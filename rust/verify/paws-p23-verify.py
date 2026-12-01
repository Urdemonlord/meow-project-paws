"""Paws Phase 23 sandbox verification: per-user AI accounts (BYO).

Server is started by this script itself (scratch DB + scratch
port 8194, scratch worktrees, stopped afterwards). Fake ACP
adapters in a temp bin dir on the server PATH: `claude-agent-acp`
and `opencode`, both gated (they refuse the handshake unless
the expected argv AND the expected account env var arrive), so
a passing test/turn proves the account env reached the child.
A fake gateway is NEVER contacted: base URLs point at
127.0.0.1:9 (closed), the fake adapters never dial out.
Trunk build + release server binary must exist first
(./build-web.sh, cargo build --release -p paws-server).

Phases:
  1. Setup + login; accounts list starts empty.
  2. Connection test before any account: 409 "Belum ada akun
     AI" (fail fast, no false success).
  3. Create validations: bad provider 400, empty key 400,
     opencode + base_url 400, bad base_url 400, duplicate
     provider 409.
  4. Create Claude + OpenCode accounts; the list shows last4
     only and the raw response never contains the full key;
     the DB file bytes never contain either plaintext key.
  5. Account test (Claude, OpenCode): handshake passes with
     the account env; the connection test passes too, which
     proves argv `acp` + env reach the child for OpenCode.
  6. Turn guards: Codex thread (mapped, no account, never
     tested) 409 via the Connected gate; Cursor thread
     (unmapped, made Connected by an adapter-only test) 409
     via the turn guard "belum mendukung akun per user".
  7. Claude thread turn runs with the account env (the fake
     adapter gates on it) and records a REAL diff (hasil.txt).
  8. UI: /agents/connections shows "Akun AI kamu", the
     account row with last4, the Claude card "Tersambung",
     the Codex card "Akun kamu: belum tersambung".
  9. Delete: own account deletes, second delete 404, unknown
     id 404; deleting the Claude account after it is
     Connected exposes the turn account guard directly
     ("sambungkan akun AI kamu dulu"). Zero page/console
     errors, zero failed resource responses throughout.

Per-user scoping (one user cannot see/delete another's id)
is covered at Rust unit level (user_ai.rs tests with two
usernames): this server is single-user, there is no second
user to log in as yet (invite flow D2 is still open).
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

BASE = "http://127.0.0.1:8194"
DB = "/tmp/paws_p23_verify.db"
WORKTREES = "/tmp/paws_p23_worktrees"
TMP = "/tmp/paws_p23_verify"
BIN = os.path.join(TMP, "bin")
PASSWORD = "paws-verify-23"
CLAUDE_KEY = "test-api-key-fake-1234"
OPENCODE_KEY = "test-api-key-opencode-1"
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
        with socket.create_connection(("127.0.0.1", 8194), timeout=1):
            raise AssertionError("port 8194 already in use before start")
    except OSError:
        pass
    env = dict(os.environ)
    env["PAWS_PORT"] = "8194"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_WORKTREE_ROOT"] = WORKTREES
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    env["PAWS_TURN_TIMEOUT_SECS"] = "10"
    env["PATH"] = BIN + ":" + env.get("PATH", "")
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL",
                "PAWS_PROJECT_REPO", "PAWS_AI_CREDENTIALS_KEY"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p23_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8194), "paws-server did not listen"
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


def fake_gated_adapter(path, env_var, env_value, require_argv=None):
    """Fake ACP adapter that refuses the handshake unless the
    expected argv token (if any) AND the expected env var
    arrive: a passing test/turn proves both reached the child.
    --version always answers (the probe needs it). Pass
    env_var=None for an argv-only gate (e.g. Cursor, whose
    login lives on the VPS)."""
    argv_check = (
        f"if {require_argv!r} not in sys.argv[1:]:\n        sys.exit(1)"
        if require_argv else ""
    )
    env_check = (
        f"if os.environ.get({env_var!r}) != {env_value!r}:\n    sys.exit(1)"
        if env_var else ""
    )
    with open(path, "w") as f:
        f.write(f"""#!/usr/bin/env python3
import json, os, sys
if "--version" in sys.argv:
    print("fake-gated 1.0.0")
    sys.exit(0)
{argv_check}
{env_check}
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
        if cwd:
            with open(os.path.join(cwd, "hasil.txt"), "a") as fh:
                fh.write("baris\\n")
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "sess-1", "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "Menulis hasil... selesai."}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn"}}}}), flush=True)
""")
    os.chmod(path, 0o755)
    return path


def main():
    for path in (DB,):
        if os.path.exists(path):
            os.remove(path)
    subprocess.run(["rm", "-rf", WORKTREES, TMP], check=False)
    os.makedirs(BIN, exist_ok=True)
    # claude-agent-acp: no argv (builtin claude-code has none),
    # gates on ANTHROPIC_AUTH_TOKEN. opencode: gates on argv
    # "acp" AND ANTHROPIC_API_KEY (model anthropic/...).
    fake_gated_adapter(os.path.join(BIN, "claude-agent-acp"),
                       "ANTHROPIC_AUTH_TOKEN", CLAUDE_KEY)
    fake_gated_adapter(os.path.join(BIN, "opencode"),
                       "ANTHROPIC_API_KEY", OPENCODE_KEY, require_argv="acp")
    # cursor-agent: argv-only gate, no account env. Cursor is
    # unmapped: its test is adapter-only, which makes it
    # Connected, so the turn guard (not the Connected gate)
    # is what refuses the turn.
    fake_gated_adapter(os.path.join(BIN, "cursor-agent"),
                       None, None, require_argv="acp")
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
            bad_responses = []
            page.on("response", lambda r: bad_responses.append((r.url, r.status))
                    if r.status >= 400 else None)

            def on_console(msg):
                # Two API 404s are expected here (second delete,
                # unknown id): Chromium logs fetch 404s as console
                # errors. Real resource 404s are caught by the
                # non-API response check below, not by this filter.
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text and "502" not in msg.text \
                        and "504" not in msg.text \
                        and "404" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            pid, rid = project["id"], room["id"]

            snap = get_state(page)
            conns = {c["agent_id"]: c for c in snap.get("agent_connections", [])}
            claude_id = conns["claude-code"]["id"]
            opencode_id = conns["opencode"]["id"]

            # ---- Phase 1: empty list ----
            r = api(page, "GET", "/api/ai-accounts")
            check("accounts: list starts empty",
                  r["status"] == 200 and r["body"].get("accounts") == [], json.dumps(r))

            # ---- Phase 2: test before any account fails fast ----
            r = api(page, "POST", f"/api/agents/connections/{claude_id}/test", {})
            check("guard: connection test without account is 409",
                  r["status"] == 409
                  and "Belum ada akun AI" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))

            # ---- Phase 3: create validations ----
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "gpt-x", "label": "X", "api_key": "test-api-key-12345678"})
            check("guard: unknown provider 400", r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "claude-code", "label": "Akun", "api_key": "pendek"})
            check("guard: short key 400", r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "opencode", "label": "Akun", "base_url": "http://x.example",
                "api_key": "test-api-key-12345678"})
            check("guard: opencode + base_url 400", r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "claude-code", "label": "Akun", "base_url": "not a url",
                "api_key": "test-api-key-12345678"})
            check("guard: bad base_url 400", r["status"] == 400, json.dumps(r))

            # ---- Phase 4: create + list, no key ever leaks ----
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "claude-code", "label": "Akun Claude",
                "base_url": "http://127.0.0.1:9", "model": "kr/claude-sonnet-4.5",
                "api_key": CLAUDE_KEY})
            check("account: create claude ok", r["status"] == 200
                  and r["body"].get("ok") is True
                  and CLAUDE_KEY not in json.dumps(r["body"]), json.dumps(r))
            claude_acc = r["body"]["id"]
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "claude-code", "label": "Kedua", "api_key": "test-api-key-87654321"})
            check("guard: duplicate provider 409", r["status"] == 409, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts", {
                "provider": "opencode", "label": "Akun OpenCode",
                "model": "anthropic/claude-sonnet-4.5", "api_key": OPENCODE_KEY})
            check("account: create opencode ok", r["status"] == 200
                  and r["body"].get("ok") is True, json.dumps(r))
            opencode_acc = r["body"]["id"]
            r = api(page, "GET", "/api/ai-accounts")
            accounts = r["body"].get("accounts", [])
            check("account: list shows 2, last4 only, no full key",
                  len(accounts) == 2
                  and CLAUDE_KEY not in json.dumps(r["body"])
                  and OPENCODE_KEY not in json.dumps(r["body"])
                  and any(a.get("last4") == "1234" for a in accounts),
                  json.dumps(r["body"]))
            with open(DB, "rb") as fh:
                db_bytes = fh.read()
            check("account: DB file holds no plaintext key",
                  CLAUDE_KEY.encode() not in db_bytes
                  and OPENCODE_KEY.encode() not in db_bytes)

            # ---- Phase 5: account test + connection test ----
            r = api(page, "POST", f"/api/ai-accounts/{claude_acc}/test", {})
            check("account: claude test ok (env reached the adapter)",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/agents/connections/{claude_id}/test", {})
            check("conn: claude test ok with account env",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/agents/connections/{opencode_id}/test", {})
            check("conn: opencode test ok (argv acp + env reached the child)",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "GET", "/api/ai-accounts")
            check("account: claude status Connected after test",
                  any(a.get("id") == claude_acc and a.get("status") == "Connected"
                      for a in r["body"].get("accounts", [])), json.dumps(r["body"]))

            # ---- Phase 6: turn guards ----
            # Codex has no account and was never tested, so the
            # Connected gate fires first: still a 409, never a
            # false success. The account guard itself is proven
            # in Phase 9 (account deleted after Connected).
            def make_thread(agent_id, title):
                rr = api(page, "POST", "/api/threads", {
                    "channel_room_id": rid, "project_id": pid,
                    "agent_id": agent_id, "title": title, "repo_path": repo})
                assert rr["status"] == 200, f"create thread {agent_id}: {rr}"
                return rr["body"]["id"]

            th_codex = make_thread("codex", "Kerja codex")
            r = api(page, "POST", f"/api/threads/{th_codex}/turns", {"prompt": "Kerja"})
            check("guard: codex turn without account is 409",
                  r["status"] == 409
                  and "belum tersambung" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))
            # Cursor is unmapped, so its test is adapter-only:
            # the fake cursor-agent answers, it becomes
            # Connected, and the TURN guard is what refuses.
            cursor_id = conns["cursor"]["id"]
            r = api(page, "POST", f"/api/agents/connections/{cursor_id}/test", {})
            check("guard: cursor test is adapter-only (Connected)",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            th_cursor = make_thread("cursor", "Kerja cursor")
            r = api(page, "POST", f"/api/threads/{th_cursor}/turns", {"prompt": "Kerja"})
            check("guard: cursor turn (unmapped, Connected) is 409",
                  r["status"] == 409
                  and "belum mendukung akun per user" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))

            # ---- Phase 7: real turn with the account env ----
            th = make_thread("claude-code", "Kerja claude")
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "Buatkan hasil.txt"})
            check("turn: claude turn runs with account env",
                  r["status"] == 200, json.dumps(r))
            snap = wait_for(page, "turn 1 PendingReview",
                            lambda s: any(t.get("thread_id") == th and t.get("n") == 1
                                        and t.get("status") == "PendingReview"
                                        for t in s.get("thread_turns", [])),
                            timeout=30)
            turn = next(t for t in snap["thread_turns"]
                        if t.get("thread_id") == th and t.get("n") == 1)
            check("turn: recorded PendingReview with real diff",
                  turn["files_changed"] == 1 and turn["added"] == 1
                  and turn["removed"] == 0, json.dumps(turn))
            check("turn: prompt stored verbatim",
                  turn.get("prompt") == "Buatkan hasil.txt", json.dumps(turn))
            thread = next(t for t in snap["agent_threads"] if t["id"] == th)
            wt = thread.get("worktree_path")
            check("turn: fake agent wrote hasil.txt (real diff)",
                  wt is not None
                  and os.path.exists(os.path.join(wt, "hasil.txt")),
                  str(wt))

            # ---- Phase 8: UI ----
            snap = get_state(page)
            server_claude = next(
                (c for c in snap.get("agent_connections", [])
                 if c.get("agent_id") == "claude-code"), {})
            print(f"DEBUG server claude status: {server_claude.get('status')!r} "
                  f"hint={server_claude.get('login_hint')!r}")
            nav(page, BASE + "/agents/connections", wait_until="networkidle")
            page.wait_for_timeout(2000)
            print(f"DEBUG sse_last: {page.evaluate('window.__paws_sse_last')!r}")
            print(f"DEBUG sse_connected: {page.evaluate('window.__paws_sse_connected')!r}")
            body = text(page)
            check("ui: Akun AI kamu section present", "Akun AI kamu" in body, body[:400])
            check("ui: account row shows label + model + last4",
                  "Akun Claude" in body and "kr/claude-sonnet-4.5" in body
                  and "1234" in body, body[:600])
            card_text = page.locator('[data-connection="ac-claude-code"]').inner_text()
            print(f"DEBUG claude card text: {card_text!r}")
            print(f"DEBUG tersambung buttons: {count(page, 'button:has-text(\'Tersambung\')')}")
            check("ui: claude card shows account + Tersambung",
                  "Akun kamu: Akun Claude" in body
                  and count(page, "button:has-text('Tersambung')") >= 1, body[:600])
            check("ui: codex card shows belum tersambung",
                  "Akun kamu: belum tersambung" in body, body[:600])
            check("ui: full key never rendered",
                  CLAUDE_KEY not in body and OPENCODE_KEY not in body)

            # ---- Phase 9: delete + the account guard, proven ----
            r = api(page, "POST", f"/api/ai-accounts/{opencode_acc}/delete", {})
            check("account: delete own ok", r["status"] == 200
                  and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/ai-accounts/{opencode_acc}/delete", {})
            check("guard: second delete 404", r["status"] == 404, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/uaa-tidak-ada/delete", {})
            check("guard: delete unknown id 404", r["status"] == 404, json.dumps(r))
            r = api(page, "GET", "/api/ai-accounts")
            check("account: list back to 1",
                  len(r["body"].get("accounts", [])) == 1, json.dumps(r["body"]))
            # The Claude connection is Connected from Phase 5,
            # so deleting its account exposes the TURN account
            # guard directly (not the Connected gate).
            r = api(page, "POST", f"/api/ai-accounts/{claude_acc}/delete", {})
            check("account: delete claude ok", r["status"] == 200
                  and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "Kerja lagi"})
            check("guard: claude turn after account deleted is 409",
                  r["status"] == 409
                  and "sambungkan akun AI kamu dulu" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))
            r = api(page, "GET", "/api/ai-accounts")
            check("account: list back to 0",
                  r["body"].get("accounts") == [], json.dumps(r["body"]))

            check("no page errors", not page_errors, "; ".join(page_errors[:3]))
            check("no console errors", not console_errors, "; ".join(console_errors[:3]))
            # API error responses (409/400 from the guard checks
            # above) are expected outcomes, not broken resources:
            # only non-API responses count here.
            non_api_bad = [(u, s) for u, s in bad_responses if "/api/" not in u]
            check("no failed resource responses", not non_api_bad,
                  "; ".join(f"{u} -> {s}" for u, s in non_api_bad[:5]))
            browser.close()
    finally:
        stop(proc)

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("FAILED:")
        for name, _, detail in failed:
            print(f"  - {name} {detail}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
