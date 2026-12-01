"""Mock Hermes agent API server for the Paws Phase 13 sandbox verification.

Serves ONLY 127.0.0.1. No live Hermes traffic: the Paws server is
pointed at this mock with PAWS_HERMES_API_URL, and the key it uses
is the fake one from the verify script, never the real
API_SERVER_KEY. Never run against the real Hermes (127.0.0.1:8642)
in a verify: the real Hermes is slow (a one-word probe did not
finish in 120s) and the verify needs a fast, deterministic answer.

  GET  /v1/models          -> {"data":[{"id":"hermes-agent"}]}
  POST /v1/chat/completions -> canned OpenAI-shaped answer, fast:
    "Ringkasan hasil kerja Hermes.\nDetail: tugas selesai oleh
    Hermes (mock)."

Every call is appended to CALLS_FILE as one JSON line
({"method","path","body"}) so the verify script can prove the
executor really called the mock, and with what prompt.

Usage: python3 mock-hermes.py [port]  (default 8898)
Env: MOCK_HERMES_KEY (default fake-hermes-key-1234567890)
     MOCK_HERMES_CALLS (default /tmp/p13_mock_calls.jsonl)
"""
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse

KEY = os.environ.get("MOCK_HERMES_KEY", "fake-hermes-key-1234567890")
CALLS_FILE = os.environ.get("MOCK_HERMES_CALLS", "/tmp/p13_mock_calls.jsonl")

CANNED = "Ringkasan hasil kerja Hermes.\nDetail: tugas selesai oleh Hermes (mock)."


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

    def _log(self, method, path, body):
        with open(CALLS_FILE, "a") as f:
            f.write(json.dumps({"method": method, "path": path, "body": body}) + "\n")

    def _authed(self):
        return self.headers.get("Authorization") == f"Bearer {KEY}"

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path == "/v1/models":
            self._log("GET", parsed.path, None)
            if not self._authed():
                self._json(401, {"error": {"message": "unauthorized"}})
                return
            self._json(200, {"data": [{"id": "hermes-agent"}]})
            return
        self._json(404, {"error": {"message": "Not Found"}})

    def do_POST(self):
        parsed = urlparse(self.path)
        if parsed.path == "/v1/chat/completions":
            length = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(length) or b"{}")
            self._log("POST", parsed.path, body)
            if not self._authed():
                self._json(401, {"error": {"message": "unauthorized"}})
                return
            self._json(200, {
                "id": "chatcmpl-mock",
                "object": "chat.completion",
                "choices": [{"message": {"role": "assistant", "content": CANNED}}],
            })
            return
        self._json(404, {"error": {"message": "Not Found"}})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8898
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"mock Hermes on 127.0.0.1:{port}", flush=True)
    server.serve_forever()
