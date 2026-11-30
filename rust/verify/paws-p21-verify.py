"""Paws Phase 21 sandbox verification: Slack shell + agent
connections + thread diff + approval mode + mobile.

Server is started by this script itself (scratch DB + scratch
port 8192, scratch worktrees, stopped afterwards). Fake ACP CLI
in a temp dir, scratch git repo with two commits (so a seeded
turn has a real base..head diff). Trunk build + release server
binary must exist first (./build-web.sh, cargo build --release
-p paws-server).

Phases:
  1. Shell default at `/`: CHANNEL / THREAD / SAMBUNGAN AGENT,
     token note, chips, composer. Dashboard moved to
     `/dashboard`. Majelis at `/majelis` (Ringkasan Tugas).
  2. Connections: 11 builtin cards + add card; verified models
     only (Cursor Auto, Muse Code Muse Spark 1.2, rest bawaan);
     status shown as-is (Belum login).
  3. Custom form: failing CLI test shows the server reason and
     stays "Belum terverifikasi"; the custom card can be
     deleted. Fake ACP CLI tests to Connected.
  4. Threads: chat-only thread via the shell button; its diff
     honestly says no repo linked and ship stays inactive.
     Repo thread via API (worktree created); a second thread
     of the same agent gets its own branch + worktree (branch
     per thread, Arya 30 Nov 2026).
  5. Diff: seeded turn renders a real per-turn diff; the
     cumulative tab shows a dirty worktree file. Setujui decides
     the turn AND the same Approvals item; ship then offers
     "Setujui & siapkan PR" and fails honestly (no origin, no
     fake PR). A rejected second turn closes the gate again.
  6. Bypass: radio shows the olive warning; the shell mirrors
     the mode; switching back to Tanya dulu clears it.
     Handoff is recorded and shown as a bar in the shell.
  7. Mobile 390px: drawer, members sheet, Mobile Thread Diff.
Zero page/console errors throughout.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request

from playwright.sync_api import sync_playwright

# Stock headless shell (Remotion/Hyperframes cache). The Meta
# Chromium in /opt/meta-chromium CANNOT verify a local server:
# its Hatch build blocks every loopback navigation with
# ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS (policy file,
# LNA flags, permission grants, typed/CDP/createTarget
# navigations all tried 30 Nov 2026), and the Playwright CDN
# download is rejected by the egress gateway (HTTP 400).
CHROMIUM_EXECUTABLE = os.environ.get(
    "PAWS_VERIFY_CHROMIUM",
    "/home/hatch/.cache/hyperframes/chrome/chrome-headless-shell"
    "/linux-152.0.7977.30/chrome-headless-shell-linux64/chrome-headless-shell")

BASE = "http://127.0.0.1:8192"
DB = "/tmp/paws_p21_verify.db"
WORKTREES = "/tmp/paws_p21_worktrees"
TMP = "/tmp/paws_p21_verify"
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
    # A stale server on the scratch port would silently make
    # every check test the wrong process (happened 30 Nov 2026
    # with a leftover probe http.server on 8192).
    import socket
    try:
        with socket.create_connection(("127.0.0.1", 8192), timeout=1):
            raise AssertionError("port 8192 already in use before start")
    except OSError:
        pass
    env = dict(os.environ)
    env["PAWS_PORT"] = "8192"
    env["PAWS_DB_PATH"] = DB
    env["PAWS_WORKTREE_ROOT"] = WORKTREES
    env["PAWS_CHAT_POLL_SECS"] = "2"
    env["PAWS_ROUTINE_POLL_SECS"] = "2"
    for key in ("PAWS_TELEGRAM_BOT_TOKEN", "PAWS_TELEGRAM_API_BASE",
                "IRIS_MAILBOX_ID", "SEBARIN_API_KEY",
                "PAWS_HERMES_API_KEY", "PAWS_HERMES_API_URL",
                "PAWS_PROJECT_REPO"):
        env.pop(key, None)
    proc = subprocess.Popen(
        ["./target/release/paws-server"],
        env=env,
        stdout=open("/tmp/paws_p21_server.log", "ab"),
        stderr=subprocess.STDOUT,
    )
    assert wait_port(8192), "paws-server did not listen"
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
    commit_a = git(["rev-parse", "HEAD"], repo)
    with open(os.path.join(repo, "a.txt"), "w") as f:
        f.write("satu berubah\n")
    with open(os.path.join(repo, "b.txt"), "w") as f:
        f.write("baru satu\nbaru dua\n")
    git(["add", "-A"], repo)
    git(["-c", "user.name=T", "-c", "user.email=t@t", "commit", "-m", "kedua"], repo)
    commit_b = git(["rev-parse", "HEAD"], repo)
    return repo, commit_a, commit_b


def fake_acp_script():
    path = os.path.join(TMP, "fake-acp")
    with open(path, "w") as f:
        f.write("""#!/usr/bin/env python3
import json, sys
if "--version" in sys.argv:
    print("fake-acp 1.2.3")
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
""")
    os.chmod(path, 0o755)
    return path


def seed_turn(page, thread_id, n, agent_id, summary, base, head, status="PendingReview"):
    snap = get_state(page)
    turns = [t for t in snap.get("thread_turns", []) if t.get("thread_id") != thread_id]
    turns.append({
        "id": f"{thread_id}-turn-{n}", "thread_id": thread_id, "n": n,
        "agent_id": agent_id, "summary": summary, "files_changed": 2,
        "added": 3, "removed": 1, "base_commit": base, "head_commit": head,
        "status": status,
    })
    snap["thread_turns"] = turns
    r = api(page, "POST", "/api/state", snap)
    assert r["status"] == 200, f"seed turn failed: {r}"


def main():
    for path in (DB,):
        if os.path.exists(path):
            os.remove(path)
    subprocess.run(["rm", "-rf", WORKTREES, TMP], check=False)
    os.makedirs(TMP, exist_ok=True)
    fake_cli = fake_acp_script()
    repo, commit_a, commit_b = scratch_repo()
    proc = None
    try:
        proc = start_server()
        with sync_playwright() as p:
            browser = p.chromium.launch(
                executable_path=CHROMIUM_EXECUTABLE,
                args=[
                    # Sandbox egress proxy must not touch localhost.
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
                        and "ERR_INCOMPLETE_CHUNKED_ENCODING" not in msg.text:
                    console_errors.append(msg.text)

            page.on("console", on_console)
            setup_once(page)
            project, room = ensure_room(page)
            pid, rid = project["id"], room["id"]

            # ---- Phase 1: shell default, dashboard moved, Majelis ----
            nav(page, BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("shell: CHANNEL section", "CHANNEL" in body)
            check("shell: THREAD section", "THREAD" in body)
            check("shell: SAMBUNGAN AGENT section", "SAMBUNGAN AGENT" in body)
            check("shell: no token banner (removed 30 Nov 2026)",
                  "Paws tidak menjual token" not in body)
            check("shell: chips", "@ Agent" in body and "Tanya Progres" in body
                  and "Buat Task" in body)
            check("shell: composer", count(page, ".slack-composer-input") == 1)
            check("shell: default pill", "Layar default" in body)
            page.screenshot(path="verify/paws-p21-shell.png")

            nav(page, BASE + "/dashboard", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("dashboard moved to /dashboard",
                  "Lanjutkan kerja" in body and "Selamat" in body)

            nav(page, BASE + "/majelis", wait_until="networkidle")
            page.wait_for_timeout(1200)
            body = text(page)
            check("majelis: Ringkasan Tugas",
                  "Ringkasan Tugas" in body and "sedang dikerjakan" in body)
            check("majelis: no thread strip", "Ganti agent" not in body)
            page.screenshot(path="verify/paws-p21-majelis.png")

            # ---- Phase 2: connections grid ----
            nav(page, BASE + "/agents/connections", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("connections: 11 builtin cards",
                  count(page, "[data-connection]") == 11,
                  f"got {count(page, '[data-connection]')}")
            check("connections: add card in sel 12", "+ Sambung agent" in body)
            check("connections: Cursor model Auto", "Model: Auto" in body)
            check("connections: Muse Code model verified",
                  "Model: Muse Spark 1.2" in body)
            # 9 builtin cards say bawaan; the footer note mentions
            # the same phrase once, so count cards, not raw text.
            check("connections: rest Model bawaan",
                  page.locator(".slack-agent-card",
                               has_text="Model: bawaan").count() == 9,
                  f"got {page.locator('.slack-agent-card', has_text='Model: bawaan').count()}")
            check("connections: status honest Belum login", "Belum login" in body)
            check("connections: no fake Tersambung",
                  body.count("Tersambung") == 0, f"got {body.count('Tersambung')}")
            page.screenshot(path="verify/paws-p21-connections.png")

            # ---- Phase 3: custom form, fail then success ----
            nav(page, BASE + "/agents/connections/new", wait_until="networkidle")
            page.wait_for_timeout(1000)
            page.fill("#conn-name", "Rusak")
            page.fill("#conn-cli", os.path.join(TMP, "tidak-ada"))
            page.click("button:has-text('Uji sambungan')")
            page.wait_for_timeout(4000)
            body = text(page)
            check("form: failing CLI shows server reason",
                  "Gagal:" in body and "tidak ditemukan" in body, body[:400])
            snap = wait_for(page, "rusak connection saved",
                            lambda s: any(c.get("id") == "ac-rusak"
                                        for c in s.get("agent_connections", [])))
            rusak = next(c for c in snap["agent_connections"] if c["id"] == "ac-rusak")
            check("form: failing test stays Belum terverifikasi",
                  rusak["status"] == "Unknown", json.dumps(rusak))
            nav(page, BASE + "/agents/connections", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.locator("[data-connection='ac-rusak'] button:has-text('Hapus')").click()
            page.wait_for_timeout(800)
            page.locator("[data-connection='ac-rusak'] button:has-text('Yakin hapus?')").click()
            wait_for(page, "rusak deleted",
                     lambda s: all(c.get("id") != "ac-rusak"
                               for c in s.get("agent_connections", [])))
            check("form: custom card deleted", True)

            nav(page, BASE + "/agents/connections/new", wait_until="networkidle")
            page.wait_for_timeout(1000)
            page.fill("#conn-name", "Fake")
            page.fill("#conn-cli", fake_cli)
            page.click("button:has-text('Uji sambungan')")
            page.wait_for_timeout(6000)
            body = text(page)
            check("form: fake ACP tests Connected",
                  "Tersambung" in body, body[:400])
            snap = wait_for(page, "fake Connected",
                            lambda s: any(c.get("id") == "ac-fake"
                                      and c.get("status") == "Connected"
                                      for c in s.get("agent_connections", [])))
            check("form: fake status stored Connected", True)

            # ---- Phase 4: threads ----
            nav(page, BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1200)
            page.click("button:has-text('+ Thread baru')")
            snap = wait_for(page, "chat-only thread created",
                            lambda s: len(s.get("agent_threads", [])) >= 1)
            th1 = snap["agent_threads"][0]["id"]
            check("thread: created via shell", snap["agent_threads"][0]["title"] == "Thread baru")
            check("thread: branch per thread agent/claude-code-<id>",
                  snap["agent_threads"][0]["branch"] == f"agent/claude-code-{th1}")
            page.wait_for_timeout(1200)
            body = text(page)
            check("thread: listed in shell", "Thread baru" in body)

            nav(page, BASE + f"/threads/{th1}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: chat-only thread honest no repo",
                  "belum ada repo yang ditautkan" in body)
            check("diff: ship steps inactive before approval",
                  "SESUDAH SETUJU" in body)
            # NOTE: the inactive panel lists the three steps
            # without the ship button; count the button.
            check("diff: no ship button before approval",
                  count(page, "button:has-text('Setujui & siapkan PR')") == 0)

            r = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake", "title": "Kerja repo",
                "repo_path": repo})
            assert r["status"] == 200, f"create repo thread: {r}"
            th2 = r["body"]["id"]
            check("thread: repo thread worktree created",
                  r["body"]["repo_linked"] is True
                  and r["body"]["worktree_error"] is None
                  and r["body"]["worktree_path"] is not None, json.dumps(r["body"]))
            r2 = api(page, "POST", "/api/threads", {
                "channel_room_id": rid, "project_id": pid,
                "agent_id": "custom:fake", "title": "Kerja repo 2",
                "repo_path": repo})
            check("thread: second thread same agent gets own worktree",
                  r2["status"] == 200
                  and r2["body"].get("worktree_error") is None
                  and r2["body"].get("worktree_path") is not None,
                  json.dumps(r2["body"]))
            th2b = r2["body"]["id"]
            s2 = api(page, "GET", "/api/state")["body"]
            b1 = next(t["branch"] for t in s2["agent_threads"] if t["id"] == th2)
            b2 = next(t["branch"] for t in s2["agent_threads"] if t["id"] == th2b)
            check("thread: second thread branch differs (branch per thread)",
                  b1 != b2 and b1.startswith("agent/fake-") and b2.startswith("agent/fake-"),
                  f"{b1} vs {b2}")

            # ---- Phase 5: diff per turn, approve, ship gate ----
            seed_turn(page, th2, 1, "custom:fake", "Ubah a dan b", commit_a, commit_b)
            nav(page, BASE + f"/threads/{th2}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: per-turn files shown",
                  "a.txt" in body and "b.txt" in body, body[:600])
            check("diff: added/removed lines shown",
                  "satu berubah" in body and "baru satu" in body)
            check("diff: turn summary counts",
                  "2 file" in body and "+3 -1" in body, body[:600])
            page.screenshot(path="verify/paws-p21-diff.png")
            page.click("button:has-text('Semua yang belum commit')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: cumulative tab clean at first",
                  "Belum ada perubahan" in body)
            wt = os.path.join(WORKTREES, th2)
            with open(os.path.join(wt, "a.txt"), "a") as f:
                f.write("tambahan belum commit\n")
            page.click("button:has-text('Turn ini')")
            page.wait_for_timeout(800)
            page.click("button:has-text('Semua yang belum commit')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("diff: cumulative tab shows dirty file", "a.txt" in body)
            page.click("button:has-text('Turn ini')")
            page.wait_for_timeout(1200)

            page.click("button:has-text('Setujui')")
            snap = wait_for(page, "turn approved",
                            lambda s: any(t.get("thread_id") == th2
                                        and t.get("n") == 1
                                        and t.get("status") == "Approved"
                                        for t in s.get("thread_turns", [])))
            item = next(a for a in snap["approvals"]
                        if a["id"] == f"ap-thread-{th2}-1")
            check("diff: same Approvals item decided",
                  item["status"] == "Approved", json.dumps(item))
            page.wait_for_timeout(1200)
            body = text(page)
            check("diff: ship button after approval",
                  "Setujui & siapkan PR" in body)
            page.click("button:has-text('Setujui & siapkan PR')")
            page.wait_for_timeout(4000)
            body = text(page)
            check("ship: fails honestly, no fake PR",
                  ("PR dibuat" not in body)
                  and ("git push" in body or "gh tidak" in body or "origin" in body),
                  body[:500])
            snap = get_state(page)
            thread = next(t for t in snap["agent_threads"] if t["id"] == th2)
            check("ship: thread still Active after failed ship",
                  thread["status"] == "Active")

            seed_turn(page, th2, 2, "custom:fake", "Lanjut", commit_a, commit_b)
            nav(page, BASE + f"/threads/{th2}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("button:has-text('Turn 2')")
            page.wait_for_timeout(1200)
            page.click("button:has-text('Tolak')")
            snap = wait_for(page, "turn 2 rejected",
                            lambda s: any(t.get("thread_id") == th2
                                        and t.get("n") == 2
                                        and t.get("status") == "Rejected"
                                        for t in s.get("thread_turns", [])))
            page.wait_for_timeout(1200)
            body = text(page)
            # NOTE: the inactive panel lists the three steps
            # without the ship button; count the button.
            check("diff: rejected turn closes ship gate",
                  count(page, "button:has-text('Setujui & siapkan PR')") == 0
                  and "SESUDAH SETUJU" in body)

            # ---- Phase 6: Bypass + handoff ----
            page.click("label:has-text('Bypass')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("mode: Bypass warning strip",
                  "Bypass: agent commit, push, dan buka PR tanpa bertanya" in body)
            snap = wait_for(page, "mode Bypass in state",
                            lambda s: any(t.get("id") == th2
                                        and t.get("approval_mode") == "Bypass"
                                        for t in s.get("agent_threads", [])))
            check("mode: Bypass stored", True)
            nav(page, BASE + "/", wait_until="networkidle")
            page.wait_for_timeout(1500)
            # The shell mirrors the SELECTED thread's mode; th2
            # was created via API, so select it first.
            page.get_by_role("button", name=f"Kerja repo agent/fake-{th2}", exact=True).click()
            page.wait_for_timeout(1200)
            body = text(page)
            check("mode: shell mirrors Bypass", "Mode aktif: Bypass" in body)
            r = api(page, "POST", f"/api/threads/{th2}/handoff", {"agent_id": "codex"})
            check("handoff: to codex ok", r["status"] == 200, json.dumps(r))
            # The handoff bar belongs to the selected thread; th2
            # was created via API, so select it in the shell first.
            page.get_by_role("button", name=f"Kerja repo agent/fake-{th2}", exact=True).click()
            page.wait_for_timeout(1500)
            body = text(page)
            check("handoff: bar shown in shell, sub-teks dihapus",
                  page.locator(".slack-handoff").count() == 1
                  and "Ringkasan dan file yang diubah dibawa" not in body)
            nav(page, BASE + f"/threads/{th2}/diff", wait_until="networkidle")
            page.wait_for_timeout(1500)
            page.click("label:has-text('Tanya dulu')")
            page.wait_for_timeout(1500)
            body = text(page)
            check("mode: back to Tanya dulu clears warning",
                  "Bypass: agent commit, push, dan buka PR tanpa bertanya" not in body)

            # ---- Phase 7: mobile 390px ----
            mobile = browser.new_page(viewport={"width": 390, "height": 844})
            mobile.on("pageerror", lambda e: page_errors.append(str(e)))
            mobile.on("console", on_console)
            ensure_logged_in(mobile)
            mobile.wait_for_timeout(1200)
            body = text(mobile)
            check("mobile: shell renders", "CHANNEL" in body or "Channel" in body)
            mobile.click("button:has-text('Channel')")
            mobile.wait_for_timeout(800)
            check("mobile: drawer opens",
                  count(mobile, ".slack-left.open") == 1)
            mobile.screenshot(path="verify/paws-p21-mobile-drawer.png")
            mobile.mouse.click(370, 400)
            mobile.wait_for_timeout(500)
            mobile.click("button:has-text('Anggota')")
            mobile.wait_for_timeout(800)
            check("mobile: members sheet opens",
                  count(mobile, ".slack-right.open") == 1)
            mobile.mouse.click(195, 100)
            mobile.wait_for_timeout(500)
            # Bypass state for the mobile diff second state.
            api(mobile, "PATCH", f"/api/threads/{th2}/mode", {"mode": "Bypass"})
            nav(mobile, BASE + f"/threads/{th2}/diff", wait_until="networkidle")
            mobile.wait_for_timeout(1500)
            body = text(mobile)
            check("mobile: diff renders", "Review diff" in body)
            check("mobile: Bypass button state",
                  "Bypass aktif" in body)
            check("mobile: mode picker present", "MODE PERSETUJUAN" in body)
            mobile.screenshot(path="verify/paws-p21-diff-mobile.png")
            api(mobile, "PATCH", f"/api/threads/{th2}/mode", {"mode": "AskFirst"})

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
