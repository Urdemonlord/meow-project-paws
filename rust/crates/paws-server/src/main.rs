//! Axum server for Paws, Phase 05.
//!
//! Serves the static Leptos build in `dist/` (produced by
//! `trunk build`), a `/api/health` endpoint, and the Phase 05
//! backend: SQLite persistence, password-session auth, and SSE.
//!
//! ## Persistence
//!
//! The workspace store is SQLite by default (`PAWS_DB_PATH`,
//! default `./data/paws.db`), through `SqliteStore`, which
//! implements the same `WorkspaceStore` trait as the in-browser
//! `MemoryStore`. `PAWS_STORE=memory` keeps the workspace in
//! memory instead (tests and dev only); auth still uses the SQLite
//! file either way. The browser owns the live store and syncs whole
//! snapshots over `GET` / `POST /api/state`; the server persists
//! each push and broadcasts the diff as SSE events. Two clients
//! pushing at once resolve last-writer-wins on the snapshot; there
//! is no per-field merge in this phase.
//!
//! ## Auth
//!
//! Password sessions, Argon2id, signed HttpOnly cookie (see
//! `auth.rs`). First run: `POST /api/setup` sets the founder
//! password (founder: Arya); after the first user exists the route
//! answers 409. `POST /api/login` and `/api/logout` manage the
//! session. Reads and mutations under `/api/state` and the SSE
//! stream require a valid session; `/api/health` and
//! `/api/setup/status` stay open. There are no roles yet: any
//! logged-in session is the founder, and the Founder-only
//! permission toggles from Phase 04 are still not enforced beyond
//! "logged in as founder".
//!
//! ## Realtime
//!
//! `GET /api/events` is a Server-Sent Events stream (one-way).
//! Event kinds are documented in `events.rs`; the client
//! re-fetches `/api/state` on any event and never patches its own
//! state from a payload. No WebSocket yet.

mod a2a;
mod a2a_client;
mod agent21;
mod agent22;
mod agent_sandbox;
mod auth;
mod child_env;
mod events;
mod external_agent;
mod hermes;
mod iris;
mod oauth;
mod rate_limit;
mod sebarin;
mod telegram;
mod user_ai;
mod worktree;
mod zapsend;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Instant};

use auth::{
    clear_cookie_header, count_users, create_session, create_user, delete_session, find_user,
    hash_password, load_or_create_secret, set_cookie_header, token_from_headers, user_role,
    validate_token,
    verify_cookie, verify_password,
};
use axum::{
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use events::{diff_snapshots, StoreEvent};
use futures_util::StreamExt;
use hermes::{
    hermes_chat_prompt, hermes_chat_system_prompt, hermes_system_prompt, hermes_task_prompt,
    HermesClient,
};
use iris::{parse_list_body, IrisClient};
use paws_core::phase23::{ai_provider_for, AiAccountStatus, AiProvider};
use paws_core::phase24::{
    build_auth_url, generate_pkce, new_flow_id, parse_callback_url, supports_oauth, AuthType,
    OAuthMethod,
};
use paws_core::{
    parse_hermes_task_answer, today_from_unix, ApprovalMode, ChatAction, ChatIntentRecord,
    ChatProcessOutcome, ClaimError, EmailMessage, ExternalAgentId, MemoryStore, ProgressCard,
    PulledFile, ReportError, ReportOutcome, RunnerApprovalRequest, RunnerId, RunnerProgressError,
    RunnerStatus, Snapshot, SocialPostStatus, TransferDirection, TransferStatus, WorkspaceStore,
    SNAPSHOT_VERSION,
};
use paws_sqlite::SqliteStore;
use rate_limit::{client_ip, KeyRateLimiter, RateLimiter};
use sebarin::{first_target_error, read_back_status, SebarinClient};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::sqlite::SqlitePool;
use telegram::{next_offset, ProcessOutcome, TelegramClient, BOT_USERNAME};
use tokio::sync::{broadcast, Mutex};
use zapsend::ZapsendClient;

/// The workspace store behind the sync endpoints. SQLite is the
/// default; Memory is the test/dev switch.
enum ServerStore {
    Sqlite(SqliteStore),
    Memory(MemoryStore),
}

impl ServerStore {
    fn snapshot(&self) -> Snapshot {
        match self {
            ServerStore::Sqlite(s) => s.snapshot(),
            ServerStore::Memory(s) => s.snapshot(),
        }
    }

    /// Phase 16: run a closure against the inner store, so A2A
    /// handlers and watchers can use the `WorkspaceStore` trait
    /// without caring which backend is live.
    fn with_store<R>(&mut self, f: impl FnOnce(&mut dyn WorkspaceStore) -> R) -> R {
        match self {
            ServerStore::Sqlite(s) => f(s),
            ServerStore::Memory(s) => f(s),
        }
    }

    /// Phase 14.1: merge the server-created collections before
    /// replacing (see `Snapshot::merge_server_created`): a tab
    /// that loaded before the chat watcher / a runner wrote a
    /// record must not delete that record with its next push.
    /// The version gate lives in `post_state`, not here: this
    /// merge is the second line of defence for same-version
    /// stale pushes too.
    ///
    /// Phase 20: the merge runs EXACTLY once per replace. It
    /// used to run here AND inside `SqliteStore::replace_snapshot`,
    /// and the second pass undid the Phase 20 re-enable reset:
    /// the first pass resets failure_count 10 to 0, and the
    /// second pass read 0 < 10 as a stale push and forced the
    /// routine off again. The SQLite path merges inside
    /// `replace_snapshot`; the Memory path merges here.
    fn replace(&mut self, snap: Snapshot) {
        match self {
            ServerStore::Sqlite(s) => s.replace_snapshot(snap),
            ServerStore::Memory(s) => {
                let merged = Snapshot::merge_server_created(&s.snapshot(), snap);
                *s = MemoryStore::from_snapshot(merged);
            }
        }
    }

    /// Phase 06: record an IRIS inbox listing. Returns the ids
    /// that were new (each becomes a `NewMail` notification inside
    /// the store, and a `mail.received` SSE event from the
    /// watcher). Metadata only; see `EmailMessage`.
    fn record_emails(&mut self, mailbox_id: &str, messages: Vec<EmailMessage>) -> Vec<String> {
        match self {
            ServerStore::Sqlite(s) => s.record_emails(mailbox_id, messages),
            ServerStore::Memory(s) => s.record_emails(mailbox_id, messages),
        }
    }

    /// Phase 07: record a Sebarin create (server watcher only).
    /// Returns `false` when the draft is not `Approved`.
    fn record_sebarin_created(
        &mut self,
        draft_id: &str,
        sebarin_post_id: &str,
        scheduled_at: &str,
    ) -> bool {
        match self {
            ServerStore::Sqlite(s) => {
                s.record_sebarin_created(draft_id, sebarin_post_id, scheduled_at)
            }
            ServerStore::Memory(s) => {
                s.record_sebarin_created(draft_id, sebarin_post_id, scheduled_at)
            }
        }
    }

    /// Phase 07: record a Sebarin status read back (server
    /// watcher only). Returns `false` when the draft is not
    /// `Scheduled` or the status is not a terminal Sebarin
    /// outcome.
    fn record_sebarin_status(
        &mut self,
        draft_id: &str,
        status: SocialPostStatus,
        error: Option<String>,
    ) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_sebarin_status(draft_id, status, error),
            ServerStore::Memory(s) => s.record_sebarin_status(draft_id, status, error),
        }
    }

    /// Phase 08: record a successful Zapsend CLI send (server
    /// watcher only). Returns `false` when the transfer is not
    /// `Approved`.
    fn record_zapsend_sent(&mut self, transfer_id: &str, bytes: u64) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_zapsend_sent(transfer_id, bytes),
            ServerStore::Memory(s) => s.record_zapsend_sent(transfer_id, bytes),
        }
    }

    /// Phase 08: record a failed Zapsend CLI send (server watcher
    /// only). Returns `false` when the transfer is not `Approved`.
    fn record_zapsend_failed(&mut self, transfer_id: &str, error: String) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_zapsend_failed(transfer_id, error),
            ServerStore::Memory(s) => s.record_zapsend_failed(transfer_id, error),
        }
    }

    /// Phase 11: record a finished Zapsend CLI pull (server
    /// watcher only). Returns `false` when the transfer is not
    /// an `Approved` pull draft or no file arrived.
    fn record_zapsend_pulled(&mut self, transfer_id: &str, files: Vec<PulledFile>) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_zapsend_pulled(transfer_id, files),
            ServerStore::Memory(s) => s.record_zapsend_pulled(transfer_id, files),
        }
    }

    /// Phase 11: record a failed Zapsend CLI pull (server watcher
    /// only). Returns `false` when the transfer is not an
    /// `Approved` pull draft.
    fn record_zapsend_pull_failed(&mut self, transfer_id: &str, error: String) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_zapsend_pull_failed(transfer_id, error),
            ServerStore::Memory(s) => s.record_zapsend_pull_failed(transfer_id, error),
        }
    }

    /// Phase 12: handle one Telegram update against the store
    /// (server watcher only). Maps the chat to its persistent
    /// room and records the message, or refuses a chat that is
    /// not on the allowlist. See `telegram.rs`.
    fn process_telegram_update(
        &mut self,
        client: &TelegramClient,
        update: &telegram::TelegramUpdate,
    ) -> ProcessOutcome {
        match self {
            ServerStore::Sqlite(s) => client.process_update(s, update),
            ServerStore::Memory(s) => client.process_update(s, update),
        }
    }

    /// Phase 13: claim one queue item for one runner (Runner API
    /// + Hermes watcher). Atomic inside the store: the check and
    /// the flip happen in one `&mut self` call under the server
    /// lock, so two runners can never both win.
    fn runner_claim(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> Result<paws_core::ClaimReceipt, ClaimError> {
        match self {
            ServerStore::Sqlite(s) => s.claim_queue_item(queue_id, runner, now, lease_secs),
            ServerStore::Memory(s) => s.claim_queue_item(queue_id, runner, now, lease_secs),
        }
    }

    /// Phase 13: report a claimed run's outcome (Runner API +
    /// Hermes watcher). Writes the room message, flips the task,
    /// closes the progress card, finishes the run, releases the
    /// claim; a `needs_approval` request becomes a Pending
    /// Persetujuan item instead of executing anything.
    fn runner_report(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError> {
        match self {
            ServerStore::Sqlite(s) => s.report_runner_result(
                queue_id,
                runner,
                outcome,
                summary,
                detail,
                needs_approval,
                now,
            ),
            ServerStore::Memory(s) => s.report_runner_result(
                queue_id,
                runner,
                outcome,
                summary,
                detail,
                needs_approval,
                now,
            ),
        }
    }

    /// Phase 13: advance the claiming runner's progress card one
    /// step (Runner API). Only the claiming runner may move it.
    fn runner_progress(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        step_label: &str,
        now: u64,
    ) -> Result<ProgressCard, RunnerProgressError> {
        match self {
            ServerStore::Sqlite(s) => s.runner_progress(queue_id, runner, step_label, now),
            ServerStore::Memory(s) => s.runner_progress(queue_id, runner, step_label, now),
        }
    }

    /// Phase 13: renew a live claim's lease (Hermes watcher,
    /// every tick while its run is in flight).
    fn runner_touch(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.touch_runner_claim(queue_id, runner, now, lease_secs),
            ServerStore::Memory(s) => s.touch_runner_claim(queue_id, runner, now, lease_secs),
        }
    }

    /// Phase 13: record a runner heartbeat (Runner API).
    fn runner_heartbeat(&mut self, runner: RunnerId, status: RunnerStatus, now: u64) {
        match self {
            ServerStore::Sqlite(s) => s.runner_heartbeat(runner, status, now),
            ServerStore::Memory(s) => s.runner_heartbeat(runner, status, now),
        }
    }

    /// Phase 13: drop expired claims (Runner API reads + Hermes
    /// watcher tick). Returns the requeued queue ids.
    fn runner_reap(&mut self, now: u64) -> Vec<String> {
        match self {
            ServerStore::Sqlite(s) => s.reap_expired_claims(now),
            ServerStore::Memory(s) => s.reap_expired_claims(now),
        }
    }

    /// Phase 14: process one Room chat message (chat watcher
    /// only). At most once per message id (dedupe record in the
    /// store); agent messages and non-Arya senders are Ignored.
    fn process_chat_message(
        &mut self,
        message_id: &str,
        today: (i32, u32, u32),
        hermes_available: bool,
    ) -> ChatProcessOutcome {
        match self {
            ServerStore::Sqlite(s) => s.process_chat_message(message_id, today, hermes_available),
            ServerStore::Memory(s) => s.process_chat_message(message_id, today, hermes_available),
        }
    }

    /// Phase 19: initialise due times for enabled routines
    /// that never had one (routine watcher only). Returns the
    /// ids that were initialised.
    fn init_routine_dues(&mut self, now: u64) -> Vec<String> {
        match self {
            ServerStore::Sqlite(s) => s.init_routine_dues(now),
            ServerStore::Memory(s) => s.init_routine_dues(now),
        }
    }

    /// Phase 19: execute one routine, if it is due (routine
    /// watcher only). Guardrails, policy gateway, then the
    /// normal delegation path, in one lock hold.
    fn execute_routine(&mut self, id: &str, now: u64) -> paws_core::RoutineRunOutcome {
        match self {
            ServerStore::Sqlite(s) => s.execute_routine(id, now),
            ServerStore::Memory(s) => s.execute_routine(id, now),
        }
    }

    /// Phase 19: record one routine failure from the Routines
    /// page dev control (see `routine_failure`); the server
    /// applies it, so the snapshot merge cannot discard it.
    fn record_routine_failure(&mut self, id: &str, reason: &str) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_routine_failure(id, reason),
            ServerStore::Memory(s) => s.record_routine_failure(id, reason),
        }
    }

    /// Phase 19: record one routine success from the Routines
    /// page dev control (see `routine_success`).
    fn record_routine_success(&mut self, id: &str) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.record_routine_success(id),
            ServerStore::Memory(s) => s.record_routine_success(id),
        }
    }

    /// Phase 20 (D3): add a Policy rule through the form
    /// (see `policy_rule_create`). Validated in core; the
    /// change is written to the audit log by the same call.
    fn add_policy_rule_full(
        &mut self,
        name: &str,
        tool: &str,
        intent: Option<String>,
        agent: Option<String>,
        initiator: Option<paws_core::InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
        effect: paws_core::PolicyEffect,
    ) -> Result<String, String> {
        match self {
            ServerStore::Sqlite(s) => s.add_policy_rule_full(
                name, tool, intent, agent, initiator, pattern, project, effect,
            ),
            ServerStore::Memory(s) => s.add_policy_rule_full(
                name, tool, intent, agent, initiator, pattern, project, effect,
            ),
        }
    }

    /// Phase 20 (D3): replace a rule's editable fields
    /// (see `policy_rule_update`). `always_allow` is never
    /// edited here; it is preserved from the stored rule.
    fn update_policy_rule(
        &mut self,
        id: &str,
        name: &str,
        tool: &str,
        intent: Option<String>,
        agent: Option<String>,
        initiator: Option<paws_core::InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
        effect: paws_core::PolicyEffect,
    ) -> Result<(), String> {
        match self {
            ServerStore::Sqlite(s) => s.update_policy_rule(
                id, name, tool, intent, agent, initiator, pattern, project, effect,
            ),
            ServerStore::Memory(s) => s.update_policy_rule(
                id, name, tool, intent, agent, initiator, pattern, project, effect,
            ),
        }
    }

    /// Phase 20 (D3): delete a Policy rule (see
    /// `policy_rule_delete`). Returns false for an unknown id.
    fn delete_policy_rule(&mut self, id: &str) -> bool {
        match self {
            ServerStore::Sqlite(s) => s.delete_policy_rule(id),
            ServerStore::Memory(s) => s.delete_policy_rule(id),
        }
    }

    /// Phase 14: resolve a `PendingHermes` chat intent with
    /// Hermes's answer (chat watcher only). Returns the reply
    /// message id, or `None` when there is no pending intent.
    fn resolve_chat_with_hermes(
        &mut self,
        message_id: &str,
        reply_text: &str,
        sender: &str,
    ) -> Option<String> {
        match self {
            ServerStore::Sqlite(s) => s.resolve_chat_with_hermes(message_id, reply_text, sender),
            ServerStore::Memory(s) => s.resolve_chat_with_hermes(message_id, reply_text, sender),
        }
    }

    /// Phase 14: Hermes answered a pending chat message with a
    /// `TASK: <judul>` line (chat watcher only). Creates the task
    /// and posts the Meow reply. Returns (task, queue, reply)
    /// ids, or `None` when there is no pending intent.
    fn apply_hermes_task(
        &mut self,
        message_id: &str,
        title: &str,
        today: (i32, u32, u32),
    ) -> Option<(String, Option<String>, String)> {
        match self {
            ServerStore::Sqlite(s) => s.apply_hermes_task(message_id, title, today),
            ServerStore::Memory(s) => s.apply_hermes_task(message_id, title, today),
        }
    }

    /// Phase 08: record files the inbox watcher found (server
    /// watcher only). Returns the ids that were new.
    fn record_received_files(&mut self, files: Vec<(String, u64)>) -> Vec<String> {
        match self {
            ServerStore::Sqlite(s) => s.record_received_files(files),
            ServerStore::Memory(s) => s.record_received_files(files),
        }
    }

    /// Phase 09: record one received file with its transfer manifest
    /// (owner, recipients, size, SHA-256). The SHA-256 is computed
    /// from the file bytes by the watcher, and a mismatch with the
    /// manifest fails the transfer inside the store.
    fn record_received_file_with_manifest(
        &mut self,
        file_name: &str,
        size_bytes: u64,
        sha256: &str,
        owner: &str,
        recipients: Vec<String>,
    ) -> String {
        match self {
            ServerStore::Sqlite(s) => s.record_received_file_with_manifest(
                file_name, size_bytes, sha256, owner, recipients,
            ),
            ServerStore::Memory(s) => s.record_received_file_with_manifest(
                file_name, size_bytes, sha256, owner, recipients,
            ),
        }
    }
}

/// Phase 13: the one Hermes executor run currently in flight.
/// The watcher holds at most one: Hermes runs are slow, so a
/// second run never starts while one is going. `abort` cancels
/// the spawned run task when it passes the max run time.
struct HermesFlight {
    queue_id: String,
    started_at: u64,
    abort: tokio::task::AbortHandle,
}

#[derive(Clone)]
struct AppState {
    store: Arc<Mutex<ServerStore>>,
    /// Auth tables live in this pool (migration 009).
    pool: SqlitePool,
    events: broadcast::Sender<StoreEvent>,
    secret: Arc<Vec<u8>>,
    /// P1 A8: failed-auth rate limiters, one bucket per IP for
    /// `/api/login` and one for `/api/setup`, kept separate so
    /// hammering setup (which answers 409 once the founder exists)
    /// can never lock out real logins. See `rate_limit.rs`.
    login_limiter: Arc<Mutex<RateLimiter>>,
    setup_limiter: Arc<Mutex<RateLimiter>>,
    /// Phase 31: failed-auth rate limiter for external-agent
    /// tokens, one bucket per token hash (see
    /// `external_agent::resolve_runner_caller`). Kept separate
    /// from the login/setup limiters so guessing an agent token
    /// can never lock out Arya's login, and vice versa.
    agent_token_limiter: Arc<Mutex<KeyRateLimiter>>,
    /// Phase 23: key that encrypts per-user AI account keys
    /// (`user_ai_accounts.credential_enc`). `None` when neither
    /// `PAWS_AI_CREDENTIALS_KEY` nor the 0600 key file next to
    /// the DB is available: the account endpoints then answer
    /// 503, fail-closed, never plaintext storage.
    credentials_key: Option<Arc<Vec<u8>>>,
    /// Phase 24: one refresh mutex per (username, provider),
    /// so two turns racing a Codex refresh wait for the same
    /// result instead of firing two refreshes (a rotated
    /// refresh token reused revokes the whole OpenAI session).
    oauth_refresh_locks: oauth::OAuthRefreshLocks,
    /// Phase 24: mock OAuth base URL from
    /// `PAWS_OAUTH_MOCK_BASE_URL` (tests/verify only): when
    /// set, every provider endpoint is rewritten to this
    /// origin. `None` in production.
    oauth_mock_base: Option<String>,
    /// Phase 06: IRIS webmail client (env-configured, or
    /// unconfigured when the env vars are absent).
    iris: Arc<IrisClient>,
    /// Phase 07: Sebarin client (env-configured, or unconfigured
    /// when `SEBARIN_API_KEY` is absent).
    sebarin: Arc<SebarinClient>,
    /// Phase 08: Zapsend client (drives the `zapsend` CLI;
    /// "configured" means the binary answered `--version`).
    zapsend: Arc<ZapsendClient>,
    /// Phase 12: Telegram client (the Hermes bot
    /// `@aleistermbot`, shared, not a second bot; env-configured,
    /// or unconfigured when `PAWS_TELEGRAM_BOT_TOKEN` is absent).
    telegram: Arc<TelegramClient>,
    /// Phase 13: Hermes executor client (the Hermes agent server
    /// API, env-configured, or unconfigured when
    /// `PAWS_HERMES_API_KEY` is absent).
    hermes: Arc<HermesClient>,
    /// Phase 13: the Hermes executor on/off switch, flipped by
    /// the Settings Start/Stop button (Paws session, not the
    /// runner token). Default OFF: the executor never calls
    /// Hermes until Arya starts it, even when configured.
    hermes_enabled: Arc<Mutex<bool>>,
    /// Phase 13: the Hermes run in flight, if any (at most one).
    hermes_flight: Arc<Mutex<Option<HermesFlight>>>,
    /// Phase 14: a Hermes chat interpretation is in flight (at
    /// most one): the chat watcher never starts a second one
    /// while one is going, so ambiguous messages queue up
    /// behind it instead of fanning out.
    chat_hermes_busy: Arc<Mutex<bool>>,
    /// Phase 13: Runner API token from `PAWS_RUNNER_TOKEN`
    /// (`None` = the runner endpoints answer 503). The value is
    /// never logged or returned.
    runner_token: Option<String>,
    /// Phase 13: claim lease in seconds (`PAWS_RUNNER_LEASE_SECS`,
    /// default 900, min 5).
    runner_lease_secs: u64,
    /// Phase 16: A2A server token from `PAWS_A2A_TOKEN`
    /// (`None` = the A2A endpoints answer 503). The value is
    /// never logged or returned.
    a2a_token: Option<String>,
    /// Phase 16: the A2A server on/off switch, flipped by the
    /// Settings Start/Stop button (Paws session). Default OFF:
    /// the server never answers an A2A call until Arya starts
    /// it, even when configured. The client watcher is not
    /// gated by this toggle.
    a2a_enabled: Arc<Mutex<bool>>,
    /// Phase 16: blocking-send / stream cap in seconds
    /// (`PAWS_A2A_BLOCK_SECS`, default 300).
    a2a_block_secs: u64,
    /// Phase 16: client watcher poll interval in seconds
    /// (`PAWS_A2A_CLIENT_POLL_SECS`, default 10).
    a2a_client_poll_secs: u64,
    /// Phase 16: client watcher overall timeout in seconds
    /// (`PAWS_A2A_CLIENT_TIMEOUT_SECS`, default 900).
    a2a_client_timeout_secs: u64,
    /// Phase 16: the A2A client run in flight, if any (at most
    /// one, same guard as Hermes).
    a2a_flight: Arc<Mutex<Option<a2a_client::A2aFlight>>>,
    /// Phase 16: the last A2A client error, for
    /// `GET /api/a2a/status` (`None` = no error / last run ok).
    a2a_last_error: Arc<Mutex<Option<String>>>,
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "service": "paws-server",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

/// The session username for a request, or `None` when there is no
/// valid signed session cookie.
async fn authed_user(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let cookie = token_from_headers(headers)?;
    let token = verify_cookie(&state.secret, &cookie)?;
    validate_token(&state.pool, &token).await
}

fn unauthorized() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "login dulu"})),
    )
}

/// Bug hunt 26 Dec 2026, tenant gate before a second user:
/// the workspace snapshot, threads, mail, social, transfers,
/// policy, and agent connections are one shared workspace with
/// no per-user owner fields yet. Until tenant isolation lands,
/// only the Founder role may reach them. A second account can
/// log in and manage its own AI accounts, but reads and writes
/// of the founder workspace answer 403 instead of leaking it.
/// No session passes through so handlers keep answering 401.
/// Runner and routine routes are gated too: the Hermes toggle
/// and the routine success/failure marks are session actions a
/// Member must not reach. A runner token request carries no
/// session, so it passes the gate and the handler checks the
/// token itself.
fn founder_gate_rejects(path: &str, session_role: Option<&str>) -> bool {
    const GATED: &[&str] = &[
        "/api/state",
        "/api/events",
        "/api/chat/",
        "/api/policy/",
        "/api/agents/",
        "/api/threads",
        "/api/mail/",
        "/api/social/",
        "/api/zapsend/",
        "/api/telegram/",
        "/api/approvals/",
        "/api/a2a/",
        "/api/external-agents",
        "/api/runner/",
        "/api/routines/",
    ];
    GATED.iter().any(|prefix| path.starts_with(prefix))
        && matches!(session_role, Some(role) if role != "Founder")
}

async fn founder_gate(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = request.uri().path().to_string();
    // A session whose role row is missing counts as non-Founder:
    // map it to a sentinel so the pure check still rejects. No
    // session at all (runner token) passes through.
    let session_role = match authed_user(&state, request.headers()).await {
        Some(username) => Some(user_role(&state.pool, &username).await.unwrap_or_default()),
        None => None,
    };
    let session_role = session_role.as_deref();
    if founder_gate_rejects(&path, session_role) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "workspace ini khusus founder sampai isolasi tenant selesai"})),
        )
            .into_response();
    }
    next.run(request).await
}

#[derive(Deserialize)]
struct ApprovalDecision {
    approved: bool,
}

/// Approval decisions are server actions, not snapshot edits:
/// the merge drops a pushed status flip, this endpoint is the
/// only way Pending becomes Approved or Rejected.
async fn decide_approval_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<ApprovalDecision>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let done = tokio::task::spawn_blocking(move || {
        store
            .blocking_lock()
            .with_store(|s| s.decide_approval(&id, body.approved))
    })
    .await
    .unwrap_or(false);
    if done {
        Ok(Json(json!({"ok": true})))
    } else {
        Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "approval tidak pending atau tidak ditemukan"})),
        ))
    }
}

async fn undo_approval_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let done = tokio::task::spawn_blocking(move || {
        store.blocking_lock().with_store(|s| s.undo_approval(&id))
    })
    .await
    .unwrap_or(false);
    if done {
        Ok(Json(json!({"ok": true})))
    } else {
        Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "approval tidak bisa diurungkan"})),
        ))
    }
}

#[derive(Serialize)]
struct SetupStatus {
    needs_setup: bool,
}

async fn setup_status(State(state): State<AppState>) -> Json<SetupStatus> {
    let needs_setup = count_users(&state.pool).await.unwrap_or(0) == 0;
    Json(SetupStatus { needs_setup })
}

#[derive(Deserialize)]
struct SetupBody {
    password: String,
    #[serde(default)]
    username: Option<String>,
}

async fn setup(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SetupBody>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let ip = client_ip(&headers, peer);
    let now = Instant::now();
    if let Err(retry_after) = state.setup_limiter.lock().await.check(ip, now) {
        return Ok(too_many_attempts(retry_after));
    }
    if count_users(&state.pool).await.unwrap_or(0) > 0 {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "setup sudah selesai, founder sudah ada"})),
        ));
    }
    if body.password.len() < 8 {
        state.setup_limiter.lock().await.record_failure(ip, now);
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "kata sandi minimal 8 karakter"})),
        ));
    }
    let username = body.username.unwrap_or_else(|| "Arya".to_string());
    let hash = hash_password(&body.password).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal mengacak kata sandi"})),
        )
    })?;
    create_user(&state.pool, &username, &hash, "Founder")
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membuat akun founder"})),
            )
        })?;
    let token = create_session(&state.pool, &username).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membuat sesi"})),
        )
    })?;
    state.setup_limiter.lock().await.record_success(ip);
    let mut response = Json(json!({"ok": true, "username": username})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, set_cookie_header(&state.secret, &token));
    Ok(response)
}

#[derive(Deserialize)]
struct LoginBody {
    username: String,
    password: String,
}

/// 429 for a rate-limited auth attempt: the same generic shape as
/// the other auth errors, plus `Retry-After` so the client knows how
/// long the backoff lasts. Never names the account.
fn too_many_attempts(retry_after: u64) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({"error": "Terlalu banyak percobaan, coba lagi nanti"})),
    )
        .into_response();
    response.headers_mut().insert(
        header::RETRY_AFTER,
        HeaderValue::from_str(&retry_after.to_string()).expect("retry-after"),
    );
    response
}

async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let ip = client_ip(&headers, peer);
    let now = Instant::now();
    if let Err(retry_after) = state.login_limiter.lock().await.check(ip, now) {
        return Ok(too_many_attempts(retry_after));
    }
    // One generic error for an unknown user and a wrong password.
    let invalid = || {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Nama atau kata sandi salah"})),
        )
    };
    let Some((username, hash)) = find_user(&state.pool, &body.username).await.ok().flatten() else {
        state.login_limiter.lock().await.record_failure(ip, now);
        return Err(invalid());
    };
    if !verify_password(&hash, &body.password) {
        state.login_limiter.lock().await.record_failure(ip, now);
        return Err(invalid());
    }
    state.login_limiter.lock().await.record_success(ip);
    let token = create_session(&state.pool, &username).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membuat sesi"})),
        )
    })?;
    let mut response = Json(json!({"ok": true, "username": username})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, set_cookie_header(&state.secret, &token));
    Ok(response)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(cookie) = token_from_headers(&headers) {
        if let Some(token) = verify_cookie(&state.secret, &cookie) {
            let _ = delete_session(&state.pool, &token).await;
        }
    }
    let mut response = Json(json!({"ok": true})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_cookie_header());
    response
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Json<serde_json::Value> {
    match authed_user(&state, &headers).await {
        Some(username) => Json(json!({"logged_in": true, "username": username})),
        None => Json(json!({"logged_in": false})),
    }
}

async fn get_state(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let snap = tokio::task::spawn_blocking(move || store.blocking_lock().snapshot())
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membaca workspace"})),
            )
        })?;
    Ok(Json(snap))
}

async fn post_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(snap): Json<Snapshot>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    // Phase 14.1: refuse a push from a build older than the
    // server's snapshot version (a build that predates the field
    // sends 0). Such a build does not know about the
    // server-created collections (Phase 14 `chat_intents` and
    // the runner collections), so its whole-snapshot replace
    // would silently delete the dedupe records the chat watcher
    // just wrote and the watcher would answer the same message
    // again on the next tick (the live 22x reply loop). The
    // client answers a 409 by showing the wajib-reload banner
    // and stopping its pushes; nothing is written. Same-version
    // stale pushes are handled one layer down, by the merge in
    // `ServerStore::replace`.
    if snap.snapshot_version < SNAPSHOT_VERSION {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "snapshot kedaluwarsa: tab ini memakai build Paws yang lebih lama dari server, muat ulang halaman sebelum mengirim lagi",
                "stale_snapshot": true,
                "server_version": SNAPSHOT_VERSION,
                "client_version": snap.snapshot_version,
            })),
        ));
    }
    let store = state.store.clone();
    let (old, new) = tokio::task::spawn_blocking(move || {
        let mut guard = store.blocking_lock();
        let old = guard.snapshot();
        guard.replace(snap);
        let new = guard.snapshot();
        (old, new)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal menyimpan workspace"})),
        )
    })?;
    let events = diff_snapshots(&old, &new);
    for event in &events {
        match state.events.send(event.clone()) {
            Ok(receivers) => {
                tracing::info!("SSE broadcast {} to {} receivers", event.kind, receivers)
            }
            Err(_) => tracing::info!("SSE broadcast {}: no receivers", event.kind),
        }
    }
    Ok(Json(
        json!({"ok": true, "events": events, "snapshot_version": SNAPSHOT_VERSION}),
    ))
}

async fn sse_events(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<
    Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>>,
    (StatusCode, Json<serde_json::Value>),
> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let rx = state.events.subscribe();
    tracing::info!(
        "SSE client connected (receivers: {})",
        state.events.receiver_count()
    );
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|msg| async move {
        match msg {
            Ok(event) => {
                let data = serde_json::to_string(&event).unwrap_or_default();
                Some(Ok(Event::default().event(&event.kind).data(data)))
            }
            Err(_) => None,
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15))))
}

/// Phase 06: IRIS mail endpoints. All require a Paws session,
/// like `/api/state`. When IRIS is not configured the answer is
/// 503 with a plain message naming the missing env vars; the
/// mailbox password is never accepted, logged, or returned here
/// (it comes from the server env only).
fn mail_unconfigured() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(
            json!({"error": "IRIS belum dikonfigurasi: atur IRIS_MAILBOX_ID, IRIS_EMAIL, dan IRIS_MAILBOX_PASSWORD di env server, lalu restart"}),
        ),
    )
}

fn mail_gateway(error: String) -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::BAD_GATEWAY, Json(json!({"error": error})))
}

async fn mail_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<iris::IrisStatus>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    Ok(Json(state.iris.status().await))
}

#[derive(Deserialize)]
struct MailListQuery {
    folder: Option<String>,
    limit: Option<u32>,
}

/// IRIS folder roles the list endpoint accepts. Anything else is
/// a 400 here, before IRIS sees it.
const MAIL_FOLDERS: [&str; 4] = ["inbox", "sent", "drafts", "trash"];

async fn mail_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<MailListQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.iris.configured() {
        return Err(mail_unconfigured());
    }
    let folder = query.folder.unwrap_or_else(|| "inbox".to_string());
    if !MAIL_FOLDERS.contains(&folder.as_str()) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "folder harus salah satu dari: inbox, sent, drafts, trash"})),
        ));
    }
    let limit = query.limit.unwrap_or(25).clamp(1, 50);
    match state.iris.list_messages(&folder, limit).await {
        Ok(value) => Ok(Json(value)),
        Err(e) => Err(mail_gateway(e)),
    }
}

fn valid_iris_message_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

async fn mail_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(message_id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.iris.configured() {
        return Err(mail_unconfigured());
    }
    if !valid_iris_message_id(&message_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "id pesan tidak valid"})),
        ));
    }
    match state.iris.get_message(&message_id).await {
        Ok(value) => Ok(Json(value)),
        Err(e) => Err(mail_gateway(e)),
    }
}

#[derive(Deserialize)]
struct MailSendBody {
    to: Vec<String>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    text: String,
}

async fn mail_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MailSendBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.iris.configured() {
        return Err(mail_unconfigured());
    }
    let to: Vec<String> = body
        .to
        .iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    if to.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "tujuan (to) wajib diisi"})),
        ));
    }
    // IRIS validates addresses, subject length, and body size
    // itself; Paws only refuses the empty cases here.
    match state.iris.send(to, body.subject, body.text).await {
        Ok(value) => Ok(Json(value)),
        Err(e) => Err(mail_gateway(e)),
    }
}

#[derive(Deserialize)]
struct MailSeenBody {
    seen: bool,
}

async fn mail_seen(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(message_id): axum::extract::Path<String>,
    Json(body): Json<MailSeenBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.iris.configured() {
        return Err(mail_unconfigured());
    }
    if !valid_iris_message_id(&message_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "id pesan tidak valid"})),
        ));
    }
    match state.iris.set_seen(&message_id, body.seen).await {
        Ok(()) => Ok(Json(json!({"ok": true}))),
        Err(e) => Err(mail_gateway(e)),
    }
}

/// Phase 07: Sebarin endpoints. All require a Paws session, like
/// `/api/state`. When Sebarin is not configured the answer is 503
/// with a plain message naming the missing env var; the API key is
/// never accepted, logged, or returned here (it comes from the
/// server env only). The browser never creates a Sebarin post
/// directly: drafts are created in the store, approved in
/// Persetujuan, and the server watcher creates them in Sebarin.
fn social_unconfigured() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(
            json!({"error": "Sebarin belum dikonfigurasi: atur SEBARIN_API_KEY di env server, lalu restart"}),
        ),
    )
}

fn social_gateway(error: String) -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::BAD_GATEWAY, Json(json!({"error": error})))
}

async fn social_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<sebarin::SebarinStatus>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    Ok(Json(state.sebarin.status().await))
}

async fn social_accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.sebarin.configured() {
        return Err(social_unconfigured());
    }
    match state.sebarin.accounts().await {
        Ok(accounts) => Ok(Json(json!({"accounts": accounts}))),
        Err(e) => Err(social_gateway(e.message())),
    }
}

async fn social_cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(draft_id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.sebarin.configured() {
        return Err(social_unconfigured());
    }
    // The draft must exist in the server store and already have a
    // Sebarin post id: cancel only makes sense for a post Sebarin
    // holds. A draft still in Paws is canceled locally instead
    // (`cancel_social_draft` in the store).
    let draft_id_for_lookup = draft_id.clone();
    let sebarin_post_id = {
        let store = state.store.clone();
        tokio::task::spawn_blocking(move || {
            store
                .blocking_lock()
                .snapshot()
                .social_posts
                .into_iter()
                .find(|p| p.id == draft_id_for_lookup)
                .and_then(|p| p.sebarin_post_id)
        })
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membaca workspace"})),
            )
        })?
    };
    let Some(sebarin_post_id) = sebarin_post_id else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(
                json!({"error": "draft ini belum dibuat di Sebarin, batalkan dari halaman Sosial"}),
            ),
        ));
    };
    match state.sebarin.cancel_post(&sebarin_post_id).await {
        Ok(()) => {
            let store = state.store.clone();
            let events = state.events.clone();
            let draft_id_for_record = draft_id.clone();
            let changed = tokio::task::spawn_blocking(move || {
                let mut guard = store.blocking_lock();
                guard.record_sebarin_status(&draft_id_for_record, SocialPostStatus::Canceled, None)
            })
            .await
            .unwrap_or(false);
            if changed {
                let _ = events.send(StoreEvent {
                    kind: "social.status".to_string(),
                    id: draft_id.clone(),
                    title: "Postingan dibatalkan".to_string(),
                });
                let _ = events.send(StoreEvent {
                    kind: "notification.created".to_string(),
                    id: draft_id.clone(),
                    title: "Postingan dibatalkan di Sebarin".to_string(),
                });
            }
            Ok(Json(json!({"ok": true, "status": "canceled"})))
        }
        Err(e) => Err(social_gateway(e.message())),
    }
}

/// Phase 08: Zapsend endpoints. All require a Paws session, like
/// `/api/state`. When the `zapsend` binary is missing the answer
/// is 503 naming `ZAPSEND_BIN`; the binary path is never accepted,
/// logged, or returned here (it comes from the server env only).
/// The browser never sends a file directly: drafts are created in
/// the store, approved in Persetujuan, and the server watcher
/// runs the CLI.
fn zapsend_unconfigured() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(
            json!({"error": "Zapsend belum dikonfigurasi: binary zapsend tidak ditemukan (atur ZAPSEND_BIN di env server, lalu restart)"}),
        ),
    )
}

fn zapsend_gateway(error: String) -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::BAD_GATEWAY, Json(json!({"error": error})))
}

async fn zapsend_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<zapsend::ZapsendStatus>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    Ok(Json(state.zapsend.status().await))
}

async fn zapsend_hosts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.zapsend.configured().await {
        return Err(zapsend_unconfigured());
    }
    match state.zapsend.hosts().await {
        Ok(hosts) => Ok(Json(json!({"hosts": hosts}))),
        Err(e) => Err(zapsend_gateway(e.message())),
    }
}

#[derive(Deserialize)]
struct ZapsendDiscoverBody {
    wait_secs: Option<u64>,
}

async fn zapsend_discover(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ZapsendDiscoverBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    if !state.zapsend.configured().await {
        return Err(zapsend_unconfigured());
    }
    match state.zapsend.discover(body.wait_secs.unwrap_or(5)).await {
        Ok(devices) => Ok(Json(json!({"devices": devices}))),
        Err(e) => Err(zapsend_gateway(e.message())),
    }
}

async fn zapsend_outbox(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    // No binary gate here on purpose: listing a directory needs
    // no CLI, so a draft can be created and approved while the
    // binary is still missing (like a Sebarin draft waiting for
    // its key). Only the send itself needs the binary.
    Ok(Json(json!({"files": state.zapsend.outbox_files()})))
}

async fn zapsend_inbox(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    // Same as the outbox: a plain directory listing, no CLI.
    Ok(Json(json!({"files": state.zapsend.inbox_files()})))
}

/// Phase 12: Telegram endpoint. Requires a Paws session, like
/// `/api/state`. The status makes no network call (the bot
/// username is the cached `getMe` result, `reachable` is the
/// last poll's outcome), so it answers honestly with a fake or
/// missing token instead of hanging or crashing. The token is
/// never accepted, logged, or returned here (it comes from the
/// server env only).
async fn telegram_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<telegram::TelegramStatus>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    Ok(Json(state.telegram.status().await))
}

/// Phase 13: Runner API (mus + Hermes). Auth is the runner token
/// (`PAWS_RUNNER_TOKEN`, `Authorization: Bearer <token>`) for
/// the mutating endpoints (claim / report / progress /
/// heartbeat): the runners are external processes, not browser
/// sessions. The two read endpoints (queue / status) accept
/// either a Paws session or the runner token, so the Settings
/// page (session) and the runners (token) read the same state.
/// The token is compared in constant time and never logged or
/// returned. Without `PAWS_RUNNER_TOKEN` every runner endpoint
/// answers 503: there is no runner access without a token.
fn runner_unconfigured() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(
            json!({"error": "Runner belum dikonfigurasi: atur PAWS_RUNNER_TOKEN di env server, lalu restart"}),
        ),
    )
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let auth = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    auth.strip_prefix("Bearer ").map(str::to_string)
}

fn valid_runner_token(state: &AppState, headers: &HeaderMap) -> bool {
    a2a::valid_bearer_token(&state.runner_token, headers)
}

async fn authed_or_runner(state: &AppState, headers: &HeaderMap) -> bool {
    if valid_runner_token(state, headers) {
        return true;
    }
    authed_user(state, headers).await.is_some()
}

fn broadcast(state: &AppState, kind: &str, id: &str, title: &str) {
    let _ = state.events.send(StoreEvent {
        kind: kind.to_string(),
        id: id.to_string(),
        title: title.to_string(),
    });
}

fn runner_error(
    status: StatusCode,
    code: &str,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(json!({"error": message, "code": code})))
}

async fn runner_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: resolve the caller first. An external agent
    // bypasses the `PAWS_RUNNER_TOKEN` 503 gate (its own token
    // is its auth); a bad agent token answers 401/429 here, and
    // a legacy caller falls through to the checks below,
    // unchanged.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    if external.is_none() {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !authed_or_runner(&state, &headers).await {
            return Err(unauthorized());
        }
    }
    let now = paws_core::now_unix();
    let store = state.store.clone();
    let (snap, requeued) = tokio::task::spawn_blocking(move || {
        let mut guard = store.blocking_lock();
        let requeued = guard.runner_reap(now);
        let snap = guard.snapshot();
        (snap, requeued)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca antrean"})),
        )
    })?;
    let items: Vec<serde_json::Value> = snap
        .queue_items
        .iter()
        .filter(|q| {
            matches!(
                q.status,
                paws_core::QueueStatus::Queued | paws_core::QueueStatus::Running
            )
        })
        // Phase 31: an external agent sees only its own items
        // in scope; everyone else sees the whole queue.
        .filter(|q| match &external {
            Some(agent) => {
                external_agent::queue_item_visible_to_external(&snap, q, agent)
            }
            None => true,
        })
        .map(|q| {
            let claim = snap.runner_claims.iter().find(|c| c.queue_id == q.id);
            let task = q
                .task_id
                .as_deref()
                .and_then(|t| snap.tasks.iter().find(|t2| t2.id == t));
            let project = task.and_then(|t| snap.projects.iter().find(|p| p.id == t.project_id));
            let room_id = task.and_then(|t| t.related_room.clone()).or_else(|| {
                task.and_then(|t| {
                    snap.rooms
                        .iter()
                        .find(|r| r.project_id == t.project_id)
                        .map(|r| r.id.clone())
                })
            });
            json!({
                "queue_id": q.id,
                "agent": q.agent,
                "title": q.title,
                "status": q.status.label(),
                "runner": q.runner.map(|r| r.label()),
                "task_id": q.task_id,
                "task_title": task.map(|t| t.title.clone()),
                "task_description": task.map(|t| t.description.clone()),
                "project_id": project.map(|p| p.id.clone()),
                "project_name": project.map(|p| p.name.clone()),
                "room_id": room_id,
                "claimed_by": claim.map(|c| c.runner.label()),
                "lease_until": claim.map(|c| c.lease_until),
            })
        })
        .collect();
    Ok(Json(json!({"items": items, "requeued": requeued})))
}

async fn runner_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: same resolve-first shape as `runner_queue`.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    if external.is_none() {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !authed_or_runner(&state, &headers).await {
            return Err(unauthorized());
        }
    }
    let now = paws_core::now_unix();
    let store = state.store.clone();
    let snap = tokio::task::spawn_blocking(move || store.blocking_lock().snapshot())
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membaca status runner"})),
            )
        })?;
    // Phase 31: an external agent sees only its own runner
    // state (same shape as a `runner_status_views` row), never
    // mus/Hermes or the Hermes executor config. The `External`
    // row is shared by every external agent, so its `last_task`
    // and `last_error` (written when any agent reports) would
    // leak other agents' task titles here: they are always null
    // for an external caller. No `runner_token_configured`
    // either: that flag is meaningless to a caller whose only
    // credential is its own agent token.
    if let Some(agent) = &external {
        let (display, last_seen, secs_ago) = match snap
            .runner_states
            .iter()
            .find(|s| s.runner == RunnerId::External)
        {
            None => ("never".to_string(), None, None),
            Some(s) => {
                let secs = now.saturating_sub(s.last_seen);
                let display = if secs > paws_core::RUNNER_OFFLINE_AFTER_SECS {
                    "offline".to_string()
                } else {
                    match s.status {
                        RunnerStatus::Active => "active".to_string(),
                        RunnerStatus::Idle => "idle".to_string(),
                    }
                };
                (display, Some(s.last_seen), Some(secs))
            }
        };
        return Ok(Json(json!({
            "runners": [{
                "runner": RunnerId::External.label(),
                "display": display,
                "last_seen": last_seen,
                "secs_ago": secs_ago,
                "last_task": None::<String>,
                "last_error": None::<String>,
            }],
            "agent": agent.name,
        })));
    }
    let views = {
        let store = MemoryStore::from_snapshot(snap);
        store.runner_status_views(now)
    };
    let hermes = state.hermes.status().await;
    let enabled = *state.hermes_enabled.lock().await;
    let flight = state.hermes_flight.lock().await;
    let flight_queue = flight.as_ref().map(|f| f.queue_id.clone());
    let runners: Vec<serde_json::Value> = views
        .iter()
        .map(|v| {
            json!({
                "runner": v.runner.label(),
                "display": v.display,
                "last_seen": v.last_seen,
                "secs_ago": v.secs_ago,
                "last_task": v.last_task,
                "last_error": v.last_error,
            })
        })
        .collect();
    Ok(Json(json!({
        "runners": runners,
        "runner_token_configured": true,
        "hermes": {
            "configured": hermes.configured,
            "enabled": enabled,
            "reachable": hermes.reachable,
            "model": hermes.model,
            "last_error": hermes.last_error,
            "flight_queue_id": flight_queue,
        },
    })))
}

#[derive(Deserialize)]
struct RunnerHeartbeatBody {
    runner: String,
    #[serde(default)]
    status: Option<String>,
}

async fn runner_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RunnerHeartbeatBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: an external agent bypasses the 503 gate and
    // heartbeats as `RunnerId::External`; the body's `runner`
    // field is ignored for it. Legacy callers keep the exact
    // existing behavior.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    let runner = if external.is_some() {
        RunnerId::External
    } else {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !valid_runner_token(&state, &headers) {
            return Err(unauthorized());
        }
        let Some(runner) = RunnerId::parse_runner_api(&body.runner) else {
            return Err(runner_error(
                StatusCode::BAD_REQUEST,
                "bad_runner",
                "runner harus \"mus\" atau \"hermes\"",
            ));
        };
        runner
    };
    let status = body
        .status
        .as_deref()
        .and_then(RunnerStatus::parse)
        .unwrap_or(RunnerStatus::Idle);
    let now = paws_core::now_unix();
    let store = state.store.clone();
    let _ = tokio::task::spawn_blocking(move || {
        store.blocking_lock().runner_heartbeat(runner, status, now)
    })
    .await;
    Ok(Json(
        json!({"ok": true, "runner": runner.label(), "status": status.label()}),
    ))
}

#[derive(Deserialize)]
struct RunnerClaimBody {
    queue_id: String,
    runner: String,
}

async fn runner_claim(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RunnerClaimBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: same resolve-first shape as `runner_heartbeat`.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    let runner = if external.is_some() {
        RunnerId::External
    } else {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !valid_runner_token(&state, &headers) {
            return Err(unauthorized());
        }
        let Some(runner) = RunnerId::parse_runner_api(&body.runner) else {
            return Err(runner_error(
                StatusCode::BAD_REQUEST,
                "bad_runner",
                "runner harus \"mus\" atau \"hermes\"",
            ));
        };
        runner
    };
    let now = paws_core::now_unix();
    let lease_secs = state.runner_lease_secs;
    let store = state.store.clone();
    let queue_id = body.queue_id.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let mut guard = store.blocking_lock();
        // Phase 31: an external agent may only claim its own
        // items. Anything else (missing, another agent's, or a
        // mus/Hermes item) answers NotFound, so the caller
        // cannot even confirm the item exists. The check and
        // the claim run under the same lock, so no race.
        if let Some(agent) = &external {
            let snap = guard.snapshot();
            let mine = snap
                .queue_items
                .iter()
                .find(|q| q.id == queue_id)
                .map(|q| {
                    q.runner == Some(RunnerId::External)
                        && q.remote_agent.as_deref() == Some(agent.id.as_str())
                })
                .unwrap_or(false);
            if !mine {
                return Err(ClaimError::NotFound);
            }
        }
        let outcome = guard.runner_claim(&queue_id, runner, now, lease_secs);
        // Phase 31: first successful claim flips the agent
        // Pending to Active. Never revives a revoked agent
        // (core: activation is Pending to Active only).
        if outcome.is_ok() {
            if let Some(agent) = &external {
                let id = agent.id.clone();
                guard.with_store(|s| {
                    s.activate_external_agent(&id);
                });
            }
        }
        outcome
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal claim antrean"})),
        )
    })?;
    match outcome {
        Ok(receipt) => {
            broadcast(&state, "runner.claimed", &receipt.queue_id, runner.label());
            broadcast(&state, "queue.updated", &receipt.queue_id, "");
            if receipt.progress_card_id.is_some() {
                broadcast(
                    &state,
                    "progress.updated",
                    receipt.progress_card_id.as_deref().unwrap_or(""),
                    "",
                );
            }
            Ok(Json(json!({
                "ok": true,
                "queue_id": receipt.queue_id,
                "runner": receipt.runner.label(),
                "lease_until": receipt.lease_until,
                "task_id": receipt.task_id,
                "room_id": receipt.room_id,
                "progress_card_id": receipt.progress_card_id,
            })))
        }
        Err(e) => Err(match e {
            ClaimError::NotFound => runner_error(StatusCode::NOT_FOUND, e.code(), &e.message()),
            ClaimError::NotQueued | ClaimError::AlreadyClaimed { .. } => {
                runner_error(StatusCode::CONFLICT, e.code(), &e.message())
            }
            ClaimError::WrongRunner { .. } => {
                runner_error(StatusCode::CONFLICT, e.code(), &e.message())
            }
        }),
    }
}

#[derive(Deserialize)]
struct RunnerApprovalBody {
    title: String,
    command: String,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
struct RunnerReportBody {
    queue_id: String,
    runner: String,
    outcome: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    needs_approval: Option<RunnerApprovalBody>,
}

async fn runner_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RunnerReportBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: same resolve-first shape as `runner_claim`.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    let runner = if external.is_some() {
        RunnerId::External
    } else {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !valid_runner_token(&state, &headers) {
            return Err(unauthorized());
        }
        let Some(runner) = RunnerId::parse_runner_api(&body.runner) else {
            return Err(runner_error(
                StatusCode::BAD_REQUEST,
                "bad_runner",
                "runner harus \"mus\" atau \"hermes\"",
            ));
        };
        runner
    };
    let Some(outcome) = ReportOutcome::parse(&body.outcome) else {
        return Err(runner_error(
            StatusCode::BAD_REQUEST,
            "bad_outcome",
            "outcome harus \"result\" atau \"failed\"",
        ));
    };
    if body.summary.trim().is_empty() {
        return Err(runner_error(
            StatusCode::BAD_REQUEST,
            "empty_summary",
            "summary wajib diisi: satu baris hasil kerja",
        ));
    }
    let needs_approval = body.needs_approval.map(|a| RunnerApprovalRequest {
        title: a.title,
        command: a.command,
        reason: a.reason,
    });
    let approval_created = needs_approval.is_some();
    let now = paws_core::now_unix();
    let store = state.store.clone();
    let queue_id = body.queue_id.clone();
    let outcome_result = tokio::task::spawn_blocking(move || {
        let mut guard = store.blocking_lock();
        // Phase 31: same ownership pre-check as `runner_claim`
        // (404 for another agent's item).
        if let Some(agent) = &external {
            let snap = guard.snapshot();
            let mine = snap
                .queue_items
                .iter()
                .find(|q| q.id == queue_id)
                .map(|q| {
                    q.runner == Some(RunnerId::External)
                        && q.remote_agent.as_deref() == Some(agent.id.as_str())
                })
                .unwrap_or(false);
            if !mine {
                return Err(ReportError::NotFound);
            }
            // Phase 31: the report is written under the agent's
            // name (room message, approval agent, activity
            // actor), never the shared "external" fallback.
            let name = agent.name.clone();
            return guard.with_store(|s| {
                s.report_runner_result_named(
                    &queue_id,
                    runner,
                    &name,
                    outcome,
                    &body.summary,
                    &body.detail,
                    needs_approval,
                    now,
                )
            });
        }
        guard.runner_report(
            &queue_id,
            runner,
            outcome,
            &body.summary,
            &body.detail,
            needs_approval,
            now,
        )
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal menyimpan laporan"})),
        )
    })?;
    match outcome_result {
        Ok(()) => {
            broadcast(&state, "runner.reported", &body.queue_id, runner.label());
            broadcast(&state, "message.sent", &body.queue_id, runner.label());
            broadcast(&state, "progress.updated", &body.queue_id, "");
            broadcast(&state, "queue.updated", &body.queue_id, "");
            broadcast(&state, "task.updated", &body.queue_id, "");
            if approval_created {
                // A new Pending approval exists: make every page
                // re-fetch, including Persetujuan.
                broadcast(&state, "state.changed", "", "");
            }
            Ok(Json(json!({"ok": true, "queue_id": body.queue_id})))
        }
        Err(e) => Err(match e {
            ReportError::NotFound => runner_error(StatusCode::NOT_FOUND, e.code(), &e.message()),
            ReportError::NotClaimed => runner_error(StatusCode::CONFLICT, e.code(), &e.message()),
            ReportError::WrongRunner { .. } => {
                runner_error(StatusCode::FORBIDDEN, e.code(), &e.message())
            }
            // Phase 31: a Deny rule (or the per-tool approval
            // flag) refused this agent's submission. 403, same
            // as a wrong-runner report: the caller must not be
            // able to tell the two apart.
            ReportError::PolicyRefused { .. } => {
                runner_error(StatusCode::FORBIDDEN, e.code(), &e.message())
            }
        }),
    }
}

#[derive(Deserialize)]
struct RunnerProgressBody {
    queue_id: String,
    runner: String,
    #[serde(default)]
    step: String,
}

async fn runner_progress(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RunnerProgressBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Phase 31: same resolve-first shape as `runner_claim`.
    let external = match external_agent::resolve_runner_caller(&state, &headers).await? {
        external_agent::RunnerCaller::External(agent) => Some(agent),
        external_agent::RunnerCaller::Legacy => None,
    };
    let runner = if external.is_some() {
        RunnerId::External
    } else {
        if state.runner_token.is_none() {
            return Err(runner_unconfigured());
        }
        if !valid_runner_token(&state, &headers) {
            return Err(unauthorized());
        }
        let Some(runner) = RunnerId::parse_runner_api(&body.runner) else {
            return Err(runner_error(
                StatusCode::BAD_REQUEST,
                "bad_runner",
                "runner harus \"mus\" atau \"hermes\"",
            ));
        };
        runner
    };
    let now = paws_core::now_unix();
    let store = state.store.clone();
    let queue_id = body.queue_id.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let mut guard = store.blocking_lock();
        // Phase 31: same ownership pre-check as `runner_claim`
        // (404 for another agent's item).
        if let Some(agent) = &external {
            let snap = guard.snapshot();
            let mine = snap
                .queue_items
                .iter()
                .find(|q| q.id == queue_id)
                .map(|q| {
                    q.runner == Some(RunnerId::External)
                        && q.remote_agent.as_deref() == Some(agent.id.as_str())
                })
                .unwrap_or(false);
            if !mine {
                return Err(RunnerProgressError::NotFound);
            }
        }
        guard.runner_progress(&queue_id, runner, &body.step, now)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal memperbarui progres"})),
        )
    })?;
    match outcome {
        Ok(card) => {
            broadcast(&state, "runner.progress", &body.queue_id, runner.label());
            broadcast(&state, "progress.updated", &card.id, &card.title);
            Ok(Json(json!({
                "ok": true,
                "queue_id": body.queue_id,
                "progress_card": card,
            })))
        }
        Err(e) => Err(match e {
            RunnerProgressError::NotFound => {
                runner_error(StatusCode::NOT_FOUND, e.code(), &e.message())
            }
            RunnerProgressError::NotClaimed => {
                runner_error(StatusCode::CONFLICT, e.code(), &e.message())
            }
            RunnerProgressError::WrongRunner { .. } => {
                runner_error(StatusCode::FORBIDDEN, e.code(), &e.message())
            }
            RunnerProgressError::NoCard => {
                runner_error(StatusCode::CONFLICT, e.code(), &e.message())
            }
        }),
    }
}

#[derive(Deserialize)]
struct HermesToggleBody {
    enabled: bool,
}

/// Phase 13: the Hermes executor Start/Stop switch. Paws
/// session only (the runner token must not flip it: a runner
/// turning its own executor on would bypass Arya). Flipping it
/// really starts/stops the `watch_hermes` work loop; it does not
/// touch the Hermes process or gateway.
async fn runner_hermes_toggle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<HermesToggleBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    *state.hermes_enabled.lock().await = body.enabled;
    let configured = state.hermes.configured();
    tracing::info!(
        "Hermes executor {} (configured: {})",
        if body.enabled {
            "dinyalakan"
        } else {
            "dimatikan"
        },
        configured
    );
    Ok(Json(
        json!({"ok": true, "enabled": body.enabled, "configured": configured}),
    ))
}

/// Phase 14: processed Room chat intents, for debugging and
/// for the Room page to see what the watcher did with a
/// message. Paws session only; the records carry no secrets
/// (message ids, intent, status, task/queue/reply ids).
async fn chat_intents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ChatIntentRecord>>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let intents =
        tokio::task::spawn_blocking(move || store.blocking_lock().snapshot().chat_intents)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": "gagal membaca chat intents"})),
                )
            })?;
    Ok(Json(intents))
}

/// Phase 19: the Routines page dev controls ("Simulasikan
/// kegagalan" / "Catat berhasil"). They mutate server-owned
/// routine state (failure count, last failure, diagnosis), so
/// they go through the server, not through the whole-snapshot
/// push: `merge_server_created` keeps the server's copy of
/// those fields, and a push carrying a locally bumped counter
/// would be silently discarded. The reason is redacted like the
/// watcher's own failure reasons. Unknown routine id answers
/// 404; the browser updates its local copy only on Ok.
#[derive(serde::Deserialize)]
struct RoutineFailureBody {
    reason: String,
}

async fn routine_failure(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<RoutineFailureBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let (reason, _) = paws_core::redact_secrets(&body.reason);
    let store = state.store.clone();
    let ok = tokio::task::spawn_blocking(move || {
        store.blocking_lock().record_routine_failure(&id, &reason)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal mencatat kegagalan routine"})),
        )
    })?;
    if !ok {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "routine tidak ditemukan"})),
        ));
    }
    Ok(Json(json!({"ok": true})))
}

async fn routine_success(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let ok = tokio::task::spawn_blocking(move || store.blocking_lock().record_routine_success(&id))
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal mencatat keberhasilan routine"})),
            )
        })?;
    if !ok {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "routine tidak ditemukan"})),
        ));
    }
    Ok(Json(json!({"ok": true})))
}

/// Phase 20 (D3): Policy rule form endpoints. The rules were
/// read-only in the UI until now (pol10 had to be added through
/// the DB + a restart), so these three endpoints let the
/// Persetujuan page add, edit, and delete them. Validation
/// lives in core (`add_policy_rule_full` /
/// `update_policy_rule`); a bad value answers 400 with the
/// core's message, an unknown id answers 404. Every change
/// writes one audit row in the same core call, and the endpoint
/// broadcasts `policy.updated` so every open tab re-fetches
/// (the app re-fetches state on any SSE event).
#[derive(serde::Deserialize)]
struct PolicyRuleBody {
    name: String,
    tool: String,
    #[serde(default)]
    intent: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    initiator: Option<String>,
    #[serde(default)]
    pattern: Option<String>,
    #[serde(default)]
    project: Option<String>,
    effect: String,
}

fn parse_policy_rule_body(
    body: PolicyRuleBody,
) -> Result<
    (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<paws_core::InitiatorKind>,
        Option<String>,
        Option<String>,
        paws_core::PolicyEffect,
    ),
    (StatusCode, Json<serde_json::Value>),
> {
    let initiator = match body.initiator.as_deref() {
        None | Some("") => None,
        Some("Person") => Some(paws_core::InitiatorKind::Person),
        Some("Routine") => Some(paws_core::InitiatorKind::Routine),
        Some("Agent") => Some(paws_core::InitiatorKind::Agent),
        Some(other) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("initiator tidak dikenal: {other}")})),
            ));
        }
    };
    let effect = match body.effect.as_str() {
        "Allow" => paws_core::PolicyEffect::Allow,
        "Deny" => paws_core::PolicyEffect::Deny,
        other => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("effect tidak dikenal: {other}")})),
            ));
        }
    };
    Ok((
        body.name,
        body.tool,
        body.intent,
        body.agent,
        initiator,
        body.pattern,
        body.project,
        effect,
    ))
}

async fn policy_rule_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PolicyRuleBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let (name, tool, intent, agent, initiator, pattern, project, effect) =
        parse_policy_rule_body(body)?;
    let store = state.store.clone();
    let id = tokio::task::spawn_blocking(move || {
        store.blocking_lock().add_policy_rule_full(
            &name, &tool, intent, agent, initiator, pattern, project, effect,
        )
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal menambah aturan Policy"})),
        )
    })?;
    let id = id.map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({"error": e}))))?;
    broadcast(&state, "policy.updated", &id, "aturan Policy ditambah");
    Ok(Json(json!({"ok": true, "id": id})))
}

async fn policy_rule_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<PolicyRuleBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let (name, tool, intent, agent, initiator, pattern, project, effect) =
        parse_policy_rule_body(body)?;
    let store = state.store.clone();
    let id2 = id.clone();
    let result = tokio::task::spawn_blocking(move || {
        store.blocking_lock().update_policy_rule(
            &id2, &name, &tool, intent, agent, initiator, pattern, project, effect,
        )
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal mengubah aturan Policy"})),
        )
    })?;
    result.map_err(|e| {
        if e.contains("tidak ditemukan") {
            (StatusCode::NOT_FOUND, Json(json!({"error": e})))
        } else {
            (StatusCode::BAD_REQUEST, Json(json!({"error": e})))
        }
    })?;
    broadcast(&state, "policy.updated", &id, "aturan Policy diubah");
    Ok(Json(json!({"ok": true})))
}

async fn policy_rule_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let store = state.store.clone();
    let id2 = id.clone();
    let ok = tokio::task::spawn_blocking(move || store.blocking_lock().delete_policy_rule(&id2))
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal menghapus aturan Policy"})),
            )
        })?;
    if !ok {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "aturan Policy tidak ditemukan"})),
        ));
    }
    broadcast(&state, "policy.updated", &id, "aturan Policy dihapus");
    Ok(Json(json!({"ok": true})))
}

/// Phase 07: the social watcher. While Sebarin is configured, it
/// runs every `SEBARIN_POLL_SECS` seconds (default 60) and does
/// two jobs over the server store snapshot:
/// 1. Publish: an `Approved` draft with no Sebarin post id is
///    created in Sebarin (`POST /v1/posts`). The Persetujuan
///    decision is the only trigger: a `Draft` is never sent. A
///    permanent Sebarin rejection (HTTP 4xx, for example a
///    Threads 500-char validation) records the draft as Failed
///    with Sebarin's own error text; a transient failure (network,
///    HTTP 5xx) leaves the draft alone for the next poll.
/// 2. Refresh: a `Scheduled` draft with a Sebarin post id is read
///    back (`GET /v1/posts/{id}`, at most 5 per cycle). A terminal
///    Sebarin status (published/partial/failed/canceled) is
///    recorded with the first failed target's error text, and the
///    browser hears `social.status` + `notification.created`.
/// While Sebarin is unconfigured the loop just sleeps: no call is
/// ever attempted without the API key, and an approved draft
/// simply waits for configuration.
async fn watch_social(state: AppState) {
    let interval_secs: u64 = env::var("SEBARIN_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .max(15);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        if !state.sebarin.configured() {
            continue;
        }
        let posts = {
            let store = state.store.clone();
            match tokio::task::spawn_blocking(move || store.blocking_lock().snapshot().social_posts)
                .await
            {
                Ok(posts) => posts,
                Err(_) => continue,
            }
        };
        // Job 1: publish approved drafts. Values are cloned out of
        // the snapshot up front: the `spawn_blocking` closures
        // below must own everything they touch.
        for post in posts
            .iter()
            .filter(|p| p.status == SocialPostStatus::Approved && p.sebarin_post_id.is_none())
        {
            let draft_id = post.id.clone();
            let content = post.content.clone();
            let account_ids = post.account_ids.clone();
            let scheduled_at = post.scheduled_at.clone();
            if account_ids.is_empty() {
                tracing::warn!(
                    "Sebarin watch: draft {} disetujui tapi belum ada akun, lewati (pilih akun di halaman Sosial)",
                    draft_id
                );
                continue;
            }
            match state
                .sebarin
                .create_post(&content, &account_ids, scheduled_at.as_deref())
                .await
            {
                Ok(created) => {
                    // Sebarin always answers with scheduled_at, but
                    // keep the draft's own time when it does not:
                    // an empty string would erase the schedule.
                    let sebarin_post_id = created.post_id.clone();
                    let when = created
                        .scheduled_at
                        .clone()
                        .or(scheduled_at.clone())
                        .unwrap_or_default();
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let draft_id_for_record = draft_id.clone();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_sebarin_created(&draft_id_for_record, &sebarin_post_id, &when)
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "social.scheduled".to_string(),
                            id: draft_id.clone(),
                            title: content.chars().take(80).collect(),
                        });
                        let _ = events.send(StoreEvent {
                            kind: "notification.created".to_string(),
                            id: draft_id.clone(),
                            title: "Postingan dijadwalkan di Sebarin".to_string(),
                        });
                        tracing::info!(
                            "Sebarin watch: draft {} dibuat di Sebarin sebagai {}",
                            draft_id,
                            created.post_id
                        );
                    }
                }
                Err(e) if e.is_permanent() => {
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let draft_id_for_record = draft_id.clone();
                    let message = e.message();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_sebarin_status(
                            &draft_id_for_record,
                            SocialPostStatus::Failed,
                            Some(message),
                        )
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "social.status".to_string(),
                            id: draft_id.clone(),
                            title: "Postingan gagal di Sebarin".to_string(),
                        });
                        let _ = events.send(StoreEvent {
                            kind: "notification.created".to_string(),
                            id: draft_id.clone(),
                            title: "Postingan gagal di Sebarin".to_string(),
                        });
                    }
                    tracing::warn!(
                        "Sebarin watch: draft {} ditolak Sebarin: {}",
                        draft_id,
                        e.message()
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "Sebarin watch: draft {} gagal dibuat (coba lagi poll berikut): {}",
                        draft_id,
                        e.message()
                    );
                }
            }
        }
        // Job 2: refresh scheduled posts (at most 5 per cycle).
        for post in posts
            .iter()
            .filter(|p| p.status == SocialPostStatus::Scheduled && p.sebarin_post_id.is_some())
            .take(5)
        {
            let sebarin_post_id = post.sebarin_post_id.clone().unwrap_or_default();
            let read = match state.sebarin.get_post(&sebarin_post_id).await {
                Ok(read) => read,
                Err(e) => {
                    tracing::warn!(
                        "Sebarin watch: baca status {} gagal: {}",
                        sebarin_post_id,
                        e.message()
                    );
                    continue;
                }
            };
            let Some(mapped) = read_back_status(&read) else {
                continue;
            };
            if mapped == SocialPostStatus::Scheduled {
                continue;
            }
            let error = first_target_error(&read);
            let store = state.store.clone();
            let events = state.events.clone();
            let draft_id = post.id.clone();
            let changed = tokio::task::spawn_blocking(move || {
                let mut guard = store.blocking_lock();
                guard.record_sebarin_status(&draft_id, mapped, error)
            })
            .await
            .unwrap_or(false);
            if changed {
                let _ = events.send(StoreEvent {
                    kind: "social.status".to_string(),
                    id: post.id.clone(),
                    title: format!("Postingan {}", mapped.label()),
                });
                let _ = events.send(StoreEvent {
                    kind: "notification.created".to_string(),
                    id: post.id.clone(),
                    title: format!("Postingan {}", mapped.label()),
                });
                tracing::info!(
                    "Sebarin watch: draft {} sekarang {}",
                    post.id,
                    mapped.label()
                );
            }
        }
    }
}

/// Phase 06: the mail watcher. While IRIS is configured, it polls
/// the inbox list every `IRIS_POLL_SECS` seconds (default 60) and
/// records new metadata into the server store (SQLite): each new
/// message becomes a `NewMail` notification there, and the watcher
/// broadcasts `mail.received` (+ `notification.created`, like the
/// snapshot diff does for client pushes) so the browser re-fetches
/// and the bell badge grows. While IRIS is unconfigured the loop
/// just sleeps: no login is ever attempted without credentials.
/// Polling, not the IRIS SSE stream: the stream needs a live
/// session per mailbox and Paws has exactly one mailbox, so one
/// poll per minute is the cheaper correct shape here.
async fn watch_mail(state: AppState) {
    let interval_secs: u64 = env::var("IRIS_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .max(15);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        if !state.iris.configured() {
            continue;
        }
        let mailbox_id = match state.iris.mailbox_id() {
            Some(id) => id,
            None => continue,
        };
        let list = match state.iris.list_messages("inbox", 5).await {
            Ok(value) => value,
            Err(e) => {
                tracing::warn!("IRIS mail watch poll failed: {e}");
                continue;
            }
        };
        let parsed = match parse_list_body(&list.to_string()) {
            Ok(parsed) => parsed,
            Err(e) => {
                tracing::warn!("IRIS mail watch: {e}");
                continue;
            }
        };
        if parsed.messages.is_empty() {
            continue;
        }
        let store = state.store.clone();
        let events = state.events.clone();
        let fresh = tokio::task::spawn_blocking(move || {
            let mut guard = store.blocking_lock();
            guard.record_emails(&mailbox_id, parsed.messages)
        })
        .await
        .unwrap_or_default();
        for id in &fresh {
            let event = StoreEvent {
                kind: "mail.received".to_string(),
                id: id.clone(),
                title: String::new(),
            };
            let _ = events.send(event);
            let _ = events.send(StoreEvent {
                kind: "notification.created".to_string(),
                id: id.clone(),
                title: "Email baru".to_string(),
            });
        }
        if !fresh.is_empty() {
            tracing::info!("IRIS mail watch: {} pesan baru", fresh.len());
        }
    }
}

/// Phase 08: the Zapsend watcher. While the `zapsend` binary is
/// present, it runs every `ZAPSEND_POLL_SECS` seconds (default
/// 60) and does three jobs over the server store snapshot:
/// 1. Send: an `Approved` transfer is sent through the CLI
///    (`zapsend --json send <outbox>/<file> --to <host>`). The
///    Persetujuan decision is the only trigger: a `Draft` is
///    never sent. A CLI rejection records the transfer as Failed
///    with the CLI's own error text; a timeout leaves it
///    Approved for the next poll.
/// 1b. Pull (Phase 11): an `Approved` pull draft (a `Receive`
///    transfer with a target host) is pulled through the CLI
///    (`zapsend --json pull --to <host> --dir <inbox>
///    [--file <filter>]`). The Persetujuan decision is the only
///    trigger. A clean pull records the pull as `Received` with
///    the files' SHA-256 manifests; a partial or empty pull
///    records it as Failed with the CLI's own error text.
/// 2. Receive: the inbox directory is scanned; each new file is
///    recorded as a `Received` transfer, and the browser hears
///    `zapsend.received` (+ `notification.created`). The
///    receiver's `.zapsend-parts` directory and hidden files are
///    skipped by the directory listing itself.
/// While the binary is missing the loop just sleeps: no CLI call
/// is ever attempted without it, and an approved transfer simply
/// waits for configuration.
async fn watch_zapsend(state: AppState) {
    let interval_secs: u64 = env::var("ZAPSEND_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .max(15);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        if !state.zapsend.configured().await {
            continue;
        }
        // Job 1: send approved transfers, one at a time.
        // Phase 11: only `Send` transfers: an approved pull
        // draft is a `Receive` transfer, and the old filter
        // (status only) would have fed it to `send` with an
        // empty file name and failed it.
        let transfers = {
            let store = state.store.clone();
            match tokio::task::spawn_blocking(move || store.blocking_lock().snapshot().transfers)
                .await
            {
                Ok(transfers) => transfers,
                Err(_) => continue,
            }
        };
        for transfer in transfers
            .iter()
            .filter(|t| t.status == TransferStatus::Approved)
            .filter(|t| t.direction == TransferDirection::Send)
        {
            let Some(target) = transfer.target_host.clone() else {
                tracing::warn!(
                    "Zapsend watch: transfer {} disetujui tapi tanpa tujuan, lewati",
                    transfer.id
                );
                continue;
            };
            let transfer_id = transfer.id.clone();
            let file_name = transfer.file_name.clone();
            match state.zapsend.send(&file_name, &target).await {
                Ok(bytes) => {
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_sent(&transfer_id_for_record, bytes)
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "zapsend.sent".to_string(),
                            id: transfer_id.clone(),
                            title: file_name.clone(),
                        });
                        let _ = events.send(StoreEvent {
                            kind: "notification.created".to_string(),
                            id: transfer_id.clone(),
                            title: format!("File terkirim ke {target}: {file_name}"),
                        });
                        tracing::info!(
                            "Zapsend watch: transfer {} terkirim ke {} ({} byte)",
                            transfer_id,
                            target,
                            bytes
                        );
                    }
                }
                Err(e) if e.is_permanent() => {
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    let message = e.message();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_failed(&transfer_id_for_record, message)
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "zapsend.sent".to_string(),
                            id: transfer_id.clone(),
                            title: file_name.clone(),
                        });
                        let _ = events.send(StoreEvent {
                            kind: "notification.created".to_string(),
                            id: transfer_id.clone(),
                            title: format!("File gagal terkirim ke {target}: {file_name}"),
                        });
                    }
                    tracing::warn!(
                        "Zapsend watch: transfer {} ditolak CLI: {}",
                        transfer_id,
                        e.message()
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "Zapsend watch: transfer {} gagal dikirim (coba lagi poll berikut): {}",
                        transfer_id,
                        e.message()
                    );
                }
            }
        }
        // Job 1b (Phase 11): pull approved pull drafts, one at a
        // time. A pull draft is a `Receive` transfer with a
        // target host; the Persetujuan decision is the only
        // trigger, like the send job. The CLI writes into the
        // inbox directory, so job 2 below records each pulled
        // file as its own `Received` transfer with its manifest;
        // this job records the pull itself. A pull with no
        // matching file is a terminal failure ("tidak ada file
        // yang cocok"), not a retry: re-polling would loop
        // forever on a stable fact. A partial pull (some files
        // failed) is a failed pull at the transfer level; the
        // files that did arrive are still recorded by job 2.
        for transfer in transfers.iter().filter(|t| {
            t.status == TransferStatus::Approved
                && t.direction == TransferDirection::Receive
                && t.target_host.is_some()
        }) {
            let host = transfer.target_host.clone().unwrap_or_default();
            let filter = transfer.pull_filter.clone();
            let transfer_id = transfer.id.clone();
            match state.zapsend.pull(&host, filter.as_deref()).await {
                Ok(result) if result.failed == 0 && !result.files.is_empty() => {
                    // Hash each pulled file from the real
                    // destination the CLI reported (`path`: the
                    // CLI renames on collision, so the name
                    // alone is not the file on disk). A path
                    // outside the inbox directory is never
                    // trusted: it falls back to the name join.
                    let total_bytes = result.total_bytes;
                    let inbox_dir = state.zapsend.inbox_dir().to_path_buf();
                    let hashed: Vec<PulledFile> = result
                        .files
                        .into_iter()
                        .filter(|f| f.ok)
                        .map(|f| {
                            let dest = f.path.as_deref().map(std::path::PathBuf::from);
                            let path = match dest {
                                Some(p) if p.starts_with(&inbox_dir) => p,
                                _ => inbox_dir.join(&f.name),
                            };
                            let digest = std::fs::read(&path)
                                .map(|bytes| paws_core::sha256_hex(&bytes))
                                .unwrap_or_default();
                            let shown_name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or(f.name);
                            PulledFile {
                                file_name: shown_name,
                                size_bytes: f.size,
                                sha256: digest,
                            }
                        })
                        .collect();
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_pulled(&transfer_id_for_record, hashed)
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "zapsend.received".to_string(),
                            id: transfer_id.clone(),
                            title: format!("Pull dari {host} selesai"),
                        });
                        let _ = events.send(StoreEvent {
                            kind: "notification.created".to_string(),
                            id: transfer_id.clone(),
                            title: format!("File ditarik dari {host}"),
                        });
                        tracing::info!(
                            "Zapsend watch: pull {} dari {} selesai ({} byte)",
                            transfer_id,
                            host,
                            total_bytes
                        );
                    }
                }
                Ok(result) if result.files.is_empty() => {
                    let message = match &filter {
                        Some(f) => format!(
                            "tidak ada file yang cocok dengan filter \"{f}\" di folder share {host}"
                        ),
                        None => format!("tidak ada file di folder share {host}"),
                    };
                    let store = state.store.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_pull_failed(&transfer_id_for_record, message)
                    })
                    .await;
                    tracing::warn!("Zapsend watch: pull {} dari {} kosong", transfer_id, host);
                }
                Ok(result) => {
                    let errors: Vec<String> = result
                        .files
                        .iter()
                        .filter(|f| !f.ok)
                        .map(|f| {
                            format!(
                                "{}: {}",
                                f.name,
                                f.error.clone().unwrap_or_else(|| "gagal".to_string())
                            )
                        })
                        .collect();
                    let message = format!("pull sebagian gagal: {}", errors.join("; "));
                    let store = state.store.clone();
                    let events = state.events.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    let changed = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_pull_failed(&transfer_id_for_record, message)
                    })
                    .await
                    .unwrap_or(false);
                    if changed {
                        let _ = events.send(StoreEvent {
                            kind: "zapsend.received".to_string(),
                            id: transfer_id.clone(),
                            title: format!("Pull dari {host} gagal"),
                        });
                    }
                    tracing::warn!(
                        "Zapsend watch: pull {} dari {} sebagian gagal",
                        transfer_id,
                        host
                    );
                }
                Err(e) if e.is_permanent() => {
                    let store = state.store.clone();
                    let transfer_id_for_record = transfer_id.clone();
                    // The CLI reports "no file matches --file" as
                    // an error answer on stderr, not as an empty
                    // files list, so translate that one known
                    // message into the same Indonesian text the
                    // empty-list arm records. Other CLI errors
                    // stay verbatim.
                    let message = if e.message().contains("none match --file") {
                        match &filter {
                            Some(f) => format!(
                                "tidak ada file yang cocok dengan filter \"{f}\" di folder share {host}"
                            ),
                            None => format!("tidak ada file di folder share {host}"),
                        }
                    } else {
                        e.message()
                    };
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut guard = store.blocking_lock();
                        guard.record_zapsend_pull_failed(&transfer_id_for_record, message)
                    })
                    .await;
                    tracing::warn!(
                        "Zapsend watch: pull {} dari {} ditolak CLI: {}",
                        transfer_id,
                        host,
                        e.message()
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "Zapsend watch: pull {} dari {} gagal (coba lagi poll berikut): {}",
                        transfer_id,
                        host,
                        e.message()
                    );
                }
            }
        }
        // Job 2: scan the inbox directory for arrivals. Phase 09:
        // each arrival is hashed (SHA-256 of the file bytes) and
        // recorded with its transfer manifest, so the Transfers
        // page can show the manifest and verify the checksum.
        let found = state.zapsend.inbox_files();
        if found.is_empty() {
            continue;
        }
        let inbox_dir = state.zapsend.inbox_dir().to_path_buf();
        let hashed: Vec<(String, u64, String)> = found
            .into_iter()
            .map(|f| {
                let digest = std::fs::read(inbox_dir.join(&f.name))
                    .map(|bytes| paws_core::sha256_hex(&bytes))
                    .unwrap_or_default();
                (f.name, f.size_bytes, digest)
            })
            .collect();
        let store = state.store.clone();
        let events = state.events.clone();
        let fresh = tokio::task::spawn_blocking(move || {
            let mut guard = store.blocking_lock();
            let mut fresh = Vec::new();
            for (name, size, digest) in hashed {
                if digest.is_empty() {
                    fresh.extend(guard.record_received_files(vec![(name, size)]));
                } else {
                    let id = guard.record_received_file_with_manifest(
                        &name,
                        size,
                        &digest,
                        "Zapsend",
                        vec!["Arya".to_string()],
                    );
                    if !id.is_empty() {
                        fresh.push(id);
                    }
                }
            }
            fresh
        })
        .await
        .unwrap_or_default();
        for id in &fresh {
            let event = StoreEvent {
                kind: "zapsend.received".to_string(),
                id: id.clone(),
                title: String::new(),
            };
            let _ = events.send(event);
            let _ = events.send(StoreEvent {
                kind: "notification.created".to_string(),
                id: id.clone(),
                title: "File diterima lewat Zapsend".to_string(),
            });
        }
        if !fresh.is_empty() {
            tracing::info!("Zapsend watch: {} file baru di inbox", fresh.len());
        }
    }
}

/// Phase 12: the Telegram watcher. While a bot token is
/// configured, it runs every `PAWS_TELEGRAM_POLL_SECS` seconds
/// (default 30, min 5) and does two jobs:
///
/// 1. Inbound: long-poll `getUpdates` (timeout 30). Each update
///    is handled by `TelegramClient::process_update`: an allowed
///    chat's text message becomes a message in that chat's
///    persistent room (created on first sight, under the
///    "Telegram" project); a chat outside the allowlist is
///    counted as denied and gets no room and no reply; a
///    non-text update only advances the offset. The offset is
///    persisted after every cycle, so a restart never
///    re-processes an update. New room messages broadcast
///    `telegram.received` + `message.sent` (+
///    `notification.created`) so the browser re-fetches.
/// 2. Outbound: for every linked chat, the room messages Arya
///    or an agent wrote after the last relayed one are sent back
///    with `sendMessage`. Telegram-originated messages are never
///    sent back. A send failure stops that chat's relay for this
///    cycle (the cursor stays, so the message is retried, not
///    lost and not skipped). There is no auto-reply: only
///    messages a human or an agent actually wrote are relayed.
///
/// While unconfigured the loop just sleeps: no call is ever
/// attempted without the token, and no second poller is ever
/// started while Hermes still polls (see `telegram.rs` and
/// `PHASE12-AUDIT.md`: the handover switches Hermes off
/// first). A cycle is roughly one 30-second long-poll plus the
/// configured sleep.
async fn watch_telegram(state: AppState) {
    let interval_secs: u64 = env::var("PAWS_TELEGRAM_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30)
        .max(5);
    // Load the persisted offset + links once (a no-op without a
    // pool, and "no state yet" on a fresh database).
    state.telegram.load_state_from_db().await;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        if !state.telegram.configured() {
            continue;
        }
        // Job 0: cache the bot username once, for the status
        // endpoint. A failure here only warns: the poll below
        // still runs (a network blip and a bad token look the
        // same at this point, and the poll's own error says
        // which it is).
        if state.telegram.bot_username().is_none() {
            if let Err(e) = state.telegram.get_me().await {
                tracing::warn!("Telegram getMe gagal: {e}");
            }
        }
        // Job 1: inbound long-poll.
        let offset = state.telegram.last_update_id();
        let poll = state
            .telegram
            .get_updates(if offset > 0 { Some(offset) } else { None }, 30)
            .await;
        state.telegram.record_poll_result(&poll).await;
        let updates = match poll {
            Ok(updates) => updates,
            Err(e) => {
                tracing::warn!("Telegram poll gagal: {e}");
                continue;
            }
        };
        for update in &updates {
            let client = state.telegram.clone();
            let store = state.store.clone();
            let update = update.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                store
                    .blocking_lock()
                    .process_telegram_update(&client, &update)
            })
            .await
            .unwrap_or(ProcessOutcome::Skipped);
            match outcome {
                ProcessOutcome::Recorded {
                    room_id,
                    message_id,
                    created_room,
                } => {
                    if created_room {
                        tracing::info!("Telegram watch: room baru untuk chat Telegram ({room_id})");
                    }
                    let _ = state.events.send(StoreEvent {
                        kind: "telegram.received".to_string(),
                        id: message_id.clone(),
                        title: room_id.clone(),
                    });
                    let _ = state.events.send(StoreEvent {
                        kind: "message.sent".to_string(),
                        id: message_id.clone(),
                        title: room_id.clone(),
                    });
                    let _ = state.events.send(StoreEvent {
                        kind: "notification.created".to_string(),
                        id: message_id.clone(),
                        title: "Pesan baru dari Telegram".to_string(),
                    });
                }
                ProcessOutcome::Denied { chat_id } => {
                    tracing::warn!(
                        "Telegram watch: chat {chat_id} belum diizinkan, pesan tidak dibuatkan room"
                    );
                }
                ProcessOutcome::Skipped => {}
            }
        }
        let next = next_offset(&updates);
        if next > 0 {
            state.telegram.advance_offset(next);
        }
        state.telegram.save_state_to_db().await;
        // Job 2: outbound relay for every linked chat.
        for link in state.telegram.links_snapshot() {
            let room_id = link.room_id.clone();
            let messages = {
                let store = state.store.clone();
                match tokio::task::spawn_blocking(move || {
                    store
                        .blocking_lock()
                        .snapshot()
                        .messages
                        .into_iter()
                        .filter(|m| m.room_id == room_id)
                        .collect::<Vec<_>>()
                })
                .await
                {
                    Ok(messages) => messages,
                    Err(_) => continue,
                }
            };
            match state
                .telegram
                .relay_room_messages(link.chat_id, &messages)
                .await
            {
                Ok(sent) => {
                    if !sent.is_empty() {
                        tracing::info!(
                            "Telegram watch: {} balasan dikirim ke chat {}",
                            sent.len(),
                            link.chat_id
                        );
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "Telegram watch: balasan ke chat {} gagal, coba lagi poll berikut: {e}",
                        link.chat_id
                    );
                }
            }
        }
        state.telegram.save_state_to_db().await;
    }
}

/// Phase 13: the Hermes executor watcher. While the executor is
/// enabled (Settings Start, default OFF) and Hermes is
/// configured, each tick it claims the oldest Queued item routed
/// to Hermes (or unrouted) and runs it in a spawned background
/// task, one run at a time. The tick loop never awaits Hermes
/// itself: Hermes runs are slow (a one-word probe did not finish
/// in 120s), so the chat call lives in the spawned task with a
/// 900-second request timeout, while the loop keeps renewing the
/// claim lease every tick and aborts the run past
/// `PAWS_HERMES_MAX_RUN_SECS` (default 3600). A run that ends
/// reports through the same store path as the Runner API
/// (`report_runner_result`): room message from Meow, task Done
/// (or Review when the result carries a `BUTUH PERSETUJUAN:`
/// marker, which becomes a Pending Persetujuan item), progress
/// card closed, run finished. A failed call reports Failed with
/// the error text and requeues the item. The executor never
/// performs a sensitive action itself: it only calls
/// `/v1/chat/completions` and reports text.
/// Phase 14: the Room chat-to-task watcher (OpenBot / Grok
/// Bot UX). Every `PAWS_CHAT_POLL_SECS` seconds (default 5, min
/// 2) it scans the store for Room messages with no
/// `chat_intents` record and processes each once through
/// `process_chat_message` (core, deterministic). A created task
/// lands on the Board of the room's project + a queue item for
/// a runner (Hermes when its executor is configured and on,
/// else Otomatis for the mus cron); the agent reply, the task,
/// and the queue item all reach the browser through SSE, so the
/// Room shows the reply live with no reload. A message the
/// parser cannot decide becomes a clarification reply, unless
/// the Hermes executor is available: then it is handed to
/// Hermes for interpretation instead (one chat in flight at a
/// time; see `resolve_chat_with_hermes_answer`). Agent messages
/// never trigger: the core records them Ignored, so there is no
/// reply loop. The loop never blocks server startup and never
/// calls Hermes while the executor is off or unconfigured.
/// Open-task context lines for the Hermes chat prompt.
/// Ranking matches core `open_tasks` (phase14): In Progress,
/// then Review, then Todo, newest first inside each status,
/// top five. Short title, status, priority only: the task
/// description never enters the Room chat prompt, and a
/// brief-length stored title is cut by core `short_task_title`
/// so it cannot forge context lines or flood the prompt.
fn hermes_open_task_context(tasks: &[paws_core::Task], project_id: &str) -> String {
    let rank = |status: paws_core::TaskStatus| match status {
        paws_core::TaskStatus::InProgress => 0,
        paws_core::TaskStatus::Review => 1,
        paws_core::TaskStatus::Todo => 2,
        paws_core::TaskStatus::Done => 3,
    };
    let mut open: Vec<(usize, &paws_core::Task)> = tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.project_id == project_id && t.status != paws_core::TaskStatus::Done
        })
        .collect();
    open.sort_by(|a, b| rank(a.1.status).cmp(&rank(b.1.status)).then(b.0.cmp(&a.0)));
    let lines: Vec<String> = open
        .into_iter()
        .take(5)
        .map(|(_, t)| {
            format!(
                "- {} ({}, prioritas {})",
                paws_core::short_task_title(&t.title),
                t.status.label(),
                t.priority.label()
            )
        })
        .collect();
    if lines.is_empty() {
        "Belum ada task terbuka di proyek ini.".to_string()
    } else {
        lines.join("\n")
    }
}

async fn watch_chat(state: AppState) {
    let interval_secs: u64 = env::var("PAWS_CHAT_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5)
        .max(2);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        let snap = {
            let store = state.store.clone();
            match tokio::task::spawn_blocking(move || store.blocking_lock().snapshot()).await {
                Ok(snap) => snap,
                Err(_) => continue,
            }
        };
        let processed: std::collections::HashSet<&str> = snap
            .chat_intents
            .iter()
            .map(|r| r.message_id.as_str())
            .collect();
        let hermes_available = state.hermes.configured() && *state.hermes_enabled.lock().await;
        let pending: Vec<(String, String)> = snap
            .messages
            .iter()
            .filter(|m| !processed.contains(m.id.as_str()))
            .map(|m| (m.id.clone(), m.room_id.clone()))
            .collect();
        for (message_id, room_id) in pending {
            let today = today_from_unix(paws_core::now_unix());
            let store = state.store.clone();
            let message_id_for_process = message_id.clone();
            let outcome = match tokio::task::spawn_blocking(move || {
                store.blocking_lock().process_chat_message(
                    &message_id_for_process,
                    today,
                    hermes_available,
                )
            })
            .await
            {
                Ok(outcome) => outcome,
                Err(_) => continue,
            };
            match outcome.action {
                ChatAction::CreatedTask {
                    task_id,
                    queue_id,
                    reply_id,
                } => {
                    broadcast(&state, "chat.intent", &message_id, "create_task");
                    broadcast(&state, "message.sent", &reply_id, &room_id);
                    broadcast(&state, "task.created", &task_id, "");
                    if let Some(queue_id) = queue_id {
                        broadcast(&state, "queue.updated", &queue_id, "");
                    }
                    broadcast(&state, "delegation.created", &task_id, "");
                }
                ChatAction::SensitiveTask {
                    task_id,
                    approval_id: _,
                    reply_id,
                } => {
                    broadcast(&state, "chat.intent", &message_id, "create_task");
                    broadcast(&state, "message.sent", &reply_id, &room_id);
                    broadcast(&state, "task.created", &task_id, "");
                }
                ChatAction::Replied { reply_id } => {
                    broadcast(&state, "chat.intent", &message_id, "");
                    broadcast(&state, "message.sent", &reply_id, &room_id);
                }
                ChatAction::NeedsHermes {
                    message_id: pending_id,
                    text: pending_text,
                } => {
                    let mut busy = state.chat_hermes_busy.lock().await;
                    if *busy {
                        continue;
                    }
                    *busy = true;
                    drop(busy);
                    let run_state = state.clone();
                    let room_name = snap
                        .rooms
                        .iter()
                        .find(|r| r.id == room_id)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| room_id.clone());
                    let project_id = snap
                        .rooms
                        .iter()
                        .find(|r| r.id == room_id)
                        .map(|r| r.project_id.clone())
                        .unwrap_or_default();
                    let project_name = snap
                        .projects
                        .iter()
                        .find(|p| p.id == project_id)
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    // Open-task context, so Hermes proposes a
                    // concrete continuation instead of asking
                    // Arya to explain again. Same ranking as
                    // core open_tasks: In Progress, Review,
                    // Todo, newest first inside each status.
                    let context = hermes_open_task_context(&snap.tasks, &project_id);
                    tokio::spawn(async move {
                        resolve_chat_with_hermes_answer(
                            run_state,
                            pending_id,
                            pending_text,
                            room_name,
                            project_name,
                            context,
                        )
                        .await;
                    });
                }
                ChatAction::Ignored | ChatAction::NotFound => {}
            }
        }
    }
}

/// Phase 19 (D1): run due routines on their schedule.
///
/// Every `PAWS_ROUTINE_POLL_SECS` seconds (default 60, min 2)
/// the watcher initialises due times for routines that never
/// had one (now + the jittered interval each, so pre-watcher
/// routines do not all fire at once) and executes the routines
/// whose due time has passed, one store lock hold per routine.
/// All decisions live in `paws_core::execute_routine`:
/// guardrails, policy gateway (`create_task`, initiator
/// Routine), then the normal delegation path (task + queue
/// item, runner `None`, first runner to claim).
///
/// A due routine is never fired twice: the due check, the due
/// advance, and the task creation happen in that one hold, and
/// this loop is sequential, so a later tick only ever sees the
/// advanced due time. A run that creates a task broadcasts
/// `task.created` + `queue.updated` like the chat watcher;
/// every other outcome is already in the activity log (and, for
/// a refusal, in the routine's failure record).
/// Phase 20: the watcher honours the persisted Settings
/// toggle `settings.routine_watcher_enabled` (default ON).
/// When Arya switches it off, the loop keeps ticking but
/// executes nothing (and does not initialise due times either,
/// so no routine fires the moment it is switched back on with
/// a stale due time): the Routines page stays openable, the
/// watcher just does not run. The setting is read from the
/// snapshot each tick, so a Settings change applies on the
/// next tick without a restart.
async fn watch_routine(state: AppState) {
    let interval_secs: u64 = env::var("PAWS_ROUTINE_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .max(2);
    tracing::info!("Routine watcher aktif (poll {interval_secs} detik)");
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        let now = paws_core::now_unix();
        let store = state.store.clone();
        let snap = {
            let store = state.store.clone();
            match tokio::task::spawn_blocking(move || store.blocking_lock().snapshot()).await {
                Ok(snap) => snap,
                Err(_) => continue,
            }
        };
        if !snap.settings.routine_watcher_enabled {
            continue;
        }
        let _ =
            tokio::task::spawn_blocking(move || store.blocking_lock().init_routine_dues(now)).await;
        let snap = {
            let store = state.store.clone();
            match tokio::task::spawn_blocking(move || store.blocking_lock().snapshot()).await {
                Ok(snap) => snap,
                Err(_) => continue,
            }
        };
        let due: Vec<String> = snap
            .routines
            .iter()
            .filter(|r| r.enabled && r.next_due_epoch.map(|d| d <= now as i64).unwrap_or(false))
            .map(|r| r.id.clone())
            .collect();
        for id in due {
            let store = state.store.clone();
            let outcome = match tokio::task::spawn_blocking(move || {
                store.blocking_lock().execute_routine(&id, now)
            })
            .await
            {
                Ok(outcome) => outcome,
                Err(_) => continue,
            };
            if let paws_core::RoutineRunOutcome::Ran { task_id, queue_id } = outcome {
                broadcast(&state, "task.created", &task_id, "");
                if let Some(queue_id) = queue_id {
                    broadcast(&state, "queue.updated", &queue_id, "");
                }
                broadcast(&state, "delegation.created", &task_id, "");
            }
        }
    }
}

/// Phase 14: interpret one pending chat message through Hermes
/// (only ever called when the Hermes executor is configured and
/// switched on). One HTTP chat call, long timeout, in a spawned
/// task: a slow Hermes never blocks the watcher tick. A `TASK:
/// <judul>` first line becomes a real task (Hermes runner, Task
/// Agent) with a Meow reply naming it; any other answer is
/// posted as a Meow reply verbatim (capped); a Hermes error
/// becomes an honest mus fallback reply, never a fabricated
/// answer. The busy flag is always cleared, so the next pending
/// message is tried on the next tick.
async fn resolve_chat_with_hermes_answer(
    state: AppState,
    message_id: String,
    text: String,
    room: String,
    project: String,
    context: String,
) {
    let system = hermes_chat_system_prompt();
    let user = hermes_chat_prompt(&text, &room, &project, &context);
    let answer = state.hermes.chat(&system, &user).await;
    let today = today_from_unix(paws_core::now_unix());
    match answer {
        Ok(reply) => {
            if let Some(title) = parse_hermes_task_answer(&reply) {
                let store = state.store.clone();
                let message_id_for_task = message_id.clone();
                let created = tokio::task::spawn_blocking(move || {
                    store
                        .blocking_lock()
                        .apply_hermes_task(&message_id_for_task, &title, today)
                })
                .await
                .unwrap_or(None);
                if let Some((task_id, queue_id, reply_id)) = created {
                    broadcast(&state, "chat.intent", &message_id, "create_task");
                    broadcast(&state, "message.sent", &reply_id, "");
                    broadcast(&state, "task.created", &task_id, "");
                    if let Some(queue_id) = queue_id {
                        broadcast(&state, "queue.updated", &queue_id, "");
                    }
                    broadcast(&state, "delegation.created", &task_id, "");
                }
            } else {
                let capped: String = reply.chars().take(2000).collect();
                let store = state.store.clone();
                let message_id_for_reply = message_id.clone();
                let reply_id = tokio::task::spawn_blocking(move || {
                    store.blocking_lock().resolve_chat_with_hermes(
                        &message_id_for_reply,
                        &capped,
                        "Meow",
                    )
                })
                .await
                .unwrap_or(None);
                if let Some(reply_id) = reply_id {
                    broadcast(&state, "chat.intent", &message_id, "");
                    broadcast(&state, "message.sent", &reply_id, "");
                }
            }
        }
        Err(error) => {
            let fallback = format!(
                "Maaf, Meow tidak bisa menjawab sekarang ({error}). Kalau ini perlu jadi kerjaan, tulis saja \"buatkan task ...\", nanti kubuatkan tasknya di Board."
            );
            let store = state.store.clone();
            let message_id_for_reply = message_id.clone();
            let reply_id = tokio::task::spawn_blocking(move || {
                store.blocking_lock().resolve_chat_with_hermes(
                    &message_id_for_reply,
                    &fallback,
                    "mus",
                )
            })
            .await
            .unwrap_or(None);
            if let Some(reply_id) = reply_id {
                broadcast(&state, "chat.intent", &message_id, "");
                broadcast(&state, "message.sent", &reply_id, "");
            }
        }
    }
    *state.chat_hermes_busy.lock().await = false;
}

async fn watch_hermes(state: AppState) {
    let interval_secs: u64 = env::var("PAWS_HERMES_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30)
        .max(10);
    let max_run_secs: u64 = env::var("PAWS_HERMES_MAX_RUN_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3600)
        .max(60);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        let now = paws_core::now_unix();
        // Flight first: renew the lease, or abort + fail a run
        // that has gone on too long. Either way the loop never
        // starts a second run while one is in flight.
        let flight = state.hermes_flight.lock().await;
        let flight_queue = flight.as_ref().map(|f| (f.queue_id.clone(), f.started_at));
        let flight_abort = flight.as_ref().map(|f| f.abort.clone());
        drop(flight);
        if let Some((queue_id, started_at)) = flight_queue {
            if now.saturating_sub(started_at) > max_run_secs {
                if let Some(abort) = flight_abort {
                    abort.abort();
                }
                let store = state.store.clone();
                let queue_id_for_report = queue_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let mut guard = store.blocking_lock();
                    let _ = guard.runner_report(
                        &queue_id_for_report,
                        RunnerId::Hermes,
                        ReportOutcome::Failed,
                        "Run Hermes melebihi batas waktu.",
                        &format!(
                            "Run dibatalkan setelah {max_run_secs} detik tanpa jawaban dari Hermes."
                        ),
                        None,
                        paws_core::now_unix(),
                    );
                })
                .await;
                broadcast(&state, "runner.reported", &queue_id, "hermes");
                broadcast(&state, "queue.updated", &queue_id, "");
                *state.hermes_flight.lock().await = None;
                tracing::warn!(
                    "Hermes watch: run {} dibatalkan (melebihi {max_run_secs} detik)",
                    queue_id
                );
            } else {
                // Renew the lease so a slow-but-alive run is never
                // reaped mid-work.
                let store = state.store.clone();
                let lease_secs = state.runner_lease_secs;
                let queue_id_for_touch = queue_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    store.blocking_lock().runner_touch(
                        &queue_id_for_touch,
                        RunnerId::Hermes,
                        paws_core::now_unix(),
                        lease_secs,
                    )
                })
                .await;
            }
            continue;
        }
        if !*state.hermes_enabled.lock().await {
            continue;
        }
        if !state.hermes.configured() {
            continue;
        }
        // Cheap liveness probe before claiming work: if Hermes
        // is down or the key is wrong, skip the tick (the error
        // is visible in `/api/runner/status`) instead of
        // claiming a task and failing it.
        if let Err(error) = state.hermes.models().await {
            tracing::debug!("Hermes watch: probe gagal, lewati tick: {error}");
            continue;
        }
        // Reap expired claims, then take the oldest claimable item
        // (Hermes-routed first by queue order; unrouted items are
        // claimable by whichever runner comes first).
        let store = state.store.clone();
        let snap = match tokio::task::spawn_blocking(move || {
            let mut guard = store.blocking_lock();
            guard.runner_reap(now);
            guard.snapshot()
        })
        .await
        {
            Ok(snap) => snap,
            Err(_) => continue,
        };
        let Some(item) = snap
            .queue_items
            .iter()
            .filter(|q| {
                q.status == paws_core::QueueStatus::Queued
                    && matches!(q.runner, None | Some(RunnerId::Hermes))
            })
            .cloned()
            .next()
        else {
            continue;
        };
        // Claim it as Hermes (atomic in the store).
        let store = state.store.clone();
        let lease_secs = state.runner_lease_secs;
        let queue_id = item.id.clone();
        let claimed = tokio::task::spawn_blocking(move || {
            store.blocking_lock().runner_claim(
                &queue_id,
                RunnerId::Hermes,
                paws_core::now_unix(),
                lease_secs,
            )
        })
        .await
        .map(|r| r.ok())
        .unwrap_or(None);
        let Some(receipt) = claimed else {
            continue;
        };
        broadcast(&state, "runner.claimed", &receipt.queue_id, "hermes");
        broadcast(&state, "queue.updated", &receipt.queue_id, "");
        // Task detail for the prompt, from the same snapshot.
        let task = receipt
            .task_id
            .as_deref()
            .and_then(|t| snap.tasks.iter().find(|t2| t2.id == t));
        let title = task
            .map(|t| t.title.clone())
            .unwrap_or_else(|| item.title.clone());
        let description = task.map(|t| t.description.clone()).unwrap_or_default();
        let project = task
            .and_then(|t| snap.projects.iter().find(|p| p.id == t.project_id))
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let agent = item.agent.clone();
        // Spawn the run: chat first, then report. The flight
        // handle is stored before the spawn so the next tick sees
        // it; the task clears it when it finishes.
        let run_state = state.clone();
        let run_queue_id = receipt.queue_id.clone();
        let handle = tokio::spawn(async move {
            let system = hermes_system_prompt();
            let user = hermes_task_prompt(&title, &description, &project, &agent);
            let outcome = run_state.hermes.chat(&system, &user).await;
            let now = paws_core::now_unix();
            match outcome {
                Ok(text) => {
                    let needs_approval = paws_core::parse_needs_approval(&text);
                    let summary = text
                        .lines()
                        .next()
                        .unwrap_or("Selesai.")
                        .chars()
                        .take(300)
                        .collect::<String>();
                    // The room message is "summary\n\ndetail": the
                    // detail is the REST of the answer, not the
                    // full text, or the first line would appear
                    // twice. Cap the room message: a full Hermes
                    // answer can be long, and the room is not a
                    // log file.
                    let rest: String = text.lines().skip(1).collect::<Vec<_>>().join("\n");
                    let detail: String = rest.chars().take(4000).collect();
                    let detail = if rest.chars().count() > 4000 {
                        format!("{detail}\n…(dipotong, jawaban penuh melebihi 4000 karakter)")
                    } else {
                        detail
                    };
                    let store = run_state.store.clone();
                    let queue_id_for_report = run_queue_id.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        store.blocking_lock().runner_report(
                            &queue_id_for_report,
                            RunnerId::Hermes,
                            ReportOutcome::Result,
                            &summary,
                            &detail,
                            needs_approval,
                            now,
                        )
                    })
                    .await;
                    broadcast(&run_state, "runner.reported", &run_queue_id, "hermes");
                    broadcast(&run_state, "message.sent", &run_queue_id, "hermes");
                    broadcast(&run_state, "progress.updated", &run_queue_id, "");
                    broadcast(&run_state, "queue.updated", &run_queue_id, "");
                    broadcast(&run_state, "task.updated", &run_queue_id, "");
                    tracing::info!("Hermes watch: run {} selesai", run_queue_id);
                }
                Err(error) => {
                    let error_for_report = error.clone();
                    let store = run_state.store.clone();
                    let queue_id_for_report = run_queue_id.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        store.blocking_lock().runner_report(
                            &queue_id_for_report,
                            RunnerId::Hermes,
                            ReportOutcome::Failed,
                            "Hermes gagal menjalankan task.",
                            &error_for_report,
                            None,
                            paws_core::now_unix(),
                        )
                    })
                    .await;
                    broadcast(&run_state, "runner.reported", &run_queue_id, "hermes");
                    broadcast(&run_state, "queue.updated", &run_queue_id, "");
                    tracing::warn!("Hermes watch: run {} gagal: {}", run_queue_id, error);
                }
            }
            let mut flight = run_state.hermes_flight.lock().await;
            if flight.as_ref().map(|f| f.queue_id.as_str()) == Some(run_queue_id.as_str()) {
                *flight = None;
            }
        });
        *state.hermes_flight.lock().await = Some(HermesFlight {
            queue_id: receipt.queue_id.clone(),
            started_at: now,
            abort: handle.abort_handle(),
        });
        tracing::info!(
            "Hermes watch: run dimulai untuk antrean {}",
            receipt.queue_id
        );
    }
}

/// Phase 21: agent connections + threads (Slack shell).
///
/// All endpoints require a Paws session, like `/api/state`.
/// Store access goes through `store21` (spawn_blocking +
/// `with_store`), the git/ACP work through the `agent21` and
/// `worktree` modules. Nothing here invents state: a missing
/// repo answers `repo_linked: false`, a missing `gh` answers
/// 503, and a closed ship gate answers 409.

fn err21(status: StatusCode, message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(json!({"error": message})))
}

/// Run a store closure off the async runtime, like
/// `a2a::with_store` but with the plain error shape the
/// Phase 21 handlers return.
async fn store21<R: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&mut dyn WorkspaceStore) -> R + Send + 'static,
) -> Result<R, (StatusCode, Json<serde_json::Value>)> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.blocking_lock().with_store(f))
        .await
        .map_err(|_| {
            err21(
                StatusCode::INTERNAL_SERVER_ERROR,
                "gagal mengakses workspace",
            )
        })
}

async fn snapshot21(state: &AppState) -> Result<Snapshot, (StatusCode, Json<serde_json::Value>)> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.blocking_lock().snapshot())
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca workspace"))
}

async fn list_connections(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    Ok(Json(json!({"connections": snap.agent_connections})))
}

#[derive(Deserialize)]
struct CreateConnectionBody {
    name: String,
    slug: String,
    #[serde(default)]
    cli_command: Option<String>,
    #[serde(default)]
    cli_args: Vec<String>,
    #[serde(default)]
    acp_endpoint: Option<String>,
    #[serde(default)]
    default_model: Option<String>,
}

// Phase 23: per-user AI accounts (BYO, ala 9Router/herdr/Orca).
// Every endpoint needs a session and is scoped to the calling
// username; another user's id answers 404, never 403, so
// existence does not leak. No endpoint ever returns a key, and
// no key is ever logged.
fn credentials_key_or_503(
    state: &AppState,
) -> Result<Arc<Vec<u8>>, (StatusCode, Json<serde_json::Value>)> {
    state.credentials_key.clone().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "penyimpanan kredensial akun AI belum tersedia di server ini"})),
    ))
}

/// The spawn environment for the calling user's account of
/// this provider, plus the Codex temp-home guard when the
/// account needs one. `None` provider means no per-user
/// mapping: the caller then runs the adapter-only handshake
/// (test) or refuses the turn (turn handler checks that
/// itself). Mapped + no account -> 409; a permanently dead
/// OAuth token -> 409 "sambungkan ulang"; a transient
/// refresh failure -> 502; the server key unavailable or
/// the stored credential undecryptable -> 503.
///
/// The returned runtime MUST be held across the whole spawn
/// (test handshake or turn) and dropped after: dropping it
/// deletes the Codex temp home. Phase 24 replaces the
/// Phase 23 `account_env_for_user` (env only) because a
/// Codex OAuth account has no env form at all.
async fn account_runtime_for_user(
    state: &AppState,
    username: &str,
    provider: Option<AiProvider>,
) -> Result<oauth::AccountRuntime, (StatusCode, Json<serde_json::Value>)> {
    let Some(provider) = provider else {
        return Ok(oauth::AccountRuntime {
            env: vec![],
            codex_home: None,
        });
    };
    let key = credentials_key_or_503(state)?;
    let config = oauth::config_for(provider, state.oauth_mock_base.as_deref());
    match oauth::resolve_account_runtime(
        &state.pool,
        &key,
        &state.oauth_refresh_locks,
        username,
        provider,
        config.as_ref(),
    )
    .await
    {
        Ok(Some(runtime)) => Ok(runtime),
        Ok(None) => Err(err21(
            StatusCode::CONFLICT,
            &format!(
                "Belum ada akun AI untuk {} — sambungkan akun AI kamu dulu di halaman Sambungan Agent",
                provider.label()
            ),
        )),
        Err(oauth::RuntimeError::Permanent(message)) => {
            Err(err21(StatusCode::CONFLICT, &message))
        }
        Err(oauth::RuntimeError::Transient(message)) => Err((
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        )),
        Err(oauth::RuntimeError::Decrypt(message)) => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": message})),
        )),
        Err(oauth::RuntimeError::NoAccount) => Err(err21(
            StatusCode::CONFLICT,
            &format!(
                "Belum ada akun AI untuk {} — sambungkan akun AI kamu dulu di halaman Sambungan Agent",
                provider.label()
            ),
        )),
    }
}

async fn list_ai_accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    // Listing reads non-secret fields only, so it does not need
    // the credentials key.
    let accounts = user_ai::list_accounts(&state.pool, &username)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca akun AI"))?;
    Ok(Json(json!({"accounts": accounts})))
}

#[derive(Deserialize)]
struct CreateAiAccountBody {
    provider: String,
    label: String,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    model: Option<String>,
    api_key: String,
}

async fn create_ai_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateAiAccountBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let key = credentials_key_or_503(&state)?;
    let Some(provider) = AiProvider::parse(&body.provider) else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider tidak dikenal (claude-code, codex, opencode)",
        ));
    };
    let id = user_ai::create_account(
        &state.pool,
        &key,
        &username,
        provider,
        &body.label,
        body.base_url.as_deref(),
        body.model.as_deref(),
        &body.api_key,
    )
    .await;
    match id {
        Ok(id) => Ok(Json(json!({"ok": true, "id": id}))),
        Err(user_ai::CreateAccountError::Validation(msg)) => {
            Err(err21(StatusCode::BAD_REQUEST, &msg))
        }
        Err(user_ai::CreateAccountError::Duplicate) => Err(err21(
            StatusCode::CONFLICT,
            "sudah ada akun untuk provider ini; hapus dulu yang lama",
        )),
        Err(user_ai::CreateAccountError::Db(_)) => Err(err21(
            StatusCode::INTERNAL_SERVER_ERROR,
            "gagal menyimpan akun AI",
        )),
    }
}

async fn test_ai_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let key = credentials_key_or_503(&state)?;
    let Some(account) = user_ai::get_account(&state.pool, &username, &id)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca akun AI"))?
    else {
        return Err(err21(StatusCode::NOT_FOUND, "akun AI tidak ditemukan"));
    };
    let snap = snapshot21(&state).await?;
    let Some(conn) = snap
        .agent_connections
        .iter()
        .find(|c| ai_provider_for(&c.agent_id) == Some(account.provider))
    else {
        return Err(err21(
            StatusCode::NOT_FOUND,
            "tidak ada koneksi agent untuk provider ini",
        ));
    };
    let conn = conn.clone();
    // Phase 24: the test runs with the resolved runtime
    // (Claude env, or a Codex temp CODEX_HOME held for the
    // whole handshake and deleted after). The runtime is
    // dropped at the end of this handler on every path.
    let runtime = account_runtime_for_user(&state, &username, Some(account.provider)).await?;
    let cwd = env::current_dir().unwrap_or_else(|_| worktree::worktree_root());
    let now = paws_core::now_unix() as i64;
    let mut outcome = agent21::test_connection(&conn, &cwd, &runtime.env).await;
    // Phase 24 §6(d): one retry after a refresh, and only
    // when the token was already expired at spawn time (a
    // token expiring mid-handshake). A second failure stands:
    // retrying again would only mask the real error.
    if !outcome.ok && account.auth_type == AuthType::OAuth {
        let expired = user_ai::get_oauth_tokens(&state.pool, &key, &username, account.provider)
            .await
            .ok()
            .flatten()
            .and_then(|t| t.expires_at)
            .map(|exp| exp <= now)
            .unwrap_or(false);
        if expired {
            if let Some(config) =
                oauth::config_for(account.provider, state.oauth_mock_base.as_deref())
            {
                if oauth::refresh_account(
                    &state.pool,
                    &key,
                    &state.oauth_refresh_locks,
                    &username,
                    account.provider,
                    &config,
                    true,
                )
                .await
                .is_ok()
                {
                    if let Ok(runtime2) =
                        account_runtime_for_user(&state, &username, Some(account.provider)).await
                    {
                        outcome = agent21::test_connection(&conn, &cwd, &runtime2.env).await;
                    }
                }
            }
        }
    }
    drop(runtime);
    let status = outcome.status;
    // The test ran: Connected stays Connected, anything else is
    // a failed test for this account (the handshake did not
    // answer with this account's env).
    let account_status = match status {
        paws_core::AgentConnectionStatus::Connected => AiAccountStatus::Connected,
        _ => AiAccountStatus::Failed,
    };
    // The account row keeps its own status; the connection
    // probe keeps the generic outcome detail (it names no
    // user and no account, so the snapshot stays safe to sync).
    let _ = user_ai::set_account_status(&state.pool, &username, &id, account_status, now).await;
    let id2 = conn.id.clone();
    let hint = Some(outcome.detail.clone());
    let _ = store21(&state, move |store| {
        store.set_agent_connection_probe(&id2, status, Some(now), hint)
    })
    .await;
    Ok(Json(json!({
        "ok": outcome.ok,
        "detail": outcome.detail,
        "status": match account_status {
            AiAccountStatus::Unknown => "Unknown",
            AiAccountStatus::Connected => "Connected",
            AiAccountStatus::Failed => "Failed",
        },
    })))
}

async fn delete_ai_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    delete_own_ai_account(&state, &username, &id).await
}

/// Shared by the API-key delete endpoint and the OAuth
/// "Putuskan" endpoint (design §5.7): deleting a row needs
/// no decryption, so it does not need the credentials key.
async fn delete_own_ai_account(
    state: &AppState,
    username: &str,
    id: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let deleted = user_ai::delete_account(&state.pool, username, id)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal menghapus akun AI"))?;
    if !deleted {
        return Err(err21(StatusCode::NOT_FOUND, "akun AI tidak ditemukan"));
    }
    Ok(Json(json!({"ok": true})))
}

// Phase 24: OAuth endpoints (design §5). Every endpoint
// needs a session and is scoped to the calling username;
// another user's id/flow answers 404, never 403. No
// endpoint ever returns a token, a code verifier, or a
// state value.

/// The public origin of this Paws server, for the
/// best-effort `redirect` mode callback URI: env
/// `PAWS_PUBLIC_ORIGIN` first, else the request Host
/// header as `https://<host>`, else the production origin.
fn paws_origin(headers: &HeaderMap) -> String {
    if let Ok(origin) = std::env::var("PAWS_PUBLIC_ORIGIN") {
        if !origin.trim().is_empty() {
            return origin.trim().trim_end_matches('/').to_string();
        }
    }
    if let Some(host) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|h| !h.is_empty())
    {
        return format!("https://{host}");
    }
    "https://paws.meowlabs.id".to_string()
}

#[derive(Deserialize)]
struct StartOAuthBody {
    provider: String,
    #[serde(default)]
    method: Option<String>,
}

async fn start_oauth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<StartOAuthBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    // Starting a flow the server cannot finish (no
    // encryption key to store the tokens with) would waste
    // the user's login: fail fast here, not at exchange.
    let _key = credentials_key_or_503(&state)?;
    let Some(provider) = AiProvider::parse(&body.provider) else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider tidak dikenal (claude-code, codex, opencode)",
        ));
    };
    if !supports_oauth(provider) {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider ini belum mendukung OAuth, pakai API key",
        ));
    }
    let method = OAuthMethod::parse(body.method.as_deref().unwrap_or("paste")).ok_or_else(
        || err21(StatusCode::BAD_REQUEST, "method tidak dikenal (paste, redirect, device)"),
    )?;
    if method == OAuthMethod::Device && provider != AiProvider::Codex {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "device code hanya tersedia untuk Codex",
        ));
    }
    let Some(config) = oauth::config_for(provider, state.oauth_mock_base.as_deref()) else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider ini belum mendukung OAuth, pakai API key",
        ));
    };
    oauth::sweep_expired_flows(&state.pool, &username).await;
    let (verifier, challenge, flow_state) = generate_pkce();
    let now = paws_core::now_unix() as i64;
    let flow_id = new_flow_id(now);
    match method {
        OAuthMethod::Device => {
            let device = oauth::request_device_code(&config).await.map_err(|reason| {
                (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error": reason})),
                )
            })?;
            let flow = oauth::OAuthFlow {
                id: flow_id.clone(),
                username: username.clone(),
                provider,
                state: flow_state,
                code_verifier: Some(verifier),
                redirect_uri: config.paste_redirect_uri.to_string(),
                auth_method: OAuthMethod::Device,
                device_code: Some(device.device_auth_id),
                device_user_code: Some(device.user_code.clone()),
                created_at: now,
                expires_at: now + oauth::flow_ttl_secs(),
            };
            oauth::create_flow(&state.pool, &flow)
                .await
                .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal memulai alur OAuth"))?;
            Ok(Json(json!({
                "ok": true,
                "flow_id": flow_id,
                "method": "device",
                "verification_uri": device.verification_uri,
                "user_code": device.user_code,
                "interval": device.interval_secs,
                "expires_in": device.expires_in_secs,
            })))
        }
        _ => {
            let redirect_uri = if method == OAuthMethod::Redirect {
                config.paws_callback_uri(&paws_origin(&headers))
            } else {
                config.paste_redirect_uri.to_string()
            };
            let auth_url = build_auth_url(&config, &redirect_uri, &flow_state, &challenge);
            let flow = oauth::OAuthFlow {
                id: flow_id.clone(),
                username,
                provider,
                state: flow_state,
                code_verifier: Some(verifier),
                redirect_uri: redirect_uri.clone(),
                auth_method: method,
                device_code: None,
                device_user_code: None,
                created_at: now,
                expires_at: now + oauth::flow_ttl_secs(),
            };
            oauth::create_flow(&state.pool, &flow)
                .await
                .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal memulai alur OAuth"))?;
            Ok(Json(json!({
                "ok": true,
                "flow_id": flow_id,
                "auth_url": auth_url,
                "method": method.slug(),
                "redirect_uri": redirect_uri,
            })))
        }
    }
}

/// Exchange one flow's code for tokens and store the
/// account (design §5.4). Used by the paste exchange
/// endpoint and, internally, by the redirect callback and
/// the device poll. The flow row is deleted on every exit
/// (success or failure): a code is single-use at the
/// provider, and a stored flow is a replayable login.
async fn complete_oauth_flow(
    state: &AppState,
    username: &str,
    flow: &oauth::OAuthFlow,
    code: &str,
    label: Option<&str>,
    model: Option<&str>,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    let Some(config) = oauth::config_for(flow.provider, state.oauth_mock_base.as_deref()) else {
        let _ = oauth::delete_flow(&state.pool, &flow.id).await;
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider ini belum mendukung OAuth",
        ));
    };
    let exchanged = oauth::exchange_code(
        &config,
        code,
        &flow.redirect_uri,
        flow.code_verifier.as_deref(),
        &flow.state,
    )
    .await;
    let tokens = match exchanged {
        Ok(tokens) => tokens,
        Err(reason) => {
            let _ = oauth::delete_flow(&state.pool, &flow.id).await;
            return Err((
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": reason})),
            ));
        }
    };
    let claude_email = if flow.provider == AiProvider::ClaudeCode {
        oauth::fetch_claude_profile_email(&config, &tokens.access_token).await
    } else {
        None
    };
    store_oauth_tokens(
        state,
        username,
        flow,
        tokens,
        claude_email,
        label,
        model,
    )
    .await
}

/// Map raw tokens, upsert the account, delete the flow row.
/// The flow is deleted on every exit (success or storage
/// failure): a code is single-use, and a stored flow is a
/// replayable login.
async fn store_oauth_tokens(
    state: &AppState,
    username: &str,
    flow: &oauth::OAuthFlow,
    tokens: oauth::TokenSet,
    claude_email: Option<String>,
    label: Option<&str>,
    model: Option<&str>,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    let key = credentials_key_or_503(state)?;
    let mapped = oauth::map_tokens(flow.provider, tokens, claude_email, paws_core::now_unix() as i64);
    let email = mapped.email.clone();
    let stored = user_ai::upsert_oauth_account(
        &state.pool,
        &key,
        username,
        flow.provider,
        label.unwrap_or(""),
        model,
        &mapped,
    )
    .await;
    let _ = oauth::delete_flow(&state.pool, &flow.id).await;
    match stored {
        Ok(id) => Ok((id, email)),
        Err(reason) => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": reason})),
        )),
    }
}

#[derive(Deserialize)]
struct ExchangeOAuthBody {
    flow_id: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    callback_url: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

async fn exchange_oauth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExchangeOAuthBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let Some(flow) = oauth::get_flow_by_id(&state.pool, &username, &body.flow_id)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca alur OAuth"))?
    else {
        return Err(err21(StatusCode::NOT_FOUND, "alur OAuth tidak ditemukan"));
    };
    // The pasted input: a full callback URL, or a bare code
    // (optionally `CODE#STATE`). A state that IS present
    // must match the flow; a missing state is accepted
    // because the flow id (unguessable, user-scoped) already
    // binds this exchange to the flow that started it.
    let raw = body
        .callback_url
        .as_deref()
        .or(body.code.as_deref())
        .ok_or_else(|| err21(StatusCode::BAD_REQUEST, "code atau callback_url wajib diisi"))?;
    let (code, pasted_state) = parse_callback_url(raw).map_err(|reason| {
        err21(StatusCode::BAD_REQUEST, &reason)
    })?;
    if let Some(pasted) = pasted_state {
        if pasted != flow.state {
            let _ = oauth::delete_flow(&state.pool, &flow.id).await;
            return Err(err21(
                StatusCode::BAD_REQUEST,
                "state callback tidak cocok dengan alur ini",
            ));
        }
    }
    let (id, email) = complete_oauth_flow(
        &state,
        &username,
        &flow,
        &code,
        body.label.as_deref(),
        body.model.as_deref(),
    )
    .await?;
    Ok(Json(json!({
        "ok": true,
        "id": id,
        "email": email,
        "provider": flow.provider.slug(),
    })))
}

fn oauth_error_page(message: &str) -> axum::response::Html<String> {
    axum::response::Html(format!(
        "<!DOCTYPE html><html lang=\"id\"><head><meta charset=\"utf-8\"><title>Paws OAuth</title></head>\
        <body><p>{message}</p><p><a href=\"/agents/connections\">Kembali ke Paws</a></p></body></html>"
    ))
}

/// `GET /api/ai-accounts/oauth/callback/<provider>`:
/// best-effort redirect mode (design §5.2, §3.1). The
/// browser that opens this URL just came from the
/// provider; the session cookie usually travels with it,
/// but a cross-site redirect may drop it, so the flow's
/// `state` (a 256-bit random secret in the callback URL
/// itself) is accepted as the credential when no session
/// is present, and a present session must own the flow.
/// The response is plain HTML that sends the browser back
/// to the connections page, never JSON.
async fn oauth_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(provider_slug): axum::extract::Path<String>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::response::Html<String> {
    let redirect_back = |ok: bool| {
        let suffix = if ok { "?oauth=ok" } else { "?oauth=error" };
        format!("/agents/connections{suffix}")
    };
    let Some(provider) = AiProvider::parse(&provider_slug) else {
        return oauth_error_page("Provider tidak dikenal.");
    };
    if let Some(error) = query.get("error") {
        if let Some(flow_state) = query.get("state") {
            if let Ok(Some(flow)) = oauth::get_flow_by_state(&state.pool, flow_state).await {
                let _ = oauth::delete_flow(&state.pool, &flow.id).await;
            }
        }
        let _ = error;
        return oauth_error_page(
            "Provider menolak otorisasi. Ulangi dari halaman Sambungan Agent.",
        );
    }
    let (Some(code), Some(flow_state)) = (query.get("code"), query.get("state")) else {
        return oauth_error_page(
            "Callback tidak mengandung code. Ulangi dari halaman Sambungan Agent.",
        );
    };
    let Ok(Some(flow)) = oauth::get_flow_by_state(&state.pool, flow_state).await else {
        return oauth_error_page(
            "Alur OAuth kedaluwarsa atau tidak dikenal. Ulangi dari halaman Sambungan Agent.",
        );
    };
    if flow.provider != provider {
        let _ = oauth::delete_flow(&state.pool, &flow.id).await;
        return oauth_error_page(
            "Provider callback tidak cocok dengan alur ini. Ulangi dari halaman Sambungan Agent.",
        );
    }
    if let Some(username) = authed_user(&state, &headers).await {
        if !username.eq_ignore_ascii_case(&flow.username) {
            return oauth_error_page(
                "Alur ini milik pengguna lain. Ulangi dari halaman Sambungan Agent.",
            );
        }
    }
    let username = flow.username.clone();
    match complete_oauth_flow(&state, &username, &flow, code, None, None).await {
        Ok(_) => axum::response::Html(format!(
            "<!DOCTYPE html><html lang=\"id\"><head><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; url={}\"><title>Paws OAuth</title></head>\
            <body><p>Akun tersambung. <a href=\"{}\">Kembali ke Paws</a></p></body></html>",
            redirect_back(true),
            redirect_back(true)
        )),
        Err(_) => oauth_error_page(
            "Penukaran code gagal. Ulangi dari halaman Sambungan Agent.",
        ),
    }
}

#[derive(Deserialize)]
struct DevicePollBody {
    flow_id: String,
}

async fn device_poll_oauth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DevicePollBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let Some(flow) = oauth::get_flow_by_id(&state.pool, &username, &body.flow_id)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca alur OAuth"))?
    else {
        return Err(err21(StatusCode::NOT_FOUND, "alur OAuth tidak ditemukan"));
    };
    if flow.auth_method != OAuthMethod::Device || flow.provider != AiProvider::Codex {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "alur ini bukan device code Codex",
        ));
    }
    let Some(device_auth_id) = flow.device_code.clone() else {
        let _ = oauth::delete_flow(&state.pool, &flow.id).await;
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "alur device code ini rusak, mulai lagi",
        ));
    };
    let Some(config) = oauth::config_for(flow.provider, state.oauth_mock_base.as_deref()) else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider ini belum mendukung OAuth",
        ));
    };
    // The poll body is `{device_auth_id, user_code}` (the
    // Codex device flow): both halves were stored at start.
    let user_code = flow.device_user_code.clone().unwrap_or_default();
    let polled = oauth::poll_device_code(&config, &device_auth_id, &user_code)
        .await
        .map_err(|reason| (StatusCode::BAD_GATEWAY, Json(json!({"error": reason}))))?;
    match polled {
        oauth::DevicePoll::Pending => Ok(Json(json!({ "pending": true }))),
        oauth::DevicePoll::Denied(message) => {
            let _ = oauth::delete_flow(&state.pool, &flow.id).await;
            Err((
                StatusCode::GONE,
                Json(json!({"error": message})),
            ))
        }
        oauth::DevicePoll::Code {
            authorization_code,
            code_verifier,
        } => {
            let verifier = code_verifier
                .as_deref()
                .or(flow.code_verifier.as_deref());
            // Exchange with the device flow's verifier (or the
            // one the poll returned): the token endpoint gets
            // the same redirect URI the flow started with.
            let exchanged = oauth::exchange_code(
                &config,
                &authorization_code,
                &flow.redirect_uri,
                verifier,
                &flow.state,
            )
            .await;
            let tokens = match exchanged {
                Ok(tokens) => tokens,
                Err(reason) => {
                    let _ = oauth::delete_flow(&state.pool, &flow.id).await;
                    return Err((
                        StatusCode::BAD_GATEWAY,
                        Json(json!({"error": reason})),
                    ));
                }
            };
            let (id, email) = store_oauth_tokens(&state, &username, &flow, tokens, None, None, None).await?;
            Ok(Json(json!({
                "ok": true,
                "id": id,
                "email": email,
                "provider": flow.provider.slug(),
            })))
        }
        oauth::DevicePoll::Tokens(tokens) => {
            let (id, email) = store_oauth_tokens(&state, &username, &flow, tokens, None, None, None).await?;
            Ok(Json(json!({
                "ok": true,
                "id": id,
                "email": email,
                "provider": flow.provider.slug(),
            })))
        }
    }
}

#[derive(Deserialize)]
struct RefreshOAuthBody {
    id: String,
}

async fn refresh_oauth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RefreshOAuthBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let key = credentials_key_or_503(&state)?;
    let Some(account) = user_ai::get_account(&state.pool, &username, &body.id)
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca akun AI"))?
    else {
        return Err(err21(StatusCode::NOT_FOUND, "akun AI tidak ditemukan"));
    };
    if account.auth_type != AuthType::OAuth {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "akun API key tidak punya token OAuth untuk diperbarui",
        ));
    }
    let Some(config) = oauth::config_for(account.provider, state.oauth_mock_base.as_deref())
    else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "provider ini belum mendukung OAuth",
        ));
    };
    match oauth::refresh_account(
        &state.pool,
        &key,
        &state.oauth_refresh_locks,
        &username,
        account.provider,
        &config,
        true,
    )
    .await
    {
        Ok(tokens) => Ok(Json(json!({
            "ok": true,
            "email": tokens.email,
            "provider": account.provider.slug(),
        }))),
        Err(oauth::RefreshError::Permanent(_)) => Err(err21(
            StatusCode::CONFLICT,
            "token sudah tidak berlaku, sambungkan ulang akun ini",
        )),
        Err(oauth::RefreshError::Transient(_)) => Err((
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": "refresh token gagal, coba lagi"})),
        )),
        Err(oauth::RefreshError::NoAccount) => {
            Err(err21(StatusCode::NOT_FOUND, "akun AI tidak ditemukan"))
        }
        Err(oauth::RefreshError::Decrypt(reason)) => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": reason})),
        )),
    }
}

async fn disconnect_oauth(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    delete_own_ai_account(&state, &username, &id).await
}

async fn create_connection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateConnectionBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let id = store21(&state, move |store| {
        store.add_agent_connection(
            &body.name,
            &body.slug,
            body.cli_command,
            body.cli_args,
            body.acp_endpoint,
            body.default_model,
        )
    })
    .await?;
    let id = id.map_err(|e| err21(StatusCode::BAD_REQUEST, &e))?;
    broadcast(&state, "state.changed", &id, "agent custom ditambah");
    Ok(Json(json!({"ok": true, "id": id})))
}

async fn test_connection_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let snap = snapshot21(&state).await?;
    let Some(conn) = snap.agent_connections.iter().find(|c| c.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "agent tidak ditemukan"));
    };
    let conn = conn.clone();
    let cwd = env::current_dir().unwrap_or_else(|_| worktree::worktree_root());
    // Phase 23/24: a mapped provider is tested with the
    // CALLING user's account runtime (no account = fail
    // fast, 409). An unmapped provider keeps the
    // adapter-only handshake.
    let runtime =
        account_runtime_for_user(&state, &username, ai_provider_for(&conn.agent_id)).await?;
    let outcome = agent21::test_connection(&conn, &cwd, &runtime.env).await;
    drop(runtime);
    let now = paws_core::now_unix() as i64;
    let status = outcome.status;
    let hint = Some(outcome.detail.clone());
    let id2 = id.clone();
    store21(&state, move |store| {
        store.set_agent_connection_probe(&id2, status, Some(now), hint)
    })
    .await?;
    if outcome.ok {
        broadcast(&state, "agent.connected", &id, &conn.name);
    } else {
        broadcast(&state, "state.changed", &id, &conn.name);
    }
    Ok(Json(json!({
        "ok": outcome.ok,
        "detail": outcome.detail,
        "status": format!("{:?}", outcome.status),
    })))
}

async fn delete_connection(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    let Some(conn) = snap.agent_connections.iter().find(|c| c.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "agent tidak ditemukan"));
    };
    if conn.kind != paws_core::AgentConnectionKind::Custom {
        return Err(err21(
            StatusCode::CONFLICT,
            "agent builtin tidak bisa dihapus",
        ));
    }
    let id2 = id.clone();
    let removed = store21(&state, move |store| store.remove_agent_connection(&id2)).await?;
    if !removed {
        return Err(err21(
            StatusCode::CONFLICT,
            "agent masih dipakai thread, hapus thread-nya dulu",
        ));
    }
    broadcast(&state, "state.changed", &id, "agent custom dihapus");
    Ok(Json(json!({"ok": true})))
}

async fn list_threads(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    Ok(Json(json!({"threads": snap.agent_threads})))
}

#[derive(Deserialize)]
struct CreateThreadBody {
    channel_room_id: String,
    project_id: String,
    agent_id: String,
    title: String,
    #[serde(default)]
    repo_path: Option<String>,
}

async fn create_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateThreadBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let Some(agent_id) = ExternalAgentId::parse(&body.agent_id) else {
        return Err(err21(StatusCode::BAD_REQUEST, "agent tidak dikenal"));
    };
    // The repo is validated before the row exists, so a bad
    // repo path never leaves a half-created thread behind.
    let repo_path = body.repo_path.filter(|p| !p.trim().is_empty()).or_else(|| {
        env::var("PAWS_PROJECT_REPO")
            .ok()
            .filter(|p| !p.trim().is_empty())
    });
    if let Some(repo) = &repo_path {
        let repo_pb = PathBuf::from(repo);
        let is_repo = tokio::task::spawn_blocking(move || worktree::is_git_repo(&repo_pb))
            .await
            .unwrap_or(false);
        if !is_repo {
            return Err(err21(StatusCode::BAD_REQUEST, "repo_path bukan repo git"));
        }
    }
    let room = body.channel_room_id.clone();
    let project = body.project_id.clone();
    let title = body.title.clone();
    let thread_id = store21(&state, move |store| {
        store.add_agent_thread(&room, &project, &agent_id, &title)
    })
    .await?;
    let Some(thread_id) = thread_id else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "room/agent tidak dikenal atau judul kosong",
        ));
    };
    // With a repo, the worktree is created now, on the thread
    // branch. A worktree failure does not delete the thread:
    // the thread stays chat-only and the failure is reported
    // honestly in the response.
    let mut worktree_error: Option<String> = None;
    let mut worktree_path: Option<String> = None;
    if let Some(repo) = &repo_path {
        let snap = snapshot21(&state).await?;
        let branch = snap
            .agent_threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| t.branch.clone())
            .unwrap_or_default();
        let root = worktree::worktree_root();
        let dest = worktree::worktree_path_for(&root, &thread_id);
        let repo_pb = PathBuf::from(repo);
        let created = tokio::task::spawn_blocking(move || {
            worktree::create_worktree(&repo_pb, &dest, &branch)
        })
        .await;
        match created {
            Ok(Ok(())) => {
                let dest_str = worktree::worktree_path_for(&root, &thread_id)
                    .to_string_lossy()
                    .into_owned();
                let tid = thread_id.clone();
                store21(&state, move |store| {
                    store.set_thread_worktree_path(&tid, &dest_str)
                })
                .await?;
                worktree_path = Some(
                    worktree::worktree_path_for(&root, &thread_id)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            Ok(Err(e)) => worktree_error = Some(e),
            Err(_) => {
                worktree_error = Some("gagal membuat worktree".to_string());
            }
        }
    }
    broadcast(&state, "thread.updated", &thread_id, &body.title);
    Ok(Json(json!({
        "ok": true,
        "id": thread_id,
        "repo_linked": repo_path.is_some(),
        "worktree_path": worktree_path,
        "worktree_error": worktree_error,
    })))
}

async fn get_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    let Some(thread) = snap.agent_threads.iter().find(|t| t.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    };
    let turns: Vec<_> = snap
        .thread_turns
        .iter()
        .filter(|t| t.thread_id == id)
        .cloned()
        .collect();
    Ok(Json(json!({"thread": thread, "turns": turns})))
}

/// Phase 22: run one turn on a thread.
///
/// `POST /api/threads/:id/turns` with `{prompt}`: claims
/// the next turn number (one running turn per thread, a
/// second concurrent start is 409), runs the thread's agent
/// CLI over ACP (`session/new` in the thread worktree, then
/// `session/prompt`) with live `turn.progress` SSE, and when
/// the agent finishes checkpoints the worktree, measures
/// the real diff, and records the turn as PendingReview with
/// a `diff.ready` broadcast.
///
/// Only an agent whose connection status is `Connected`
/// (the Phase 21 probe passed) may run: `NotLoggedIn` /
/// `Unknown` / missing CLI / chat-only thread (no repo) all
/// answer 409/503 honestly, never a fake run. Bypass mode
/// changes nothing here: it only applies to approving the
/// diff afterwards, never to skipping execution. A timeout
/// (default 600 dtk, `PAWS_TURN_TIMEOUT_SECS`) kills the
/// agent cleanly, clears the running flag, and answers 504
/// with no turn recorded; an agent error answers 502, also
/// with no turn recorded.
#[derive(Deserialize)]
struct RunTurnBody {
    prompt: String,
}

async fn run_thread_turn(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<RunTurnBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(username) = authed_user(&state, &headers).await else {
        return Err(unauthorized());
    };
    let prompt = body.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err(err21(StatusCode::BAD_REQUEST, "prompt tidak boleh kosong"));
    }
    if prompt.chars().count() > paws_core::MAX_TURN_PROMPT_CHARS {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "prompt terlalu panjang (maksimum 20.000 karakter)",
        ));
    }
    let snap = snapshot21(&state).await?;
    let Some(thread) = snap.agent_threads.iter().find(|t| t.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    };
    if thread.status != paws_core::AgentThreadStatus::Active {
        return Err(err21(
            StatusCode::CONFLICT,
            "thread sudah selesai atau diarsipkan, tidak bisa jalan turn baru",
        ));
    }
    let Some(conn) = snap
        .agent_connections
        .iter()
        .find(|c| c.agent_id == thread.agent_id)
    else {
        return Err(err21(
            StatusCode::CONFLICT,
            "agent thread ini tidak dikenal",
        ));
    };
    if conn.status != paws_core::AgentConnectionStatus::Connected {
        return Err(err21(
            StatusCode::CONFLICT,
            &format!(
                "agent {} belum tersambung (status: {}). Jalankan Uji sambungan dulu.",
                conn.name,
                conn.status.label()
            ),
        ));
    }
    let Some(cli) = conn.cli_command.clone() else {
        return Err(err21(
            StatusCode::CONFLICT,
            "agent ini tidak punya perintah CLI yang terverifikasi",
        ));
    };
    // Phase 23: the turn runs with the CALLING user's AI
    // account, never a shared one. A mapped provider without
    // an account fails here with 409, before any process is
    // spawned. A BUILTIN unmapped provider cannot run a
    // per-user turn at all (its login lives on the VPS, not in
    // Paws). A CUSTOM agent is different: its auth lives in
    // the CLI itself (that is the point of a custom agent), so
    // it keeps the Phase 22 behaviour and runs with no extra
    // env. (Correction 1 Dec 2026: the first draft 409'd
    // custom agents too, which broke the three agent22
    // integration tests and the custom-agent turn feature.)
    let provider = ai_provider_for(&conn.agent_id);
    let runtime = match provider {
        Some(p) => account_runtime_for_user(&state, &username, Some(p)).await?,
        None if conn.kind == paws_core::AgentConnectionKind::Builtin => {
            return Err(err21(
                StatusCode::CONFLICT,
                "agent ini belum mendukung akun per user; butuh login di VPS",
            ));
        }
        None => oauth::AccountRuntime {
            env: vec![],
            codex_home: None,
        },
    };
    let account_env = runtime.env.clone();
    let cli_args = conn.cli_args.clone();
    let Some(worktree_path) = thread.worktree_path.clone() else {
        return Err(err21(
            StatusCode::CONFLICT,
            "thread ini belum ada repo yang ditautkan, tidak ada worktree untuk dijalankan",
        ));
    };
    let thread_title = thread.title.clone();
    let max_turns = thread.max_turns;
    let running = thread.running_turn;
    // The claim is the guard: one store call, under the store
    // lock, so a concurrent second start loses here.
    let id2 = id.clone();
    let claimed = store21(&state, move |store| store.try_start_turn(&id2)).await?;
    let n = match claimed {
        Ok(n) => n,
        Err("berjalan") => {
            return Err(err21(
                StatusCode::CONFLICT,
                &format!(
                    "turn {} sedang berjalan di thread ini",
                    running.unwrap_or(0)
                ),
            ));
        }
        Err("maksimum") => {
            return Err(err21(
                StatusCode::CONFLICT,
                &format!("thread sudah mencapai {max_turns} turn maksimum"),
            ));
        }
        Err(_) => {
            return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
        }
    };
    let wt = PathBuf::from(&worktree_path);
    let base = tokio::task::spawn_blocking({
        let wt = wt.clone();
        move || worktree::current_head(&wt)
    })
    .await
    .unwrap_or(None);
    broadcast(
        &state,
        "turn.started",
        &id,
        &prompt.chars().take(120).collect::<String>(),
    );
    let events = state.events.clone();
    let progress_thread = id.clone();
    let timeout = agent22::run_turn_timeout();
    let outcome = agent22::run_turn(&cli, &cli_args, &account_env, &wt, &prompt, timeout, move |ev| {
        let text = match ev {
            agent22::TurnEvent::Message(t)
            | agent22::TurnEvent::Thought(t)
            | agent22::TurnEvent::Tool(t)
            | agent22::TurnEvent::Other(t) => t,
        };
        let short: String = text.chars().take(500).collect();
        let _ = events.send(StoreEvent {
            kind: "turn.progress".to_string(),
            id: progress_thread.clone(),
            title: short,
        });
    })
    .await;
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(agent22::TurnError::Timeout) => {
            let id3 = id.clone();
            store21(&state, move |store| store.clear_turn_running(&id3)).await?;
            broadcast(&state, "turn.failed", &id, "agent tidak menjawab");
            return Err((
                StatusCode::GATEWAY_TIMEOUT,
                Json(
                    json!({"error": format!("agent tidak menjawab dalam {} detik; turn tidak dicatat", timeout.as_secs())}),
                ),
            ));
        }
        Err(agent22::TurnError::Failed(reason)) => {
            let id3 = id.clone();
            store21(&state, move |store| store.clear_turn_running(&id3)).await?;
            broadcast(&state, "turn.failed", &id, "agent gagal");
            return Err(err21(StatusCode::BAD_GATEWAY, &reason));
        }
    };
    // Phase 24: the turn is over on every path past here, so
    // the Codex temp home (if any) is deleted now.
    drop(runtime);
    let summary = {
        let first = outcome.agent_text.lines().next().unwrap_or("").trim();
        let mut summary: String = first.chars().take(200).collect();
        if summary.is_empty() {
            summary = format!("Turn selesai (stopReason: {})", outcome.stop_reason);
        } else if outcome.stop_reason != "end_turn" {
            summary = format!("{summary} (stop: {})", outcome.stop_reason);
        }
        summary
    };
    // Measure the real diff: checkpoint the worktree, then
    // diff base..head. A checkpoint failure does not invent
    // a turn: the turn is still recorded (the agent did run),
    // with no head commit, so the Diff page honestly says
    // "turn ini belum punya commit" and the uncommitted files
    // stay in the worktree for the next turn.
    let wt2 = wt.clone();
    let base2 = base.clone();
    let summary2 = summary.clone();
    let measured = tokio::task::spawn_blocking(move || {
        let head = match worktree::checkpoint(&wt2, &format!("Turn {n}: {summary2}")) {
            Ok(Some(head)) => Some(head),
            Ok(None) => base2.clone(),
            Err(_) => None,
        };
        let (files_changed, added, removed) = match (&base2, &head) {
            (Some(base), Some(head)) if base != head => {
                match worktree::diff_range(&wt2, base, head) {
                    Ok(diff) => (diff.files_changed, diff.added, diff.removed),
                    Err(_) => (0, 0, 0),
                }
            }
            _ => (0, 0, 0),
        };
        (head, files_changed, added, removed)
    })
    .await
    .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal mengukur diff"))?;
    let (head, files_changed, added, removed) = measured;
    // Record the turn + its approval item and clear the
    // running flag in one store call: the turn number, the
    // count, and the flag can never disagree afterwards.
    let id4 = id.clone();
    let prompt2 = prompt.clone();
    let summary3 = summary.clone();
    let base3 = base.clone();
    let recorded = store21(&state, move |store| {
        let turn_id = store.add_thread_turn(
            &id4,
            &prompt2,
            &summary3,
            files_changed,
            added,
            removed,
            base3,
            head,
        );
        if let Some(turn_id) = turn_id {
            store.ensure_thread_approval(&id4, n);
            store.clear_turn_running(&id4);
            Some(turn_id)
        } else {
            store.clear_turn_running(&id4);
            None
        }
    })
    .await?;
    let Some(turn_id) = recorded else {
        return Err(err21(
            StatusCode::CONFLICT,
            "gagal mencatat turn (thread penuh atau hilang)",
        ));
    };
    broadcast(&state, "diff.ready", &id, &turn_id);
    broadcast(&state, "thread.updated", &id, &thread_title);
    Ok(Json(json!({
        "ok": true,
        "turn": n,
        "turn_id": turn_id,
        "stop_reason": outcome.stop_reason,
        "files_changed": files_changed,
        "added": added,
        "removed": removed,
        "status": "PendingReview",
    })))
}

#[derive(Deserialize)]
struct HandoffBody {
    agent_id: String,
}

async fn handoff_thread_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<HandoffBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let Some(agent_id) = ExternalAgentId::parse(&body.agent_id) else {
        return Err(err21(StatusCode::BAD_REQUEST, "agent tidak dikenal"));
    };
    let snap = snapshot21(&state).await?;
    let Some(thread) = snap.agent_threads.iter().find(|t| t.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    };
    if snap
        .agent_connections
        .iter()
        .all(|c| c.agent_id != agent_id)
    {
        return Err(err21(StatusCode::BAD_REQUEST, "agent belum tersambung"));
    }
    if thread.agent_id == agent_id {
        return Err(err21(
            StatusCode::CONFLICT,
            "thread sudah dipegang agent itu",
        ));
    }
    let id2 = id.clone();
    let done = store21(&state, move |store| store.handoff_thread(&id2, &agent_id)).await?;
    if !done {
        return Err(err21(StatusCode::CONFLICT, "handoff gagal"));
    }
    broadcast(&state, "thread.updated", &id, "handoff thread");
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct ModeBody {
    mode: String,
}

async fn set_thread_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<ModeBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let Some(mode) = ApprovalMode::parse(&body.mode) else {
        return Err(err21(
            StatusCode::BAD_REQUEST,
            "mode harus AskFirst atau Bypass",
        ));
    };
    let id2 = id.clone();
    let done = store21(&state, move |store| {
        store.set_thread_approval_mode(&id2, mode)
    })
    .await?;
    if !done {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    }
    broadcast(&state, "approval.mode", &id, mode.label());
    Ok(Json(json!({"ok": true, "mode": body.mode})))
}

async fn get_thread_diff(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    let Some(thread) = snap.agent_threads.iter().find(|t| t.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    };
    let Some(worktree_path) = thread.worktree_path.clone() else {
        return Ok(Json(json!({"repo_linked": false})));
    };
    let tab = query.get("tab").map(|s| s.as_str()).unwrap_or("turn");
    let wt = PathBuf::from(&worktree_path);
    if tab == "all" {
        let status = tokio::task::spawn_blocking(move || worktree::status_summary(&wt))
            .await
            .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca worktree"))?
            .map_err(|e| err21(StatusCode::BAD_GATEWAY, &e))?;
        return Ok(Json(json!({
            "repo_linked": true,
            "tab": "all",
            "files": status.files,
        })));
    }
    let turns: Vec<_> = snap
        .thread_turns
        .iter()
        .filter(|t| t.thread_id == id)
        .cloned()
        .collect();
    let n = match query.get("turn").and_then(|s| s.parse::<u32>().ok()) {
        Some(n) => n,
        None => turns.iter().map(|t| t.n).max().unwrap_or(0),
    };
    if turns.is_empty() || n == 0 {
        return Ok(Json(json!({
            "repo_linked": true,
            "tab": "turn",
            "turn": null,
            "diff": "",
            "files_changed": 0,
            "added": 0,
            "removed": 0,
        })));
    }
    let Some(turn) = turns.iter().find(|t| t.n == n) else {
        return Err(err21(StatusCode::NOT_FOUND, "turn tidak ditemukan"));
    };
    let (Some(base), Some(head)) = (&turn.base_commit, &turn.head_commit) else {
        return Ok(Json(json!({
            "repo_linked": true,
            "tab": "turn",
            "turn": turn,
            "diff": "",
            "files_changed": turn.files_changed,
            "added": turn.added,
            "removed": turn.removed,
            "note": "turn ini belum punya commit",
        })));
    };
    let base = base.clone();
    let head = head.clone();
    let diff = tokio::task::spawn_blocking(move || worktree::diff_range(&wt, &base, &head))
        .await
        .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal membaca diff"))?
        .map_err(|e| err21(StatusCode::BAD_GATEWAY, &e))?;
    Ok(Json(json!({
        "repo_linked": true,
        "tab": "turn",
        "turn": turn,
        "diff": diff.text,
        "files_changed": diff.files_changed,
        "added": diff.added,
        "removed": diff.removed,
    })))
}

/// Approve / reject one turn. The turn and the Approvals-queue
/// item (`ap-thread-<thread>-<turn>`) are decided together, in
/// one store call, so the Diff page and the queue can never
/// disagree. An already-decided approval that disagrees with
/// the requested decision refuses with 409 instead of silently
/// splitting the two.
async fn decide_turn(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path((id, n)): axum::extract::Path<(String, u32)>,
    approved: bool,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let verb = if approved { "disetujui" } else { "ditolak" };
    let outcome = store21(&state, move |store| {
        let Some(turn) = store.thread_turn(&id, n) else {
            return Err("not-found".to_string());
        };
        if turn.status != paws_core::TurnStatus::PendingReview {
            return Err("decided".to_string());
        }
        let Some(approval_id) = store.ensure_thread_approval(&id, n) else {
            return Err("not-found".to_string());
        };
        if let Some(existing) = store.approvals().iter().find(|a| a.id == approval_id) {
            let decided_approved = existing.status == paws_core::ApprovalStatus::Approved;
            if existing.status != paws_core::ApprovalStatus::Pending && decided_approved != approved
            {
                return Err("approval-conflict".to_string());
            }
        }
        let changed = if approved {
            store.approve_thread_turn(&id, n)
        } else {
            store.reject_thread_turn(&id, n)
        };
        if !changed {
            return Err("decided".to_string());
        }
        store.decide_approval(&approval_id, approved);
        Ok(approval_id)
    })
    .await?;
    let approval_id = match outcome {
        Ok(id) => id,
        Err(reason) => {
            return Err(match reason.as_str() {
                "not-found" => err21(StatusCode::NOT_FOUND, "turn tidak ditemukan"),
                "decided" => err21(StatusCode::CONFLICT, "turn sudah diputuskan"),
                "approval-conflict" => err21(
                    StatusCode::CONFLICT,
                    "item Persetujuan ini sudah diputuskan berlawanan di antrean",
                ),
                _ => err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal memutuskan turn"),
            });
        }
    };
    broadcast(&state, "approval.decided", &approval_id, verb);
    Ok(Json(json!({"ok": true, "approval_id": approval_id})))
}

async fn approve_turn(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(path): axum::extract::Path<(String, u32)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    decide_turn(State(state), headers, axum::extract::Path(path), true).await
}

async fn reject_turn(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(path): axum::extract::Path<(String, u32)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    decide_turn(State(state), headers, axum::extract::Path(path), false).await
}

async fn ship_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot21(&state).await?;
    let Some(thread) = snap.agent_threads.iter().find(|t| t.id == id) else {
        return Err(err21(StatusCode::NOT_FOUND, "thread tidak ditemukan"));
    };
    let turns: Vec<_> = snap
        .thread_turns
        .iter()
        .filter(|t| t.thread_id == id)
        .cloned()
        .collect();
    if !paws_core::can_ship(thread.approval_mode, &turns) {
        let pending = turns
            .iter()
            .filter(|t| t.status == paws_core::TurnStatus::PendingReview)
            .count();
        let rejected = turns
            .iter()
            .filter(|t| t.status == paws_core::TurnStatus::Rejected)
            .count();
        return Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "belum bisa ship: {} turn menunggu persetujuan, {} turn ditolak",
                    pending, rejected
                ),
                "code": "ship_gate",
            })),
        ));
    }
    let Some(worktree_path) = thread.worktree_path.clone() else {
        return Err(err21(
            StatusCode::CONFLICT,
            "thread ini belum ada repo yang ditautkan, tidak ada yang bisa di-push",
        ));
    };
    let branch = thread.branch.clone();
    let title = thread.title.clone();
    let thread_id = thread.id.clone();
    let wt = PathBuf::from(&worktree_path);
    let turn_lines: Vec<String> = turns
        .iter()
        .map(|t| format!("- Turn {}: {}", t.n, t.summary))
        .collect();
    let branch_for_ship = branch.clone();
    let shipped = tokio::task::spawn_blocking(move || {
        // Commit first when the worktree is dirty, then push,
        // then open the PR. Each step reports its own honest
        // failure; a missing `gh` is 503, never a fake PR.
        if let Err(e) = worktree::checkpoint(&wt, "Ship: commit sisa perubahan") {
            return Err((StatusCode::BAD_GATEWAY, e));
        }
        if let Err(e) = worktree::push_branch(&wt, &branch_for_ship) {
            return Err((StatusCode::BAD_GATEWAY, e));
        }
        if !worktree::gh_available() {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "gh tidak terpasang atau tidak login di server ini".to_string(),
            ));
        }
        let body = format!(
            "Thread {} oleh Paws Phase 21.\n\n{}",
            thread_id,
            turn_lines.join("\n")
        );
        match worktree::open_pr(&wt, &title, &body) {
            Ok(url) => Ok(url),
            Err(e) => Err((StatusCode::BAD_GATEWAY, e)),
        }
    })
    .await
    .map_err(|_| err21(StatusCode::INTERNAL_SERVER_ERROR, "gagal menjalankan ship"))?;
    let pr_url = shipped.map_err(|(status, message)| err21(status, &message))?;
    let id2 = id.clone();
    store21(&state, move |store| {
        store.set_thread_status(&id2, paws_core::AgentThreadStatus::Done)
    })
    .await?;
    broadcast(&state, "thread.updated", &id, "thread di-ship");
    Ok(Json(
        json!({"ok": true, "pr_url": pr_url, "branch": branch}),
    ))
}

fn dist_dir() -> PathBuf {
    env::var("PAWS_DIST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("dist"))
}

fn db_path() -> PathBuf {
    env::var("PAWS_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/paws.db"))
}

/// Static files from `dist/`, with an SPA fallback to `index.html`.
/// A request for a missing asset (js, css, wasm, image) answers 404
/// instead of the fallback page, so broken asset links stay visible.
/// `/api/*` never falls back: unknown API paths answer 404.
async fn spa_fallback(uri: Uri) -> Response {
    let dist = dist_dir();
    let req_path = uri.path().trim_start_matches('/');

    if req_path.contains("..") || req_path.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }

    let is_asset = matches!(
        PathBuf::from(req_path).extension().and_then(|e| e.to_str()),
        Some("js" | "mjs" | "css" | "wasm" | "map" | "png" | "jpg" | "svg" | "ico" | "json")
    );

    let candidate = dist.join(req_path);
    let path = if !req_path.is_empty() && candidate.is_file() {
        candidate
    } else if is_asset {
        return StatusCode::NOT_FOUND.into_response();
    } else {
        dist.join("index.html")
    };

    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let mime = match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    };
    ([(header::CONTENT_TYPE, mime)], bytes).into_response()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let dist = dist_dir();
    let port: u16 = env::var("PAWS_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);

    if !dist.join("index.html").exists() {
        tracing::warn!(
            "dist/index.html not found in {}: run `trunk build` first, the server will answer 404 for app routes",
            dist.display()
        );
    }

    // SqliteStore owns a Tokio runtime and blocks on it, so it must
    // be opened outside the async runtime context: spawn_blocking.
    // In memory mode the store is dropped inside that thread too:
    // dropping its runtime from async context panics.
    let path = db_path();
    let want_sqlite = env::var("PAWS_STORE").as_deref() != Ok("memory");
    let (pool, sqlite) = tokio::task::spawn_blocking(move || {
        let store = SqliteStore::open(&path).expect("opening the SQLite store");
        let pool = store.pool().clone();
        if want_sqlite {
            (pool, Some(store))
        } else {
            (pool, None)
        }
    })
    .await
    .expect("opening the SQLite store");
    let secret = Arc::new(load_or_create_secret(&db_path()));
    let store = match sqlite {
        Some(sqlite) => ServerStore::Sqlite(sqlite),
        None => {
            tracing::info!("PAWS_STORE=memory: workspace lives in memory, auth still uses SQLite");
            ServerStore::Memory(MemoryStore::new())
        }
    };
    let (events, _) = broadcast::channel::<StoreEvent>(64);
    let iris = Arc::new(IrisClient::from_env_with_pool(pool.clone()));
    if iris.configured() {
        tracing::info!(
            "IRIS mail configured for mailbox {}",
            iris.mailbox_id().unwrap_or_default()
        );
    } else {
        tracing::info!("IRIS mail not configured (set IRIS_MAILBOX_ID, IRIS_EMAIL, IRIS_MAILBOX_PASSWORD to enable)");
    }
    let sebarin = Arc::new(SebarinClient::from_env());
    if sebarin.configured() {
        tracing::info!("Sebarin configured (SEBARIN_API_KEY set)");
    } else {
        tracing::info!("Sebarin not configured (set SEBARIN_API_KEY to enable)");
    }
    let zapsend = Arc::new(ZapsendClient::from_env());
    if zapsend.configured().await {
        tracing::info!("Zapsend configured (binary answers --version)");
    } else {
        tracing::info!(
            "Zapsend not configured (binary zapsend tidak ditemukan, set ZAPSEND_BIN to enable)"
        );
    }
    let telegram = Arc::new(TelegramClient::from_env_with_pool(pool.clone()));
    if telegram.configured() {
        tracing::info!(
            "Telegram configured (bot @{BOT_USERNAME}, token dari PAWS_TELEGRAM_BOT_TOKEN)"
        );
    } else {
        tracing::info!("Telegram not configured (set PAWS_TELEGRAM_BOT_TOKEN to enable; bot yang sama dengan Hermes, polling hanya boleh satu consumer)");
    }
    let hermes = Arc::new(HermesClient::from_env());
    if hermes.configured() {
        tracing::info!("Hermes executor configured (API {}, model hermes-agent; executor MATI sampai dinyalakan dari Settings)", hermes::DEFAULT_API_URL);
    } else {
        tracing::info!("Hermes executor not configured (set PAWS_HERMES_API_KEY to enable)");
    }
    let runner_token = env::var("PAWS_RUNNER_TOKEN")
        .ok()
        .filter(|v| !v.trim().is_empty());
    match crate::agent_sandbox::sandbox_mode() {
        Ok(crate::agent_sandbox::SandboxMode::Bwrap) => {
            tracing::info!("Agent sandbox ON (PAWS_AGENT_SANDBOX=bwrap)");
        }
        Ok(crate::agent_sandbox::SandboxMode::Off) => {
            tracing::info!("Agent sandbox off (PAWS_AGENT_SANDBOX unset or off)");
        }
        Err(e) => {
            tracing::error!("{e}");
        }
    }
    if runner_token.is_some() {
        tracing::info!("Runner API configured (PAWS_RUNNER_TOKEN set)");
    } else {
        tracing::info!("Runner API not configured (set PAWS_RUNNER_TOKEN to enable; endpoint /api/runner/* menjawab 503)");
    }
    let runner_lease_secs: u64 = env::var("PAWS_RUNNER_LEASE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(paws_core::RUNNER_LEASE_SECS)
        .max(5);
    let a2a_token = env::var("PAWS_A2A_TOKEN")
        .ok()
        .filter(|v| !v.trim().is_empty());
    if a2a_token.is_some() {
        tracing::info!("A2A server configured (PAWS_A2A_TOKEN set; server MATI sampai dinyalakan dari Settings)");
    } else {
        tracing::info!("A2A server not configured (set PAWS_A2A_TOKEN to enable; kartu /.well-known/agent-card.json tetap publik)");
    }
    let a2a_block_secs: u64 = env::var("PAWS_A2A_BLOCK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
        .max(1);
    let a2a_client_poll_secs: u64 = env::var("PAWS_A2A_CLIENT_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
        .max(2);
    let a2a_client_timeout_secs: u64 = env::var("PAWS_A2A_CLIENT_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(900)
        .max(60);
    let state = AppState {
        store: Arc::new(Mutex::new(store)),
        pool,
        events,
        secret,
        login_limiter: Arc::new(Mutex::new(RateLimiter::new())),
        setup_limiter: Arc::new(Mutex::new(RateLimiter::new())),
        agent_token_limiter: Arc::new(Mutex::new(KeyRateLimiter::new())),
        // Phase 23: the key that encrypts per-user AI account keys.
        // Loaded once here (env, else the 0600 file next to the
        // DB, created on first use). `None` means the account
        // endpoints answer 503; the server still starts, because
        // the rest of Paws does not need it.
        credentials_key: user_ai::load_or_create_credentials_key(&db_path())
            .map(Arc::new),
        oauth_refresh_locks: oauth::new_refresh_locks(),
        oauth_mock_base: oauth::mock_base_from_env(),
        iris: iris.clone(),
        sebarin: sebarin.clone(),
        zapsend: zapsend.clone(),
        telegram: telegram.clone(),
        hermes: hermes.clone(),
        hermes_enabled: Arc::new(Mutex::new(false)),
        hermes_flight: Arc::new(Mutex::new(None)),
        chat_hermes_busy: Arc::new(Mutex::new(false)),
        runner_token,
        runner_lease_secs,
        a2a_token,
        a2a_enabled: Arc::new(Mutex::new(false)),
        a2a_block_secs,
        a2a_client_poll_secs,
        a2a_client_timeout_secs,
        a2a_flight: Arc::new(Mutex::new(None)),
        a2a_last_error: Arc::new(Mutex::new(None)),
    };
    // The mail watcher polls IRIS in the background (see
    // `watch_mail`); it never blocks server startup.
    tokio::spawn(watch_mail(state.clone()));
    // The social watcher publishes approved drafts to Sebarin and
    // reads back their status (see `watch_social`); it never
    // blocks server startup either.
    tokio::spawn(watch_social(state.clone()));
    // The Zapsend watcher sends approved transfers through the
    // CLI and records inbox arrivals (see `watch_zapsend`); it
    // never blocks server startup either.
    tokio::spawn(watch_zapsend(state.clone()));
    // The Telegram watcher long-polls the shared Hermes bot and
    // relays room replies back (see `watch_telegram`); it never
    // blocks server startup either. While the token is absent
    // the loop just sleeps.
    tokio::spawn(watch_telegram(state.clone()));
    // The Hermes executor claims Hermes-routed queue items and
    // runs them through the Hermes agent server (see
    // `watch_hermes`); it never blocks server startup either.
    // While the executor is off (default) or unconfigured the
    // loop just sleeps: Hermes is never called without Arya
    // starting it from Settings.
    tokio::spawn(watch_hermes(state.clone()));
    // The A2A client watcher claims A2A-routed queue items and
    // runs them against remote agents (see `watch_a2a_client`
    // in `a2a_client.rs`); it never blocks server startup
    // either. While there is no A2A work the loop just sleeps.
    tokio::spawn(a2a_client::watch_a2a_client(state.clone()));
    // The chat watcher turns Arya's Room messages into tasks,
    // replies, or clarifications (see `watch_chat`); it never
    // blocks server startup either.
    tokio::spawn(watch_chat(state.clone()));
    // The routine watcher runs due routines on their schedule
    // (see `watch_routine`); it never blocks server startup
    // either. While no routine is due the loop just sleeps.
    tokio::spawn(watch_routine(state.clone()));

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/setup/status", get(setup_status))
        .route("/api/setup", post(setup))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me))
        .route("/api/state", get(get_state).post(post_state))
        .route("/api/approvals/{id}/decide", post(decide_approval_handler))
        .route("/api/approvals/{id}/undo", post(undo_approval_handler))
        .route("/api/events", get(sse_events))
        .route("/api/runner/queue", get(runner_queue))
        .route("/api/runner/status", get(runner_status))
        .route("/api/runner/heartbeat", post(runner_heartbeat))
        .route("/api/runner/claim", post(runner_claim))
        .route("/api/runner/report", post(runner_report))
        .route("/api/runner/progress", post(runner_progress))
        .route("/api/runner/hermes-toggle", post(runner_hermes_toggle))
        .route("/api/chat/intents", get(chat_intents))
        .route("/api/routines/{id}/failure", post(routine_failure))
        .route("/api/routines/{id}/success", post(routine_success))
        .route("/api/policy/rules", post(policy_rule_create))
        .route("/api/policy/rules/{id}", put(policy_rule_update))
        .route("/api/policy/rules/{id}", delete(policy_rule_delete))
        .route(
            "/api/agents/connections",
            get(list_connections).post(create_connection),
        )
        .route(
            "/api/agents/connections/{id}/test",
            post(test_connection_handler),
        )
        // Phase 23: per-user AI accounts (BYO, ala 9Router).
        .route(
            "/api/ai-accounts",
            get(list_ai_accounts).post(create_ai_account),
        )
        .route("/api/ai-accounts/{id}/test", post(test_ai_account))
        .route("/api/ai-accounts/{id}/delete", post(delete_ai_account))
        // Phase 24: OAuth (design §5). Static `oauth`
        // segments win over the `{id}` routes above.
        .route("/api/ai-accounts/oauth/start", post(start_oauth))
        .route(
            "/api/ai-accounts/oauth/callback/{provider}",
            get(oauth_callback),
        )
        .route("/api/ai-accounts/oauth/exchange", post(exchange_oauth))
        .route(
            "/api/ai-accounts/oauth/device/poll",
            post(device_poll_oauth),
        )
        .route("/api/ai-accounts/oauth/refresh", post(refresh_oauth))
        .route(
            "/api/ai-accounts/{id}/disconnect",
            post(disconnect_oauth),
        )
        .route(
            "/api/agents/connections/{id}/delete",
            post(delete_connection),
        )
        .route("/api/threads", get(list_threads).post(create_thread))
        .route("/api/threads/{id}", get(get_thread))
        .route("/api/threads/{id}/turns", post(run_thread_turn))
        .route("/api/threads/{id}/handoff", post(handoff_thread_handler))
        .route("/api/threads/{id}/mode", patch(set_thread_mode))
        .route("/api/threads/{id}/diff", get(get_thread_diff))
        .route("/api/threads/{id}/turns/{n}/approve", post(approve_turn))
        .route("/api/threads/{id}/turns/{n}/reject", post(reject_turn))
        .route("/api/threads/{id}/ship", post(ship_thread))
        .route("/api/mail/status", get(mail_status))
        .route("/api/mail/messages", get(mail_list))
        .route("/api/mail/messages/{id}", get(mail_get))
        .route("/api/mail/messages/{id}/seen", post(mail_seen))
        .route("/api/mail/send", post(mail_send))
        .route("/api/social/status", get(social_status))
        .route("/api/social/accounts", get(social_accounts))
        .route("/api/social/posts/{id}/cancel", post(social_cancel))
        .route("/api/zapsend/status", get(zapsend_status))
        .route("/api/zapsend/hosts", get(zapsend_hosts))
        .route("/api/zapsend/discover", post(zapsend_discover))
        .route("/api/zapsend/outbox", get(zapsend_outbox))
        .route("/api/zapsend/inbox", get(zapsend_inbox))
        .route("/api/telegram/status", get(telegram_status))
        .route("/.well-known/agent-card.json", get(a2a::agent_card))
        .route("/a2a/rpc", post(a2a::json_rpc))
        .route("/message:send", post(a2a::rest_send_message))
        .route("/message:stream", post(a2a::rest_send_streaming))
        .route("/tasks", get(a2a::rest_list_tasks))
        .route(
            "/tasks/{*rest}",
            get(a2a::rest_get_task).post(a2a::rest_task_action),
        )
        .route("/extendedAgentCard", get(a2a::rest_extended_card))
        .route("/api/a2a/status", get(a2a::api_status))
        .route("/api/a2a/toggle", post(a2a::api_toggle))
        .route(
            "/api/a2a/remotes",
            get(a2a::api_list_remotes).post(a2a::api_add_remote),
        )
        .route("/api/a2a/remotes/{id}", delete(a2a::api_delete_remote))
        // Phase 31: invited external agents (runner-relay).
        // Session only; the runner token must not manage agents.
        .route(
            "/api/external-agents",
            get(external_agent::api_list_external_agents)
                .post(external_agent::api_create_external_agent),
        )
        .route(
            "/api/external-agents/{id}/revoke",
            post(external_agent::api_revoke_external_agent),
        )
        .fallback(spa_fallback)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            founder_gate,
        ))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tracing::info!(
        "Paws server listening on http://{addr} (dist: {})",
        dist.display()
    );
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::MemoryStore;

    #[test]
    fn founder_gate_covers_runner_and_routines_for_members_only() {
        // Member session: Hermes toggle and routine marks shut.
        assert!(founder_gate_rejects(
            "/api/runner/hermes-toggle",
            Some("Member")
        ));
        assert!(founder_gate_rejects(
            "/api/routines/r1/success",
            Some("Member")
        ));
        assert!(founder_gate_rejects(
            "/api/routines/r1/failure",
            Some("Member")
        ));
        assert!(founder_gate_rejects("/api/state", Some("")));
        // Runner token carries no session: passes the gate, the
        // handler checks the token.
        assert!(!founder_gate_rejects("/api/runner/claim", None));
        assert!(!founder_gate_rejects("/api/runner/hermes-toggle", None));
        // Founder passes everywhere.
        assert!(!founder_gate_rejects(
            "/api/runner/hermes-toggle",
            Some("Founder")
        ));
        // Own-account routes stay open to a Member.
        assert!(!founder_gate_rejects("/api/me", Some("Member")));
        assert!(!founder_gate_rejects(
            "/api/ai-accounts/list",
            Some("Member")
        ));
    }

    #[test]
    fn hermes_context_ranks_like_core() {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Kirana");
        store.add_task(&pid, "Todo lama");
        let review = store.add_task(&pid, "Review ini");
        store.move_task(&review, paws_core::TaskStatus::Review);
        let running = store.add_task(&pid, "Jalan ini");
        store.move_task(&running, paws_core::TaskStatus::InProgress);
        store.add_task(&pid, "Todo baru");
        let done = store.add_task(&pid, "Sudah beres");
        store.move_task(&done, paws_core::TaskStatus::Done);
        let ctx = hermes_open_task_context(&store.tasks(), &pid);
        let titles: Vec<&str> = ctx.lines().collect();
        assert_eq!(titles.len(), 4, "{ctx}");
        assert!(titles[0].contains("Jalan ini"), "{ctx}");
        assert!(titles[1].contains("Review ini"), "{ctx}");
        assert!(titles[2].contains("Todo baru"), "{ctx}");
        assert!(titles[3].contains("Todo lama"), "{ctx}");
        assert!(!ctx.contains("Sudah beres"), "{ctx}");
    }

    // Arya, 13 Dec 2026: the Hermes Room prompt context must
    // carry short title, status, priority only. A brief-length
    // stored title and a long description stay out, so Hermes
    // cannot dump them back into the Room.
    #[test]
    fn hermes_context_never_carries_description_or_brief() {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Kirana");
        let task_id = store.add_task(
            &pid,
            "Kritik Weblab v0.8 dari sudut implementasi, tanpa pujian umum. \
             Proof: https://urdemonlord.github.io/las-jaya-steel/ dan kekurangan gate.",
        );
        store.update_task(
            &task_id,
            paws_core::TaskUpdate {
                description: Some(
                    "Deskripsi rahasia panjang https://contoh.invalid/deskripsi".to_string(),
                ),
                priority: Some(paws_core::Priority::High),
                ..Default::default()
            },
        );
        let ctx = hermes_open_task_context(&store.tasks(), &pid);
        assert!(
            ctx.contains("Kritik Weblab v0.8 dari sudut implementasi, tanpa pujian umum"),
            "{ctx}"
        );
        assert!(ctx.contains("(Todo, prioritas High)"), "{ctx}");
        assert!(!ctx.contains("https://"), "{ctx}");
        assert!(!ctx.contains("Proof"), "{ctx}");
        assert!(!ctx.contains("Deskripsi rahasia"), "{ctx}");
        assert!(ctx.chars().count() < 160, "{ctx}");
    }

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.db");
        let _ = Box::leak(Box::new(dir));
        tokio::task::spawn_blocking(move || {
            let store = SqliteStore::open(&path).unwrap();
            store.pool().clone()
        })
        .await
        .unwrap()
    }

    async fn test_state(pool: SqlitePool) -> AppState {
        let (events, _) = broadcast::channel::<StoreEvent>(64);
        AppState {
            store: Arc::new(Mutex::new(ServerStore::Memory(MemoryStore::new()))),
            pool: pool.clone(),
            events,
            secret: Arc::new(vec![7u8; 32]),
            login_limiter: Arc::new(Mutex::new(RateLimiter::new())),
            setup_limiter: Arc::new(Mutex::new(RateLimiter::new())),
            agent_token_limiter: Arc::new(Mutex::new(KeyRateLimiter::new())),
            credentials_key: None,
            oauth_refresh_locks: oauth::new_refresh_locks(),
            oauth_mock_base: None,
            iris: Arc::new(IrisClient::from_env_with_pool(pool.clone())),
            sebarin: Arc::new(SebarinClient::from_env()),
            zapsend: Arc::new(ZapsendClient::from_env()),
            telegram: Arc::new(TelegramClient::from_env_with_pool(pool.clone())),
            hermes: Arc::new(HermesClient::from_env()),
            hermes_enabled: Arc::new(Mutex::new(false)),
            hermes_flight: Arc::new(Mutex::new(None)),
            chat_hermes_busy: Arc::new(Mutex::new(false)),
            runner_token: None,
            runner_lease_secs: 900,
            a2a_token: None,
            a2a_enabled: Arc::new(Mutex::new(false)),
            a2a_block_secs: 5,
            a2a_client_poll_secs: 10,
            a2a_client_timeout_secs: 900,
            a2a_flight: Arc::new(Mutex::new(None)),
            a2a_last_error: Arc::new(Mutex::new(None)),
        }
    }

    fn headers_for(ip: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", ip.parse().unwrap());
        headers
    }

    fn peer() -> ConnectInfo<SocketAddr> {
        ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 52341)))
    }

    async fn attempt_login(
        state: &AppState,
        ip: &str,
        username: &str,
        password: &str,
    ) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
        login(
            State(state.clone()),
            peer(),
            headers_for(ip),
            Json(LoginBody {
                username: username.to_string(),
                password: password.to_string(),
            }),
        )
        .await
    }

    #[tokio::test]
    async fn login_sixth_failure_is_429_with_retry_after() {
        let pool = test_pool().await;
        let state = test_state(pool.clone()).await;
        let hash = hash_password("founder-password-1").unwrap();
        create_user(&pool, "Arya", &hash, "Founder").await.unwrap();
        for _ in 0..5 {
            let err = attempt_login(&state, "203.0.113.1", "Arya", "wrong-password")
                .await
                .unwrap_err();
            assert_eq!(err.0, StatusCode::UNAUTHORIZED);
            let Json(body) = err.1;
            assert_eq!(body["error"], "Nama atau kata sandi salah");
        }
        let limited = attempt_login(&state, "203.0.113.1", "Arya", "wrong-password")
            .await
            .unwrap();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(limited.headers().contains_key(header::RETRY_AFTER));
    }

    #[tokio::test]
    async fn login_success_clears_failures_and_other_ip_unaffected() {
        let pool = test_pool().await;
        let state = test_state(pool.clone()).await;
        let hash = hash_password("founder-password-1").unwrap();
        create_user(&pool, "Arya", &hash, "Founder").await.unwrap();
        // One unknown user plus three wrong passwords: all 401,
        // all counted.
        let unknown = attempt_login(&state, "203.0.113.1", "mus", "whatever").await;
        assert!(unknown.is_err());
        for _ in 0..3 {
            let wrong = attempt_login(&state, "203.0.113.1", "Arya", "wrong-password").await;
            assert!(wrong.is_err());
        }
        // The correct password still works on the 5th attempt and
        // clears the bucket: the next wrong password is 401, not 429.
        let ok = attempt_login(&state, "203.0.113.1", "Arya", "founder-password-1")
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        assert!(ok.headers().contains_key(header::SET_COOKIE));
        let err = attempt_login(&state, "203.0.113.1", "Arya", "wrong-password")
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::UNAUTHORIZED);
        // A different IP was never affected.
        let err = attempt_login(&state, "203.0.113.2", "Arya", "wrong-password")
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn setup_sixth_short_password_is_429() {
        let pool = test_pool().await;
        let state = test_state(pool).await;
        for _ in 0..5 {
            let err = setup(
                State(state.clone()),
                peer(),
                headers_for("203.0.113.1"),
                Json(SetupBody {
                    password: ["sh", "ort"].concat(),
                    username: None,
                }),
            )
            .await
            .unwrap_err();
            assert_eq!(err.0, StatusCode::BAD_REQUEST);
        }
        let limited = setup(
            State(state.clone()),
            peer(),
            headers_for("203.0.113.1"),
            Json(SetupBody {
                password: ["sh", "ort"].concat(),
                username: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(limited.headers().contains_key(header::RETRY_AFTER));
    }
}
