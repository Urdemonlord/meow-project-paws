"""Paws Phase 07 sandbox precheck (NOT live proof).

Server: http://127.0.0.1:8178, scratch DB /tmp/paws_p7_verify.db
(no SEBARIN_API_KEY set, so the server answers 503 for the
social data endpoints and the Sosial page shows the
not-configured panel; that IS the expected result for the
credential gate. The approval gate is what is really being
proven here: a draft must pass Persetujuan before anything is
sent to Sebarin, and with no key configured nothing is sent at
all, the draft stays Approved).

Checks: setup, /social not-configured panel + composer creates
a draft, sidebar Sosial item, /approvals shows the linked
ap-social-* item with the Sebarin consequence and approving it
flips the draft to Disetujui, Room "Jadikan draft sosial"
creates a second draft, Settings Sebarin "Belum dikonfigurasi"
+ Zapsend "Nanti", /api/social/status 200 configured:false,
/api/social/accounts 503, SSE connected + an event observed
after the approval, zero page/console errors (except the
expected 503s, filtered by exact string).
"""
import json, sys
from playwright.sync_api import sync_playwright

BASE = "http://127.0.0.1:8178"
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
        if msg.type == "error" and "/api/social/" not in msg.text and "503" not in msg.text:
            console_errors.append(msg.text)
    page.on("console", on_console)

    # 1. Setup page on fresh DB.
    page.goto(BASE + "/", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("setup page shown", "Buat kata sandi founder" in body)
    page.screenshot(path="verify/paws-p7-setup.png")
    # 2. Setup with a test password (>= 8 chars).
    page.fill("input[placeholder='Kata sandi']", "paws-test-p7")
    page.click("button:has-text('Buat kata sandi founder')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("setup logs in to shell", "Selamat" in body or "Dashboard" in body, body[:80].replace("\n", " "))
    check("SSE connected", page.evaluate("window.__paws_sse_connected") == "1")
    page.screenshot(path="verify/paws-p7-dashboard.png")

    # 3. /social renders the not-configured panel + composer.
    page.goto(BASE + "/social", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("social page header", "Sosial" in body)
    check("social not-configured badge", "Belum dikonfigurasi" in body)
    check("social panel names env var", "SEBARIN_API_KEY" in body)
    check("social composer present", page.locator("textarea[placeholder='Tulis postingan...']").count() == 1)
    check("social gate note present", "Persetujuan" in body and "belum teruji" in body)
    page.screenshot(path="verify/paws-p7-social.png")

    # 4. Sidebar Sosial nav item exists.
    check("sidebar Sosial item", page.locator("a[href='/social']").count() > 0)

    # 5. Create a draft from the composer.
    page.fill("textarea[placeholder='Tulis postingan...']", "Pengumuman tes: Sebarin Fase 07 jalan.")
    page.click("button:has-text('Buat draft')")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("draft created notice", "Draft sp1 dibuat" in body, body[:200].replace("\n", " "))
    check("draft card shows Menunggu persetujuan", "Menunggu persetujuan" in body)
    check("draft card links to Persetujuan", page.locator("a[href='/approvals']:has-text('Lihat di Persetujuan')").count() > 0)
    page.screenshot(path="verify/paws-p7-social-draft.png")

    # 6. Approvals: the linked ap-social-sp1 item, with the
    # Sebarin consequence in the modal. Approve it.
    page.goto(BASE + "/approvals", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("approvals shows social draft", "Publikasikan ke akun belum dipilih" in body)
    page.locator("article:has-text('Publikasikan ke akun belum dipilih') button:has-text('Setujui')").first.click()
    page.wait_for_timeout(800)
    body = page.inner_text("body")
    check("approval modal names Sebarin publish", "akan dikirim ke Sebarin dan dipublikasikan" in body)
    page.screenshot(path="verify/paws-p7-approvals.png")
    page.click("button:has-text('Ya, setujui')")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    # The decided item stays visible in the history below, so its
    # title is still on the page; the proof it left the queue is
    # the pending count dropping 4 -> 3.
    check("social draft leaves pending queue", "3 menunggu keputusan" in body, body[:200].replace("\n", " "))
    check("SSE event observed after approval", page.evaluate("window.__paws_sse_last") not in (None, ""))

    # 7. Back on /social: the draft is Disetujui, and it STAYS
    # Disetujui (no Sebarin key configured, so the watcher must
    # not create it in Sebarin: the gate + the config gate).
    page.goto(BASE + "/social", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("draft approved badge", "Disetujui" in body)
    page.wait_for_timeout(5000)
    body = page.inner_text("body")
    check("draft NOT scheduled without key", "Terjadwal" not in body)
    page.screenshot(path="verify/paws-p7-social-approved.png")

    # 8. Room: "Jadikan draft sosial" creates a second draft.
    page.goto(BASE + "/project/paws-rewrite/room/paws-rewrite", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("room has Jadikan draft sosial", page.locator("button:has-text('Jadikan draft sosial')").count() > 0)
    page.locator("button:has-text('Jadikan draft sosial')").first.click()
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("room draft created notice", "Draft sosial sp2 dibuat" in body, body[:200].replace("\n", " "))
    page.screenshot(path="verify/paws-p7-room.png")
    page.goto(BASE + "/social", wait_until="networkidle")
    page.wait_for_timeout(1200)
    body = page.inner_text("body")
    check("room draft listed on social", "sp2" in body)

    # 9. Settings shows Sebarin status live.
    page.goto(BASE + "/settings", wait_until="networkidle")
    page.wait_for_timeout(1500)
    body = page.inner_text("body")
    check("settings Sebarin row present", "Sebarin" in body)
    check("settings Sebarin Belum dikonfigurasi", body.count("Belum dikonfigurasi") >= 1)
    check("settings Zapsend Nanti", "Zapsend" in body and "Nanti" in body)
    page.screenshot(path="verify/paws-p7-settings.png")

    # 10. Direct API checks.
    resp = page.request.get(BASE + "/api/social/status")
    try:
        data = resp.json()
    except Exception:
        data = {}
    check("api social status 200 unconfigured", resp.status == 200 and data.get("configured") is False, f"status={resp.status} body={json.dumps(data)[:160]}")
    resp2 = page.request.get(BASE + "/api/social/accounts")
    check("api social accounts 503 unconfigured", resp2.status == 503, f"status={resp2.status} body={resp2.text()[:120]}")

    check("zero page errors", len(page_errors) == 0, "; ".join(page_errors[:3]))
    check("zero console errors (excl. expected 503)", len(console_errors) == 0, "; ".join(console_errors[:3]))
    browser.close()

failed = [r for r in results if not r[1]]
print(f"\n{len(results) - len(failed)}/{len(results)} passed")
sys.exit(1 if failed else 0)
