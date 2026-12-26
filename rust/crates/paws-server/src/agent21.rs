//! Phase 21: agent registry probe + connection test (server).
//!
//! Honest status only. `--version` proves a CLI is installed,
//! nothing more: no builtin agent has a verified login/status
//! command in DESIGN.md v20-v24, so a version answer leaves the
//! connection `Unknown` with a hint saying so, it never becomes
//! `Connected` on version alone. `Connected` comes only from a
//! successful ACP handshake (the agent process runs and speaks
//! ACP v1), and even then the hint says the account login itself
//! was not verified by the CLI. No credential is ever read,
//! logged, or returned here.
//!
//! ACP reference (verified Context7 30 Nov 2026, library
//! `/agentclientprotocol/agent-client-protocol`): JSON-RPC 2.0
//! over stdio, `initialize` `{protocolVersion: 1,
//! clientCapabilities: {fs: {readTextFile, writeTextFile},
//! terminal}, clientInfo: {name: "paws", version: "0.1.0"}}`
//! -> `{protocolVersion: 1}`, then `session/new` `{cwd,
//! mcpServers: []}` -> `{sessionId}`. The test never sends
//! `session/prompt`.
//!
//! Only the command stored on the `AgentConnection` is ever
//! spawned, as argv directly (never a shell), always with a
//! timeout. A custom agent whose stored command is an absolute
//! path spawns that path; the core validator already refused
//! shell metacharacters at creation time.

use std::path::Path;
use std::time::Duration;

use paws_core::{AgentConnection, AgentConnectionStatus};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Timeout for `<cli> --version`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Timeout for the whole ACP handshake (`initialize` +
/// `session/new`).
pub const ACP_TIMEOUT: Duration = Duration::from_secs(15);

/// What the probe learned. `version` is the first line of
/// `--version` stdout, truncated; it never carries a secret
/// (a version string has no credential in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeResult {
    pub installed: bool,
    pub version: Option<String>,
    pub status: AgentConnectionStatus,
    pub hint: Option<String>,
}

fn short(s: &str) -> String {
    let first = s.lines().next().unwrap_or("").trim();
    first.chars().take(120).collect()
}

/// Probe one connection: `which` is skipped, spawning
/// `<cli> --version` and getting `NotFound` proves the same
/// thing with one less process. A connection with no CLI and
/// no endpoint has nothing to probe.
pub async fn probe_connection(conn: &AgentConnection) -> ProbeResult {
    let Some(cli) = conn.cli_command.as_deref() else {
        if conn.acp_endpoint.is_some() {
            return ProbeResult {
                installed: false,
                version: None,
                status: AgentConnectionStatus::Unknown,
                hint: Some(
                    "Endpoint ACP http(s) belum bisa diuji di Fase B (hanya CLI stdio)."
                        .to_string(),
                ),
            };
        }
        return ProbeResult {
            installed: false,
            version: None,
            status: AgentConnectionStatus::Unknown,
            hint: Some(
                "Tidak ada perintah CLI atau endpoint ACP yang terverifikasi untuk agent ini."
                    .to_string(),
            ),
        };
    };
    let mut cmd = match crate::agent_sandbox::agent_command(cli, None) {
        Ok(cmd) => cmd,
        Err(e) => {
            return ProbeResult {
                installed: false,
                version: None,
                status: AgentConnectionStatus::Unknown,
                hint: Some(e),
            }
        }
    };
    crate::child_env::apply_tokio(&mut cmd, &[]);
    cmd.arg("--version");
    // Explicit null stdin: a CLI that reads stdin (like an ACP
    // agent waiting for a handshake) must not hang the probe
    // on an inherited open stdin.
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    // Spawn first and keep the handle: `cmd.output()` hides the
    // child, and dropping it on timeout does NOT kill the process
    // in tokio, it keeps running orphaned. On timeout kill the
    // child explicitly, then reap it. The stdout pipe is drained
    // concurrently with the wait, never after it: a child that
    // writes more than the 64 KiB pipe buffer blocks in `write()`
    // until someone reads, so waiting first deadlocks and the
    // timeout fires on a child that was only stuck on a full pipe
    // (same shape as `zapsend::wait_drained`).
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ProbeResult {
                installed: false,
                version: None,
                status: AgentConnectionStatus::Unknown,
                hint: Some(format!("Perintah {cli} tidak ditemukan di PATH.")),
            };
        }
        Err(e) => {
            return ProbeResult {
                installed: false,
                version: None,
                status: AgentConnectionStatus::Unknown,
                hint: Some(format!("Gagal menjalankan {cli}: {e}")),
            };
        }
    };
    let mut stdout_pipe = child.stdout.take();
    let mut stdout_bytes = Vec::new();
    let status = {
        use tokio::io::AsyncReadExt;
        let drain = async {
            if let Some(mut pipe) = stdout_pipe.take() {
                let _ = pipe.read_to_end(&mut stdout_bytes).await;
            }
        };
        let outcome = {
            let joined = async { tokio::join!(drain, child.wait()) };
            tokio::time::timeout(PROBE_TIMEOUT, joined).await
        };
        match outcome {
            Ok(((), Ok(status))) => status,
            Ok(((), Err(e))) => {
                return ProbeResult {
                    installed: false,
                    version: None,
                    status: AgentConnectionStatus::Unknown,
                    hint: Some(format!("Gagal menjalankan {cli}: {e}")),
                };
            }
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return ProbeResult {
                    installed: false,
                    version: None,
                    status: AgentConnectionStatus::Unknown,
                    hint: Some(format!(
                        "{cli} --version tidak menjawab dalam {} detik.",
                        PROBE_TIMEOUT.as_secs()
                    )),
                };
            }
        }
    };
    let stdout = String::from_utf8_lossy(&stdout_bytes);
    if !status.success() {
        return ProbeResult {
            installed: true,
            version: None,
            status: AgentConnectionStatus::Unknown,
            hint: Some(format!(
                "{cli} --version keluar dengan kode {}.",
                status.code().unwrap_or(-1)
            )),
        };
    }
    let version = short(&stdout);
    ProbeResult {
        installed: true,
        version: if version.is_empty() {
            None
        } else {
            Some(version.clone())
        },
        status: AgentConnectionStatus::Unknown,
        hint: Some(format!(
            "Terpasang{}; tidak ada perintah status login yang terverifikasi untuk agent ini.",
            if version.is_empty() {
                String::new()
            } else {
                format!(" ({version})")
            }
        )),
    }
}

/// The outcome of a connection test: whether the agent
/// answered, what the user should read, and the status to
/// store. `detail` never includes CLI output beyond one short
/// line (a failing CLI can print paths; credentials never
/// appear because none are passed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestOutcome {
    pub ok: bool,
    pub detail: String,
    pub status: AgentConnectionStatus,
}

/// Test one connection. First the probe (`--version`): a
/// missing CLI fails fast with the probe's reason. Then the
/// ACP stdio handshake on the stored CLI command + argv, with
/// `extra_env` (Phase 23: the calling user's AI account env)
/// passed to the child. An agent that answers `--version` but
/// not the handshake is not `Connected`: the detail says which
/// step failed.
pub async fn test_connection(
    conn: &AgentConnection,
    cwd: &Path,
    extra_env: &[(String, String)],
) -> TestOutcome {
    let probe = probe_connection(conn).await;
    if !probe.installed {
        return TestOutcome {
            ok: false,
            detail: probe
                .hint
                .unwrap_or_else(|| "agent tidak bisa diuji.".to_string()),
            status: AgentConnectionStatus::Unknown,
        };
    }
    let Some(cli) = conn.cli_command.as_deref() else {
        return TestOutcome {
            ok: false,
            detail: "Tidak ada perintah CLI yang terverifikasi untuk agent ini.".to_string(),
            status: AgentConnectionStatus::Unknown,
        };
    };
    let version_note = probe
        .version
        .map(|v| format!(" (terpasang: {v})"))
        .unwrap_or_default();
    match test_acp(cli, &conn.cli_args, extra_env, cwd).await {
        Ok(note) => TestOutcome {
            ok: true,
            detail: format!(
                "Handshake ACP berhasil{note}; status login akun belum diverifikasi oleh CLI ini."
            ),
            status: AgentConnectionStatus::Connected,
        },
        Err(reason) => TestOutcome {
            ok: false,
            detail: format!("{reason}{version_note}"),
            status: AgentConnectionStatus::Unknown,
        },
    }
}

/// Spawn `cli` with `args`, send `initialize`, expect
/// `result.protocolVersion == 1`, then send `session/new`
/// and accept either a `sessionId` or an error (the agent may
/// not support sessions yet; `initialize` alone is the pass).
/// Returns a short note about the `session/new` outcome.
async fn test_acp(
    cli: &str,
    args: &[String],
    extra_env: &[(String, String)],
    cwd: &Path,
) -> Result<String, String> {
    let mut cmd = crate::agent_sandbox::agent_command(cli, Some(cwd))?;
    crate::child_env::apply_tokio(&mut cmd, extra_env);
    let mut child = cmd
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("Perintah {cli} tidak ditemukan di PATH.")
            } else {
                format!("Gagal menjalankan {cli}: {e}")
            }
        })?;
    let outcome = test_acp_with_child(&mut child, cwd).await;
    // Never leave a test agent running behind the endpoint.
    let _ = child.kill().await;
    let _ = child.wait().await;
    outcome
}

async fn rpc_send(
    stdin: &mut tokio::process::ChildStdin,
    value: serde_json::Value,
) -> Result<(), String> {
    let mut line = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stdin.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Read lines until one parses as the JSON-RPC response with
/// this id (a CLI may print a banner first). At most 20 lines.
async fn rpc_read(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    id: u64,
) -> Result<serde_json::Value, String> {
    let mut line = String::new();
    for _ in 0..20 {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("agent menutup stdout sebelum menjawab.".to_string());
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) {
            if value.get("id").and_then(|v| v.as_u64()) == Some(id) {
                return Ok(value);
            }
        }
    }
    Err("agent tidak menjawab dengan JSON-RPC yang cocok.".to_string())
}

async fn test_acp_with_child(
    child: &mut tokio::process::Child,
    cwd: &Path,
) -> Result<String, String> {
    let mut stdin = child.stdin.take().ok_or("stdin agent tidak tersedia")?;
    let stdout = child.stdout.take().ok_or("stdout agent tidak tersedia")?;
    let mut reader = BufReader::new(stdout);
    let run = async {
        rpc_send(
            &mut stdin,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": 1,
                    "clientCapabilities": {"fs": {"readTextFile": true, "writeTextFile": true}, "terminal": true},
                    "clientInfo": {"name": "paws", "version": "0.1.0"}
                }
            }),
        )
        .await?;
        let init = rpc_read(&mut reader, 1).await?;
        let version = init
            .get("result")
            .and_then(|r| r.get("protocolVersion"))
            .and_then(|v| v.as_u64());
        if version != Some(1) {
            return Err(format!(
                "initialize dijawab tanpa protocolVersion 1: {}.",
                short(&init.to_string())
            ));
        }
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
        match rpc_read(&mut reader, 2).await {
            Ok(session) => {
                if session
                    .get("result")
                    .and_then(|r| r.get("sessionId"))
                    .is_some()
                {
                    Ok(" dan session/new berhasil".to_string())
                } else if let Some(error) = session.get("error") {
                    Ok(format!(
                        " (session/new ditolak: {})",
                        short(&error.to_string())
                    ))
                } else {
                    Ok(" (session/new dijawab tanpa sessionId)".to_string())
                }
            }
            Err(e) => Ok(format!(" (session/new tidak dijawab: {e})")),
        }
    };
    match tokio::time::timeout(ACP_TIMEOUT, run).await {
        Ok(outcome) => outcome,
        Err(_) => Err(format!(
            "agent tidak menjawab handshake dalam {} detik.",
            ACP_TIMEOUT.as_secs()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::ExternalAgentId;

    /// A fake ACP agent: answers `--version`, then speaks
    /// ACP on stdin/stdout (initialize + session/new).
    fn fake_acp_script(dir: &Path) -> std::path::PathBuf {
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

    fn fake_conn(cli: &str) -> AgentConnection {
        AgentConnection {
            id: "ac-fake".to_string(),
            agent_id: ExternalAgentId::Custom("fake".to_string()),
            name: "Fake".to_string(),
            kind: paws_core::AgentConnectionKind::Custom,
            cli_command: Some(cli.to_string()),
            cli_args: vec![],
            acp_endpoint: None,
            default_model: None,
            status: AgentConnectionStatus::NotLoggedIn,
            last_checked: None,
            login_hint: None,
        }
    }

    #[tokio::test]
    async fn probe_fake_cli_reports_installed_but_unknown_login() {
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_acp_script(dir.path());
        let conn = fake_conn(&cli.to_string_lossy());
        let probe = probe_connection(&conn).await;
        assert!(probe.installed);
        assert_eq!(probe.version.as_deref(), Some("fake-acp 1.2.3"));
        // --version alone never claims Connected: no verified
        // login command exists for this agent.
        assert_eq!(probe.status, AgentConnectionStatus::Unknown);
        assert!(probe
            .hint
            .as_deref()
            .unwrap()
            .contains("tidak ada perintah status login"));
    }

    #[tokio::test]
    async fn probe_missing_cli_is_unknown_not_connected() {
        let conn = fake_conn("/tmp/paws-tidak-ada-cli-xyz");
        let probe = probe_connection(&conn).await;
        assert!(!probe.installed);
        assert_eq!(probe.version, None);
        assert_eq!(probe.status, AgentConnectionStatus::Unknown);
        assert!(probe.hint.unwrap().contains("tidak ditemukan"));
    }

    #[tokio::test]
    async fn probe_no_cli_no_endpoint_is_unknown() {
        let mut conn = fake_conn("x");
        conn.cli_command = None;
        let probe = probe_connection(&conn).await;
        assert_eq!(probe.status, AgentConnectionStatus::Unknown);
    }

    #[tokio::test]
    async fn probe_endpoint_only_is_unknown() {
        let mut conn = fake_conn("x");
        conn.cli_command = None;
        conn.acp_endpoint = Some("https://acp.example.com/".to_string());
        let probe = probe_connection(&conn).await;
        assert_eq!(probe.status, AgentConnectionStatus::Unknown);
        assert!(probe.hint.unwrap().contains("hanya CLI stdio"));
    }

    #[tokio::test]
    async fn test_acp_handshake_succeeds_with_fake_agent() {
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_acp_script(dir.path());
        let conn = fake_conn(&cli.to_string_lossy());
        let outcome = test_connection(&conn, dir.path(), &[]).await;
        assert!(outcome.ok, "{}", outcome.detail);
        assert_eq!(outcome.status, AgentConnectionStatus::Connected);
        assert!(outcome.detail.contains("Handshake ACP berhasil"));
        assert!(outcome.detail.contains("session/new berhasil"));
        assert!(outcome.detail.contains("belum diverifikasi"));
    }

    #[tokio::test]
    async fn test_acp_wrong_protocol_version_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-old");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport json, sys\nfor line in sys.stdin:\n    req = json.loads(line)\n    print(json.dumps({\"jsonrpc\": \"2.0\", \"id\": req.get(\"id\"), \"result\": {\"protocolVersion\": 2}}), flush=True)\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let conn = fake_conn(&path.to_string_lossy());
        let outcome = test_connection(&conn, dir.path(), &[]).await;
        assert!(!outcome.ok, "{}", outcome.detail);
        assert!(
            outcome.detail.contains("protocolVersion 1"),
            "{}",
            outcome.detail
        );
        assert_eq!(outcome.status, AgentConnectionStatus::Unknown);
    }

    #[tokio::test]
    async fn test_acp_silent_agent_times_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-silent");
        std::fs::write(&path, "#!/bin/sh\nsleep 60\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let conn = fake_conn(&path.to_string_lossy());
        let outcome = test_connection(&conn, dir.path(), &[]).await;
        assert!(!outcome.ok, "{}", outcome.detail);
        assert!(
            outcome.detail.contains("tidak menjawab"),
            "{}",
            outcome.detail
        );
    }

    #[tokio::test]
    async fn test_connection_without_cli_fails_honestly() {
        let mut conn = fake_conn("x");
        conn.cli_command = None;
        let outcome = test_connection(&conn, Path::new("/tmp"), &[]).await;
        assert!(!outcome.ok);
        assert_eq!(outcome.status, AgentConnectionStatus::Unknown);
    }

    /// Phase 23: the handshake proves the argv and the env reach
    /// the child. The fake agent refuses to answer `initialize`
    /// unless it was started with argv `acp` AND env
    /// `ANTHROPIC_AUTH_TOKEN=fake-key`: a fake agent with
    /// neither fails, a fake agent with both passes.
    #[tokio::test]
    async fn test_connection_passes_argv_and_account_env() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-gated");
        std::fs::write(
            &path,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"fake-gated 1.0.0\"; exit 0; fi\nif [ \"$1\" != \"acp\" ] || [ \"$ANTHROPIC_AUTH_TOKEN\" != \"fake-key\" ]; then exit 1; fi\npython3 \"$0.py\"\n",
        )
        .unwrap();
        let script = dir.path().join("fake-gated.py");
        std::fs::write(
            &script,
            "import sys, json\nfor line in sys.stdin:\n    req = json.loads(line)\n    if req['method'] == 'initialize':\n        print(json.dumps({'jsonrpc':'2.0','id':req['id'],'result':{'protocolVersion':1}}), flush=True)\n    elif req['method'] == 'session/new':\n        print(json.dumps({'jsonrpc':'2.0','id':req['id'],'error':{'code':-32601,'message':'no session'}}), flush=True)\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Without the argv and the env, the gate fails: no
        // handshake, no false success.
        let conn = fake_conn(&path.to_string_lossy());
        let outcome = test_connection(&conn, dir.path(), &[]).await;
        assert!(!outcome.ok, "{}", outcome.detail);
        // With both, the handshake passes.
        let mut conn = fake_conn(&path.to_string_lossy());
        conn.cli_args = vec!["acp".to_string()];
        let env = vec![("ANTHROPIC_AUTH_TOKEN".to_string(), "fake-key".to_string())];
        let outcome = test_connection(&conn, dir.path(), &env).await;
        assert!(outcome.ok, "{}", outcome.detail);
        assert_eq!(outcome.status, AgentConnectionStatus::Connected);
    }

    #[tokio::test]
    async fn probe_big_version_output_does_not_time_out() {
        // A --version answer whose first line alone is 200 KiB:
        // more than the 64 KiB pipe buffer. The old
        // spawn-wait-then-read order blocked the child on a full
        // pipe and reported a timeout instead of the version.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-big-version");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport sys\nif \"--version\" in sys.argv:\n    sys.stdout.write(\"v\" * 204800)\n    sys.stdout.flush()\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let conn = fake_conn(&path.to_string_lossy());
        let probe = probe_connection(&conn).await;
        assert!(probe.installed);
        let want = "v".repeat(120);
        assert_eq!(probe.version.as_deref(), Some(want.as_str()));
    }
}
