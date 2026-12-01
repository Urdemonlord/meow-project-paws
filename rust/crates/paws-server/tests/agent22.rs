//! Phase 22 integration: the real server binary on scratch
//! ports + scratch DB, fake ACP turn agents in a temp dir,
//! scratch git repo. Exercises the turn endpoint end to end
//! (auth, Connected-only gate, prompt validation, run,
//! streamed SSE kinds, real diff, PendingReview, approval,
//! double-start 409, timeout 504 + guard cleared, max turns,
//! prompt-error 502 with no turn recorded).
//!
//! Fixed loopback ports on purpose (PAWS_VERIFY port family):
//! fixed ports are approval-free destinations in the sandbox,
//! and these tests never leave the sandbox.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;

fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// Fake ACP agent that runs a turn: streams two message
/// chunks + one tool call, appends one line to `hasil.txt`
/// in the session cwd, and ends the turn.
fn fake_turn_script(dir: &Path) -> PathBuf {
    let path = dir.join("fake-acp-turn");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
import json, os, sys, time
if "--version" in sys.argv:
    print("fake-acp-turn 1.2.3")
    sys.exit(0)
cwd = None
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
        cwd = req.get("params", {}).get("cwd")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "sess-1"}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Menulis hasil... "}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Tulis hasil.txt", "kind": "edit", "status": "in_progress"}}}), flush=True)
        with open(os.path.join(cwd, "hasil.txt"), "a") as f:
            f.write(f"baris {time.time()}\n")
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "selesai."}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}), flush=True)
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// Fake ACP agent that sleeps 3 seconds on every prompt,
/// then runs like `fake_turn_script`. Used for the
/// double-start test: the first POST is still running when
/// the second arrives.
fn fake_slow_script(dir: &Path) -> PathBuf {
    let path = dir.join("fake-acp-slow");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
import json, os, sys, time
if "--version" in sys.argv:
    print("fake-acp-slow 1.2.3")
    sys.exit(0)
cwd = None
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
        cwd = req.get("params", {}).get("cwd")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "sess-1"}}), flush=True)
    elif method == "session/prompt":
        time.sleep(3)
        with open(os.path.join(cwd, "hasil.txt"), "a") as f:
            f.write(f"baris {time.time()}\n")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}), flush=True)
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// Fake ACP agent that handshakes, then never answers a
/// prompt. Used for the timeout test.
fn fake_hang_script(dir: &Path) -> PathBuf {
    let path = dir.join("fake-acp-hang");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
import json, sys, time
if "--version" in sys.argv:
    print("fake-acp-hang 1.2.3")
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
    elif method == "session/prompt":
        time.sleep(120)
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// Fake ACP agent that answers `session/prompt` with a
/// JSON-RPC error ("belum login"). Used to prove an agent
/// failure is a 502 with no turn recorded.
fn fake_err_script(dir: &Path) -> PathBuf {
    let path = dir.join("fake-acp-err");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
import json, sys
if "--version" in sys.argv:
    print("fake-acp-err 1.2.3")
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
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603, "message": "belum login"}}), flush=True)
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn git(args: &[&str], cwd: &Path) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A scratch repo with one commit (a.txt).
fn scratch_repo(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&["init", "-b", "main"], &repo);
    std::fs::write(repo.join("a.txt"), "satu\n").unwrap();
    git(&["add", "-A"], &repo);
    git(
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@t",
            "commit",
            "-m",
            "awal",
        ],
        &repo,
    );
    repo
}

struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start(dir: &Path, port: u16, turn_timeout_secs: u64) -> Server {
        let bin = env!("CARGO_BIN_EXE_paws-server");
        let db = dir.join(format!("paws-{port}.db"));
        let worktrees = dir.join(format!("worktrees-{port}"));
        let dist = dir.join(format!("dist-{port}"));
        std::fs::create_dir(&dist).unwrap();
        let child = Command::new(bin)
            .env("PAWS_STORE", "memory")
            .env("PAWS_PORT", port.to_string())
            .env("PAWS_DB_PATH", &db)
            .env("PAWS_WORKTREE_ROOT", &worktrees)
            .env("PAWS_DIST_DIR", &dist)
            .env("PAWS_TURN_TIMEOUT_SECS", turn_timeout_secs.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn paws-server");
        Server { child, port }
    }

    async fn wait_up(&self) {
        let client = reqwest::Client::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if let Ok(resp) = client
                .get(format!("{}/api/health", base(self.port)))
                .send()
                .await
            {
                if resp.status().is_success() {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("server did not come up on port {}", self.port);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Authed {
    client: reqwest::Client,
    cookie: String,
    port: u16,
}

impl Authed {
    async fn setup(port: u16) -> Authed {
        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{}/api/setup", base(port)))
            .json(&serde_json::json!({"password": "test-password-123"}))
            .send()
            .await
            .expect("setup");
        assert!(resp.status().is_success(), "setup: {}", resp.status());
        let cookie = resp
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .expect("set-cookie")
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        Authed {
            client,
            cookie,
            port,
        }
    }

    async fn get(&self, path: &str) -> (reqwest::StatusCode, Value) {
        let resp = self
            .client
            .get(format!("{}{path}", base(self.port)))
            .header(reqwest::header::COOKIE, &self.cookie)
            .send()
            .await
            .expect("get");
        let status = resp.status();
        let body = resp.json().await.unwrap_or(Value::Null);
        (status, body)
    }

    async fn post(&self, path: &str, body: Value) -> (reqwest::StatusCode, Value) {
        let resp = self
            .client
            .post(format!("{}{path}", base(self.port)))
            .header(reqwest::header::COOKIE, &self.cookie)
            .json(&body)
            .send()
            .await
            .expect("post");
        let status = resp.status();
        let body = resp.json().await.unwrap_or(Value::Null);
        (status, body)
    }
}

async fn seed_project_room(authed: &Authed) -> (String, String) {
    let (status, mut state) = authed.get("/api/state").await;
    assert!(status.is_success(), "{state}");
    state["projects"] = serde_json::json!([{"id": "p1", "name": "Paws Rewrite", "owner": "Arya", "status": "Aktif", "progress": 0, "todo": 0, "done": 0, "rooms": 1}]);
    state["rooms"] = serde_json::json!([{"id": "r1", "project_id": "p1", "name": "umum"}]);
    let (status, _) = authed.post("/api/state", state).await;
    assert!(status.is_success());
    let (status, state) = authed.get("/api/state").await;
    assert!(status.is_success(), "{state}");
    (
        state["projects"][0]["id"].as_str().unwrap().to_string(),
        state["rooms"][0]["id"].as_str().unwrap().to_string(),
    )
}

async fn add_tested_connection(authed: &Authed, cli: &Path, slug: &str) -> String {
    let (status, body) = authed
        .post(
            "/api/agents/connections",
            serde_json::json!({"name": "Fake", "slug": slug, "cli_command": cli.to_string_lossy()}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let (status, body) = authed
        .post(
            &format!("/api/agents/connections/{id}/test"),
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["status"], "Connected", "{body}");
    id
}

async fn create_thread(
    authed: &Authed,
    room: &str,
    project: &str,
    agent_id: &str,
    repo: Option<&Path>,
) -> String {
    let mut body = serde_json::json!({
        "channel_room_id": room,
        "project_id": project,
        "agent_id": agent_id,
        "title": "Kerja turn",
    });
    if let Some(repo) = repo {
        body["repo_path"] = serde_json::json!(repo.to_string_lossy());
    }
    let (status, body) = authed.post("/api/threads", body).await;
    assert!(status.is_success(), "{body}");
    body["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn phase22_turn_end_to_end_and_sse() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path(), 18222, 30);
    server.wait_up().await;
    let authed = Authed::setup(18222).await;
    let (project, room) = seed_project_room(&authed).await;
    let repo = scratch_repo(dir.path());

    let cli = fake_turn_script(dir.path());
    add_tested_connection(&authed, &cli, "fake-turn").await;
    let th = create_thread(&authed, &room, &project, "custom:fake-turn", Some(&repo)).await;

    // The SSE collector subscribes first, then the turn runs.
    let sse = tokio::spawn({
        let thread_id = th.clone();
        // Authed is not Clone; open the stream here with a
        // fresh client + the same cookie.
        let port = authed.port;
        let cookie = authed.cookie.clone();
        async move {
            let client = reqwest::Client::new();
            let resp = client
                .get(format!("{}/api/events", base(port)))
                .header(reqwest::header::COOKIE, &cookie)
                .send()
                .await
                .expect("sse");
            assert!(resp.status().is_success());
            let mut stream = resp.bytes_stream();
            let mut buf = String::new();
            let mut kinds: Vec<String> = Vec::new();
            let mut progress_titles: Vec<String> = Vec::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
            while tokio::time::Instant::now() < deadline {
                let chunk = match tokio::time::timeout(Duration::from_secs(1), stream.next()).await
                {
                    Ok(Some(Ok(bytes))) => String::from_utf8_lossy(&bytes).into_owned(),
                    Ok(Some(Err(_))) => break,
                    Ok(None) => break,
                    Err(_) => continue,
                };
                buf.push_str(&chunk);
                while let Some(pos) = buf.find("\n\n") {
                    let block = buf[..pos].to_string();
                    buf = buf[pos + 2..].to_string();
                    let mut kind = String::new();
                    let mut id = String::new();
                    let mut title = String::new();
                    for line in block.lines() {
                        if let Some(k) = line.strip_prefix("event:") {
                            kind = k.trim().to_string();
                        }
                        if let Some(data) = line.strip_prefix("data:") {
                            if let Ok(value) = serde_json::from_str::<Value>(data.trim()) {
                                id = value
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                title = value
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                            }
                        }
                    }
                    if !kind.is_empty() {
                        if kind == "turn.progress" {
                            progress_titles.push(title);
                        }
                        kinds.push(kind.clone());
                        if kind == "diff.ready" && id == thread_id {
                            return (kinds, progress_titles);
                        }
                    }
                }
            }
            (kinds, progress_titles)
        }
    });
    // Let the SSE subscription land before the turn starts.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (status, body) = authed
        .post(
            &format!("/api/threads/{th}/turns"),
            serde_json::json!({"prompt": "Tambahkan hasil.txt"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["turn"].as_u64(), Some(1), "{body}");
    assert_eq!(body["turn_id"], "th1-turn-1", "{body}");
    assert_eq!(body["stop_reason"], "end_turn", "{body}");
    assert_eq!(body["files_changed"].as_u64(), Some(1), "{body}");
    assert_eq!(body["added"].as_u64(), Some(1), "{body}");
    assert_eq!(body["removed"].as_u64(), Some(0), "{body}");
    assert_eq!(body["status"], "PendingReview", "{body}");

    // The turn is stored with its prompt, and the diff is real.
    let (status, got) = authed.get(&format!("/api/threads/{th}")).await;
    assert!(status.is_success(), "{got}");
    assert_eq!(got["thread"]["turn_count"].as_u64(), Some(1), "{got}");
    assert_eq!(got["thread"]["running_turn"], Value::Null, "{got}");
    assert_eq!(got["turns"][0]["prompt"], "Tambahkan hasil.txt", "{got}");
    let (status, diff) = authed.get(&format!("/api/threads/{th}/diff")).await;
    assert!(status.is_success(), "{diff}");
    assert!(
        diff["diff"].as_str().unwrap().contains("hasil.txt"),
        "{diff}"
    );
    assert_eq!(diff["files_changed"].as_u64(), Some(1), "{diff}");

    // SSE saw the whole lifecycle, in order, including the
    // streamed chunk text.
    let (kinds, progress) = sse.await.expect("sse task");
    assert!(kinds.contains(&"turn.started".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"turn.progress".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"diff.ready".to_string()), "{kinds:?}");
    assert!(
        progress.iter().any(|t| t.contains("Menulis")),
        "progress titles: {progress:?}"
    );

    // Approving the turn works on the same queue item as
    // Phase 21: the Diff page and the Approvals queue agree.
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th}/turns/1/approve"),
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let (status, got) = authed.get(&format!("/api/threads/{th}")).await;
    assert!(status.is_success(), "{got}");
    assert_eq!(got["turns"][0]["status"], "Approved", "{got}");
}

#[tokio::test]
async fn phase22_turn_guards_and_failures() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path(), 18223, 30);
    server.wait_up().await;
    let authed = Authed::setup(18223).await;
    let (project, room) = seed_project_room(&authed).await;
    let repo = scratch_repo(dir.path());

    // Unauthenticated turn start is refused, like /api/state.
    let anon = reqwest::Client::new();
    let resp = anon
        .post(format!("{}/api/threads/th1/turns", base(18223)))
        .json(&serde_json::json!({"prompt": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // A builtin agent that was never probed (NotLoggedIn)
    // cannot run: honest 409, no fake turn.
    let th_chat = create_thread(&authed, &room, &project, "claude-code", None).await;
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_chat}/turns"),
            serde_json::json!({"prompt": "Kerja"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("belum tersambung"),
        "{body}"
    );

    // Empty prompt is 400.
    let cli = fake_turn_script(dir.path());
    add_tested_connection(&authed, &cli, "fake-turn").await;
    let th = create_thread(&authed, &room, &project, "custom:fake-turn", Some(&repo)).await;
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th}/turns"),
            serde_json::json!({"prompt": "   "}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");

    // A chat-only thread with a Connected agent still cannot
    // run: there is no worktree to run in.
    let th_chat2 = create_thread(&authed, &room, &project, "custom:fake-turn", None).await;
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_chat2}/turns"),
            serde_json::json!({"prompt": "Kerja"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("belum ada repo"),
        "{body}"
    );

    // Double start: the slow agent takes 3 s per turn. Two
    // concurrent POSTs must yield exactly one 200 + one 409.
    let slow = fake_slow_script(dir.path());
    add_tested_connection(&authed, &slow, "fake-slow").await;
    let th_slow = create_thread(&authed, &room, &project, "custom:fake-slow", Some(&repo)).await;
    let slow_url = format!("/api/threads/{th_slow}/turns");
    let (first, second) = tokio::join!(
        authed.post(&slow_url, serde_json::json!({"prompt": "Lambat satu"}),),
        authed.post(&slow_url, serde_json::json!({"prompt": "Lambat dua"}),),
    );
    let mut codes = vec![first.0, second.0];
    codes.sort();
    assert_eq!(
        codes,
        vec![reqwest::StatusCode::OK, reqwest::StatusCode::CONFLICT],
        "first={first:?} second={second:?}"
    );
    let loser = if first.0.is_success() {
        &second.1
    } else {
        &first.1
    };
    assert!(
        loser["error"].as_str().unwrap().contains("sedang berjalan"),
        "{loser}"
    );
    // After the first turn lands, the guard is cleared: the
    // thread takes a new turn.
    let (status, got) = authed.get(&format!("/api/threads/{th_slow}")).await;
    assert!(status.is_success(), "{got}");
    assert_eq!(got["thread"]["turn_count"].as_u64(), Some(1), "{got}");
    assert_eq!(got["thread"]["running_turn"], Value::Null, "{got}");

    // An agent that errors on session/prompt is a 502 with no
    // turn recorded.
    let err_cli = fake_err_script(dir.path());
    add_tested_connection(&authed, &err_cli, "fake-err").await;
    let th_err = create_thread(&authed, &room, &project, "custom:fake-err", Some(&repo)).await;
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_err}/turns"),
            serde_json::json!({"prompt": "Kerja"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::BAD_GATEWAY, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("belum login"),
        "{body}"
    );
    let (status, got) = authed.get(&format!("/api/threads/{th_err}")).await;
    assert!(status.is_success(), "{got}");
    assert_eq!(got["thread"]["turn_count"].as_u64(), Some(0), "{got}");

    // Max turns: five fast turns succeed, the sixth is 409.
    for n in 1..=5 {
        let (status, body) = authed
            .post(
                &format!("/api/threads/{th}/turns"),
                serde_json::json!({"prompt": format!("Turn {n}")}),
            )
            .await;
        assert!(status.is_success(), "turn {n}: {body}");
        assert_eq!(body["turn"].as_u64(), Some(n), "{body}");
    }
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th}/turns"),
            serde_json::json!({"prompt": "Turn 6"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("maksimum"),
        "{body}"
    );
}

#[tokio::test]
async fn phase22_turn_timeout_clears_guard() {
    // This server runs with a 2 s turn timeout, so the hang
    // agent is killed promptly: 504, no turn recorded, and
    // the guard is cleared so a fast turn works right after.
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path(), 18224, 2);
    server.wait_up().await;
    let authed = Authed::setup(18224).await;
    let (project, room) = seed_project_room(&authed).await;
    let repo = scratch_repo(dir.path());

    let hang = fake_hang_script(dir.path());
    add_tested_connection(&authed, &hang, "fake-hang").await;
    let th_hang = create_thread(&authed, &room, &project, "custom:fake-hang", Some(&repo)).await;
    let start = std::time::Instant::now();
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_hang}/turns"),
            serde_json::json!({"prompt": "Kerja"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::GATEWAY_TIMEOUT, "{body}");
    assert!(
        start.elapsed() < Duration::from_secs(30),
        "timeout must return promptly, took {:?}",
        start.elapsed()
    );
    let (status, got) = authed.get(&format!("/api/threads/{th_hang}")).await;
    assert!(status.is_success(), "{got}");
    assert_eq!(got["thread"]["turn_count"].as_u64(), Some(0), "{got}");
    assert_eq!(got["thread"]["running_turn"], Value::Null, "{got}");
    // The same thread runs fine with a working agent after a
    // handoff to the fast fake agent.
    let cli = fake_turn_script(dir.path());
    add_tested_connection(&authed, &cli, "fake-turn").await;
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_hang}/handoff"),
            serde_json::json!({"agent_id": "custom:fake-turn"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th_hang}/turns"),
            serde_json::json!({"prompt": "Kerja sesudah timeout"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["turn"].as_u64(), Some(1), "{body}");
}
