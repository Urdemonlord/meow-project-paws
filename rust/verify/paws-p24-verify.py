"""Paws Phase 24 sandbox verification: OAuth in "Akun AI kamu".

Server is started by this script itself (scratch DB + scratch
port 8195, scratch worktrees, stopped afterwards). A mock OAuth
provider runs on 127.0.0.1:18095 (plain HTTP, only ever returns
clearly-fake tokens); the server is pointed at it with
PAWS_OAUTH_MOCK_BASE_URL. Fake ACP adapters in a temp bin dir
on the server PATH: `claude-agent-acp` (gates on the refreshed
fake OAuth access token) and `codex-acp` (gates on the
$CODEX_HOME/auth.json the server renders per turn, and refuses
when OPENAI_API_KEY is set at all). Trunk build + release
server binary must exist first (./build-web.sh, cargo build
--release -p paws-server).

Phases:
  1. Setup + login; accounts list starts empty.
  2. OAuth start guards: unknown provider 400, opencode 400,
     device for claude 400; exchange with unknown flow 404.
  3. Claude paste flow (API): start returns an authorize URL
     and NO code verifier/state; wrong state 400, bad code
     502, good callback URL 200; the flow is single-use
     (second exchange 404); the list shows the OAuth account
     with its fake email and NO token anywhere; the DB file
     bytes hold no plaintext fake token.
  4. Claude redirect mode (API): start method=redirect, then
     GET the Paws callback with code+state from the authorize
     URL -> HTML sending the browser to /agents/connections
     ?oauth=ok; the account upserts (still 1 row).
  5. Refresh (forced): the mock returns a new access token
     and NO new refresh token; the account test then passes
     with the fake adapter gated on the NEW token, which
     proves the old refresh token survived and the new
     access token reached the child env.
  6. Claude turn runs with the OAuth account env and
     records a REAL diff (hasil.txt).
  7. Codex device flow (API): start returns user_code +
     verification_uri; two polls pending, third succeeds;
     the account lists with its fake email from the fake
     id_token claims.
  8. Codex account test: the fake codex-acp reads the
     $CODEX_HOME/auth.json the server rendered (access
     token + account id inside, OPENAI_API_KEY unset) and
     the temp dir is gone after the test.
  9. Codex turn runs with the OAuth runtime and records a
     REAL diff (hasil-codex.txt); the temp dir is gone
     after the turn.
 10. UI: /agents/connections shows the new OAuth text and
     both "Sambungkan lewat OAuth" buttons; the full Claude
     paste flow works from the panel (read the authorize
     URL, paste the callback URL, success panel with the
     fake email); the full Codex device flow works from
     the panel (user code shown, auto-polls to success).
 11. Disconnect: codex disconnect ok, second 404, claude
     disconnect ok, list back to 0; a turn after disconnect
     is 409.
 12. Zero page/console errors, zero failed non-API responses.

Per-user scoping (one user cannot see/use another's flow or
id) is covered at Rust unit level (oauth.rs tests with two
usernames): this server is single-user, there is no second
user to log in as yet (invite flow D2 is still open).
"""

import base64
import json
import os
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from playwright.sync_api import sync_playwright

CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/hyperframes/chrome/chrome-headless-shell"
    "/linux-152.0.7977.30/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8195"
MOCK_PORT = 18095
MOCK_BASE = f"http://127.0.0.1:{MOCK_PORT}"
DB = "/tmp/paws_p24_verify.db"
WORKTREES = "/tmp/paws_p24_worktrees"
TMP = "/tmp/paws_p24_verify"
BIN = os.path.join(TMP, "bin")
PASSWORD = "password-p24-verify"
CLAUDE_ACCESS = "fake-access-token-claude-aaaa"
CLAUDE_ACCESS_2 = "fake-access-token-claude-bbbb"
CLAUDE_REFRESH = "fake-refresh-token-claude-1111"
CODEX_ACCESS = "fake-access-token-codex-cccc"
CODEX_ACCESS_2 = "fake-access-token-codex-dddd"
CODEX_REFRESH = "fake-refresh-token-codex-2222"
FAKE_EMAIL = "fake-user@example.com"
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


# ---------------------------------------------------------------- mock OAuth
def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def fake_codex_id_token() -> str:
    header = b64url(b'{"alg":"none"}')
    payload = b64url(json.dumps({
        "email": FAKE_EMAIL,
        "https://api.openai.com/auth": {
            "chatgpt_account_id": "acc-fake-1",
            "chatgpt_plan_type": "plus",
        },
    }).encode())
    return f"{header}.{payload}.c2ln"


class MockOAuthHandler(BaseHTTPRequestHandler):
    # poll counts per device_auth_id: pending twice, then code
    polls = {}
    counter = 0
    lock = threading.Lock()

    def log_message(self, *args):
        pass

    def _json(self, status, obj):
        data = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _read_body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return self.rfile.read(n).decode() if n else ""

    def do_GET(self):
        if self.path == "/mock/claude-code/profile":
            self._json(200, {"email": FAKE_EMAIL})
        else:
            self._json(404, {"error": "not_found"})

    def do_POST(self):
        body = self._read_body()
        if self.path == "/mock/claude-code/token":
            try:
                form = json.loads(body)
            except ValueError:
                form = {}
            grant = form.get("grant_type")
            if grant == "refresh_token":
                if form.get("refresh_token") == CLAUDE_REFRESH:
                    # New access token, NO new refresh token:
                    # the old one must survive (9Router merge).
                    self._json(200, {"access_token": CLAUDE_ACCESS_2,
                                     "expires_in": 3600})
                elif form.get("refresh_token") == "fake-refresh-permanent":
                    self._json(400, {"error": "invalid_grant"})
                else:
                    self._json(400, {"error": "invalid_grant"})
            elif form.get("code") == "fake-auth-code-claude":
                self._json(200, {"access_token": CLAUDE_ACCESS,
                                 "refresh_token": CLAUDE_REFRESH,
                                 "expires_in": 3600})
            else:
                self._json(400, {"error": "invalid_grant",
                                 "error_description": "fake bad code"})
        elif self.path == "/mock/codex/token":
            form = dict(urllib.parse.parse_qsl(body))
            grant = form.get("grant_type")
            if grant == "refresh_token":
                if form.get("refresh_token") == CODEX_REFRESH:
                    self._json(200, {"access_token": CODEX_ACCESS_2,
                                     "expires_in": 3600})
                else:
                    self._json(400, {"error": "invalid_grant"})
            elif form.get("code") in ("fake-auth-code-codex",
                                     "fake-device-auth-code"):
                self._json(200, {"access_token": CODEX_ACCESS,
                                 "refresh_token": CODEX_REFRESH,
                                 "id_token": fake_codex_id_token(),
                                 "expires_in": 3600})
            else:
                self._json(400, {"error": "invalid_grant",
                                 "error_description": "fake bad code"})
        elif self.path == "/mock/codex/deviceauth/usercode":
            with MockOAuthHandler.lock:
                MockOAuthHandler.counter += 1
                device_id = f"fake-device-auth-{MockOAuthHandler.counter}"
                MockOAuthHandler.polls[device_id] = 0
            self._json(200, {"device_auth_id": device_id,
                             "user_code": f"FAKE-CODE-{MockOAuthHandler.counter}",
                             "verification_uri": f"{MOCK_BASE}/mock/codex/device",
                             "interval": 1,
                             "expires_in": 900})
        elif self.path == "/mock/codex/deviceauth/token":
            try:
                form = json.loads(body)
            except ValueError:
                form = {}
            device_id = form.get("device_auth_id", "")
            with MockOAuthHandler.lock:
                n = MockOAuthHandler.polls.get(device_id, 0) + 1
                MockOAuthHandler.polls[device_id] = n
            if n <= 2:
                self._json(400, {"error": "authorization_pending"})
            else:
                self._json(200, {"authorization_code": "fake-device-auth-code",
                                 "code_verifier": "fake-device-code-verifier"})
        else:
            self._json(404, {"error": "not_found"})


def start_mock():
    server = ThreadingHTTPServer(("127.0.0.1", MOCK_PORT), MockOAuthHandler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    assert wait_port(MOCK_PORT), "mock OAuth did not listen"
    return server


# ---------------------------------------------------------------- server
def start_server():
    import socket
    try:
        with socket.create_connection(("127.0.0.1", 8195), timeout=1):
            raise AssertionError("port 8195 already in use before start")
    except OSError:
        pass
    env = dict(os.environ)
    env["PAWS_PORT"] = "8195"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_WORKTREE_ROOT"] = WORKTREES
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    env["PAWS_TURN_TIMEOUT_SECS"] = "10"
    env["PAWS_OAUTH_MOCK_BASE_URL"] = MOCK_BASE
    env["PATH"] = BIN + ":" + env.get("PATH", "")
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL",
                "PAWS_PROJECT_REPO", "PAWS_AI_CREDENTIALS_KEY"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p24_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8195), "paws-server did not listen"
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


def api_raw(page, method, path):
    return page.evaluate(
        """async ([method, path]) => {
            const r = await fetch(path, {method});
            return {status: r.status, text: await r.text()};
        }""",
        [method, path],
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


def fake_gated_adapter(path, gate):
    """Fake ACP adapter: --version always answers; the ACP
    handshake runs `gate` (a Python expression string using
    os.environ) and exits 1 when it fails, so a passing
    test/turn proves the expected credential reached the
    child. On session/prompt it writes the marker file named
    in MARKER (env) into the session cwd."""
    with open(path, "w") as f:
        f.write(f"""#!/usr/bin/env python3
import json, os, sys
if "--version" in sys.argv:
    print("fake-gated 1.0.0")
    sys.exit(0)
{gate}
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
        marker = os.environ.get("PAWS_VERIFY_MARKER", "hasil.txt")
        if cwd:
            with open(os.path.join(cwd, marker), "a") as fh:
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
    seen_path = os.path.join(TMP, "codex_home_seen.txt")
    # claude-agent-acp: gates on the REFRESHED fake OAuth
    # access token (the account test runs after the forced
    # refresh, so this proves the new token reached the env).
    fake_gated_adapter(
        os.path.join(BIN, "claude-agent-acp"),
        f"if os.environ.get('ANTHROPIC_AUTH_TOKEN') != {CLAUDE_ACCESS_2!r}:\n    sys.exit(1)")
    # codex-acp: gates on the rendered $CODEX_HOME/auth.json
    # (access token + account id from the fake id_token) and
    # refuses when OPENAI_API_KEY is set at all (it would
    # override the subscription login). Records the temp dir
    # it saw, so the script can prove it was deleted after.
    fake_gated_adapter(
        os.path.join(BIN, "codex-acp"),
        f"""if 'OPENAI_API_KEY' in os.environ:
    sys.exit(1)
_home = os.environ.get('CODEX_HOME', '')
_auth = os.path.join(_home, 'auth.json')
try:
    _data = json.load(open(_auth))
except Exception:
    sys.exit(1)
if _data.get('tokens', {{}}).get('access_token') != {CODEX_ACCESS!r}:
    sys.exit(1)
if _data.get('tokens', {{}}).get('account_id') != 'acc-fake-1':
    sys.exit(1)
open({seen_path!r}, 'a').write(_home + '\\n')""")
    repo = scratch_repo()
    mock = start_mock()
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
                if msg.type == "error" and "503" not in msg.text \
                        and "409" not in msg.text and "403" not in msg.text \
                        and "400" not in msg.text and "502" not in msg.text \
                        and "504" not in msg.text \
                        and "404" not in msg.text \
                        and "410" not in msg.text \
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            pid, rid = project["id"], room["id"]

            snap = get_state(page)
            conns = {c["agent_id"]: c for c in snap.get("agent_connections", [])}
            claude_id = conns["claude-code"]["id"]
            codex_id = conns["codex"]["id"]

            # ---- Phase 1: empty list ----
            r = api(page, "GET", "/api/ai-accounts")
            check("accounts: list starts empty",
                  r["status"] == 200 and r["body"].get("accounts") == [], json.dumps(r))

            # ---- Phase 2: start guards ----
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "gpt-x", "method": "paste"})
            check("oauth guard: unknown provider 400", r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "opencode", "method": "paste"})
            check("oauth guard: opencode has no OAuth 400",
                  r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "claude-code", "method": "device"})
            check("oauth guard: device only for codex 400",
                  r["status"] == 400, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/exchange",
                    {"flow_id": "flow-tidak-ada", "code": "x"})
            check("oauth guard: exchange unknown flow 404",
                  r["status"] == 404, json.dumps(r))

            # ---- Phase 3: claude paste flow (API) ----
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "claude-code", "method": "paste"})
            check("oauth: claude start ok, auth_url, no verifier/state",
                  r["status"] == 200
                  and "mock/claude-code/authorize" in r["body"].get("auth_url", "")
                  and "code_verifier" not in json.dumps(r["body"])
                  and r["body"].get("flow_id", "").startswith("flow-"),
                  json.dumps(r))
            flow_id = r["body"]["flow_id"]
            auth_url = r["body"]["auth_url"]
            state = urllib.parse.parse_qs(
                urllib.parse.urlparse(auth_url).query)["state"][0]
            r = api(page, "POST", "/api/ai-accounts/oauth/exchange",
                    {"flow_id": flow_id,
                     "callback_url": "https://console.anthropic.com/oauth/code/callback"
                                     "?code=fake-auth-code-claude&state=state-salah"})
            check("oauth guard: wrong state 400",
                  r["status"] == 400, json.dumps(r))
            # The wrong-state exchange deleted the flow; start again.
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "claude-code", "method": "paste"})
            flow_id = r["body"]["flow_id"]
            auth_url = r["body"]["auth_url"]
            state = urllib.parse.parse_qs(
                urllib.parse.urlparse(auth_url).query)["state"][0]
            r = api(page, "POST", "/api/ai-accounts/oauth/exchange",
                    {"flow_id": flow_id, "code": "bad-code"})
            check("oauth guard: bad code 502",
                  r["status"] == 502, json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "claude-code", "method": "paste"})
            flow_id = r["body"]["flow_id"]
            auth_url = r["body"]["auth_url"]
            state = urllib.parse.parse_qs(
                urllib.parse.urlparse(auth_url).query)["state"][0]
            callback = ("https://console.anthropic.com/oauth/code/callback"
                        f"?code=fake-auth-code-claude&state={state}")
            r = api(page, "POST", "/api/ai-accounts/oauth/exchange",
                    {"flow_id": flow_id, "callback_url": callback,
                     "label": "Akun Claude", "model": "claude-sonnet-5"})
            check("oauth: claude paste exchange ok, email back",
                  r["status"] == 200 and r["body"].get("ok") is True
                  and r["body"].get("email") == FAKE_EMAIL
                  and CLAUDE_ACCESS not in json.dumps(r["body"]),
                  json.dumps(r))
            claude_acc = r["body"]["id"]
            r = api(page, "POST", "/api/ai-accounts/oauth/exchange",
                    {"flow_id": flow_id, "callback_url": callback})
            check("oauth guard: flow is single-use (second exchange 404)",
                  r["status"] == 404, json.dumps(r))
            r = api(page, "GET", "/api/ai-accounts")
            accounts = r["body"].get("accounts", [])
            check("oauth: list shows 1 OAuth account with email, no token",
                  len(accounts) == 1
                  and accounts[0].get("auth_type") == "OAuth"
                  and accounts[0].get("email") == FAKE_EMAIL
                  and accounts[0].get("status") == "Connected"
                  and CLAUDE_ACCESS not in json.dumps(r["body"])
                  and CLAUDE_REFRESH not in json.dumps(r["body"]),
                  json.dumps(r["body"]))
            with open(DB, "rb") as fh:
                db_bytes = fh.read()
            check("oauth: DB file holds no plaintext fake token",
                  CLAUDE_ACCESS.encode() not in db_bytes
                  and CLAUDE_REFRESH.encode() not in db_bytes)

            # ---- Phase 4: claude redirect mode (API) ----
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "claude-code", "method": "redirect"})
            check("oauth: redirect start ok",
                  r["status"] == 200
                  and "/api/ai-accounts/oauth/callback/claude-code"
                  in r["body"].get("redirect_uri", ""), json.dumps(r))
            auth_url = r["body"]["auth_url"]
            state = urllib.parse.parse_qs(
                urllib.parse.urlparse(auth_url).query)["state"][0]
            r = api_raw(page, "GET",
                        "/api/ai-accounts/oauth/callback/claude-code"
                        f"?code=fake-auth-code-claude&state={state}")
            check("oauth: redirect callback sends browser to ?oauth=ok",
                  r["status"] == 200
                  and "/agents/connections?oauth=ok" in r["text"],
                  r["text"][:300])
            r = api(page, "GET", "/api/ai-accounts")
            check("oauth: redirect upserts same account (still 1)",
                  len(r["body"].get("accounts", [])) == 1, json.dumps(r["body"]))

            # ---- Phase 5: forced refresh + account test ----
            r = api(page, "POST", "/api/ai-accounts/oauth/refresh",
                    {"id": claude_acc})
            check("oauth: forced refresh ok",
                  r["status"] == 200 and r["body"].get("ok") is True,
                  json.dumps(r))
            r = api(page, "POST", f"/api/ai-accounts/{claude_acc}/test", {})
            check("oauth: claude test ok with refreshed token env",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/agents/connections/{claude_id}/test", {})
            check("oauth: claude connection test ok",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))

            # ---- Phase 6: claude turn ----
            def make_thread(agent_id, title):
                rr = api(page, "POST", "/api/threads", {
                    "channel_room_id": rid, "project_id": pid,
                    "agent_id": agent_id, "title": title, "repo_path": repo})
                assert rr["status"] == 200, f"create thread {agent_id}: {rr}"
                return rr["body"]["id"]

            th = make_thread("claude-code", "Kerja claude oauth")
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "Buatkan hasil.txt"})
            check("turn: claude OAuth turn runs",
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

            # ---- Phase 7: codex device flow (API) ----
            r = api(page, "POST", "/api/ai-accounts/oauth/start",
                    {"provider": "codex", "method": "device"})
            check("oauth: codex device start ok",
                  r["status"] == 200
                  and r["body"].get("user_code", "").startswith("FAKE-CODE-")
                  and "codex/device" in r["body"].get("verification_uri", ""),
                  json.dumps(r))
            flow_id = r["body"]["flow_id"]
            r = api(page, "POST", "/api/ai-accounts/oauth/device/poll",
                    {"flow_id": flow_id})
            check("oauth: device poll 1 pending",
                  r["status"] == 200 and r["body"].get("pending") is True,
                  json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/device/poll",
                    {"flow_id": flow_id})
            check("oauth: device poll 2 pending",
                  r["status"] == 200 and r["body"].get("pending") is True,
                  json.dumps(r))
            r = api(page, "POST", "/api/ai-accounts/oauth/device/poll",
                    {"flow_id": flow_id})
            check("oauth: device poll 3 succeeds with email",
                  r["status"] == 200 and r["body"].get("ok") is True
                  and r["body"].get("email") == FAKE_EMAIL
                  and CODEX_ACCESS not in json.dumps(r["body"]),
                  json.dumps(r))
            codex_acc = r["body"]["id"]
            r = api(page, "GET", "/api/ai-accounts")
            accounts = r["body"].get("accounts", [])
            check("oauth: list shows codex OAuth account with email",
                  len(accounts) == 2
                  and any(a.get("provider") == "Codex"
                          and a.get("auth_type") == "OAuth"
                          and a.get("email") == FAKE_EMAIL
                          for a in accounts),
                  json.dumps(r["body"]))

            # ---- Phase 8: codex account test (CODEX_HOME) ----
            if os.path.exists(seen_path):
                os.remove(seen_path)
            r = api(page, "POST", f"/api/ai-accounts/{codex_acc}/test", {})
            check("oauth: codex test ok via rendered auth.json",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            seen = []
            if os.path.exists(seen_path):
                with open(seen_path) as fh:
                    seen = [ln.strip() for ln in fh if ln.strip()]
            check("oauth: codex test rendered a temp CODEX_HOME",
                  len(seen) >= 1, str(seen))
            check("oauth: temp CODEX_HOME deleted after the test",
                  all(not os.path.exists(d) for d in seen), str(seen))

            # ---- Phase 9: codex turn ----
            if os.path.exists(seen_path):
                os.remove(seen_path)
            th_codex = make_thread("codex", "Kerja codex oauth")
            r = api(page, "POST", f"/api/threads/{th_codex}/turns",
                    {"prompt": "Buatkan hasil.txt"})
            check("turn: codex OAuth turn runs",
                  r["status"] == 200, json.dumps(r))
            snap = wait_for(page, "codex turn 1 PendingReview",
                            lambda s: any(t.get("thread_id") == th_codex and t.get("n") == 1
                                        and t.get("status") == "PendingReview"
                                        for t in s.get("thread_turns", [])),
                            timeout=30)
            turn = next(t for t in snap["thread_turns"]
                        if t.get("thread_id") == th_codex and t.get("n") == 1)
            check("turn: codex recorded PendingReview with real diff",
                  turn["files_changed"] == 1 and turn["added"] == 1
                  and turn["removed"] == 0, json.dumps(turn))
            seen = []
            if os.path.exists(seen_path):
                with open(seen_path) as fh:
                    seen = [ln.strip() for ln in fh if ln.strip()]
            check("oauth: temp CODEX_HOME deleted after the turn",
                  len(seen) >= 1
                  and all(not os.path.exists(d) for d in seen), str(seen))

            # ---- Phase 10: UI ----
            nav(page, BASE + "/agents/connections", wait_until="networkidle")
            page.wait_for_timeout(2000)
            body = text(page)
            check("ui: Akun AI kamu section present", "Akun AI kamu" in body, body[:400])
            check("ui: new OAuth intro text present",
                  "sambungkan akun langgananmu (Claude Pro/Max, ChatGPT) lewat OAuth" in body, body[:600])
            check("ui: OAuth buttons present",
                  "Sambungkan lewat OAuth · Claude" in body
                  and "Sambungkan lewat OAuth · Codex" in body, body[:600])
            check("ui: OAuth rows show method + email",
                  "OAuth" in body and FAKE_EMAIL in body, body[:600])
            check("ui: OAuth rows show Putuskan + Perbarui token",
                  "Putuskan" in body and "Perbarui token" in body, body[:600])
            check("ui: full fake token never rendered",
                  CLAUDE_ACCESS not in body and CODEX_ACCESS not in body
                  and CLAUDE_ACCESS_2 not in body)
            # Full Claude paste flow from the panel: click the
            # button, read the authorize URL the panel shows,
            # paste the callback URL, success panel appears.
            page.click("button:has-text('Sambungkan lewat OAuth · Claude')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("ui: paste panel shows authorize link",
                  "Buka URL authorize" in body, body[:600])
            # The authorize URL input is input.auth-input[readonly];
            # a bare input[readonly] would match the topbar search
            # box first (components.rs, empty value). Poll until the
            # start response has populated it. The mock base URL
            # rewrites the authorize host, so assert the mock path.
            auth_url = ""
            for _ in range(10):
                auth_url = page.locator("#ai-oauth-callback").evaluate(
                    "async (el) => { const inp = document.querySelector"
                    "('input.auth-input[readonly]');"
                    " return inp ? inp.value : ''; }")
                if auth_url:
                    break
                page.wait_for_timeout(500)
            check("ui: panel shows the authorize URL",
                  "mock/claude-code/authorize" in auth_url, auth_url[:200])
            qs = urllib.parse.parse_qs(
                urllib.parse.urlparse(auth_url).query)
            check("ui: authorize URL carries a state",
                  "state" in qs, auth_url[:200])
            state = qs.get("state", [None])[0]
            if state is None:
                raise SystemExit("no state in authorize URL")
            callback = ("https://console.anthropic.com/oauth/code/callback"
                        f"?code=fake-auth-code-claude&state={state}")
            page.fill("#ai-oauth-callback", callback)
            page.click("button:text-is('Sambungkan')")
            page.wait_for_timeout(2500)
            body = text(page)
            # The success panel renders "Tersambung · <email>"
            # contiguously; the account row has the same words
            # in the opposite order, so this only matches the
            # panel.
            check("ui: paste flow success panel with email",
                  f"Tersambung · {FAKE_EMAIL}" in body, body[:600])
            # Full Codex device flow from the panel: click,
            # the user code shows, the panel auto-polls to
            # success (mock: pending twice, then the code).
            page.click("button:has-text('Sambungkan lewat OAuth · Codex')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("ui: device panel shows the user code",
                  "FAKE-CODE-" in body, body[:600])
            deadline = time.time() + 30
            ok = False
            while time.time() < deadline:
                page.wait_for_timeout(1000)
                if f"Tersambung · {FAKE_EMAIL}" in text(page):
                    ok = True
                    break
            check("ui: device flow auto-polls to success", ok)

            # ---- Phase 11: disconnect ----
            r = api(page, "POST", f"/api/ai-accounts/{codex_acc}/disconnect", {})
            check("oauth: disconnect codex ok",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "POST", f"/api/ai-accounts/{codex_acc}/disconnect", {})
            check("oauth guard: second disconnect 404",
                  r["status"] == 404, json.dumps(r))
            r = api(page, "POST", f"/api/ai-accounts/{claude_acc}/disconnect", {})
            check("oauth: disconnect claude ok",
                  r["status"] == 200 and r["body"].get("ok") is True, json.dumps(r))
            r = api(page, "GET", "/api/ai-accounts")
            check("oauth: list back to 0",
                  r["body"].get("accounts") == [], json.dumps(r["body"]))
            r = api(page, "POST", f"/api/threads/{th}/turns", {"prompt": "Kerja lagi"})
            check("guard: claude turn after disconnect is 409",
                  r["status"] == 409
                  and "sambungkan akun AI kamu dulu" in (r["body"] or {}).get("error", ""),
                  json.dumps(r))

            check("no page errors", not page_errors, "; ".join(page_errors[:3]))
            check("no console errors", not console_errors, "; ".join(console_errors[:3]))
            non_api_bad = [(u, s) for u, s in bad_responses if "/api/" not in u]
            check("no failed resource responses", not non_api_bad,
                  "; ".join(f"{u} -> {s}" for u, s in non_api_bad[:5]))
            browser.close()
    finally:
        stop(proc)
        mock.shutdown()

    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("FAILED:")
        for name, _, detail in failed:
            print(f"  - {name} {detail}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
