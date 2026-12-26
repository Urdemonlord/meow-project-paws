//! Phase 22: run one agent turn over ACP (server).
//!
//! The client side of the Agent Client Protocol v1, driving
//! the agent CLI that Phase 21 only handshook: `initialize`
//! (protocolVersion 1) -> `session/new` (cwd = the thread
//! worktree) -> `session/prompt` (one text block) -> the
//! agent streams `session/update` notifications until it
//! answers with a `stopReason`.
//!
//! Wire shapes (verified 30 Nov 2026 from the official spec,
//! `agentclientprotocol.com/protocol/prompt-turn`, plus the
//! permission / file-request shapes corroborated by the
//! `@agentclientprotocol/sdk` docs and the `rich_acp` crate
//! docs):
//!
//! - `session/prompt` params: `{sessionId, prompt:
//!   [{type: "text", text}]}`; result: `{stopReason:
//!   "end_turn" | "max_tokens" | "max_turn_requests" |
//!   "refusal" | "cancelled"}`. A result without a
//!   `stopReason` is a protocol error, never silently
//!   treated as success.
//! - `session/update` notifications: `params.update.
//!   sessionUpdate` is `agent_message_chunk`,
//!   `agent_thought_chunk`, `tool_call`, `tool_call_update`,
//!   `plan`, `available_commands_update`,
//!   `current_mode_update`, `usage_update`, and others.
//!   Message chunks carry one `content` block
//!   (`{type: "text", text}`); the reader also accepts an
//!   array of blocks, defensively.
//! - The agent may send requests back to the client. This
//!   client answers `fs/read_text_file` and
//!   `fs/write_text_file` only inside the session cwd, and
//!   answers `session/request_permission` by refusing: it
//!   picks the `reject_once` option when the agent offers
//!   one, else answers `{outcome: {outcome: "cancelled"}}`.
//!   Refusal is deliberate, not a gap: Paws approval lives
//!   at the turn / diff level (AskFirst vs Bypass), not in
//!   an interactive per-tool-call prompt the UI has no
//!   surface for. An agent that needs a tool call it was
//!   refused will end the turn with `stopReason: "refusal"`
//!   (or an error); that outcome is recorded honestly with
//!   whatever diff the agent already made. Everything else
//!   (`terminal/*`, `authenticate`, unknown methods) is
//!   answered `-32601` (method not found): the client
//!   advertises `terminal: false` at `initialize`, so a
//!   conforming agent will not ask for a terminal.
//!
//! Safety, stated plainly: the agent CLI runs as the same OS
//! user as `paws-server`, with cwd set to the thread
//! worktree. That is the same trust as running the CLI by
//! hand in that directory: the agent can read and write any
//! file that user can reach, not just the worktree. The
//! `fs/*` confinement above only binds the requests the
//! agent routes *through the client*; it is not a sandbox
//! around the agent process. Real process sandboxing is out
//! of scope for Phase 22.
//!
//! No zombie: every exit path kills the child and waits for
//! it (timeout, EOF, protocol error, prompt error). The
//! whole run is bounded by one timeout (`run_turn_timeout`);
//! on timeout the error is `TurnError::Timeout`, distinct
//! from an agent failure, so the handler can answer 504
//! instead of 502.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

/// Default whole-run timeout for one turn (10 minutes).
/// Overridden by `PAWS_TURN_TIMEOUT_SECS` in the handler.
pub const DEFAULT_TURN_TIMEOUT: Duration = Duration::from_secs(600);

/// One streamed line is at most 1 MiB: a chatty or broken
/// agent cannot grow one allocation without bound.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// A streamed progress event, in the order received. The
/// handler turns these into `turn.progress` SSE broadcasts
/// (text truncated there, never here).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEvent {
    /// `agent_message_chunk` text.
    Message(String),
    /// `agent_thought_chunk` text.
    Thought(String),
    /// `tool_call` / `tool_call_update`: human label.
    Tool(String),
    /// `plan` / other session updates: short label.
    Other(String),
}

/// What a finished turn returned: the agent's stop reason
/// plus all streamed message text, concatenated (the
/// handler truncates it into the turn summary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnOutcome {
    pub stop_reason: String,
    pub agent_text: String,
}

/// Why a run failed. `Timeout` is the handler's 504;
/// `Failed` is its 502.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnError {
    Timeout,
    Failed(String),
}

impl std::fmt::Display for TurnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "timeout"),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

fn short(s: &str) -> String {
    let first = s.lines().next().unwrap_or("").trim();
    first.chars().take(200).collect()
}

/// The timeout for one turn, from `PAWS_TURN_TIMEOUT_SECS`
/// (seconds, default 600). An unparsable or zero value falls
/// back to the default, never to "no timeout".
pub fn run_turn_timeout() -> Duration {
    std::env::var("PAWS_TURN_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_TURN_TIMEOUT)
}

/// Run one turn: spawn `cli` with `args` and `extra_env`
/// (Phase 23: the calling user's AI account env), handshake,
/// open a session in `cwd`, send `prompt`, stream progress
/// through `on_event`, and return the stop reason + agent text.
/// The child is always killed and reaped before this returns.
pub async fn run_turn(
    cli: &str,
    args: &[String],
    extra_env: &[(String, String)],
    cwd: &Path,
    prompt: &str,
    timeout: Duration,
    on_event: impl Fn(TurnEvent) + Send + Sync,
) -> Result<TurnOutcome, TurnError> {
    let mut cmd = crate::agent_sandbox::agent_command(cli, Some(cwd))
        .map_err(TurnError::Failed)?;
    crate::child_env::apply_tokio(&mut cmd, extra_env);
    let mut child = cmd
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                TurnError::Failed(format!("Perintah {cli} tidak ditemukan di PATH."))
            } else {
                TurnError::Failed(format!("Gagal menjalankan {cli}: {e}"))
            }
        })?;
    let run = run_turn_inner(&mut child, cwd, prompt, &on_event);
    let outcome = tokio::time::timeout(timeout, run).await;
    // Never leave the agent running behind the endpoint.
    let _ = child.kill().await;
    let _ = child.wait().await;
    match outcome {
        Ok(outcome) => outcome,
        Err(_) => Err(TurnError::Timeout),
    }
}

/// Read one newline-delimited JSON frame, capped at
/// `MAX_LINE_BYTES`. Returns `None` on EOF (the agent
/// closed stdout) or an over-long line.
async fn read_frame(
    reader: &mut BufReader<ChildStdout>,
) -> Result<Option<serde_json::Value>, TurnError> {
    let mut buf: Vec<u8> = Vec::new();
    let n = reader
        .read_until(b'\n', &mut buf)
        .await
        .map_err(|e| TurnError::Failed(format!("gagal membaca jawaban agent: {e}")))?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_LINE_BYTES {
        return Err(TurnError::Failed(
            "agent mengirim satu baris lebih dari 1 MiB.".to_string(),
        ));
    }
    match serde_json::from_slice::<serde_json::Value>(&buf) {
        Ok(value) => Ok(Some(value)),
        Err(_) => Err(TurnError::Failed(format!(
            "agent mengirim baris yang bukan JSON: {}",
            short(&String::from_utf8_lossy(&buf))
        ))),
    }
}

async fn rpc_send(stdin: &mut ChildStdin, value: serde_json::Value) -> Result<(), TurnError> {
    let mut line = serde_json::to_string(&value).map_err(|e| TurnError::Failed(e.to_string()))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| TurnError::Failed(format!("gagal menulis ke agent: {e}")))?;
    stdin
        .flush()
        .await
        .map_err(|e| TurnError::Failed(format!("gagal menulis ke agent: {e}")))?;
    Ok(())
}

async fn rpc_response(
    value: serde_json::Value,
    id: u64,
    what: &str,
) -> Result<serde_json::Value, TurnError> {
    if let Some(error) = value.get("error") {
        return Err(TurnError::Failed(format!(
            "{what} ditolak agent: {}",
            short(&error.to_string())
        )));
    }
    if value.get("id").and_then(|v| v.as_u64()) != Some(id) {
        return Err(TurnError::Failed(format!(
            "{what} dijawab dengan id yang tidak cocok."
        )));
    }
    Ok(value)
}

/// Text out of one content block, or out of an array of
/// blocks (defensive: some agents send a list). Non-text
/// blocks contribute nothing.
fn block_text(content: &serde_json::Value) -> String {
    match content {
        serde_json::Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join(""),
        block => block
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

/// Resolve `path` (absolute, or relative to `cwd`) and check
/// it stays inside `cwd` after canonicalization. The file
/// itself must exist for reads; for writes only the parent
/// must exist inside `cwd`.
fn confined_path(cwd: &Path, path: &str) -> Result<PathBuf, TurnError> {
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        cwd.join(path)
    };
    let canon = joined
        .canonicalize()
        .map_err(|_| TurnError::Failed(format!("file tidak ditemukan di worktree: {path}")))?;
    let root = cwd
        .canonicalize()
        .map_err(|e| TurnError::Failed(format!("worktree tidak bisa dibaca: {e}")))?;
    if canon.starts_with(&root) {
        Ok(canon)
    } else {
        Err(TurnError::Failed(format!(
            "file di luar worktree ditolak: {path}"
        )))
    }
}

/// Answer one agent-initiated request. `fs/*` is confined
/// to `cwd`; `session/request_permission` is refused
/// (see the module docs); anything else is -32601.
async fn answer_request(
    stdin: &mut ChildStdin,
    cwd: &Path,
    id: u64,
    method: &str,
    params: &serde_json::Value,
) -> Result<(), TurnError> {
    let reply = |result: serde_json::Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
    let error = |code: i64, message: &str| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}});
    let response = match method {
        "fs/read_text_file" => match params.get("path").and_then(|p| p.as_str()) {
            None => error(-32602, "fs/read_text_file butuh path"),
            Some(path) => match confined_path(cwd, path) {
                Ok(full) => match tokio::fs::read_to_string(&full).await {
                    Ok(content) => reply(json!({"content": content})),
                    Err(e) => error(-32603, &format!("gagal membaca {path}: {e}")),
                },
                Err(TurnError::Failed(reason)) => error(-32602, &reason),
                Err(TurnError::Timeout) => unreachable!(),
            },
        },
        "fs/write_text_file" => match (
            params.get("path").and_then(|p| p.as_str()),
            params.get("content").and_then(|c| c.as_str()),
        ) {
            (Some(path), Some(content)) => {
                // The parent must already exist inside the
                // worktree; the agent creates directories with
                // its own tools when it needs a new one.
                let joined = if Path::new(path).is_absolute() {
                    PathBuf::from(path)
                } else {
                    cwd.join(path)
                };
                match (joined.parent(), joined.file_name()) {
                    (Some(parent), Some(file_name)) => match parent.canonicalize() {
                        Ok(canon_parent) => match cwd.canonicalize() {
                            Ok(root) => {
                                if !canon_parent.starts_with(&root) {
                                    error(-32602, "file di luar worktree ditolak")
                                } else {
                                    match tokio::fs::write(canon_parent.join(file_name), content)
                                        .await
                                    {
                                        Ok(()) => reply(json!({})),
                                        Err(e) => {
                                            error(-32603, &format!("gagal menulis {path}: {e}"))
                                        }
                                    }
                                }
                            }
                            Err(_) => error(-32603, "worktree tidak bisa dibaca"),
                        },
                        Err(_) => error(-32602, "induk file tidak ada di worktree"),
                    },
                    _ => error(-32602, "fs/write_text_file butuh path dengan nama file"),
                }
            }
            _ => error(-32602, "fs/write_text_file butuh path dan content"),
        },
        "session/request_permission" => {
            // Refuse: pick the reject_once option when the
            // agent offers one, else the cancelled outcome.
            let options = params
                .get("options")
                .and_then(|o| o.as_array())
                .cloned()
                .unwrap_or_default();
            let reject = options
                .iter()
                .find(|o| o.get("kind").and_then(|k| k.as_str()) == Some("reject_once"));
            match reject
                .and_then(|o| o.get("optionId"))
                .and_then(|v| v.as_str())
            {
                Some(option_id) => {
                    reply(json!({"outcome": {"outcome": "selected", "optionId": option_id}}))
                }
                None => reply(json!({"outcome": {"outcome": "cancelled"}})),
            }
        }
        _ => error(-32601, "method tidak dikenal client ini"),
    };
    rpc_send(stdin, response).await
}

/// Turn one `session/update` notification into progress
/// events. Unknown variants are reported as `Other` with
/// their variant name, never dropped silently.
fn handle_update(update: &serde_json::Value, on_event: &impl Fn(TurnEvent)) {
    let variant = update
        .get("sessionUpdate")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match variant {
        "agent_message_chunk" => {
            if let Some(content) = update.get("content") {
                let text = block_text(content);
                if !text.is_empty() {
                    on_event(TurnEvent::Message(text));
                }
            }
        }
        "agent_thought_chunk" => {
            if let Some(content) = update.get("content") {
                let text = block_text(content);
                if !text.is_empty() {
                    on_event(TurnEvent::Thought(text));
                }
            }
        }
        "tool_call" | "tool_call_update" => {
            let title = update.get("title").and_then(|t| t.as_str()).unwrap_or("");
            let status = update.get("status").and_then(|s| s.as_str()).unwrap_or("");
            let label = match (title.is_empty(), status.is_empty()) {
                (true, true) => "Tool dipanggil".to_string(),
                (false, true) => format!("Tool: {title}"),
                (true, false) => format!("Tool ({status})"),
                (false, false) => format!("Tool: {title} ({status})"),
            };
            on_event(TurnEvent::Tool(label));
        }
        "plan" => {
            let entries = update
                .get("entries")
                .and_then(|e| e.as_array())
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|e| e.get("content").and_then(|c| c.as_str()))
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            if !entries.is_empty() {
                on_event(TurnEvent::Other(format!("Rencana: {entries}")));
            }
        }
        "" => {}
        other => on_event(TurnEvent::Other(format!("Update: {other}"))),
    }
}

async fn run_turn_inner(
    child: &mut Child,
    cwd: &Path,
    prompt: &str,
    on_event: &(impl Fn(TurnEvent) + Send + Sync),
) -> Result<TurnOutcome, TurnError> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| TurnError::Failed("stdin agent tidak tersedia".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| TurnError::Failed("stdout agent tidak tersedia".to_string()))?;
    let mut reader = BufReader::new(stdout);

    // 1. initialize: protocolVersion 1, fs read/write offered,
    // terminal NOT offered (see the module docs).
    rpc_send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {"fs": {"readTextFile": true, "writeTextFile": true}, "terminal": false},
                "clientInfo": {"name": "paws", "version": "0.1.0"}
            }
        }),
    )
    .await?;
    let init = match read_frame(&mut reader).await? {
        Some(value) => rpc_response(value, 1, "initialize").await?,
        None => {
            return Err(TurnError::Failed(
                "agent menutup stdout sebelum menjawab initialize.".to_string(),
            ));
        }
    };
    let version = init
        .get("result")
        .and_then(|r| r.get("protocolVersion"))
        .and_then(|v| v.as_u64());
    if version != Some(1) {
        return Err(TurnError::Failed(format!(
            "initialize dijawab tanpa protocolVersion 1: {}.",
            short(&init.to_string())
        )));
    }

    // 2. session/new in the thread worktree.
    rpc_send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {"cwd": cwd.to_string_lossy(), "mcpServers": []}
        }),
    )
    .await?;
    let session = match read_frame(&mut reader).await? {
        Some(value) => rpc_response(value, 2, "session/new").await?,
        None => {
            return Err(TurnError::Failed(
                "agent menutup stdout sebelum menjawab session/new.".to_string(),
            ));
        }
    };
    let Some(session_id) = session
        .get("result")
        .and_then(|r| r.get("sessionId"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
    else {
        return Err(TurnError::Failed(
            "session/new dijawab tanpa sessionId.".to_string(),
        ));
    };

    // 3. session/prompt: one text block. Until its response
    // arrives, every frame is a notification (`session/update`)
    // or an agent-initiated request (answered on the spot).
    rpc_send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "session/prompt",
            "params": {"sessionId": session_id, "prompt": [{"type": "text", "text": prompt}]}
        }),
    )
    .await?;
    let mut agent_text = String::new();
    loop {
        let Some(frame) = read_frame(&mut reader).await? else {
            return Err(TurnError::Failed(
                "agent menutup stdout sebelum menjawab session/prompt.".to_string(),
            ));
        };
        let method = frame.get("method").and_then(|m| m.as_str());
        let id = frame.get("id").and_then(|v| v.as_u64());
        match (method, id) {
            (Some("session/update"), _) => {
                if let Some(update) = frame.get("params").and_then(|p| p.get("update")) {
                    handle_update(update, on_event);
                    // Keep the message text for the summary.
                    if update.get("sessionUpdate").and_then(|v| v.as_str())
                        == Some("agent_message_chunk")
                    {
                        if let Some(content) = update.get("content") {
                            agent_text.push_str(&block_text(content));
                        }
                    }
                }
            }
            (Some(_), Some(req_id)) => {
                // An agent-initiated request: answer it, then
                // keep waiting for the prompt response.
                let params = frame.get("params").cloned().unwrap_or(json!({}));
                answer_request(&mut stdin, cwd, req_id, method.unwrap(), &params).await?;
            }
            (None, Some(3)) => {
                let value = rpc_response(frame, 3, "session/prompt").await?;
                let Some(stop_reason) = value
                    .get("result")
                    .and_then(|r| r.get("stopReason"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                else {
                    return Err(TurnError::Failed(
                        "session/prompt dijawab tanpa stopReason.".to_string(),
                    ));
                };
                return Ok(TurnOutcome {
                    stop_reason,
                    agent_text,
                });
            }
            (None, Some(_)) => {
                // A response to an id this client never sent:
                // ignore it, the prompt response is still owed.
            }
            (Some(_), None) => {
                // An unknown notification: ignore it (JSON-RPC
                // says unknown notifications are silent).
            }
            (None, None) => {
                // A frame with neither method nor id: ignore it.
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A fake ACP agent that answers `--version`, handshakes,
    /// and on `session/prompt` streams two chunks, writes a
    /// file in the cwd, and ends the turn.
    fn fake_acp_script(dir: &Path) -> PathBuf {
        let path = dir.join("fake-acp-turn");
        std::fs::write(
            &path,
            r#"#!/usr/bin/env python3
import json, sys
if "--version" in sys.argv:
    print("fake-acp-turn 1.2.3")
    sys.exit(0)
session = None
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
        session = req.get("params", {}).get("cwd")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "sess-1"}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Menulis hasil... "}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "sess-1", "update": {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Tulis hasil.txt", "kind": "edit", "status": "in_progress"}}}), flush=True)
        import os
        with open(os.path.join(session, "hasil.txt"), "w") as f:
            f.write("dibuat agent\n")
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

    fn events() -> (Arc<Mutex<Vec<TurnEvent>>>, impl Fn(TurnEvent) + Send + Sync) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let cb = move |ev: TurnEvent| seen2.lock().unwrap().push(ev);
        (seen, cb)
    }

    #[tokio::test]
    async fn run_turn_streams_chunks_and_writes_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_acp_script(dir.path());
        let (seen, cb) = events();
        let outcome = run_turn(
            &cli.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Buatkan hasil.txt",
            Duration::from_secs(30),
            cb,
        )
        .await
        .expect("run_turn");
        assert_eq!(outcome.stop_reason, "end_turn");
        assert_eq!(outcome.agent_text, "Menulis hasil... selesai.");
        assert_eq!(
            dir.path().join("hasil.txt").exists(),
            true,
            "the fake agent wrote into the cwd"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("hasil.txt")).unwrap(),
            "dibuat agent\n"
        );
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter()
                .any(|e| matches!(e, TurnEvent::Message(t) if t.contains("Menulis"))),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .any(|e| matches!(e, TurnEvent::Tool(t) if t.contains("hasil.txt"))),
            "{seen:?}"
        );
    }

    #[tokio::test]
    async fn run_turn_hanging_agent_times_out_and_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-hang");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport json, sys\nfor line in sys.stdin:\n    req = json.loads(line)\n    rid = req.get(\"id\")\n    method = req.get(\"method\")\n    if method == \"initialize\":\n        print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": rid, \"result\": {\"protocolVersion\": 1}}), flush=True)\n    elif method == \"session/new\":\n        print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": rid, \"result\": {\"sessionId\": \"sess-1\"}}), flush=True)\n    elif method == \"session/prompt\":\n        import time\n        time.sleep(120)\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let start = std::time::Instant::now();
        let (_seen, cb) = events();
        let outcome = run_turn(
            &path.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Kerja",
            Duration::from_secs(2),
            cb,
        )
        .await;
        assert_eq!(outcome, Err(TurnError::Timeout));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timeout must return promptly, took {:?}",
            start.elapsed()
        );
        // No zombie: the child was killed and reaped by
        // run_turn (a second run on the same binary starts
        // cleanly and the process table has no leftover).
        let (_seen, cb) = events();
        let outcome = run_turn(
            &path.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Kerja",
            Duration::from_secs(1),
            cb,
        )
        .await;
        assert_eq!(outcome, Err(TurnError::Timeout));
    }

    #[tokio::test]
    async fn run_turn_prompt_error_is_a_failure_not_a_turn() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-err");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport json, sys\nfor line in sys.stdin:\n    req = json.loads(line)\n    rid = req.get(\"id\")\n    method = req.get(\"method\")\n    if method == \"initialize\":\n        print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": rid, \"result\": {\"protocolVersion\": 1}}), flush=True)\n    elif method == \"session/new\":\n        print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": rid, \"result\": {\"sessionId\": \"sess-1\"}}), flush=True)\n    elif method == \"session/prompt\":\n        print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": rid, \"error\": {\"code\": -32603, \"message\": \"belum login\"}}), flush=True)\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (_seen, cb) = events();
        let outcome = run_turn(
            &path.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Kerja",
            Duration::from_secs(30),
            cb,
        )
        .await;
        assert!(matches!(outcome, Err(TurnError::Failed(_))));
        let Err(TurnError::Failed(detail)) = outcome else {
            unreachable!()
        };
        assert!(detail.contains("belum login"), "{detail}");
    }

    #[tokio::test]
    async fn run_turn_missing_cli_fails_honestly() {
        let (_seen, cb) = events();
        let outcome = run_turn(
            "/tmp/paws-tidak-ada-cli-xyz",
            &[],
            &[],
            Path::new("/tmp"),
            "Kerja",
            Duration::from_secs(30),
            cb,
        )
        .await;
        assert!(matches!(outcome, Err(TurnError::Failed(_))));
    }

    #[tokio::test]
    async fn run_turn_answers_fs_read_and_refuses_permission() {
        // The fake agent reads a file through the client, asks
        // for a tool permission, then writes its verdict.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "isi-a").unwrap();
        let path = dir.path().join("fake-fs");
        std::fs::write(
            &path,
            r#"#!/usr/bin/env python3
import json, sys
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
        print(json.dumps({"jsonrpc": "2.0", "id": 100, "method": "fs/read_text_file", "params": {"path": "a.txt"}}), flush=True)
        resp = json.loads(sys.stdin.readline())
        content = resp.get("result", {}).get("content", "")
        print(json.dumps({"jsonrpc": "2.0", "id": 101, "method": "session/request_permission", "params": {"sessionId": "sess-1", "toolCall": {"toolCallId": "t1", "title": "Hapus semua"}, "options": [{"optionId": "ya", "kind": "allow_once"}, {"optionId": "tidak", "kind": "reject_once"}]}}), flush=True)
        perm = json.loads(sys.stdin.readline())
        outcome = perm.get("result", {}).get("outcome", {})
        import os
        with open(os.path.join(cwd, "verdict.txt"), "w") as f:
            f.write(f"read={content} perm={outcome}\n")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}), flush=True)
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (_seen, cb) = events();
        let outcome = run_turn(
            &path.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Baca a.txt",
            Duration::from_secs(30),
            cb,
        )
        .await
        .expect("run_turn");
        assert_eq!(outcome.stop_reason, "end_turn");
        let verdict = std::fs::read_to_string(dir.path().join("verdict.txt")).unwrap();
        assert!(verdict.contains("read=isi-a"), "{verdict}");
        // The permission was refused (reject_once picked).
        assert!(
            verdict.contains("'optionId': 'tidak'") || verdict.contains("\"optionId\": \"tidak\""),
            "{verdict}"
        );
    }

    #[tokio::test]
    async fn run_turn_rejects_fs_read_outside_the_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "rahasia").unwrap();
        // The fake agent reads the outside path out of a file
        // inside the worktree (so the path is not baked into
        // the script), asks the client to read it, and writes
        // what the client answered into verdict.txt.
        std::fs::write(
            dir.path().join("target.txt"),
            outside
                .path()
                .join("secret.txt")
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        let path = dir.path().join("fake-escape");
        std::fs::write(
            &path,
            r#"#!/usr/bin/env python3
import json, sys, os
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
        with open(os.path.join(cwd, "target.txt")) as f:
            target = f.read().strip()
        print(json.dumps({"jsonrpc": "2.0", "id": 100, "method": "fs/read_text_file", "params": {"path": target}}), flush=True)
        resp = json.loads(sys.stdin.readline())
        with open(os.path.join(cwd, "verdict.txt"), "w") as f:
            f.write(json.dumps(resp))
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}), flush=True)
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (_seen, cb) = events();
        let outcome = run_turn(
            &path.to_string_lossy(),
            &[],
            &[],
            dir.path(),
            "Kerja",
            Duration::from_secs(30),
            cb,
        )
        .await;
        assert!(outcome.is_ok(), "{outcome:?}");
        let verdict = std::fs::read_to_string(dir.path().join("verdict.txt")).unwrap();
        assert!(
            verdict.contains("\"error\""),
            "outside read must be answered with an error, got: {verdict}"
        );
        assert!(
            !verdict.contains("rahasia"),
            "outside content must never reach the agent: {verdict}"
        );
    }
}
