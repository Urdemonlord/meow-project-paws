"""Mock EXTERNAL A2A server for the Paws Phase 16 sandbox verification.

Serves ONLY 127.0.0.1:8901 (never 8898: that port belongs to another
project's serve.py). Paws points at it as a registered remote agent
via its agent card; the Paws A2A client watcher sends it
`message:send` and follows it with `GET /tasks/{id}` /
`POST /tasks/{id}:subscribe`.

Modes (chosen per task, from the message text the client sends, or
from a `?mode=` query param on message:send):
  normal (default)         -> WORKING at creation, COMPLETED ~2s later,
                              artifact text "Hasil mock A2A: <first line>."
  input-required           -> TASK_STATE_INPUT_REQUIRED at once, status
                              message "Butuh info tambahan: warna apa?"
  fail                     -> TASK_STATE_FAILED at once, status message
                              "Remote mock gagal: kuota habis."
Text markers: "input-required" in the text selects input-required,
"fail-mode" selects fail. A follow-up `message:send` with a taskId
for an input-required task completes it ("Hasil lanjutan mock
setelah persetujuan.").

Endpoints:
  GET  /.well-known/agent-card.json -> a valid card (name "Mock
        Remote", version 0.1.0, HTTP+JSON + JSONRPC interfaces,
        2 skills, streaming true); ?streaming=false serves the
        polling-only variant (name "Mock Remote Poll", streaming
        false) so the verify can prove the GET-polling fallback.
  POST /message:send    -> {"task": ...} (returnImmediately ignored:
        the task is always returned at once; the client polls)
  POST /message:stream  -> SSE: Task, statusUpdate, artifactUpdate,
        final Task
  GET  /tasks/{id}      -> bare task (advances normal tasks to
        COMPLETED after 2s)
  GET  /tasks           -> {"tasks": [...], "totalSize": n}
  POST /tasks/{id}:cancel    -> CANCELED unless terminal (then 400)
  POST /tasks/{id}:subscribe -> SSE frames until terminal;
        ?mode=fail (or mode=fail in the body) answers 500
  GET  /health          -> {"ok": true} (verify readiness probe)

Every request is appended to CALLS_FILE as one JSON line
({method, path, headers: {a2a-version, authorization: present?},
body}) so the verify script can prove what Paws sent.

Usage: python3 mock-a2a-server.py [port]  (default 8901)
Env: MOCK_A2A_CALLS (default /tmp/p16_mock_calls.jsonl)
"""

import json
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8901
CALLS_FILE = os.environ.get("MOCK_A2A_CALLS", "/tmp/p16_mock_calls.jsonl")

TASKS = {}
LOCK = threading.Lock()
NEXT = [1]


def base_url():
    return f"http://127.0.0.1:{PORT}"


def card(streaming=True):
    return {
        "name": "Mock Remote" if streaming else "Mock Remote Poll",
        "description": "Agent A2A mock untuk verifikasi Paws Phase 16.",
        "version": "0.1.0",
        "supportedInterfaces": [
            {
                "url": base_url(),
                "protocolBinding": "HTTP+JSON",
                "protocolVersion": "1.0",
            },
            {
                "url": base_url() + "/a2a/rpc",
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0",
            },
        ],
        "capabilities": {
            "streaming": streaming,
            "pushNotifications": False,
            "extendedAgentCard": False,
        },
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [
            {
                "id": "ringkas",
                "name": "Meringkas",
                "description": "Meringkas teks apa pun.",
                "tags": ["ringkas", "teks"],
            },
            {
                "id": "tulis",
                "name": "Menulis",
                "description": "Menulis draf singkat.",
                "tags": ["tulis", "draf"],
            },
        ],
        "provider": {"organization": "Mock Labs", "url": "https://example.invalid"},
    }


def now_iso():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def make_task(task_id, context_id, mode, first_line):
    if mode == "input-required":
        return {
            "id": task_id,
            "contextId": context_id,
            "status": {
                "state": "TASK_STATE_INPUT_REQUIRED",
                "message": {
                    "messageId": "mock-m1",
                    "role": "ROLE_AGENT",
                    "parts": [{"text": "Butuh info tambahan: warna apa?"}],
                },
                "timestamp": now_iso(),
            },
        }
    if mode == "fail":
        return {
            "id": task_id,
            "contextId": context_id,
            "status": {
                "state": "TASK_STATE_FAILED",
                "message": {
                    "messageId": "mock-m1",
                    "role": "ROLE_AGENT",
                    "parts": [{"text": "Remote mock gagal: kuota habis."}],
                },
                "timestamp": now_iso(),
            },
        }
    return {
        "id": task_id,
        "contextId": context_id,
        "status": {"state": "TASK_STATE_WORKING", "timestamp": now_iso()},
    }


def task_view(task):
    """Advance a stored normal task to COMPLETED once 2s passed."""
    with LOCK:
        if task["mode"] == "normal" and task["status"]["state"] == "TASK_STATE_WORKING":
            if time.time() - task["created_at"] >= 2.0:
                task["status"] = {"state": "TASK_STATE_COMPLETED", "timestamp": now_iso()}
                first = task["first_line"]
                task["artifacts"] = [
                    {
                        "artifactId": "mock-art-1",
                        "name": "Hasil",
                        "parts": [{"text": f"Hasil mock A2A: {first}."}],
                    }
                ]
        view = {
            "id": task["id"],
            "contextId": task["contextId"],
            "status": task["status"],
        }
        if "artifacts" in task:
            view["artifacts"] = task["artifacts"]
        return view


def pick_mode(query, text):
    qmode = (query.get("mode") or [None])[0]
    if qmode in ("normal", "input-required", "fail"):
        return qmode
    if "input-required" in text:
        return "input-required"
    if "fail-mode" in text:
        return "fail"
    return "normal"


class Handler(BaseHTTPRequestHandler):
    # HTTP/1.0: each response ends at connection close, which is
    # what an SSE reader (reqwest bytes_stream, urllib) expects
    # from a mock that never sends Content-Length on streams.
    protocol_version = "HTTP/1.0"

    def log_message(self, *args):
        pass

    def _log(self, method, path, body):
        try:
            with open(CALLS_FILE, "a") as f:
                f.write(json.dumps({
                    "method": method,
                    "path": path,
                    "a2a_version": self.headers.get("A2A-Version"),
                    "has_auth": self.headers.get("Authorization") is not None,
                    "body": body,
                }) + "\n")
        except OSError:
            pass

    def _json(self, code, payload):
        body = json.dumps(payload).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/a2a+json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _read_body(self):
        length = int(self.headers.get("Content-Length", 0))
        raw = self.rfile.read(length) if length else b"{}"
        try:
            return json.loads(raw or b"{}")
        except (ValueError, TypeError):
            return {}

    def _sse_start(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()

    def _sse_frame(self, frame):
        data = ("data: " + json.dumps(frame) + "\n\n").encode()
        self.wfile.write(data)
        self.wfile.flush()

    def do_GET(self):
        parsed = urlparse(self.path)
        path = parsed.path
        if path == "/.well-known/agent-card.json":
            self._log("GET", path, None)
            # ?streaming=false serves the polling-only variant
            # (name "Mock Remote Poll", streaming false) so the
            # verify can prove the GET-polling fallback E2E.
            query = parse_qs(parsed.query)
            streaming = query.get("streaming", [None])[0] != "false"
            self._json(200, card(streaming=streaming))
            return
        if path == "/health":
            self._json(200, {"ok": True})
            return
        if path == "/tasks":
            self._log("GET", path, None)
            with LOCK:
                tasks = [task_view(t) for t in TASKS.values()]
            self._json(200, {"tasks": tasks, "totalSize": len(tasks)})
            return
        if path.startswith("/tasks/"):
            task_id = path[len("/tasks/"):]
            self._log("GET", path, None)
            with LOCK:
                task = TASKS.get(task_id)
            if task is None:
                self._json(404, {"error": {"code": 404, "message": "task tidak ditemukan"}})
                return
            self._json(200, task_view(task))
            return
        self._json(404, {"error": {"code": 404, "message": "Not Found"}})

    def do_POST(self):
        parsed = urlparse(self.path)
        path = parsed.path
        query = parse_qs(parsed.query)
        body = self._read_body()
        self._log("POST", self.path, body)
        if path == "/message:send":
            message = body.get("message", {}) or {}
            task_id = message.get("taskId")
            parts = message.get("parts", []) or []
            text = ""
            for part in parts:
                if isinstance(part, dict) and part.get("text"):
                    text = part["text"]
                    break
            if task_id:
                with LOCK:
                    task = TASKS.get(task_id)
                if task is None:
                    self._json(404, {"error": {"code": 404, "message": "task tidak ditemukan"}})
                    return
                # Follow-up on an input-required task completes it.
                with LOCK:
                    task["status"] = {"state": "TASK_STATE_COMPLETED", "timestamp": now_iso()}
                    task["artifacts"] = [{
                        "artifactId": "mock-art-1",
                        "name": "Hasil",
                        "parts": [{"text": "Hasil lanjutan mock setelah persetujuan."}],
                    }]
                    task["mode"] = "completed"
                self._json(200, {"task": task_view(task)})
                return
            mode = pick_mode(query, text)
            first_line = (text.strip().splitlines() or [""])[0][:120]
            with LOCK:
                n = NEXT[0]
                NEXT[0] += 1
                tid = f"mock-t{n}"
                context_id = message.get("contextId") or f"mock-ctx-{n}"
                task = {
                    "id": tid,
                    "contextId": context_id,
                    "mode": mode,
                    "first_line": first_line,
                    "created_at": time.time(),
                    "status": {},
                }
                stored = make_task(tid, context_id, mode, first_line)
                task["status"] = stored["status"]
                if mode in ("input-required", "fail"):
                    task["status"] = stored["status"]
                TASKS[tid] = task
            self._json(200, {"task": task_view(task)})
            return
        if path == "/message:stream":
            message = body.get("message", {}) or {}
            parts = message.get("parts", []) or []
            text = ""
            for part in parts:
                if isinstance(part, dict) and part.get("text"):
                    text = part["text"]
                    break
            mode = pick_mode(query, text)
            first_line = (text.strip().splitlines() or [""])[0][:120]
            with LOCK:
                n = NEXT[0]
                NEXT[0] += 1
                tid = f"mock-t{n}"
                context_id = message.get("contextId") or f"mock-ctx-{n}"
                task = {
                    "id": tid,
                    "contextId": context_id,
                    "mode": mode,
                    "first_line": first_line,
                    "created_at": time.time(),
                    "status": make_task(tid, context_id, mode, first_line)["status"],
                }
                TASKS[tid] = task
            first = task_view(task)
            self._sse_start()
            self._sse_frame({"task": first})
            if mode == "normal":
                # Let the task complete, then stream the updates.
                time.sleep(2.2)
                done = task_view(task)
                self._sse_frame({"statusUpdate": {
                    "taskId": tid, "contextId": context_id, "status": done["status"]}})
                self._sse_frame({"artifactUpdate": {
                    "taskId": tid, "contextId": context_id,
                    "artifact": done["artifacts"][0], "append": False, "lastChunk": True}})
                self._sse_frame({"task": done})
            return
        if path.startswith("/tasks/") and path.endswith(":cancel"):
            task_id = path[len("/tasks/"):-len(":cancel")]
            with LOCK:
                task = TASKS.get(task_id)
            if task is None:
                self._json(404, {"error": {"code": 404, "message": "task tidak ditemukan"}})
                return
            view = task_view(task)
            if view["status"]["state"] in ("TASK_STATE_COMPLETED", "TASK_STATE_FAILED",
                                           "TASK_STATE_CANCELED"):
                self._json(400, {"error": {"code": 400, "message": "task sudah terminal"}})
                return
            with LOCK:
                task["status"] = {"state": "TASK_STATE_CANCELED", "timestamp": now_iso()}
                task["mode"] = "canceled"
            self._json(200, task_view(task))
            return
        if path.startswith("/tasks/") and path.endswith(":subscribe"):
            task_id = path[len("/tasks/"):-len(":subscribe")]
            if (query.get("mode") or [None])[0] == "fail" or body.get("mode") == "fail":
                self._json(500, {"error": {"code": 500, "message": "subscribe mock gagal"}})
                return
            with LOCK:
                task = TASKS.get(task_id)
            if task is None:
                self._json(404, {"error": {"code": 404, "message": "task tidak ditemukan"}})
                return
            first = task_view(task)
            self._sse_start()
            self._sse_frame({"task": first})
            # Stream the state as it advances (max ~6s), then the
            # final task frame. A client that only needs the first
            # frame can close early; the handler just finishes.
            deadline = time.time() + 6
            last = first
            try:
                while time.time() < deadline:
                    time.sleep(0.5)
                    cur = task_view(task)
                    if cur["status"]["state"] != last["status"]["state"]:
                        self._sse_frame({"statusUpdate": {
                            "taskId": task_id, "contextId": task["contextId"],
                            "status": cur["status"]}})
                        last = cur
                    if cur["status"]["state"] in ("TASK_STATE_COMPLETED", "TASK_STATE_FAILED",
                                                  "TASK_STATE_CANCELED",
                                                  "TASK_STATE_INPUT_REQUIRED"):
                        break
                last = task_view(task)
                if "artifacts" in last:
                    self._sse_frame({"artifactUpdate": {
                        "taskId": task_id, "contextId": task["contextId"],
                        "artifact": last["artifacts"][0], "append": False, "lastChunk": True}})
                self._sse_frame({"task": last})
            except (BrokenPipeError, ConnectionResetError):
                pass
            return
        self._json(404, {"error": {"code": 404, "message": "Not Found"}})


if __name__ == "__main__":
    if os.path.exists(CALLS_FILE):
        os.remove(CALLS_FILE)
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    print(f"mock-a2a listening on 127.0.0.1:{PORT}", flush=True)
    server.serve_forever()
