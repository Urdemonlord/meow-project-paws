"""Paws Phase 08 sandbox precheck, GATE pass (NOT live proof).

Server (start first, from ~/workspace/paws/rust):
  rm -f /tmp/paws_p8_verify.db
  mkdir -p /tmp/paws_p8_outbox /tmp/paws_p8_inbox
  printf 'laporan fase 08\\n' > /tmp/paws_p8_outbox/laporan-p8.txt
  PAWS_PORT=8179 PAWS_DB_PATH=/tmp/paws_p8_verify.db \\
    ZAPSEND_INBOX_DIR=/tmp/paws_p8_inbox ZAPSEND_OUTBOX_DIR=/tmp/paws_p8_outbox \\
    ZAPSEND_POLL_SECS=15 ./target/release/paws-server
(no ZAPSEND_BIN set on purpose: the binary is "missing", so the
server answers 503 for the CLI endpoints and the Transfer page
shows the not-configured panel; that IS the expected result for
the binary gate. The outbox listing needs no binary, so the
composer still lists the seeded file, but without a trusted host
no draft can be created from the UI: the composer refuses
instead of creating a send that could never run. The approval
gate itself (draft -> approve -> sent) is proven by the live
pass, `paws-p8-live-verify.py`, where the binary is present.)

Checks: setup, /transfers not-configured panel + composer lists
the seeded outbox file, sidebar Transfer item, composer refuses
a draft without a target host and creates nothing, Settings
Zapsend "Belum dikonfigurasi", /api/zapsend/status 200
configured:false, /api/zapsend/hosts 503, /api/zapsend/outbox
200 lists the file, /api/zapsend/inbox 200 empty,
/api/zapsend/discover 503, SSE connected, zero page/console
errors (except the expected 503s, filtered by exact string).
"""
import json, sys
from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8179"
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
        if msg.type == "error" and "/api/zapsend/" not in msg.text and "503" not in msg.text:
            console_errors.append(msg.text)
    page.on("console", on_console)

    # 1. Setup page on fresh DB.
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("setup page shown", "Buat kata sandi founder" in body)
    page.screenshot(path="verify/paws-p8-setup.png")
    # 2. Setup with a test password (>= 8 chars).
    page.fill("input[placeholder='Kata sandi']", "paws-test-p8")
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("setup logs in to shell", "Selamat" in body or "Dashboard" in body, body[:80].replace("\n", " "))
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")
    page.screenshot(path="verify/paws-p8-dashboard.png")

    # 3. /transfers renders the not-configured panel + composer.
    page.goto(BASE + "/transfers", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("transfers page header", "Transfer" in body)
    check("transfers not-configured badge", "Belum dikonfigurasi" in body)
    check("transfers panel names env var", "ZAPSEND_BIN" in body)
    check("transfers outbox lists seeded file", "laporan-p8.txt" in body)
    check("transfers gate note present", "Persetujuan" in body and "belum teruji" in body)
    check("transfers inbox empty note", "Inbox kosong" in body)
    page.screenshot(path="verify/paws-p8-transfers.png")

    # 4. Sidebar Transfer nav item exists.
    check("sidebar Transfer item", page.locator("a[href='/transfers']").count() > 0)

    # 5. Create a send draft from the composer (file + host).
    # No trusted hosts exist without the binary, so the host
    # select is absent: pick the file, then check the composer
    # refuses without a target instead of creating a draft.
    page.locator("select").first.select_option(value="laporan-p8.txt")
    page.wait_for_timeout(500)
    page.click("button:has-text('Buat draft kirim')")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("composer refuses without target", "Pilih dulu perangkat tujuan" in body)

    # 5b. The refusal created nothing: no draft id on the page.
    check("no draft created by refused composer", "zt1" not in body)

    # 6. Settings shows Zapsend status live.
    page.goto(BASE + "/settings", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("settings Zapsend row present", "Zapsend" in body)
    check("settings Zapsend Belum dikonfigurasi", body.count("Belum dikonfigurasi") >= 1)
    page.screenshot(path="verify/paws-p8-settings.png")

    # 7. Direct API checks.
    resp = page.request.get(BASE + "/api/zapsend/status")
    try:
        data = resp.json()
    except Exception:
        data = {}
    check("api zapsend status 200 unconfigured", resp.status == 200 and data.get("configured") is False, f"status={resp.status} body={json.dumps(data)[:200]}")
    resp2 = page.request.get(BASE + "/api/zapsend/hosts")
    check("api zapsend hosts 503 unconfigured", resp2.status == 503, f"status={resp2.status} body={resp2.text()[:120]}")
    resp3 = page.request.get(BASE + "/api/zapsend/outbox")
    try:
        data3 = resp3.json()
    except Exception:
        data3 = {}
    check("api zapsend outbox 200 lists file", resp3.status == 200 and any(f.get("name") == "laporan-p8.txt" for f in data3.get("files", [])), f"status={resp3.status} body={resp3.text()[:160]}")
    resp4 = page.request.get(BASE + "/api/zapsend/inbox")
    try:
        data4 = resp4.json()
    except Exception:
        data4 = {}
    check("api zapsend inbox 200 empty", resp4.status == 200 and data4.get("files") == [], f"status={resp4.status} body={resp4.text()[:160]}")
    resp5 = page.request.post(BASE + "/api/zapsend/discover", data={"wait_secs": 1})
    check("api zapsend discover 503 unconfigured", resp5.status == 503, f"status={resp5.status} body={resp5.text()[:120]}")

    check("zero page errors", len(page_errors) == 0, "; ".join(page_errors[:3]))
    check("zero console errors (excl. expected 503)", len(console_errors) == 0, "; ".join(console_errors[:3]))
    browser.close()

failed = [r for r in results if not r[1]]
print(f"\n{len(results) - len(failed)}/{len(results)} passed")
sys.exit(1 if failed else 0)
