//! Phase 21 integration: the real server binary on a scratch
//! port + scratch DB, fake ACP CLI in a temp dir, scratch git
//! repo. Exercises the endpoints end to end (auth, create/test
//! connection, threads, diff, mode, handoff, ship gate, delete
//! rules) and one SSE kind (`approval.mode`).
//!
//! Fixed loopback port on purpose (PAWS_VERIFY port family):
//! a fixed port is one approval-free destination in the
//! sandbox, and this test never leaves the sandbox.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;

const PORT: u16 = 18221;

fn base() -> String {
    format!("http://127.0.0.1:{PORT}")
}

fn fake_acp_script(dir: &Path) -> PathBuf {
    let path = dir.join("fake-acp");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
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
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Rencana selesai."}}}}), flush=True)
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

/// A scratch repo with one commit.
fn scratch_repo(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&["init", "-b", "main"], &repo);
    git(
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@t",
            "commit",
            "--allow-empty",
            "-m",
            "awal",
        ],
        &repo,
    );
    repo
}

struct Server {
    child: Child,
}

impl Server {
    fn start(dir: &Path) -> Server {
        let bin = env!("CARGO_BIN_EXE_paws-server");
        let db = dir.join("paws.db");
        let worktrees = dir.join("worktrees");
        let dist = dir.join("dist");
        std::fs::create_dir(&dist).unwrap();
        let child = Command::new(bin)
            .env("PAWS_STORE", "memory")
            .env("PAWS_PORT", PORT.to_string())
            .env("PAWS_DB_PATH", &db)
            .env("PAWS_WORKTREE_ROOT", &worktrees)
            .env("PAWS_DIST_DIR", &dist)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn paws-server");
        Server { child }
    }

    async fn wait_up(&self) {
        let client = reqwest::Client::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if let Ok(resp) = client.get(format!("{}/api/health", base())).send().await {
                if resp.status().is_success() {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("server did not come up on port {PORT}");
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
}

impl Authed {
    async fn setup() -> Authed {
        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{}/api/setup", base()))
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
        Authed { client, cookie }
    }

    async fn get(&self, path: &str) -> (reqwest::StatusCode, Value) {
        let resp = self
            .client
            .get(format!("{}{path}", base()))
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
            .post(format!("{}{path}", base()))
            .header(reqwest::header::COOKIE, &self.cookie)
            .json(&body)
            .send()
            .await
            .expect("post");
        let status = resp.status();
        let body = resp.json().await.unwrap_or(Value::Null);
        (status, body)
    }

    async fn patch(&self, path: &str, body: Value) -> (reqwest::StatusCode, Value) {
        let resp = self
            .client
            .patch(format!("{}{path}", base()))
            .header(reqwest::header::COOKIE, &self.cookie)
            .json(&body)
            .send()
            .await
            .expect("patch");
        let status = resp.status();
        let body = resp.json().await.unwrap_or(Value::Null);
        (status, body)
    }
}

#[tokio::test]
async fn phase21_endpoints_and_sse() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path());
    server.wait_up().await;
    let authed = Authed::setup().await;

    // Unauthenticated reads are refused, like /api/state.
    let anon = reqwest::Client::new();
    let resp = anon
        .get(format!("{}/api/agents/connections", base()))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Seed state: fresh workspaces start empty (Phase 10), so
    // the test creates one project + room through the state
    // push, then reads their ids back.
    let (status, mut state) = authed.get("/api/state").await;
    assert!(status.is_success(), "{state}");
    assert_eq!(state["agent_connections"].as_array().unwrap().len(), 11);
    state["projects"] = serde_json::json!([{"id": "p1", "name": "Paws Rewrite", "owner": "Arya", "status": "Aktif", "progress": 0, "todo": 0, "done": 0, "rooms": 1}]);
    state["rooms"] = serde_json::json!([{"id": "r1", "project_id": "p1", "name": "umum"}]);
    let (status, _) = authed.post("/api/state", state).await;
    assert!(status.is_success());
    let (status, state) = authed.get("/api/state").await;
    assert!(status.is_success(), "{state}");
    let room_id = state["rooms"][0]["id"].as_str().unwrap().to_string();
    let project_id = state["projects"][0]["id"].as_str().unwrap().to_string();

    // A dangerous custom command is refused by core validation.
    let (status, body) = authed
        .post(
            "/api/agents/connections",
            serde_json::json!({"name": "Jahat", "slug": "jahat", "cli_command": "x; rm -rf /"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");

    // Custom agent on the fake ACP CLI, then test it.
    let cli = fake_acp_script(dir.path());
    let (status, body) = authed
        .post(
            "/api/agents/connections",
            serde_json::json!({"name": "Fake", "slug": "fake-agent", "cli_command": cli.to_string_lossy()}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["id"], "ac-fake-agent");
    let (status, body) = authed
        .post(
            "/api/agents/connections/ac-fake-agent/test",
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["status"], "Connected", "{body}");
    let (status, body) = authed.get("/api/agents/connections").await;
    assert!(status.is_success());
    let fake = body["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "ac-fake-agent")
        .expect("fake connection listed");
    assert_eq!(fake["status"], "Connected");
    assert!(fake["last_checked"].is_number());

    // A builtin with no verified CLI cannot be tested into Connected.
    let (status, body) = authed
        .post(
            "/api/agents/connections/ac-grok-build/test",
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["ok"], false, "{body}");

    // Chat-only thread: no repo, diff is honest about it.
    let (status, body) = authed
        .post(
            "/api/threads",
            serde_json::json!({"channel_room_id": room_id, "project_id": project_id, "agent_id": "claude-code", "title": "Perbaiki landing"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let th1 = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["repo_linked"], false);
    let (status, body) = authed.get(&format!("/api/threads/{th1}/diff")).await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["repo_linked"], false);

    // Ship gate: AskFirst with no turns refuses with 409.
    let (status, body) = authed
        .post(&format!("/api/threads/{th1}/ship"), serde_json::json!({}))
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "ship_gate");

    // Mode flip to Bypass and back, and handoff.
    let (status, _) = authed
        .patch(
            &format!("/api/threads/{th1}/mode"),
            serde_json::json!({"mode": "Bypass"}),
        )
        .await;
    assert!(status.is_success());
    let (status, body) = authed.get(&format!("/api/threads/{th1}")).await;
    assert!(status.is_success());
    assert_eq!(body["thread"]["approval_mode"], "Bypass");
    let (status, _) = authed
        .patch(
            &format!("/api/threads/{th1}/mode"),
            serde_json::json!({"mode": "AskFirst"}),
        )
        .await;
    assert!(status.is_success());
    let (status, body) = authed
        .patch(
            &format!("/api/threads/{th1}/mode"),
            serde_json::json!({"mode": "Salah"}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = authed
        .post(
            &format!("/api/threads/{th1}/handoff"),
            serde_json::json!({"agent_id": "codex"}),
        )
        .await;
    assert!(status.is_success());
    let (status, body) = authed.get(&format!("/api/threads/{th1}")).await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["thread"]["agent_id"], "codex");
    assert_eq!(body["thread"]["handoffs"].as_array().unwrap().len(), 1);

    // Unknown turn approve/reject are 404, not silent ok.
    let (status, _) = authed
        .post(
            &format!("/api/threads/{th1}/turns/1/approve"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
    let (status, _) = authed
        .post(
            &format!("/api/threads/{th1}/turns/1/reject"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);

    // Approve happy path: turns are server-created, so a
    // snapshot push cannot plant one (bug hunt 26 Dec 2026).
    // Run a real turn on a repo thread with the fake agent,
    // then Diff approve decides the turn AND the same
    // Approvals-queue item; a second decision is 409.
    let approve_parent = dir.path().join("approve");
    std::fs::create_dir(&approve_parent).unwrap();
    let approve_repo = scratch_repo(&approve_parent);
    let (status, body) = authed
        .post(
            "/api/threads",
            serde_json::json!({"channel_room_id": room_id, "project_id": project_id, "agent_id": "custom:fake-agent", "title": "Approve turn", "repo_path": approve_repo.to_string_lossy()}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let th1 = body["id"].as_str().unwrap().to_string();
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th1}/turns"),
            serde_json::json!({"prompt": "Buat rencana"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let (status, body) = authed
        .post(
            &format!("/api/threads/{th1}/turns/1/approve"),
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["approval_id"], format!("ap-thread-{th1}-1"));
    let (status, state) = authed.get("/api/state").await;
    assert!(status.is_success());
    let item = state["approvals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == format!("ap-thread-{th1}-1"))
        .expect("approval item exists");
    assert_eq!(item["status"], "Approved");
    let (status, _) = authed
        .post(
            &format!("/api/threads/{th1}/turns/1/approve"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT);
    let (status, _) = authed
        .post(
            &format!("/api/threads/{th1}/turns/1/reject"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT);

    // Thread with a scratch repo: worktree is created, the
    // cumulative diff tab is empty (clean), the turn tab has no
    // turns yet.
    let repo = scratch_repo(dir.path());
    let (status, body) = authed
        .post(
            "/api/threads",
            serde_json::json!({"channel_room_id": room_id, "project_id": project_id, "agent_id": "custom:fake-agent", "title": "Kerja repo", "repo_path": repo.to_string_lossy()}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let th2 = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["repo_linked"], true, "{body}");
    assert!(body["worktree_path"].is_string(), "{body}");
    assert!(body["worktree_error"].is_null(), "{body}");
    let wt = PathBuf::from(body["worktree_path"].as_str().unwrap());
    assert!(wt.exists());
    assert!(wt.join(".git").exists(), "worktree has no .git pointer");
    let (status, body) = authed
        .get(&format!("/api/threads/{th2}/diff?tab=all"))
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["files"].as_array().unwrap().len(), 0);
    let (status, body) = authed.get(&format!("/api/threads/{th2}/diff")).await;
    assert!(status.is_success(), "{body}");
    assert_eq!(body["turn"], Value::Null);

    // Branch per thread (Arya, 30 Nov 2026): a second thread
    // of the SAME agent on the SAME repo gets its own branch
    // and worktree instead of failing with worktree_error.
    let (status, body) = authed
        .post(
            "/api/threads",
            serde_json::json!({"channel_room_id": room_id, "project_id": project_id, "agent_id": "custom:fake-agent", "title": "Kerja repo kedua", "repo_path": repo.to_string_lossy()}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let th3 = body["id"].as_str().unwrap().to_string();
    assert!(body["worktree_error"].is_null(), "{body}");
    let wt3 = PathBuf::from(body["worktree_path"].as_str().unwrap());
    assert!(wt3.exists());
    let (status, body) = authed.get("/api/threads").await;
    assert!(status.is_success(), "{body}");
    let threads = body["threads"].as_array().unwrap();
    let b2 = threads.iter().find(|t| t["id"] == th2).unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_string();
    let b3 = threads.iter().find(|t| t["id"] == th3).unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(b2, b3, "two threads of one agent must not share a branch");
    assert!(b2.starts_with("agent/fake-agent-"), "{b2}");
    assert!(b3.starts_with("agent/fake-agent-"), "{b3}");

    // A non-repo path is refused before the thread exists.
    let (status, body) = authed
        .post(
            "/api/threads",
            serde_json::json!({"channel_room_id": room_id, "project_id": project_id, "agent_id": "codex", "title": "Repo palsu", "repo_path": dir.path().join("bukan-repo").to_string_lossy()}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");

    // Delete rules: builtin refused, in-use custom refused,
    // unused custom deleted.
    let (status, _) = authed
        .post(
            "/api/agents/connections/ac-claude-code/delete",
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT);
    let (status, _) = authed
        .post(
            "/api/agents/connections/ac-fake-agent/delete",
            serde_json::json!({}),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CONFLICT);
    let (status, body) = authed
        .post(
            "/api/agents/connections",
            serde_json::json!({"name": "Lepas", "slug": "lepas", "cli_command": "lepas-cli"}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let (status, body) = authed
        .post(
            "/api/agents/connections/ac-lepas/delete",
            serde_json::json!({}),
        )
        .await;
    assert!(status.is_success(), "{body}");

    // SSE: a mode flip broadcasts `approval.mode` on the stream.
    let resp = authed
        .client
        .get(format!("{}/api/events", base()))
        .header(reqwest::header::COOKIE, &authed.cookie)
        .send()
        .await
        .expect("sse");
    assert!(resp.status().is_success());
    let mut stream = resp.bytes_stream();
    let patch_fut = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        authed
            .patch(
                &format!("/api/threads/{th1}/mode"),
                serde_json::json!({"mode": "Bypass"}),
            )
            .await
    };
    let (_, _) = tokio::join!(
        async {
            let mut seen = String::new();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_secs(1), stream.next()).await {
                    Ok(Some(Ok(chunk))) => {
                        seen.push_str(&String::from_utf8_lossy(&chunk));
                        if seen.contains("approval.mode") {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            assert!(
                seen.contains("approval.mode"),
                "sse did not carry approval.mode: {seen}"
            );
        },
        patch_fut
    );
}
