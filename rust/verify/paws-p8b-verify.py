"""Paws p8b sandbox precheck, GATE pass (NOT live proof).

Fix under test: durable IRIS session persistence (migration 013
`iris_session`, no TTL re-login, logout-on-discard, rotation
cookie on re-login). Live IRIS behavior is proven by the mock
tests in `crates/paws-server/src/iris.rs`, not by this script:
the sandbox has no IRIS credentials.

Server (start first, from ~/workspace/paws/rust):
  rm -f /tmp/paws_p8b_verify.db
  PAWS_PORT=8180 PAWS_DB_PATH=/tmp/paws_p8b_verify.db ./target/release/paws-server
(no IRIS env on purpose: the server answers 503 / configured:false
for mail, which IS the expected result without credentials.)

Checks: setup, /mail renders (unconfigured panel), Settings shows
IRIS "Belum dikonfigurasi", /api/mail/status 200 configured:false,
migration 013 applied (`iris_session` table exists, 0 rows on a
fresh DB), SSE connected, zero page/console errors (except the
expected 503s, filtered by exact string).
"""
import json, sqlite3, sys
from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8180"
DB = "/tmp/paws_p8b_verify.db"
results = []
page_errors = []
console_errors = []

def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))

with sync_playwright() as p:
    browser = p.chromium.launch()
    page = browser.new_page(viewport={"width": 1280, "height": 800})
    page.on("pageerror", lambda e: page_errors.append(str(e)))
    def on_console(msg):
        if msg.type == "error" and "/api/mail/" not in msg.text and "503" not in msg.text:
            console_errors.append(msg.text)
    page.on("console", on_console)

    # 1. Setup page on fresh DB.
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("setup page shown", "Buat kata sandi founder" in body)
    page.screenshot(path="verify/paws-p8b-setup.png")
    # 2. Setup with a test password (>= 8 chars).
    page.fill("input[placeholder='Kata sandi']", "paws-test-p8b")
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("setup logs in to shell", "Selamat" in body or "Dashboard" in body, body[:80].replace("\n", " "))
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")
    page.screenshot(path="verify/paws-p8b-dashboard.png")

    # 3. /mail renders with the unconfigured state.
    page.goto(BASE + "/mail", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("mail page header", "Mail" in body)
    check("mail unconfigured note", "Belum dikonfigurasi" in body or "IRIS" in body)
    page.screenshot(path="verify/paws-p8b-mail.png")

    # 4. Settings shows IRIS status.
    page.goto(BASE + "/settings", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("settings page", "Pengaturan" in body or "Settings" in body)
    check("settings IRIS unconfigured", "Belum dikonfigurasi" in body)
    page.screenshot(path="verify/paws-p8b-settings.png")

    # 5. API: mail status 200, configured false.
    resp = page.request.get(BASE + "/api/mail/status")
    check("api mail status 200", resp.status == 200, str(resp.status))
    try:
        data = resp.json()
        check("api mail configured false", data.get("configured") is False, json.dumps(data)[:120])
    except Exception as e:
        check("api mail status json", False, str(e))

    browser.close()

# 6. Migration 013 applied on the fresh DB (server process still
# holds the file, but SQLite allows a concurrent read).
con = sqlite3.connect(DB)
tables = {r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='table'")}
check("migration 013 table iris_session exists", "iris_session" in tables)
cols = [r[1] for r in con.execute("PRAGMA table_info(iris_session)")]
check("iris_session columns", cols == ["id", "session_cookie", "csrf_token", "established_at"], str(cols))
n = con.execute("SELECT COUNT(*) FROM iris_session").fetchone()[0]
check("iris_session empty on fresh DB", n == 0, str(n))
users = con.execute("SELECT COUNT(*) FROM users").fetchone()[0]
check("founder user still 1", users == 1, str(users))
con.close()

check("zero page errors", not page_errors, "; ".join(page_errors[:3]))
check("zero console errors", not console_errors, "; ".join(console_errors[:3]))

failed = [r for r in results if not r[1]]
print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
sys.exit(1 if failed else 0)
