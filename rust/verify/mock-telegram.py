"""Mock Telegram Bot API for the Paws Phase 12 sandbox verification.

Serves ONLY 127.0.0.1. No live Telegram traffic: the Paws server is
pointed at this mock with PAWS_TELEGRAM_API_BASE, and the token it
uses is the fake one from the verify script, never the real token.

  GET  /bot<token>/getMe      -> {"ok":true,"result":{"username":"aleistermbot",...}}
  GET  /bot<token>/getUpdates -> one canned batch, then empty:
    update 101: DM 7890561449 (allowed) "Halo dari Telegram, ini
      pesan diskusi simulasi."
    update 102: chat 999888777 (NOT allowed) "Spam?"
    Once the caller's offset passes 102, result is [] forever.
  POST /bot<token>/sendMessage -> appends {"chat_id","text"} to
    SENT_FILE and answers ok.

Usage: python3 mock-telegram.py [port]  (default 8899)
Env: MOCK_TELEGRAM_TOKEN (default 000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE)
     MOCK_TELEGRAM_SENT (default /tmp/p12_mock_sent.jsonl)
"""
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs

TOKEN = os.environ.get(
    "MOCK_TELEGRAM_TOKEN",
    "000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE",
)
SENT_FILE = os.environ.get("MOCK_TELEGRAM_SENT", "/tmp/p12_mock_sent.jsonl")

UPDATES = [
    {
        "update_id": 101,
        "message": {
            "message_id": 1,
            "date": 1794000000,
            "text": "Halo dari Telegram, ini pesan diskusi simulasi.",
            "chat": {"id": 7890561449, "type": "private", "username": "haryaafendi"},
            "from": {"id": 7890561449, "username": "haryaafendi", "first_name": "Arya"},
        },
    },
    {
        "update_id": 102,
        "message": {
            "message_id": 2,
            "date": 1794000001,
            "text": "Spam?",
            "chat": {"id": 999888777, "type": "private", "username": "spammer"},
            "from": {"id": 999888777, "username": "spammer", "first_name": "Spammer"},
        },
    },
]


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def _json(self, code, payload):
        body = json.dumps(payload).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path == f"/bot{TOKEN}/getMe":
            self._json(200, {"ok": True, "result": {
                "id": 7990434526, "is_bot": True,
                "first_name": "ambabot", "username": "aleistermbot",
            }})
            return
        if parsed.path == f"/bot{TOKEN}/getUpdates":
            query = parse_qs(parsed.query)
            offset = query.get("offset", [None])[0]
            offset = int(offset) if offset else 0
            # First poll (no offset yet, or offset <= 102) gets the
            # canned batch; after that the offset is past it and
            # the mock answers empty forever (no duplicates).
            result = UPDATES if offset <= 102 else []
            self._json(200, {"ok": True, "result": result})
            return
        self._json(404, {"ok": False, "description": "Not Found"})

    def do_POST(self):
        parsed = urlparse(self.path)
        if parsed.path == f"/bot{TOKEN}/sendMessage":
            length = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(length) or b"{}")
            with open(SENT_FILE, "a") as f:
                f.write(json.dumps(body) + "\n")
            self._json(200, {"ok": True, "result": {"message_id": 99}})
            return
        self._json(404, {"ok": False, "description": "Not Found"})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8899
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"mock Telegram on 127.0.0.1:{port}", flush=True)
    server.serve_forever()
