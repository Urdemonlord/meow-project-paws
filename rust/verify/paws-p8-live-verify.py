"""Paws Phase 08 sandbox precheck, LIVE pass (real CLI, loopback).

This is the live proof the gate pass cannot give: a real
`zapsend` binary, a real receiver on loopback, a real trusted
host, a real file sent through the CLI, and the same file
recorded back as received. Nothing here touches the VPS or any
real device; both ends are on 127.0.0.1 in this sandbox.

Setup (start first, from ~/workspace/paws/rust):
  rm -rf /tmp/paws_p8_live /tmp/paws_p8_live.db
  mkdir -p /tmp/paws_p8_live/inbox /tmp/paws_p8_live/outbox
  printf 'kirim fase 08\\n' > /tmp/paws_p8_live/outbox/kirim-p8.txt
  # Receiver on loopback, no PIN (its inbox IS the Paws inbox,
  # so the sent file comes straight back to the watcher):
  setsid /home/hatch/workspace/zapsend-sandbox/target/release/zapsend \\
    receive --dir /tmp/paws_p8_live/inbox --share /tmp/paws_p8_live/outbox \\
    --port 53401 > /tmp/paws_p8_live/receiver.log 2>&1 < /dev/null &
  # Trust it (TOFU fetch, no PIN):
  ZAPSEND_CONFIG=/tmp/paws_p8_live/hosts.json \\
    /home/hatch/workspace/zapsend-sandbox/target/release/zapsend \\
    trust live-peer --ip 127.0.0.1:53401
  # Paws server:
  PAWS_PORT=8180 PAWS_DB_PATH=/tmp/paws_p8_live.db \\
    ZAPSEND_BIN=/home/hatch/workspace/zapsend-sandbox/target/release/zapsend \\
    ZAPSEND_CONFIG=/tmp/paws_p8_live/hosts.json \\
    ZAPSEND_INBOX_DIR=/tmp/paws_p8_live/inbox \\
    ZAPSEND_OUTBOX_DIR=/tmp/paws_p8_live/outbox \\
    ZAPSEND_RECEIVE_PORT=53401 ZAPSEND_POLL_SECS=15 \\
    ./target/release/paws-server

Checks: setup, /api/zapsend/status configured:true version
0.1.0 receiver:true host_count>=1, /transfers Terhubung +
host + outbox file, composer creates draft zt1, /approvals
shows the linked ap-zapsend-zt1 item with the Zapsend
consequence and approving it flips the draft to Disetujui, the
watcher sends it (Terkirim, CLI bytes match the file size) and
records the arrival back as a Received transfer zt2, SSE event
observed, Settings Zapsend Terhubung, zero page/console errors.
"""
import json, sys, time
from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8180"
results = []
page_errors = []
console_errors = []

def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f" -- {detail}" if detail else ""))

def get_state(page):
    resp = page.request.get(BASE + "/api/state")
    if resp.status != 200:
        return {}
    try:
        return resp.json()
    except Exception:
        return {}

def transfer_status(state, tid):
    for t in state.get("transfers", []):
        if t.get("id") == tid:
            return t.get("status")
    return None

with sync_playwright() as p:
    browser = p.chromium.launch()
    page = browser.new_page(viewport={"width": 1280, "height": 800})
    page.on("pageerror", lambda e: page_errors.append(str(e)))
    page.on("console", lambda msg: console_errors.append(msg.text) if msg.type == "error" else None)

    # 1. Setup page on fresh DB.
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("setup page shown", "Buat kata sandi founder" in body)
    # 2. Setup with a test password (>= 8 chars).
    page.fill("input[placeholder='Kata sandi']", "paws-test-p8")
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("setup logs in to shell", "Selamat" in body or "Dashboard" in body, body[:80].replace("\n", " "))
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")

    # 3. Direct API: the binary answers, the receiver listens,
    # and the trusted host is there.
    resp = page.request.get(BASE + "/api/zapsend/status")
    try:
        data = resp.json()
    except Exception:
        data = {}
    check("api zapsend status configured", resp.status == 200 and data.get("configured") is True, f"body={json.dumps(data)[:200]}")
    check("api zapsend version 0.1.0", data.get("version") == "0.1.0", f"version={data.get('version')}")
    check("api zapsend receiver listening", data.get("receiver") is True)
    check("api zapsend host_count >= 1", isinstance(data.get("host_count"), int) and data.get("host_count") >= 1, f"host_count={data.get('host_count')}")
    resp = page.request.get(BASE + "/api/zapsend/hosts")
    try:
        hosts = resp.json().get("hosts", [])
    except Exception:
        hosts = []
    check("api zapsend hosts lists live-peer", any(h.get("name") == "live-peer" for h in hosts), f"hosts={json.dumps(hosts)[:200]}")

    # 4. /transfers shows Terhubung + host + outbox file.
    page.goto(BASE + "/transfers", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("transfers Terhubung badge", "Terhubung" in body)
    check("transfers host listed", "live-peer" in body)
    check("transfers outbox lists file", "kirim-p8.txt" in body)
    check("transfers inbox empty note", "Inbox kosong" in body)
    page.screenshot(path="verify/paws-p8-live-transfers.png")

    # 5. Create a send draft from the composer.
    page.locator("select").first.select_option(value="kirim-p8.txt")
    page.locator("select").nth(1).select_option(value="live-peer")
    page.wait_for_timeout(500)
    page.click("button:has-text('Buat draft kirim')")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("draft created notice", "Draft zt1 dibuat" in body, body[:200].replace("\n", " "))
    check("draft card shows Menunggu persetujuan", "Menunggu persetujuan" in body)
    check("draft card links to Persetujuan", page.locator("a[href='/approvals']:has-text('Lihat di Persetujuan')").count() > 0)
    page.screenshot(path="verify/paws-p8-live-draft.png")

    # 6. Approvals: the linked ap-zapsend-zt1 item, with the
    # Zapsend consequence in the modal. Approve it.
    page.goto(BASE + "/approvals", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("approvals shows zapsend draft", "Kirim kirim-p8.txt ke live-peer" in body)
    page.locator("article:has-text('Kirim kirim-p8.txt ke live-peer') button:has-text('Setujui')").first.click()
    page.wait_for_timeout(800)
    body = page.inner_text("body")
    check("approval modal names Zapsend send", "akan dikirim ke perangkat tujuan lewat Zapsend" in body)
    page.screenshot(path="verify/paws-p8-live-approvals.png")
    page.click("button:has-text('Ya, setujui')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("draft leaves pending queue", "3 menunggu keputusan" in body, body[:200].replace("\n", " "))
    check("SSE event observed after approval", page.evaluate("window.__paws_sse_last") not in (None, ""))
    page.goto(BASE + "/transfers", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("draft approved badge", "Disetujui" in body)

    # 7. Wait for the watcher (poll 15s): the transfer must go
    # Sent, and the file landing back in the inbox must be
    # recorded as a Received transfer.
    sent = False
    received = False
    deadline = time.time() + 90
    while time.time() < deadline:
        state = get_state(page)
        if transfer_status(state, "zt1") == "Sent":
            sent = True
        if transfer_status(state, "zt2") == "Received":
            received = True
        if sent and received:
            break
        time.sleep(5)
    state = get_state(page)
    zt1 = next((t for t in state.get("transfers", []) if t.get("id") == "zt1"), {})
    zt2 = next((t for t in state.get("transfers", []) if t.get("id") == "zt2"), {})
    check("watcher sent approved transfer", sent, f"zt1={json.dumps(zt1)[:200]}")
    check("sent bytes match file size", zt1.get("size_bytes") == 14, f"size_bytes={zt1.get('size_bytes')}")
    check("watcher recorded arrival as Received", received, f"zt2={json.dumps(zt2)[:200]}")
    check("received file is the sent file", zt2.get("file_name") == "kirim-p8.txt" and zt2.get("size_bytes") == 14)
    page.goto(BASE + "/transfers", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("transfers page shows Terkirim", "Terkirim" in body)
    check("transfers page shows Diterima", "Diterima" in body)
    check("transfers inbox lists arrived file", "kirim-p8.txt" in body)
    page.screenshot(path="verify/paws-p8-live-sent.png")

    # 8. Discover answers 200 (devices may be empty: multicast
    # does not cross subnets, and an empty list is a normal
    # answer, not an error).
    resp = page.request.post(BASE + "/api/zapsend/discover", data={"wait_secs": 2})
    try:
        data = resp.json()
    except Exception:
        data = {}
    check("api zapsend discover 200", resp.status == 200 and "devices" in data, f"status={resp.status} body={resp.text()[:160]}")

    # 9. Settings shows Zapsend Terhubung.
    page.goto(BASE + "/settings", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("settings Zapsend Terhubung", "Zapsend" in body and body.count("Terhubung") >= 1)
    page.screenshot(path="verify/paws-p8-live-settings.png")

    check("zero page errors", len(page_errors) == 0, "; ".join(page_errors[:3]))
    check("zero console errors", len(console_errors) == 0, "; ".join(console_errors[:3]))
    browser.close()

failed = [r for r in results if not r[1]]
print(f"\n{len(results) - len(failed)}/{len(results)} passed")
sys.exit(1 if failed else 0)
