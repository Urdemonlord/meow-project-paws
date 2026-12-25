//! Zapsend client for Paws, Phase 08.
//!
//! Everything here is verified against the real Zapsend source
//! (local tree `~/workspace/zapsend-sandbox/`, head `6b9bc05`,
//! v0.1.0, repo `github.com/Urdemonlord/zapsend`) AND against a
//! live end-to-end run of the built binary in the sandbox
//! (22 Nov 2026): two loopback receivers, a `--json send` that
//! landed a file, `trust` + `hosts --json`, a `pull --json` from
//! a shared folder, and a `discover --json` that found nothing.
//! Nothing is invented: where Zapsend cannot do something, this
//! module says so instead of faking it.
//!
//! ## What Zapsend is (verified)
//!
//! A single Rust CLI binary that speaks the real LocalSend
//! protocol v2 (`src/protocol.rs`, `API = "/api/localsend/v2"`,
//! `DEFAULT_PORT = 53317`, `MULTICAST_PORT = 53317`). It is NOT
//! a cloud service and NOT a hosted API: `zapsend.meowlabs.id`
//! serves only the landing page. There is no HTTP management API,
//! no API key, no account, and no "create share link" endpoint.
//! What exists for a program to drive it:
//!
//! 1. The LocalSend protocol server (`src/server.rs:170-191`,
//!    `router`): `GET /api/localsend/v2/info`,
//!    `POST /register`, `POST /prepare-upload`, `POST /upload`,
//!    `POST /cancel`, `GET /resume`, `POST /prepare-download`,
//!    `GET /download`, `GET /verify-download`, plus the
//!    Zapsend-only `GET /api/zapsend/v1/manifest` (for `sync`).
//!    Auth is a self-signed TLS certificate pinned by its
//!    SHA-256 fingerprint, plus an optional 6-digit PIN. Paws
//!    does NOT speak this protocol directly: the cert-pinning
//!    handshake, the PIN, and the per-file upload tokens are the
//!    CLI's job, and re-implementing them would duplicate the
//!    whole client (`src/client.rs`, 1013 lines).
//! 2. The CLI with `--json` (`src/cli.rs:27-32`, `src/main.rs`,
//!    `json_mode`): "Machine-readable output: one JSON object on
//!    stdout, human progress on stderr. Exit code still carries
//!    the verdict." `ZAPSEND_JSON=1` does the same. This is the
//!    stable machine interface, built for exactly this: the
//!    README calls it "JSON and exit codes an agent can read".
//!    Paws drives Zapsend through this CLI, nothing else.
//! 3. The fleet mailbox pattern (`docs/agent-fleet.md`): one
//!    long-lived `zapsend receive` per machine, `--dir` is the
//!    inbox (where other machines put things), `--share` is the
//!    outbox (what other machines may pull), `--pin` is that
//!    machine's shared secret. "Agents never speak the network:
//!    they write into `outbox/` and read from `inbox/`, and
//!    moving the bytes is somebody else's job." Paws follows
//!    this exactly: the watcher scans the inbox directory for
//!    arrivals and runs the CLI to send files out of the outbox.
//!
//! ## Verified CLI JSON shapes (recorded from the live run)
//!
//! - `zapsend --version` → `zapsend 0.1.0` on stdout.
//! - `zapsend --json receive --dir <dir> --share <dir> --port
//!   53400 --pin 4021` → one JSON line, then it keeps running:
//!   `{"ok":true,"command":"receive","alias":"zapsend",
//!   "port":53400,"fingerprint":"dfb833...","dir":"...",
//!   "share":"...","download":true,"pinRequired":true,
//!   "acceptsAutomatically":true}`.
//! - `GET https://127.0.0.1:53400/api/localsend/v2/info?pin=4021`
//!   (self-signed, `-k`) → `{"alias":"zapsend","version":"2.0",
//!   "deviceModel":"linux x86_64","deviceType":"headless",
//!   "fingerprint":"dfb833...","port":53400,"protocol":"https",
//!   "zapsendResume":true,"download":true}`.
//! - `zapsend --json send <file> --ip 127.0.0.1:53400 --pin 4021
//!   --tofu` → `{"bytes":14,"command":"send","count":1,
//!   "files":["hello.txt"],"ok":true,"peer":{"alias":"zapsend",
//!   "fingerprint":"dfb833...","ip":"127.0.0.1","port":53400}}`,
//!   exit 0, and the file landed in the inbox (plus a
//!   `.zapsend-parts` directory for partial uploads, which the
//!   inbox watcher must skip).
//! - `zapsend --json trust loopback --ip 127.0.0.1:53400 --pin
//!   4021` → `{"command":"trust","config":".../hosts.json",
//!   "fingerprint":"dfb833...","ip":"127.0.0.1","name":
//!   "loopback","ok":true,"port":53400}`.
//! - `zapsend --json hosts` → `{"command":"hosts","config":
//!   "...","hosts":[{"fingerprint":"dfb833...","ip":"127.0.0.1",
//!   "name":"loopback","pinSet":true,"port":53400}, ...],"ok":
//!   true}`. The list also holds address-keyed TOFU entries
//!   (`"127.0.0.1:53400"`, `pinSet:false`) the CLI creates on
//!   first sight; those are real hosts too.
//! - `zapsend --json pull --to loopback --dir <dir>` → `{"bytes":
//!   12,"command":"pull","count":1,"dir":"...","failed":0,
//!   "files":[{"name":"shared.txt","ok":true,"path":"...",
//!   "size":12}],"ok":true,"peer":{...},"transferred":12}`.
//!   Pull is NOT built in Phase 08 (see "Not built").
//! - `zapsend --json discover --wait 3` → `{"command":
//!   "discover","devices":[],"ok":true}` on this sandbox: no
//!   multicast answers, and the CLI fell back to sweeping
//!   `198.19.0.0/24`. Discovery is the unreliable path (multicast
//!   does not cross subnets); `--to <trusted name>` / `--ip` is
//!   the reliable one.
//! - A failed command with `--json` answers on STDERR, not
//!   stdout: `{"error":"cannot reach 127.0.0.1:53400: ...","ok":
//!   false}`, exit 1. This client parses stderr for the error
//!   object (see `cli_error_text`).
//!
//! ## Auth (verified): no key, trust + PIN in the hosts file
//!
//! `zapsend trust <name> --ip <addr> [--fingerprint <64 hex>]
//! [--pin <pin>]` stores `{ip, port, fingerprint, pin}` under
//! the name in the hosts file (`src/hosts.rs`: JSON, written
//! 0600 on unix because it may hold a PIN; `ZAPSEND_CONFIG`
//! overrides the path, default
//! `~/.config/zapsend/hosts.json`). The device identity itself
//! is a self-signed cert in `~/.local/share/zapsend`
//! (`src/identity.rs`: `cert.pem`, `key.pem`, `fingerprint`).
//! Paws never handles a PIN or a fingerprint: sends use
//! `--to <trusted name>` only, so the CLI reads the PIN from
//! its own hosts file. Paws never passes `--pin`, `--tofu`, or
//! `--fingerprint` on the command line (a PIN on a command line
//! shows up in the process list). Trusting a new host is an
//! operator step (`zapsend trust ...` on the machine that runs
//! Paws), not a Paws UI action.
//!
//! ## Config (env only, no secrets)
//!
//! - `ZAPSEND_BIN`: path to the `zapsend` binary, default
//!   `"zapsend"` (PATH lookup). The binary is "configured" when
//!   it answers `--version`; the version is probed once and
//!   cached for the process lifetime, so installing the binary
//!   needs a Paws restart (documented in `status`).
//! - `ZAPSEND_CONFIG`: hosts-file path passed through to the
//!   CLI (same meaning as in the CLI). Unset means the CLI's own
//!   default for the user running Paws.
//! - `ZAPSEND_INBOX_DIR`: the receive daemon's `--dir`
//!   (default `data/zapsend-inbox`, next to the Paws DB).
//! - `ZAPSEND_OUTBOX_DIR`: the receive daemon's `--share`
//!   (default `data/zapsend-outbox`).
//! - `ZAPSEND_RECEIVE_PORT`: the receive daemon's port
//!   (default 53317). Only used for the "receiver listening"
//!   TCP probe in `status`; Paws never starts the daemon.
//!
//! ## Not built in Phase 08
//!
//! - `pull`: built in Phase 11 (see `ZapsendClient::pull` and
//!   the watcher job 1b in `main.rs`): a pull draft on
//!   `/transfers` waits for Persetujuan, then the watcher runs
//!   `zapsend --json pull --to <trusted host> --dir <inbox>
//!   [--file <filter>]` and records the result with its SHA-256
//!   manifest. Pulls write into the inbox directory, so the
//!   inbox scan records each pulled file as its own `Received`
//!   transfer too.
//! - `sync` / `daemon` / `ui`: same reason as Phase 08.
//!   `zapsend ui` (`src/ui.rs`, loopback page on 53318 with
//!   `/ui/state`, `/ui/stage`, `/ui/send`) is a local front end
//!   for one running process, not a management API Paws should
//!   drive.
//! - The receive daemon itself: Paws never starts it. The
//!   operator runs `zapsend receive --dir <inbox> --share
//!   <outbox> --port 53317 --pin <pin>` (see `agent-fleet.md`
//!   for the systemd unit), and Paws only reads the inbox
//!   directory and shells out to the CLI.
//!
//! ## The blockers (read this before debugging a send failure)
//!
//! 1. No `zapsend` binary is installed where Paws runs: the
//!    server reports `configured: false` until `ZAPSEND_BIN`
//!    points at one, and the watcher never runs the CLI without
//!    it. Installing the binary needs a Paws restart (the
//!    version probe is cached).
//! 2. No receive daemon is running: without `zapsend receive`
//!    nothing can arrive in the inbox, and the send target must
//!    itself be a reachable receiver (a peer's `receive`, a
//!    phone running LocalSend, ...). Multicast discovery does
//!    not cross subnets, so the target must be a trusted host
//!    (`zapsend trust`) or an `--ip` the operator trusts; do
//!    NOT open 53317 to the internet (the fleet doc: "a public
//!    port is a public mailbox" — the only auth is a PIN).
//! 3. A send is one shot: the CLI answers once, and a failed
//!    send records the transfer as `Failed` with the CLI's own
//!    error text. A timeout leaves the transfer `Approved` for
//!    the next poll; anything else needs a new draft. The
//!    operator's live peer must be reachable from the machine
//!    running Paws (on the VPS that means Tailscale/WireGuard,
//!    per the fleet doc — never verified here).
//!
//! No PIN, fingerprint, or host secret is ever logged, printed,
//! or persisted by this module: the CLI owns those, Paws only
//! passes a trusted host name.

use paws_core::{valid_transfer_file_name, ZapsendHost};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Default `zapsend` binary name (PATH lookup).
pub const DEFAULT_BIN: &str = "zapsend";
/// Default receive port (LocalSend default, `src/protocol.rs`).
pub const DEFAULT_RECEIVE_PORT: u16 = 53317;
/// Default inbox directory, next to the Paws DB.
pub const DEFAULT_INBOX_DIR: &str = "data/zapsend-inbox";
/// Default outbox directory, next to the Paws DB.
pub const DEFAULT_OUTBOX_DIR: &str = "data/zapsend-outbox";

/// Config for the Zapsend client, read from the environment only.
/// No secret is ever written to code, config files, or the repo:
/// the only credentials involved (PINs, fingerprints) live in
/// the zapsend hosts file, managed by the CLI itself.
#[derive(Clone, Debug)]
pub struct ZapsendConfig {
    pub bin: String,
    pub config_path: Option<PathBuf>,
    pub inbox_dir: PathBuf,
    pub outbox_dir: PathBuf,
    pub receive_port: u16,
}

impl ZapsendConfig {
    /// Reads `ZAPSEND_BIN` (default `"zapsend"`),
    /// `ZAPSEND_CONFIG` (hosts-file override, optional),
    /// `ZAPSEND_INBOX_DIR` / `ZAPSEND_OUTBOX_DIR` (defaults
    /// `data/zapsend-inbox` / `data/zapsend-outbox`), and
    /// `ZAPSEND_RECEIVE_PORT` (default 53317). `get` is injected
    /// so tests can pass a fake env. Always returns `Some`:
    /// every value has a default, so "not configured" is decided
    /// by the binary probe in `ZapsendClient`, not here.
    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let bin = get("ZAPSEND_BIN")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BIN.to_string());
        let config_path = get("ZAPSEND_CONFIG")
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        let inbox_dir = get("ZAPSEND_INBOX_DIR")
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_INBOX_DIR));
        let outbox_dir = get("ZAPSEND_OUTBOX_DIR")
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_OUTBOX_DIR));
        let receive_port = get("ZAPSEND_RECEIVE_PORT")
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_RECEIVE_PORT);
        Some(Self {
            bin,
            config_path,
            inbox_dir,
            outbox_dir,
            receive_port,
        })
    }

    pub fn from_env() -> Option<Self> {
        Self::from_env_vars(|k| std::env::var(k).ok())
    }
}

/// What `/api/zapsend/status` reports. No secret is included.
#[derive(Clone, Debug, Serialize)]
pub struct ZapsendStatus {
    pub configured: bool,
    pub version: Option<String>,
    pub receiver: bool,
    pub host_count: Option<usize>,
    pub inbox_dir: String,
    pub outbox_dir: String,
    pub last_error: Option<String>,
}

/// A Zapsend call failure. `Permanent` means the CLI rejected
/// the request itself (non-zero exit with a reason: unknown
/// host, missing file, peer refused, bad arguments): retrying
/// the same call will fail the same way, so the watcher records
/// the transfer as Failed with the CLI's own error text.
/// `Transient` means the call never got an answer (timeout, or
/// the binary could not start): the watcher leaves the transfer
/// alone and retries on the next poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZapsendError {
    Permanent(String),
    Transient(String),
}

impl ZapsendError {
    pub fn message(&self) -> String {
        match self {
            ZapsendError::Permanent(m) | ZapsendError::Transient(m) => m.clone(),
        }
    }

    pub fn is_permanent(&self) -> bool {
        matches!(self, ZapsendError::Permanent(_))
    }
}

/// One file in the inbox/outbox directory, as the server lists
/// it for the Transfers page and the receive watcher.
#[derive(Clone, Debug, Serialize)]
pub struct DirFile {
    pub name: String,
    pub size_bytes: u64,
}

/// List the files in a directory: regular files only, newest
/// first is the caller's job (this returns readdir order).
/// Skips subdirectories (including the receiver's
/// `.zapsend-parts` partial-upload directory) and hidden
/// dotfiles, so a half-finished upload never becomes a
/// transfer. A missing directory is an empty listing, not an
/// error: the operator may not have created it yet. Pure
/// filesystem read, so tests can feed it a temp dir.
pub fn list_dir_files(dir: &Path) -> Vec<DirFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<DirFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some(DirFile {
                name,
                size_bytes: meta.len(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// One device from `zapsend --json discover`, as the CLI prints
/// it (`src/main.rs`: alias, ip, port, protocol, fingerprint,
/// deviceType, download). `device_type` is `None` when the peer
/// did not announce one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZapsendDevice {
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default, rename = "deviceType")]
    pub device_type: Option<String>,
    #[serde(default)]
    pub download: bool,
}

/// The `zapsend --json hosts` answer, parsed into the core
/// `ZapsendHost` shape. `pinSet` is the CLI's camelCase field;
/// the core struct stores it as `pin_set`.
#[derive(Debug, Deserialize)]
struct HostsCliRow {
    #[serde(default)]
    name: String,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    fingerprint: Option<String>,
    #[serde(default, rename = "pinSet")]
    pin_set: bool,
}

/// Parse a `zapsend --json hosts` stdout body
/// (`{"ok":true,"command":"hosts","config":"...","hosts":[...]}`)
/// into `ZapsendHost`s. Pure, so tests can feed it the recorded
/// payload without any binary.
pub fn parse_hosts_body(body: &str) -> Result<Vec<ZapsendHost>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("hosts JSON rusak: {e}"))?;
    if value.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(cli_error_text(body));
    }
    let hosts = value
        .get("hosts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for row in hosts {
        let row: HostsCliRow =
            serde_json::from_value(row).map_err(|e| format!("hosts tidak cocok: {e}"))?;
        if row.name.is_empty() {
            continue;
        }
        out.push(ZapsendHost {
            name: row.name,
            ip: row.ip,
            port: row.port,
            fingerprint: row.fingerprint,
            pin_set: row.pin_set,
        });
    }
    Ok(out)
}

/// Parse a `zapsend --json discover` stdout body
/// (`{"ok":true,"command":"discover","devices":[...]}`) into
/// devices. Pure, so tests can feed it the recorded payload.
pub fn parse_discover_body(body: &str) -> Result<Vec<ZapsendDevice>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("discover JSON rusak: {e}"))?;
    if value.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(cli_error_text(body));
    }
    let devices = value
        .get("devices")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    serde_json::from_value(serde_json::Value::Array(devices))
        .map_err(|e| format!("discover tidak cocok: {e}"))
}

/// Parse a `zapsend --version` stdout (`zapsend 0.1.0`) into the
/// version string. Pure, so tests can feed it the recorded
/// output.
pub fn parse_version_output(output: &str) -> Option<String> {
    let line = output.lines().next()?.trim();
    let version = line.strip_prefix("zapsend ")?;
    let version = version.trim();
    if version.is_empty() {
        None
    } else {
        Some(version.to_string())
    }
}

/// The answer to `zapsend --json send` (single target):
/// `{"ok":true,"command":"send","peer":{...},"files":[...],
/// "count":1,"bytes":14}`. Only `bytes` is needed by the
/// watcher; the peer and file list are already in the transfer.
#[derive(Debug, Deserialize)]
struct SendCliAnswer {
    #[serde(default)]
    bytes: u64,
}

/// One file in a `zapsend --json pull` answer (Phase 11):
/// `{"name":"shared.txt","size":12,"path":"...","ok":true}`
/// on success, `{"name":"...","ok":false,"error":"..."}` on
/// failure. `path` is the real destination on disk: the CLI
/// never overwrites, so a second pull of the same name lands as
/// `name (1).ext` and `path` is the only way to find it.
#[derive(Clone, Debug, Deserialize)]
pub struct PullFileEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// A parsed `zapsend --json pull` answer: the files that
/// arrived (or failed), the total bytes of the successful ones,
/// and how many failed. The CLI exits non-zero when `failed >
/// 0`, but still prints this object on stdout, so the caller
/// parses stdout even on a non-zero exit.
#[derive(Clone, Debug)]
pub struct PullResult {
    pub files: Vec<PullFileEntry>,
    pub total_bytes: u64,
    pub failed: u64,
}

/// Parse a `zapsend --json pull` stdout body (single target,
/// `{"ok":...,"command":"pull","peer":{...},"dir":...,
/// "files":[...],"count":N,"failed":F,"bytes":B,
/// "transferred":T}`) into a `PullResult`. Pure, so tests can
/// feed it the recorded payload without any binary.
pub fn parse_pull_body(body: &str) -> Result<PullResult, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("pull JSON rusak: {e}"))?;
    let files_value = value
        .get("files")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut files = Vec::new();
    for row in files_value {
        let entry: PullFileEntry =
            serde_json::from_value(row).map_err(|e| format!("pull tidak cocok: {e}"))?;
        files.push(entry);
    }
    let failed = value.get("failed").and_then(|v| v.as_u64()).unwrap_or(0);
    let total_bytes = files.iter().filter(|f| f.ok).map(|f| f.size).sum();
    Ok(PullResult {
        files,
        total_bytes,
        failed,
    })
}

/// Parse a `zapsend --json send` stdout body into the delivered
/// byte count. Pure, so tests can feed it the recorded payload.
pub fn parse_send_body(body: &str) -> Result<u64, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("send JSON rusak: {e}"))?;
    if value.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(cli_error_text(body));
    }
    let answer: SendCliAnswer =
        serde_json::from_value(value).map_err(|e| format!("send tidak cocok: {e}"))?;
    Ok(answer.bytes)
}

/// Pull the CLI's own error text out of a failure body. A failed
/// `--json` command answers on stderr as one object,
/// `{"ok":false,"error":"..."}`, so this is read from stderr
/// first; a failure body on stdout is read the same way. Falls
/// back to truncated raw text. Pure, so tests can feed it
/// recorded output.
pub fn cli_error_text(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
            return error.to_string();
        }
        if value.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            return "zapsend gagal tanpa pesan".to_string();
        }
    }
    body.trim().chars().take(300).collect()
}

/// The Zapsend client. It shells out to the `zapsend` CLI with
/// `--json` and parses stdout; it never speaks the LocalSend
/// protocol itself. `config` is always `Some` (every value has a
/// default); "configured" means the binary answered `--version`,
/// probed once and cached, so installing the binary needs a Paws
/// restart.
pub struct ZapsendClient {
    config: ZapsendConfig,
    last_error: tokio::sync::Mutex<Option<String>>,
    version_cache: tokio::sync::Mutex<Option<Option<String>>>,
}

/// Outcome of waiting for a spawned child while draining its pipes.
enum WaitDrained {
    /// The child exited; stdout/stderr fully drained.
    Exited(std::process::ExitStatus, Vec<u8>, Vec<u8>),
    /// `wait()` itself failed.
    WaitFailed(std::io::Error),
    /// The timeout fired; the child was killed and reaped.
    TimedOut,
}

/// Wait for a spawned child while draining its stdout and stderr
/// concurrently, all under one timeout.
///
/// The pipes must be drained *during* the wait, not after it: a
/// child that writes more than the 64 KiB pipe buffer blocks in
/// `write()` until someone reads, so waiting first deadlocks and
/// the timeout fires on a child that was only stuck on a full
/// pipe (tokio's process docs warn about this). The child handle
/// is kept (never `cmd.output()`): on timeout the child is killed
/// explicitly and reaped, so it cannot survive orphaned.
async fn wait_drained(
    child: &mut tokio::process::Child,
    timeout: std::time::Duration,
) -> WaitDrained {
    use tokio::io::AsyncReadExt;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let mut stdout_bytes = Vec::new();
    let mut stderr_bytes = Vec::new();
    let drain_out = async {
        if let Some(mut pipe) = stdout_pipe.take() {
            let _ = pipe.read_to_end(&mut stdout_bytes).await;
        }
    };
    let drain_err = async {
        if let Some(mut pipe) = stderr_pipe.take() {
            let _ = pipe.read_to_end(&mut stderr_bytes).await;
        }
    };
    let outcome = {
        let joined = async { tokio::join!(drain_out, drain_err, child.wait()) };
        tokio::time::timeout(timeout, joined).await
    };
    match outcome {
        Ok(((), (), Ok(status))) => WaitDrained::Exited(status, stdout_bytes, stderr_bytes),
        Ok(((), (), Err(e))) => WaitDrained::WaitFailed(e),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            WaitDrained::TimedOut
        }
    }
}

impl ZapsendClient {
    pub fn new(config: ZapsendConfig) -> Self {
        Self {
            config,
            last_error: tokio::sync::Mutex::new(None),
            version_cache: tokio::sync::Mutex::new(None),
        }
    }

    pub fn from_env() -> Self {
        Self::new(ZapsendConfig::from_env().expect("ZapsendConfig always has defaults"))
    }

    async fn set_error(&self, error: Option<String>) {
        *self.last_error.lock().await = error;
    }

    /// Run the CLI with `--json` plus `args`, with a timeout.
    /// Returns `(stdout, stderr, success)`. A timeout is a
    /// `Transient` error; a non-zero exit is `Permanent` with the
    /// CLI's own error text from stderr (see `cli_error_text`).
    /// `ZAPSEND_CONFIG` is passed through only when set in the
    /// Paws env, so the CLI uses its own default otherwise.
    async fn run_cli(
        &self,
        args: &[&str],
        timeout_secs: u64,
    ) -> Result<(String, String, bool), ZapsendError> {
        let mut cmd = tokio::process::Command::new(&self.config.bin);
        let extra: Vec<(String, String)> = match &self.config.config_path {
            Some(config_path) => {
                vec![(
                    "ZAPSEND_CONFIG".to_string(),
                    config_path.to_string_lossy().into_owned(),
                )]
            }
            None => Vec::new(),
        };
        crate::child_env::apply_tokio(&mut cmd, &extra);
        cmd.arg("--json").args(args);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        // Spawn first and keep the handle: `cmd.output()` hides the
        // child, and dropping it on timeout does NOT kill the
        // process in tokio, it keeps running orphaned. On timeout
        // kill the child explicitly, then reap it. The pipes are
        // drained concurrently with the wait (see `wait_drained`),
        // never after it.
        let mut child = cmd
            .spawn()
            .map_err(|e| ZapsendError::Transient(format!("zapsend tidak bisa dijalankan: {e}")))?;
        let (status, stdout_bytes, stderr_bytes) =
            match wait_drained(&mut child, std::time::Duration::from_secs(timeout_secs)).await {
                WaitDrained::Exited(status, stdout, stderr) => (status, stdout, stderr),
                WaitDrained::WaitFailed(e) => {
                    return Err(ZapsendError::Transient(format!(
                        "zapsend tidak bisa dijalankan: {e}"
                    )));
                }
                WaitDrained::TimedOut => {
                    return Err(ZapsendError::Transient(format!(
                        "zapsend tidak menjawab dalam {timeout_secs} detik: {args:?}"
                    )));
                }
            };
        let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
        let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
        Ok((stdout, stderr, status.success()))
    }

    /// The binary version, probed once via `zapsend --version`
    /// and cached for the process lifetime. `None` means the
    /// binary is missing or unusable: the client is not
    /// configured, and installing the binary needs a Paws
    /// restart before this changes.
    pub async fn binary_version(&self) -> Option<String> {
        let mut cache = self.version_cache.lock().await;
        if let Some(cached) = cache.clone() {
            return cached;
        }
        let probed = self.probe_version().await;
        *cache = Some(probed.clone());
        probed
    }

    async fn probe_version(&self) -> Option<String> {
        let mut cmd = tokio::process::Command::new(&self.config.bin);
        crate::child_env::apply_tokio(&mut cmd, &[]);
        cmd.arg("--version");
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        // Same as run_cli: keep the handle so a timeout kills the
        // child instead of orphaning it. The pipe is drained
        // concurrently with the wait (see `wait_drained`), never
        // after it.
        let mut child = cmd.spawn().ok()?;
        let (status, stdout_bytes, _) =
            match wait_drained(&mut child, std::time::Duration::from_secs(10)).await {
                WaitDrained::Exited(status, stdout, stderr) => (status, stdout, stderr),
                _ => return None,
            };
        if !status.success() {
            return None;
        }
        parse_version_output(&String::from_utf8_lossy(&stdout_bytes))
    }

    /// `true` when the binary answered `--version` (cached after
    /// the first probe). The watcher gate: without the binary no
    /// CLI call is ever attempted.
    pub async fn configured(&self) -> bool {
        self.binary_version().await.is_some()
    }

    /// Current status for `/api/zapsend/status`. When the binary
    /// is missing, `configured` is false and nothing else is
    /// probed. Otherwise `receiver` is a plain TCP connect to
    /// 127.0.0.1:`receive_port` (it proves a receiver listens,
    /// not that it accepts this machine: the PIN stays with the
    /// receiver), and `host_count` comes from `hosts --json`.
    pub async fn status(&self) -> ZapsendStatus {
        let version = self.binary_version().await;
        let configured = version.is_some();
        let mut status = ZapsendStatus {
            configured,
            version,
            receiver: false,
            host_count: None,
            inbox_dir: self.config.inbox_dir.display().to_string(),
            outbox_dir: self.config.outbox_dir.display().to_string(),
            last_error: self.last_error.lock().await.clone(),
        };
        if !configured {
            return status;
        }
        status.receiver = self.receiver_listening().await;
        match self.hosts().await {
            Ok(hosts) => {
                status.host_count = Some(hosts.len());
                status.last_error = None;
                self.set_error(None).await;
            }
            Err(e) => {
                status.last_error = Some(e.message());
            }
        }
        status
    }

    /// A plain TCP connect to 127.0.0.1:`receive_port`: `true`
    /// when something listens there. Blocking connect in a
    /// blocking thread, so the async runtime never stalls.
    async fn receiver_listening(&self) -> bool {
        let port = self.config.receive_port;
        tokio::task::spawn_blocking(move || {
            use std::net::{SocketAddr, TcpStream};
            use std::time::Duration;
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok()
        })
        .await
        .unwrap_or(false)
    }

    /// `zapsend --json hosts` → the trusted hosts. Fails fast
    /// with "not configured" when the binary never answered
    /// `--version`.
    pub async fn hosts(&self) -> Result<Vec<ZapsendHost>, ZapsendError> {
        if self.binary_version().await.is_none() {
            return Err(ZapsendError::Permanent(
                "Zapsend belum dikonfigurasi: binary zapsend tidak ditemukan (atur ZAPSEND_BIN di env server, lalu restart)".to_string(),
            ));
        }
        let (stdout, stderr, success) = self.run_cli(&["hosts"], 15).await?;
        if !success {
            let detail = cli_error_text(&stderr);
            let err = format!("zapsend hosts gagal: {detail}");
            self.set_error(Some(err.clone())).await;
            return Err(ZapsendError::Permanent(err));
        }
        match parse_hosts_body(&stdout) {
            Ok(hosts) => {
                self.set_error(None).await;
                Ok(hosts)
            }
            Err(e) => {
                let err = format!("zapsend hosts gagal: {e}");
                self.set_error(Some(err.clone())).await;
                Err(ZapsendError::Transient(err))
            }
        }
    }

    /// `zapsend --json discover --wait <secs>` → the devices
    /// that answered. `wait_secs` is clamped to 1..=30; the
    /// command runs at most `wait + 15` seconds. Discovery is
    /// the unreliable path (multicast does not cross subnets, and
    /// the CLI falls back to a subnet sweep): an empty list is a
    /// normal answer, not an error.
    pub async fn discover(&self, wait_secs: u64) -> Result<Vec<ZapsendDevice>, ZapsendError> {
        if self.binary_version().await.is_none() {
            return Err(ZapsendError::Permanent(
                "Zapsend belum dikonfigurasi: binary zapsend tidak ditemukan (atur ZAPSEND_BIN di env server, lalu restart)".to_string(),
            ));
        }
        let wait = wait_secs.clamp(1, 30);
        let wait_arg = wait.to_string();
        let (stdout, stderr, success) = self
            .run_cli(&["discover", "--wait", &wait_arg], wait + 15)
            .await?;
        if !success {
            let detail = cli_error_text(&stderr);
            let err = format!("zapsend discover gagal: {detail}");
            self.set_error(Some(err.clone())).await;
            return Err(ZapsendError::Permanent(err));
        }
        match parse_discover_body(&stdout) {
            Ok(devices) => {
                self.set_error(None).await;
                Ok(devices)
            }
            Err(e) => {
                let err = format!("zapsend discover gagal: {e}");
                self.set_error(Some(err.clone())).await;
                Err(ZapsendError::Transient(err))
            }
        }
    }

    /// Send one file from the outbox directory to a trusted host:
    /// `zapsend --json send <outbox>/<file_name> --to <target>`.
    /// The file must exist in the outbox (a missing file is a
    /// permanent failure: the draft names a file that is not
    /// there). The target is a trusted-host name only; no PIN,
    /// fingerprint, or `--tofu` is ever passed, so the CLI reads
    /// the trust from its own hosts file. Returns the delivered
    /// byte count from the CLI answer. Timeout is 600 seconds: a
    /// large file over a slow link is a long command, and the
    /// watcher runs sends one at a time.
    pub async fn send(&self, file_name: &str, target_host: &str) -> Result<u64, ZapsendError> {
        if self.binary_version().await.is_none() {
            return Err(ZapsendError::Permanent(
                "Zapsend belum dikonfigurasi: binary zapsend tidak ditemukan (atur ZAPSEND_BIN di env server, lalu restart)".to_string(),
            ));
        }
        if !valid_transfer_file_name(file_name) {
            return Err(ZapsendError::Permanent(format!(
                "nama file tidak valid: {file_name}"
            )));
        }
        if target_host.trim().is_empty() {
            return Err(ZapsendError::Permanent(
                "tujuan kirim belum dipilih".to_string(),
            ));
        }
        let path = self.config.outbox_dir.join(file_name);
        if !path.is_file() {
            return Err(ZapsendError::Permanent(format!(
                "file tidak ada di outbox: {file_name}"
            )));
        }
        let path_arg = path.display().to_string();
        let (stdout, stderr, success) = self
            .run_cli(&["send", &path_arg, "--to", target_host], 600)
            .await?;
        if !success {
            let detail = cli_error_text(&stderr);
            let err = format!("zapsend send gagal: {detail}");
            self.set_error(Some(err.clone())).await;
            return Err(ZapsendError::Permanent(err));
        }
        match parse_send_body(&stdout) {
            Ok(bytes) => {
                self.set_error(None).await;
                Ok(bytes)
            }
            Err(e) => {
                let err = format!("zapsend send gagal: {e}");
                self.set_error(Some(err.clone())).await;
                Err(ZapsendError::Transient(err))
            }
        }
    }

    /// Pull files from a trusted host's shared folder:
    /// `zapsend --json pull --to <host> --dir <inbox_dir>
    /// [--file <filter>]`. The host is a trusted-host name
    /// only; no PIN, fingerprint, or `--tofu` is ever passed, so
    /// the CLI reads the trust from its own hosts file. The
    /// files land in the inbox directory, where the watcher
    /// hashes them and the inbox scan records each one.
    ///
    /// The CLI exits non-zero when any file failed, but still
    /// prints the JSON answer on stdout: a parseable answer is
    /// returned as `Ok` either way, and the caller decides from
    /// `failed` (a partial pull is a failed pull at the transfer
    /// level; the files that did arrive are still recorded by
    /// the inbox scan). Only an unparseable answer, a missing
    /// binary, or a timeout becomes a `ZapsendError`: a timeout
    /// is `Transient` (the draft stays `Approved` for the next
    /// poll), anything else is `Permanent`.
    pub async fn pull(
        &self,
        host: &str,
        file_filter: Option<&str>,
    ) -> Result<PullResult, ZapsendError> {
        if self.binary_version().await.is_none() {
            return Err(ZapsendError::Permanent(
                "Zapsend belum dikonfigurasi: binary zapsend tidak ditemukan (atur ZAPSEND_BIN di env server, lalu restart)".to_string(),
            ));
        }
        if host.trim().is_empty() {
            return Err(ZapsendError::Permanent(
                "host sumber pull belum dipilih".to_string(),
            ));
        }
        let dir_arg = self.config.inbox_dir.display().to_string();
        let mut args: Vec<&str> = vec!["pull", "--to", host, "--dir", &dir_arg];
        let filter = file_filter.map(str::trim).filter(|f| !f.is_empty());
        if let Some(filter) = filter {
            args.push("--file");
            args.push(filter);
        }
        let (stdout, stderr, success) = self.run_cli(&args, 600).await?;
        match parse_pull_body(&stdout) {
            Ok(result) => {
                self.set_error(None).await;
                Ok(result)
            }
            Err(e) => {
                let detail = if success { e } else { cli_error_text(&stderr) };
                let err = format!("zapsend pull gagal: {detail}");
                self.set_error(Some(err.clone())).await;
                Err(ZapsendError::Permanent(err))
            }
        }
    }

    /// Files currently in the outbox directory (the send form
    /// lists these). A missing directory is an empty list.
    pub fn outbox_files(&self) -> Vec<DirFile> {
        list_dir_files(&self.config.outbox_dir)
    }

    /// Files currently in the inbox directory (the receive
    /// watcher scans this). A missing directory is an empty list.
    pub fn inbox_files(&self) -> Vec<DirFile> {
        list_dir_files(&self.config.inbox_dir)
    }

    /// Phase 09: the inbox directory, so the watcher can hash a
    /// received file for its transfer manifest (A9).
    pub fn inbox_dir(&self) -> &Path {
        &self.config.inbox_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(vars: &[(&str, &str)]) -> HashMap<String, String> {
        vars.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn config_defaults_and_overrides() {
        let empty = env(&[]);
        let cfg = ZapsendConfig::from_env_vars(|k| empty.get(k).cloned()).unwrap();
        assert_eq!(cfg.bin, "zapsend");
        assert!(cfg.config_path.is_none());
        assert_eq!(cfg.inbox_dir, PathBuf::from("data/zapsend-inbox"));
        assert_eq!(cfg.outbox_dir, PathBuf::from("data/zapsend-outbox"));
        assert_eq!(cfg.receive_port, 53317);
        let full = env(&[
            ("ZAPSEND_BIN", "/usr/local/bin/zapsend"),
            ("ZAPSEND_CONFIG", "/tmp/zap/hosts.json"),
            ("ZAPSEND_INBOX_DIR", "/home/meowlabs/zap/inbox"),
            ("ZAPSEND_OUTBOX_DIR", "/home/meowlabs/zap/outbox"),
            ("ZAPSEND_RECEIVE_PORT", "53400"),
        ]);
        let cfg = ZapsendConfig::from_env_vars(|k| full.get(k).cloned()).unwrap();
        assert_eq!(cfg.bin, "/usr/local/bin/zapsend");
        assert_eq!(cfg.config_path, Some(PathBuf::from("/tmp/zap/hosts.json")));
        assert_eq!(cfg.inbox_dir, PathBuf::from("/home/meowlabs/zap/inbox"));
        assert_eq!(cfg.outbox_dir, PathBuf::from("/home/meowlabs/zap/outbox"));
        assert_eq!(cfg.receive_port, 53400);
        // A blank bin falls back to the default; a bad port falls
        // back to 53317.
        let blank = env(&[
            ("ZAPSEND_BIN", "   "),
            ("ZAPSEND_RECEIVE_PORT", "bukan-port"),
        ]);
        let cfg = ZapsendConfig::from_env_vars(|k| blank.get(k).cloned()).unwrap();
        assert_eq!(cfg.bin, "zapsend");
        assert_eq!(cfg.receive_port, 53317);
    }

    #[test]
    fn parse_version_output_matches_cli() {
        assert_eq!(
            parse_version_output("zapsend 0.1.0\n"),
            Some("0.1.0".to_string())
        );
        assert_eq!(
            parse_version_output("zapsend 0.1.0"),
            Some("0.1.0".to_string())
        );
        assert_eq!(parse_version_output(""), None);
        assert_eq!(parse_version_output("bukan zapsend\n"), None);
    }

    #[test]
    fn cli_error_text_reads_stderr_json() {
        // Recorded from the live sandbox run: a failed send
        // answers on stderr as one JSON object.
        assert_eq!(
            cli_error_text(r#"{"error":"cannot reach 127.0.0.1:53400: pass --fingerprint to save it without a check: no info from the peer","ok":false}"#),
            "cannot reach 127.0.0.1:53400: pass --fingerprint to save it without a check: no info from the peer"
        );
        assert_eq!(
            cli_error_text(r#"{"ok":false}"#),
            "zapsend gagal tanpa pesan"
        );
        assert_eq!(cli_error_text("plain failure"), "plain failure");
    }

    #[test]
    fn parse_hosts_body_matches_cli_shape() {
        // Recorded from the live sandbox run (`trust` + `--tofu`
        // left an address-keyed entry next to the named one).
        let body = r#"{"command":"hosts","config":"/tmp/zaptest/hosts.json","hosts":[{"fingerprint":"dfb833bdafb9bc8e2189eeb692d35d3eebeb012cf903b672fe5c0784cb757dc0","ip":"127.0.0.1","name":"127.0.0.1:53400","pinSet":false,"port":53400},{"fingerprint":"dfb833bdafb9bc8e2189eeb692d35d3eebeb012cf903b672fe5c0784cb757dc0","ip":"127.0.0.1","name":"loopback","pinSet":true,"port":53400}],"ok":true}"#;
        let hosts = parse_hosts_body(body).unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "127.0.0.1:53400");
        assert!(!hosts[0].pin_set);
        assert_eq!(hosts[1].name, "loopback");
        assert!(hosts[1].pin_set);
        assert_eq!(
            hosts[1].fingerprint.as_deref(),
            Some("dfb833bdafb9bc8e2189eeb692d35d3eebeb012cf903b672fe5c0784cb757dc0")
        );
        // An ok:false body is the CLI's error, not a host list.
        assert!(parse_hosts_body(r#"{"ok":false,"error":"hosts rusak"}"#).is_err());
    }

    #[test]
    fn parse_discover_body_matches_cli_shape() {
        // Empty on this sandbox (no multicast answers): a normal
        // answer, not an error.
        let body = r#"{"command":"discover","devices":[],"ok":true}"#;
        assert!(parse_discover_body(body).unwrap().is_empty());
        let found = r#"{"command":"discover","devices":[{"alias":"pixel","ip":"192.168.1.42","port":53317,"protocol":"https","fingerprint":"ab12","deviceType":"mobile","download":false}],"ok":true}"#;
        let devices = parse_discover_body(found).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].alias, "pixel");
        assert_eq!(devices[0].device_type.as_deref(), Some("mobile"));
        assert!(!devices[0].download);
    }

    #[test]
    fn parse_send_body_matches_cli_shape() {
        // Recorded from the live sandbox run.
        let body = r#"{"bytes":14,"command":"send","count":1,"files":["hello.txt"],"ok":true,"peer":{"alias":"zapsend","fingerprint":"dfb833bdafb9bc8e2189eeb692d35d3eebeb012cf903b672fe5c0784cb757dc0","ip":"127.0.0.1","port":53400}}"#;
        assert_eq!(parse_send_body(body).unwrap(), 14);
        assert!(parse_send_body(r#"{"ok":false,"error":"host tidak ditemukan"}"#).is_err());
    }

    #[test]
    fn parse_pull_body_matches_cli_shape() {
        // Single-target pull, recorded shape from pull.rs: the
        // answer carries `command: "pull"`, a per-file report
        // with `path` (the real destination, renamed on
        // collision), and `failed`/`bytes` totals.
        let body = r#"{"bytes":12,"command":"pull","count":1,"dir":"/tmp/p11-inbox","failed":0,"files":[{"name":"shared.txt","ok":true,"path":"/tmp/p11-inbox/shared.txt","size":12}],"ok":true,"peer":{"alias":"zapsend","fingerprint":"dfb833bdafb9bc8e2189eeb692d35d3eebeb012cf903b672fe5c0784cb757dc0","ip":"127.0.0.1","port":53401},"transferred":12}"#;
        let result = parse_pull_body(body).unwrap();
        assert_eq!(result.files.len(), 1);
        assert_eq!(result.files[0].name, "shared.txt");
        assert_eq!(result.files[0].size, 12);
        assert!(result.files[0].ok);
        assert_eq!(
            result.files[0].path.as_deref(),
            Some("/tmp/p11-inbox/shared.txt")
        );
        assert_eq!(result.total_bytes, 12);
        assert_eq!(result.failed, 0);
        // A partial pull: one file arrived, one failed. The CLI
        // exits non-zero here, but the JSON still parses, so the
        // caller can record what arrived.
        let partial = r#"{"bytes":5,"command":"pull","count":2,"dir":"/tmp/p11-inbox","failed":1,"files":[{"name":"a.txt","ok":true,"path":"/tmp/p11-inbox/a.txt","size":5},{"error":"peer menutup koneksi","name":"b.txt","ok":false}],"ok":false,"peer":{"alias":"zapsend","ip":"127.0.0.1","port":53401,"fingerprint":"ab12"},"transferred":5}"#;
        let result = parse_pull_body(partial).unwrap();
        assert_eq!(result.files.len(), 2);
        assert_eq!(result.total_bytes, 5);
        assert_eq!(result.failed, 1);
        assert_eq!(
            result.files[1].error.as_deref(),
            Some("peer menutup koneksi")
        );
        // An empty pull (nothing shared / nothing matched).
        let empty = r#"{"bytes":0,"command":"pull","count":0,"dir":"/tmp/p11-inbox","failed":0,"files":[],"ok":true,"peer":{"alias":"zapsend","ip":"127.0.0.1","port":53401,"fingerprint":"ab12"},"transferred":0}"#;
        let result = parse_pull_body(empty).unwrap();
        assert!(result.files.is_empty());
        assert_eq!(result.total_bytes, 0);
        assert_eq!(result.failed, 0);
        assert!(parse_pull_body("bukan json").is_err());
    }

    #[test]
    fn list_dir_files_skips_dirs_dotfiles_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"hi").unwrap();
        std::fs::write(dir.path().join("b.bin"), b"0123456789").unwrap();
        std::fs::write(dir.path().join(".hidden"), b"x").unwrap();
        std::fs::create_dir(dir.path().join(".zapsend-parts")).unwrap();
        std::fs::create_dir(dir.path().join("subdir")).unwrap();
        let files = list_dir_files(dir.path());
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "a.txt");
        assert_eq!(files[0].size_bytes, 2);
        assert_eq!(files[1].name, "b.bin");
        assert_eq!(files[1].size_bytes, 10);
        // A missing directory is an empty listing, not an error.
        assert!(list_dir_files(&dir.path().join("belum-ada")).is_empty());
    }

    /// A fake CLI that writes 200 KiB to stdout and exits 0. More
    /// than the 64 KiB pipe buffer: the old spawn-wait-then-read
    /// order blocked the child on a full pipe and reported a
    /// timeout instead of the output.
    fn fake_big_output_script(dir: &std::path::Path) -> std::path::PathBuf {
        let path = dir.join("fake-big");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport sys\nsys.stdout.write(\"x\" * 204800)\nsys.stdout.flush()\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn fake_client(bin: &std::path::Path, dir: &std::path::Path) -> ZapsendClient {
        ZapsendClient::new(ZapsendConfig {
            bin: bin.to_string_lossy().into_owned(),
            config_path: None,
            inbox_dir: dir.join("inbox"),
            outbox_dir: dir.join("outbox"),
            receive_port: 53317,
        })
    }

    #[tokio::test]
    async fn run_cli_returns_large_stdout_instead_of_timing_out() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_big_output_script(dir.path());
        let client = fake_client(&bin, dir.path());
        let (stdout, stderr, success) = client.run_cli(&["hosts"], 5).await.unwrap();
        assert!(success);
        assert!(stderr.is_empty());
        assert_eq!(stdout.len(), 204800);
        assert!(stdout.bytes().all(|b| b == b'x'));
    }

    #[tokio::test]
    async fn probe_version_returns_version_despite_large_output() {
        // Valid version line first, then 200 KiB of junk: the probe
        // only reads the first line, but the child must still be
        // drained while it writes, or it blocks on a full pipe.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-version-big");
        std::fs::write(
            &path,
            "#!/usr/bin/env python3\nimport sys\nif \"--version\" in sys.argv:\n    sys.stdout.write(\"zapsend 0.1.0\\n\" + \"x\" * 204800)\n    sys.stdout.flush()\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let client = fake_client(&path, dir.path());
        assert_eq!(client.binary_version().await.as_deref(), Some("0.1.0"));
    }
}
