//! Phase 31: External Agent Join v1 (runner-relay).
//!
//! A friend's Muse joins Paws as an *invited external agent*:
//! Arya creates the invitation in Settings (name, room scope,
//! tenant allowlist), the server generates one random token
//! (`paws_ea_` + 64 hex chars, 32 random bytes), shows it once,
//! and stores only its SHA-256 hex. The friend's relay runner
//! polls `/api/runner/queue` with that token, pastes the task
//! into their Muse, and reports the result back; the report
//! becomes a room message from the agent's name, and (by
//! default) a Pending Persetujuan item instead of Done.
//!
//! Security shape, read before touching this file:
//!
//! - The raw token exists in exactly two places: the create
//!   response (once) and the friend's runner config. Never in
//!   a log, a snapshot, a DB dump, or a report. The DB and the
//!   snapshot carry only `token_hash` (`#[serde(skip)]` on the
//!   field, so a browser snapshot push can neither read nor
//!   overwrite it; `merge_server_created` keeps the server copy
//!   on union, so a stale push can neither wipe the hashes nor
//!   resurrect a revoked agent).
//! - Auth compares hashes in constant time (XOR-fold, same as
//!   `a2a::valid_bearer_token`), and is keyed per token hash
//!   by `KeyRateLimiter` (5 failed auths per 60s per hash).
//! - Scope is enforced server-side, twice: at delegation
//!   (core: tenant allowlist + room scope, fail-closed) and at
//!   the queue (this module: only the caller's own items whose
//!   derived room is in scope, or has no room). Claim, report,
//!   and progress answer 404 for another agent's item, so a
//!   guessing caller cannot even confirm it exists.
//! - A revoked agent is refused at once (the resolve step
//!   checks status before anything else). Activation is
//!   Pending to Active on the first successful claim only;
//!   activation never revives a revoked agent (core).

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use paws_core::{AgentDto, ExternalAgent, ExternalAgentStatus, QueueItem, RunnerId, Snapshot};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

use crate::auth::sha256_hex;
use crate::{a2a, authed_user, runner_error, unauthorized, AppState};

/// Public view of one invited agent: everything Settings needs,
/// nothing the token could be derived from. The hash is never
/// in here (it is not needed to display anything, and listing
/// it would hand an offline brute-force target to anyone with a
/// session).
pub(crate) fn external_agent_public_record(agent: &ExternalAgent) -> Value {
    json!({
        "id": agent.id,
        "name": agent.name,
        "rooms": agent.rooms,
        "tenants": agent.tenants,
        "status": agent.status.label(),
        "require_approval": agent.require_approval,
        "created_at": agent.created_at,
    })
}

/// One random token + its SHA-256 hex. The token is returned to
/// the caller exactly once (the create response); the hash is
/// what gets stored.
pub(crate) fn generate_agent_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token = format!(
        "{}{}",
        paws_core::EXTERNAL_AGENT_TOKEN_PREFIX,
        hex::encode(bytes)
    );
    let hash = sha256_hex(&token);
    (token, hash)
}

/// Constant-time equality for two hash strings (XOR-fold, no
/// early exit; length mismatch never matches).
fn hashes_equal(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Who is calling a runner endpoint.
pub(crate) enum RunnerCaller {
    /// The legacy paths: a Paws session, or the shared
    /// `PAWS_RUNNER_TOKEN`. Handlers keep their exact existing
    /// behavior for this caller.
    Legacy,
    /// An invited external agent, resolved from its per-agent
    /// token. The handler derives `RunnerId::External` from
    /// this and ignores the body's `runner` field.
    External(ExternalAgent),
}

/// Resolve the caller of a runner endpoint from the Bearer
/// token, or `Legacy` when there is no Bearer at all (the
/// handler then applies the session / legacy-token checks as
/// before).
///
/// Order matters: the shared legacy token is checked first, so
/// mus/Hermes and the old runner keep working untouched. A
/// Bearer that is not the legacy token is an external-agent
/// attempt: the per-hash rate limit is checked before any
/// compare (over the limit answers 429 without recording or
/// comparing), a non-matching or revoked hash answers 401 and
/// records one failure, and a match clears the hash's failures.
pub(crate) async fn resolve_runner_caller(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<RunnerCaller, (StatusCode, Json<Value>)> {
    if crate::valid_runner_token(state, headers) {
        return Ok(RunnerCaller::Legacy);
    }
    let Some(token) = crate::bearer_token(headers) else {
        return Ok(RunnerCaller::Legacy);
    };
    let hash = sha256_hex(&token);
    {
        let mut limiter = state.agent_token_limiter.lock().await;
        if limiter.check(&hash, Instant::now()).is_err() {
            return Err(runner_error(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "terlalu banyak percobaan token, coba lagi sebentar lagi",
            ));
        }
    }
    let agent = {
        let store = state.store.clone();
        let lookup_hash = hash.clone();
        tokio::task::spawn_blocking(move || {
            let snap = store.blocking_lock().snapshot();
            snap.external_agents
                .into_iter()
                .find(|a| hashes_equal(&a.token_hash, &lookup_hash))
        })
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal memeriksa token"})),
            )
        })?
    };
    match agent {
        Some(a) if a.status != ExternalAgentStatus::Revoked => {
            let mut limiter = state.agent_token_limiter.lock().await;
            limiter.record_success(&hash);
            Ok(RunnerCaller::External(a))
        }
        _ => {
            let mut limiter = state.agent_token_limiter.lock().await;
            limiter.record_failure(&hash, Instant::now());
            Err(unauthorized())
        }
    }
}

/// The room a queue item belongs to, derived the same way
/// `runner_queue` derives it: the task's `related_room`, else
/// the first room of the task's project. `None` when the item
/// has no task (or the task has no room anywhere).
pub(crate) fn queue_item_room_id(snap: &Snapshot, q: &QueueItem) -> Option<String> {
    let task = q
        .task_id
        .as_deref()
        .and_then(|t| snap.tasks.iter().find(|t2| t2.id == t))?;
    task.related_room.clone().or_else(|| {
        snap.rooms
            .iter()
            .find(|r| r.project_id == task.project_id)
            .map(|r| r.id.clone())
    })
}

/// May this external agent see this queue item? The item must
/// be theirs (runner `external`, `remote_agent` is their id)
/// and its derived room must be in their scope; an item with no
/// derivable room is visible (there is nothing to scope it by,
/// and the delegation-time room check already refused
/// out-of-scope tasks).
pub(crate) fn queue_item_visible_to_external(
    snap: &Snapshot,
    q: &QueueItem,
    agent: &ExternalAgent,
) -> bool {
    if q.runner != Some(RunnerId::External) {
        return false;
    }
    if q.remote_agent.as_deref() != Some(agent.id.as_str()) {
        return false;
    }
    match queue_item_room_id(snap, q) {
        Some(room) => agent.rooms.contains(&room),
        None => true,
    }
}

// ---------------------------------------------------------------- management (session only)

#[derive(Deserialize)]
pub(crate) struct CreateExternalAgentBody {
    name: String,
    #[serde(default)]
    rooms: Option<Vec<String>>,
    #[serde(default)]
    tenants: Option<Vec<String>>,
    #[serde(default)]
    require_approval: Option<bool>,
}

/// `true` when `name` collides with an existing external agent
/// name. Comparison is case-insensitive: the name keys audit
/// rows, approval cards, and room messages, so "Muse Budi" and
/// "muse budi" are the same identity to a reader even when the
/// bytes differ.
fn duplicate_agent_name(name: &str, agents: &[ExternalAgent]) -> bool {
    agents
        .iter()
        .any(|a| a.name.to_lowercase() == name.to_lowercase())
}

/// The first tenant id with no matching specialist agent, if
/// any. A typo here would otherwise pass creation and only fail
/// later at delegation with a generic refusal.
fn unknown_tenant<'a>(tenants: &'a [String], agents: &'a [AgentDto]) -> Option<&'a str> {
    tenants
        .iter()
        .find(|t| !agents.iter().any(|a| &a.id == *t))
        .map(String::as_str)
}

/// `POST /api/external-agents`: invite one external agent.
/// Session only. Validates the name (non-empty, not already
/// used by another external agent) and that every requested
/// room and tenant exists; rooms omitted default to the first
/// room of the workspace, tenants omitted default to
/// `["task-agent"]`, `require_approval` omitted defaults to
/// true. Returns the public record plus the raw token, once:
/// the response is the only place the token ever appears.
pub(crate) async fn api_create_external_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateExternalAgentBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(runner_error(
            StatusCode::BAD_REQUEST,
            "empty_name",
            "nama agent wajib diisi",
        ));
    }
    let snap = a2a::snapshot_of(&state).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca state"})),
        )
    })?;
    let rooms = match body.rooms {
        Some(rooms) => {
            for room in &rooms {
                if !snap.rooms.iter().any(|r| &r.id == room) {
                    return Err(runner_error(
                        StatusCode::BAD_REQUEST,
                        "unknown_room",
                        &format!("room tidak dikenal: {room}"),
                    ));
                }
            }
            rooms
        }
        // Default scope is one room: the first room of the
        // workspace (the design default). No rooms at all means
        // an empty scope: the agent sees nothing until Arya
        // edits it, fail-closed.
        None => snap
            .rooms
            .first()
            .map(|r| vec![r.id.clone()])
            .unwrap_or_default(),
    };
    // A display name keys audit rows, approval cards, and room
    // messages, so two agents with the same name would make
    // attribution ambiguous. Revoked rows still count: the old
    // name stays visible in history.
    if duplicate_agent_name(&name, &snap.external_agents) {
        return Err(runner_error(
            StatusCode::BAD_REQUEST,
            "duplicate_name",
            "nama agent sudah dipakai",
        ));
    }
    let tenants = match body.tenants {
        Some(tenants) => {
            if let Some(unknown) = unknown_tenant(&tenants, &snap.agents) {
                return Err(runner_error(
                    StatusCode::BAD_REQUEST,
                    "unknown_tenant",
                    &format!("tenant tidak dikenal: {unknown}"),
                ));
            }
            tenants
        }
        None => vec![paws_core::DEFAULT_EXTERNAL_AGENT_TENANT.to_string()],
    };
    let require_approval = body.require_approval.unwrap_or(true);
    let (token, token_hash) = generate_agent_token();
    let created_at = paws_core::now_unix();
    let id = a2a::with_store(&state, move |store| {
        store.add_external_agent(
            &name,
            &token_hash,
            rooms,
            tenants,
            require_approval,
            created_at,
        )
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal menyimpan agent"})),
        )
    })?;
    let agent = a2a::snapshot_of(&state)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membaca agent baru"})),
            )
        })?
        .external_agents
        .into_iter()
        .find(|a| a.id == id);
    let Some(agent) = agent else {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca agent baru"})),
        ));
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({"agent": external_agent_public_record(&agent), "token": token})),
    ))
}

/// `GET /api/external-agents`: the invited agents, public
/// records only (never a hash). Session only.
pub(crate) async fn api_list_external_agents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = a2a::snapshot_of(&state).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca state"})),
        )
    })?;
    let agents: Vec<Value> = snap
        .external_agents
        .iter()
        .map(external_agent_public_record)
        .collect();
    Ok(Json(json!({"agents": agents})))
}

/// `POST /api/external-agents/{id}/revoke`: revoke one agent.
/// The row stays (auditable); the token stops working at once
/// because resolve refuses revoked agents. Session only.
/// Unknown id answers 404; an already-revoked agent answers
/// the same success (idempotent).
pub(crate) async fn api_revoke_external_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let id_for_store = id.clone();
    let revoked = a2a::with_store(&state, move |store| {
        store.revoke_external_agent(&id_for_store)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal mencabut agent"})),
        )
    })?;
    if !revoked {
        return Err(runner_error(
            StatusCode::NOT_FOUND,
            "not_found",
            "agent luar tidak ditemukan",
        ));
    }
    let agent = a2a::snapshot_of(&state)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal membaca agent"})),
            )
        })?
        .external_agents
        .into_iter()
        .find(|a| a.id == id);
    let Some(agent) = agent else {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca agent"})),
        ));
    };
    Ok(Json(json!({"agent": external_agent_public_record(&agent)})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_token_has_prefix_and_64_hex_chars() {
        let (token, hash) = generate_agent_token();
        assert!(token.starts_with(paws_core::EXTERNAL_AGENT_TOKEN_PREFIX));
        let hex_part = &token[paws_core::EXTERNAL_AGENT_TOKEN_PREFIX.len()..];
        assert_eq!(hex_part.len(), 64);
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(hash, sha256_hex(&token));
        assert_eq!(hash.len(), 64);
        // Two tokens never collide (32 random bytes each).
        let (token2, _) = generate_agent_token();
        assert_ne!(token, token2);
    }

    #[test]
    fn public_record_never_carries_hash_or_token() {
        let agent = ExternalAgent {
            id: "ea1".to_string(),
            name: "Muse Budi".to_string(),
            token_hash: "abc123".to_string(),
            rooms: vec!["rm1".to_string()],
            tenants: vec!["task-agent".to_string()],
            status: ExternalAgentStatus::Pending,
            require_approval: true,
            created_at: 1_700_000_000,
        };
        let record = external_agent_public_record(&agent);
        let text = record.to_string();
        assert!(!text.contains("abc123"), "hash leaked into record: {text}");
        assert!(!text.contains("token"), "record mentions a token: {text}");
        assert_eq!(record["id"], "ea1");
        assert_eq!(record["status"], "Pending");
    }

    #[test]
    fn hash_compare_is_exact() {
        assert!(hashes_equal("aabbcc", "aabbcc"));
        assert!(!hashes_equal("aabbcc", "aabbcd"));
        assert!(!hashes_equal("aabbcc", "aabbccdd"));
    }

    fn test_agent(id: &str) -> ExternalAgent {
        ExternalAgent {
            id: "ea1".to_string(),
            name: id.to_string(),
            token_hash: "abc123".to_string(),
            rooms: vec![],
            tenants: vec![],
            status: ExternalAgentStatus::Pending,
            require_approval: true,
            created_at: 1_700_000_000,
        }
    }

    #[test]
    fn duplicate_name_matches_case_insensitively() {
        let agents = vec![test_agent("Muse Budi")];
        assert!(duplicate_agent_name("Muse Budi", &agents));
        assert!(duplicate_agent_name("muse budi", &agents));
        assert!(duplicate_agent_name("MUSE BUDI", &agents));
        assert!(!duplicate_agent_name("Muse Andi", &agents));
        assert!(!duplicate_agent_name("Muse Budi ", &agents));
    }

    #[test]
    fn unknown_tenant_reports_first_bad_id() {
        let specialists = vec![AgentDto {
            id: "task-agent".to_string(),
            name: "Task Agent".to_string(),
            specialty: String::new(),
            color: String::new(),
            status: paws_core::AgentStatus::Idle,
            responsibilities: [String::new(), String::new(), String::new()],
            tools: vec![],
            current_task: String::new(),
            progress: None,
        }];
        assert_eq!(
            unknown_tenant(&["task-agent".to_string()], &specialists),
            None
        );
        assert_eq!(
            unknown_tenant(
                &["task-agent".to_string(), "taks-agent".to_string()],
                &specialists
            ),
            Some("taks-agent")
        );
        assert_eq!(
            unknown_tenant(&["no-such-agent".to_string()], &[]),
            Some("no-such-agent")
        );
    }
}
