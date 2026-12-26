//! Server sync client for Paws, Phase 05.
//!
//! The browser owns the live `MemoryStore` and syncs whole
//! snapshots with the server (`GET` / `POST /api/state`). Auth
//! calls (`/api/me`, `/api/login`, `/api/setup`, `/api/logout`)
//! live here too. All calls are same-origin, so the session cookie
//! rides along automatically; no token is ever handled in JS.

use gloo_net::http::Request;
use serde::Serialize;
use serde_json::json;

/// `GET /api/me` → `Some(username)` when logged in, `None` when
/// not, `Err` only on a transport failure. The server answers
/// `{"logged_in": false}` for a missing session, so a network
/// failure and "logged out" are different outcomes.
pub async fn fetch_me() -> Result<Option<String>, String> {
    let resp = Request::get("/api/me")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if body
        .get("logged_in")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        Ok(body
            .get("username")
            .and_then(|v| v.as_str())
            .map(str::to_string))
    } else {
        Ok(None)
    }
}

/// `GET /api/setup/status` → `true` when no user exists yet.
pub async fn fetch_needs_setup() -> Result<bool, String> {
    let resp = Request::get("/api/setup/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body
        .get("needs_setup")
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// `GET /api/state` as raw JSON text, so the caller can compare it
/// with the last synced snapshot before replacing the store.
pub async fn fetch_state_json() -> Result<String, String> {
    let resp = Request::get("/api/state")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    resp.text().await.map_err(|e| e.to_string())
}

/// `POST /api/state` with a snapshot JSON string. Returns the
/// server's event list (already applied by the server) as text.
/// Phase 14.1: a 409 means the server refused the push because
/// this tab's build is older than the server's snapshot version;
/// it surfaces as `Err("stale_snapshot")` so the app can show
/// the wajib-reload banner and stop pushing instead of silently
/// dropping the write.
pub async fn push_state_json(json: &str) -> Result<String, String> {
    let resp = Request::post("/api/state")
        .header("Content-Type", "application/json")
        .body(json)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    if resp.status() == 409 {
        return Err("stale_snapshot".to_string());
    }
    resp.text().await.map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct LoginBody<'a> {
    username: &'a str,
    password: &'a str,
}

/// `POST /api/login`. On success the server sets the session
/// cookie; the caller reloads so the app boots logged in.
pub async fn post_login(username: &str, password: &str) -> Result<(), String> {
    let resp = Request::post("/api/login")
        .json(&LoginBody { username, password })
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Login failed")
            .to_string())
    }
}

#[derive(Serialize)]
struct SetupBody<'a> {
    password: &'a str,
    username: Option<&'a str>,
}

/// `POST /api/setup`. The first (and only) founder account.
pub async fn post_setup(username: &str, password: &str) -> Result<(), String> {
    let resp = Request::post("/api/setup")
        .json(&SetupBody {
            password,
            username: Some(username),
        })
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Setup failed")
            .to_string())
    }
}

/// `POST /api/logout`. The caller reloads after this.
pub async fn post_logout() -> Result<(), String> {
    Request::post("/api/logout")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Phase 06: IRIS mail through the Paws server (`/api/mail/*`).
/// All calls are same-origin with the Paws session cookie. The
/// server answers 503 while IRIS is unconfigured and 502 when
/// IRIS itself fails; both surface as the `error` string here, so
/// the Mail page can show the server's own words.

fn mail_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("IRIS failed")
        .to_string()
}

/// `GET /api/mail/status` → the IRIS status object.
pub async fn fetch_mail_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/mail/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(mail_error(&body));
    }
    Ok(body)
}

/// `GET /api/mail/messages?folder&limit` → the IRIS list payload
/// (`{ messages, total, position }`).
pub async fn fetch_mail_list(folder: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/mail/messages?folder={folder}&limit=25");
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(mail_error(&body));
    }
    Ok(body)
}

/// `GET /api/mail/messages/:id` → `{ message: <detail> }`.
pub async fn fetch_mail_message(id: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/mail/messages/{id}");
    let resp = Request::get(&url).send().await.map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(mail_error(&body));
    }
    Ok(body)
}

/// `POST /api/mail/send` → the IRIS send answer
/// (`{ pending: true, id, send_at }`).
pub async fn post_mail_send(
    to: &str,
    subject: &str,
    text: &str,
) -> Result<serde_json::Value, String> {
    let resp = Request::post("/api/mail/send")
        .json(&json!({ "to": [to], "subject": subject, "text": text }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(mail_error(&body));
    }
    Ok(body)
}

/// `POST /api/mail/messages/:id/seen`.
pub async fn post_mail_seen(id: &str, seen: bool) -> Result<(), String> {
    let url = format!("/api/mail/messages/{id}/seen");
    let resp = Request::post(&url)
        .json(&json!({ "seen": seen }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(mail_error(&body))
    }
}

/// Phase 07: Sebarin through the Paws server (`/api/social/*`).
/// All calls are same-origin with the Paws session cookie. The
/// server answers 503 while Sebarin is unconfigured and 502 when
/// Sebarin itself fails; both surface as the `error` string here,
/// so the Sosial page can show the server's own words. The browser
/// never creates a Sebarin post directly: drafts live in the
/// store, the Persetujuan decision flips them, and the server
/// watcher creates them in Sebarin.

fn social_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Sebarin failed")
        .to_string()
}

/// `GET /api/social/status` → the Sebarin status object
/// (`{ configured, reachable, account_count, last_error }`).
pub async fn fetch_social_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/social/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(social_error(&body));
    }
    Ok(body)
}

/// `GET /api/social/accounts` → `{ accounts: [...] }` (Sebarin
/// accounts: id, platform, username, display_name, status).
pub async fn fetch_social_accounts() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/social/accounts")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(social_error(&body));
    }
    Ok(body)
}

/// `POST /api/social/posts/:id/cancel` → cancels a post that
/// already exists in Sebarin. A draft still in Paws is canceled
/// locally instead (`cancel_social_draft` in the store).
pub async fn post_social_cancel(id: &str) -> Result<(), String> {
    let url = format!("/api/social/posts/{id}/cancel");
    let resp = Request::post(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(social_error(&body))
    }
}

/// Phase 20 (D3): Policy rule form (`/api/policy/rules`).
/// Note: the Phase 19 routine failure/success endpoints
/// (`POST /api/routines/:id/failure` + `/success`) still exist
/// on the server for API/test use (the p19 verify script calls
/// them over HTTP); only their UI buttons and the client
/// helpers that called them were removed in Phase 20.
/// The rules were read-only in the UI until now, so the form
/// goes through these endpoints instead of a snapshot push:
/// the server validates (400 with the reason), writes one
/// audit row per change, and broadcasts `policy.updated`, so
/// the app re-fetches the new rules. The caller does not touch
/// its local copy: the SSE re-fetch is the source of truth.
fn policy_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("failed to change the Policy rule")
        .to_string()
}

pub async fn post_policy_rule(body: serde_json::Value) -> Result<String, String> {
    let resp = Request::post("/api/policy/rules")
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        let value: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Ok(value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(policy_error(&body))
    }
}

pub async fn put_policy_rule(id: &str, body: serde_json::Value) -> Result<(), String> {
    let url = format!("/api/policy/rules/{id}");
    let resp = Request::put(&url)
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(policy_error(&body))
    }
}

pub async fn delete_policy_rule(id: &str) -> Result<(), String> {
    let url = format!("/api/policy/rules/{id}");
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(policy_error(&body))
    }
}

/// Phase 08: Zapsend through the Paws server (`/api/zapsend/*`).
/// All calls are same-origin with the Paws session cookie. The
/// server answers 503 while the `zapsend` binary is missing and
/// 502 when the CLI itself fails; both surface as the `error`
/// string here, so the Transfer page can show the server's own
/// words. The browser never runs the CLI: drafts live in the
/// store, the Persetujuan decision flips them, and the server
/// watcher sends them.

fn zapsend_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Zapsend failed")
        .to_string()
}

/// `GET /api/zapsend/status` → the Zapsend status object
/// (`{ configured, version, receiver, host_count, inbox_dir,
/// outbox_dir, last_error }`).
pub async fn fetch_zapsend_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/zapsend/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(zapsend_error(&body));
    }
    Ok(body)
}

fn telegram_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Telegram failed")
        .to_string()
}

/// `GET /api/telegram/status` → the Telegram status object
/// (`{ configured, polling, bot_username, last_update_id,
/// linked_chats, denied_chats, reachable, last_error }`).
/// Phase 12 (A21). The endpoint makes no network call itself,
/// so it answers with a fake or missing token too.
pub async fn fetch_telegram_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/telegram/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(telegram_error(&body));
    }
    Ok(body)
}

/// `GET /api/runner/status` → `{ runners: [{ runner, display,
/// last_seen, secs_ago, last_task, last_error }],
/// runner_token_configured, hermes: { configured, enabled,
/// reachable, model, last_error, flight_queue_id } }`.
/// Phase 13. Without `PAWS_RUNNER_TOKEN` the endpoint answers
/// 503 and the error text says so; the Settings page shows
/// "Not configured" from that, never a fake status.
pub async fn fetch_runner_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/runner/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(runner_error(&body));
    }
    Ok(body)
}

fn runner_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Runner failed")
        .to_string()
}

/// `POST /api/runner/hermes-toggle` → `{ ok, enabled,
/// configured }`. The real Start/Stop for the Hermes executor
/// watcher: it flips the server switch, it does not touch the
/// Hermes process or gateway.
pub async fn post_runner_hermes_toggle(enabled: bool) -> Result<serde_json::Value, String> {
    let resp = Request::post("/api/runner/hermes-toggle")
        .header("Content-Type", "application/json")
        .body(serde_json::to_string(&serde_json::json!({"enabled": enabled})).unwrap())
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(runner_error(&body));
    }
    Ok(body)
}

/// `GET /api/zapsend/hosts` → `{ hosts: [...] }` (trusted hosts:
/// name, ip, port, fingerprint, pin_set).
pub async fn fetch_zapsend_hosts() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/zapsend/hosts")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(zapsend_error(&body));
    }
    Ok(body)
}

/// `GET /api/zapsend/outbox` → `{ files: [{ name, size_bytes }] }`
/// (files staged in the outbox directory, ready to send).
pub async fn fetch_zapsend_outbox() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/zapsend/outbox")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(zapsend_error(&body));
    }
    Ok(body)
}

/// `GET /api/zapsend/inbox` → `{ files: [{ name, size_bytes }] }`
/// (files currently in the inbox directory).
pub async fn fetch_zapsend_inbox() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/zapsend/inbox")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(zapsend_error(&body));
    }
    Ok(body)
}

/// `POST /api/zapsend/discover { wait_secs }` → `{ devices: [...] }`
/// (devices that answered the discovery scan).
pub async fn post_zapsend_discover(wait_secs: u64) -> Result<serde_json::Value, String> {
    let resp = Request::post("/api/zapsend/discover")
        .json(&json!({ "wait_secs": wait_secs }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(zapsend_error(&body));
    }
    Ok(body)
}

/// Phase 16: A2A through the Paws server (`/api/a2a/*`).
/// All calls are same-origin with the Paws session cookie. The
/// server answers 503 while no `PAWS_A2A_TOKEN` is configured;
/// the error text says so, and the Settings page shows it
/// instead of a fake status. The remote token value is never
/// returned by the server, only `has_token`.

fn a2a_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("A2A failed")
        .to_string()
}

/// `GET /api/a2a/status` → `{ a2a_token_configured, enabled,
/// server_url, remote_count, last_error }`.
pub async fn fetch_a2a_status() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/a2a/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&body));
    }
    Ok(body)
}

/// `POST /api/a2a/toggle { enabled }` → `{ ok, enabled }`.
/// Flips the in-memory A2A server switch on the server.
pub async fn post_a2a_toggle(enabled: bool) -> Result<serde_json::Value, String> {
    let resp = Request::post("/api/a2a/toggle")
        .header("Content-Type", "application/json")
        .body(serde_json::to_string(&serde_json::json!({"enabled": enabled})).unwrap())
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&body));
    }
    Ok(body)
}

/// `GET /api/a2a/remotes` → `{ remotes: [{ id, name, card_url,
/// endpoint_url, protocol_binding, tenant, skills: [{ id, name,
/// description }], has_token }] }`.
pub async fn fetch_a2a_remotes() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/a2a/remotes")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&body));
    }
    Ok(body)
}

/// `POST /api/a2a/remotes { card_url, token? }` → the created
/// remote record. The token value is never returned.
pub async fn post_a2a_remote(card_url: &str, token: &str) -> Result<serde_json::Value, String> {
    let mut body = json!({ "card_url": card_url });
    if !token.is_empty() {
        body["token"] = json!(token);
    }
    let resp = Request::post("/api/a2a/remotes")
        .header("Content-Type", "application/json")
        .body(serde_json::to_string(&body).unwrap())
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let resp_body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&resp_body));
    }
    Ok(resp_body)
}

/// `DELETE /api/a2a/remotes/:id` → `{ ok: true }`.
pub async fn delete_a2a_remote(id: &str) -> Result<(), String> {
    let url = format!("/api/a2a/remotes/{id}");
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    if resp.ok() {
        Ok(())
    } else {
        let body: serde_json::Value = resp.json().await.unwrap_or(json!({}));
        Err(a2a_error(&body))
    }
}

/// Phase 31: invited external agents (runner-relay) through the
/// Paws server (`/api/external-agents`). All calls are
/// same-origin with the Paws session cookie. The create response
/// carries the raw token once (`{ agent, token }`): the caller
/// must show it once and drop it, never store it. The list
/// returns public records only, never a hash.
pub async fn fetch_external_agents() -> Result<serde_json::Value, String> {
    let resp = Request::get("/api/external-agents")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&body));
    }
    Ok(body)
}

/// `POST /api/external-agents { name, rooms?, tenants?,
/// require_approval? }` → `{ agent, token }`. `rooms` omitted
/// (empty selection) means the server default (first room);
/// `tenants` omitted means `["task-agent"]`.
pub async fn create_external_agent(
    name: &str,
    rooms: Option<Vec<String>>,
    tenants: Option<Vec<String>>,
    require_approval: bool,
) -> Result<serde_json::Value, String> {
    let mut body = json!({ "name": name, "require_approval": require_approval });
    if let Some(rooms) = rooms {
        body["rooms"] = json!(rooms);
    }
    if let Some(tenants) = tenants {
        body["tenants"] = json!(tenants);
    }
    let resp = Request::post("/api/external-agents")
        .header("Content-Type", "application/json")
        .body(serde_json::to_string(&body).unwrap())
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let resp_body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&resp_body));
    }
    Ok(resp_body)
}

/// `POST /api/external-agents/:id/revoke` → the revoked agent's
/// public record. The token stops working at once.
pub async fn revoke_external_agent(id: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/external-agents/{id}/revoke");
    let resp = Request::post(&url)
        .header("Content-Type", "application/json")
        .body("{}")
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(a2a_error(&body));
    }
    Ok(body)
}

/// Phase 21: agent connections + threads through the Paws server
/// (`/api/agents/*`, `/api/threads/*`). All calls are same-origin
/// with the Paws session cookie. The server's own `error` string
/// is surfaced verbatim (400 validation, 409 ship gate / decided
/// turn, 503 missing `gh`), so the UI shows the server's reason,
/// never a fake success. Reads (connections, threads, turns)
/// come from the snapshot store + SSE re-fetch; only mutations
/// and the diff go through these helpers.
fn api21_error(body: &serde_json::Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("failed to reach the server")
        .to_string()
}

async fn api21(
    method: &str,
    url: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    // gloo_net: `.json()` returns a RequestBuilder, not a
    // Request, so each method builds (and sends) separately.
    let empty = json!({});
    let resp = match method {
        "POST" => Request::post(url)
            .json(&body.unwrap_or(empty))
            .map_err(|e| e.to_string())?
            .send()
            .await
            .map_err(|e| e.to_string())?,
        "PATCH" => Request::patch(url)
            .json(&body.unwrap_or(empty))
            .map_err(|e| e.to_string())?
            .send()
            .await
            .map_err(|e| e.to_string())?,
        "DELETE" => Request::delete(url)
            .send()
            .await
            .map_err(|e| e.to_string())?,
        _ => Request::get(url).send().await.map_err(|e| e.to_string())?,
    };
    if resp.status() == 401 {
        return Err("log in first".to_string());
    }
    let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(value)
    } else {
        Err(api21_error(&value))
    }
}

/// `POST /api/agents/connections` — custom only; the server
/// validates (core `validate_custom_agent`) and answers 400
/// with the reason. Slug is derived client-side from the name
/// only as a suggestion; the server is the validator.
pub async fn post_agent_connection(
    name: &str,
    slug: &str,
    cli_command: &str,
    acp_endpoint: &str,
    default_model: &str,
) -> Result<serde_json::Value, String> {
    let mut body = json!({ "name": name, "slug": slug });
    if !cli_command.trim().is_empty() {
        body["cli_command"] = json!(cli_command.trim());
    }
    if !acp_endpoint.trim().is_empty() {
        body["acp_endpoint"] = json!(acp_endpoint.trim());
    }
    if !default_model.trim().is_empty() {
        body["default_model"] = json!(default_model.trim());
    }
    api21("POST", "/api/agents/connections", Some(body)).await
}

/// `POST /api/agents/connections/:id/test` → `{ ok, detail,
/// status }`. `ok: false` is a result, not a transport error:
/// the detail is shown as-is.
pub async fn post_agent_connection_test(id: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/agents/connections/{id}/test");
    api21("POST", &url, Some(json!({}))).await
}

/// `POST /api/agents/connections/:id/delete` — custom only;
/// builtin / in-use answers 409 with the reason.
pub async fn post_agent_connection_delete(id: &str) -> Result<(), String> {
    let url = format!("/api/agents/connections/{id}/delete");
    api21("POST", &url, Some(json!({}))).await.map(|_| ())
}

/// Phase 23: `GET /api/ai-accounts` → `{ accounts:
/// [UserAiAccount] }`. The list carries no key, only the
/// last 4 characters.
pub async fn fetch_ai_accounts() -> Result<serde_json::Value, String> {
    api21("GET", "/api/ai-accounts", None).await
}

/// Phase 23: `POST /api/ai-accounts` → `{ ok, id }`. The key
/// travels once over the same-origin session; the server never
/// returns it and the page never reads it back.
pub async fn post_ai_account(
    provider: &str,
    label: &str,
    base_url: &str,
    model: &str,
    api_key: &str,
) -> Result<serde_json::Value, String> {
    let mut body = json!({ "provider": provider, "label": label, "api_key": api_key });
    if !base_url.trim().is_empty() {
        body["base_url"] = json!(base_url.trim());
    }
    if !model.trim().is_empty() {
        body["model"] = json!(model.trim());
    }
    api21("POST", "/api/ai-accounts", Some(body)).await
}

/// Phase 23: `POST /api/ai-accounts/:id/test` → `{ ok,
/// detail, status }`. `ok: false` is a result, not a
/// transport error: the detail is shown as-is.
pub async fn post_ai_account_test(id: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/ai-accounts/{id}/test");
    api21("POST", &url, Some(json!({}))).await
}

/// Phase 23: `POST /api/ai-accounts/:id/delete` → `{ ok }`.
/// Another user's id answers 404.
pub async fn post_ai_account_delete(id: &str) -> Result<(), String> {
    let url = format!("/api/ai-accounts/{id}/delete");
    api21("POST", &url, Some(json!({}))).await.map(|_| ())
}

/// Phase 24: `POST /api/ai-accounts/oauth/start` →
/// `{ ok, flow_id, auth_url?, method, redirect_uri? }` (paste /
/// redirect) or `{ ok, flow_id, verification_uri, user_code,
/// interval, expires_in }` (device, Codex only). The
/// `code_verifier` is never in the response: the server holds
/// it, the browser only holds `flow_id`.
pub async fn post_oauth_start(
    provider: &str,
    method: &str,
) -> Result<serde_json::Value, String> {
    api21(
        "POST",
        "/api/ai-accounts/oauth/start",
        Some(json!({ "provider": provider, "method": method })),
    )
    .await
}

/// Phase 24: `POST /api/ai-accounts/oauth/exchange` →
/// `{ ok, id, email?, provider }`. `code` is a bare code
/// (optionally `CODE#STATE`); `callback_url` is the full
/// pasted callback URL. Exactly one of the two is sent.
pub async fn post_oauth_exchange(
    flow_id: &str,
    code: Option<&str>,
    callback_url: Option<&str>,
    label: &str,
    model: &str,
) -> Result<serde_json::Value, String> {
    let mut body = json!({ "flow_id": flow_id });
    if let Some(code) = code.filter(|c| !c.trim().is_empty()) {
        body["code"] = json!(code.trim());
    }
    if let Some(url) = callback_url.filter(|u| !u.trim().is_empty()) {
        body["callback_url"] = json!(url.trim());
    }
    if !label.trim().is_empty() {
        body["label"] = json!(label.trim());
    }
    if !model.trim().is_empty() {
        body["model"] = json!(model.trim());
    }
    api21("POST", "/api/ai-accounts/oauth/exchange", Some(body)).await
}

/// Phase 24: `POST /api/ai-accounts/oauth/device/poll` →
/// `{ pending: true }` while the user has not authorized yet,
/// or `{ ok, id, email?, provider }` once they have.
pub async fn post_oauth_device_poll(flow_id: &str) -> Result<serde_json::Value, String> {
    api21(
        "POST",
        "/api/ai-accounts/oauth/device/poll",
        Some(json!({ "flow_id": flow_id })),
    )
    .await
}

/// Phase 24: `POST /api/ai-accounts/oauth/refresh` →
/// `{ ok, email?, provider }`. A permanently dead token
/// answers 409 ("sambungkan ulang"), a transient failure
/// 502 ("coba lagi").
pub async fn post_oauth_refresh(id: &str) -> Result<serde_json::Value, String> {
    api21(
        "POST",
        "/api/ai-accounts/oauth/refresh",
        Some(json!({ "id": id })),
    )
    .await
}

/// Phase 24: `POST /api/ai-accounts/:id/disconnect` →
/// `{ ok }`. Same row delete as the API-key endpoint, named
/// "Putuskan" in the OAuth UI.
pub async fn post_oauth_disconnect(id: &str) -> Result<(), String> {
    let url = format!("/api/ai-accounts/{id}/disconnect");
    api21("POST", &url, Some(json!({}))).await.map(|_| ())
}

/// `POST /api/threads` → `{ ok, id, repo_linked,
/// worktree_path, worktree_error }`. `worktree_error` is
/// reported, not hidden: two threads of one agent share one
/// branch, so the second worktree fails honestly.
pub async fn post_thread(
    channel_room_id: &str,
    project_id: &str,
    agent_id: &str,
    title: &str,
) -> Result<serde_json::Value, String> {
    api21(
        "POST",
        "/api/threads",
        Some(json!({
            "channel_room_id": channel_room_id,
            "project_id": project_id,
            "agent_id": agent_id,
            "title": title,
        })),
    )
    .await
}

/// `GET /api/threads/:id` → `{ thread, turns }`.
pub async fn fetch_thread(id: &str) -> Result<serde_json::Value, String> {
    api21("GET", &format!("/api/threads/{id}"), None).await
}

/// `POST /api/threads/:id/handoff` — body `agent_id` (slug).
pub async fn post_thread_handoff(id: &str, agent_id: &str) -> Result<(), String> {
    let url = format!("/api/threads/{id}/handoff");
    api21("POST", &url, Some(json!({ "agent_id": agent_id })))
        .await
        .map(|_| ())
}

/// `PATCH /api/threads/:id/mode` — body `mode`
/// (`AskFirst` / `Bypass`).
pub async fn patch_thread_mode(id: &str, mode: &str) -> Result<(), String> {
    let url = format!("/api/threads/{id}/mode");
    api21("PATCH", &url, Some(json!({ "mode": mode })))
        .await
        .map(|_| ())
}

/// `GET /api/threads/:id/diff?turn=N&tab=turn|all`. Without a
/// repo the server answers `{"repo_linked": false}`.
pub async fn fetch_thread_diff(
    id: &str,
    turn: Option<u32>,
    tab: &str,
) -> Result<serde_json::Value, String> {
    let mut url = format!("/api/threads/{id}/diff?tab={tab}");
    if let Some(n) = turn {
        url.push_str(&format!("&turn={n}"));
    }
    api21("GET", &url, None).await
}

/// `POST /api/threads/:id/turns/:n/approve` (or `/reject`).
/// Only from PendingReview; a decided turn answers 409.
pub async fn post_turn_decision(
    id: &str,
    n: u32,
    approved: bool,
) -> Result<serde_json::Value, String> {
    let verb = if approved { "approve" } else { "reject" };
    let url = format!("/api/threads/{id}/turns/{n}/{verb}");
    api21("POST", &url, Some(json!({}))).await
}

/// `POST /api/threads/:id/turns` — body `prompt`. Runs one
/// agent turn (ACP `session/prompt` in the thread worktree)
/// and answers `{ ok, turn, turn_id, stop_reason,
/// files_changed, added, removed, status: "PendingReview" }`.
/// A second concurrent start is 409, a not-logged-in agent
/// is 409, a timeout is 504: all surfaced verbatim, never a
/// fake turn. The call blocks until the agent finishes, so
/// the page shows live progress from SSE meanwhile.
pub async fn post_thread_turn(id: &str, prompt: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/threads/{id}/turns");
    api21("POST", &url, Some(json!({ "prompt": prompt }))).await
}

/// `POST /api/threads/:id/ship` — gated by core `can_ship`;
/// a closed gate is 409 `ship_gate`, a missing `gh` is 503.
/// On success `{ ok, pr_url, branch }`.
pub async fn post_thread_ship(id: &str) -> Result<serde_json::Value, String> {
    let url = format!("/api/threads/{id}/ship");
    api21("POST", &url, Some(json!({}))).await
}

/// Full page reload, used after login, setup, and logout so the
/// app boots from the new auth state instead of patching it.
pub fn reload_page() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

/// `POST /api/approvals/:id/decide` — approval decisions are
/// server actions. A pushed snapshot cannot flip a status.
pub async fn post_approval_decision(id: &str, approved: bool) -> Result<(), String> {
    let url = format!("/api/approvals/{id}/decide");
    api21("POST", &url, Some(json!({ "approved": approved })))
        .await
        .map(|_| ())
}

/// `POST /api/approvals/:id/undo`.
pub async fn post_approval_undo(id: &str) -> Result<(), String> {
    let url = format!("/api/approvals/{id}/undo");
    api21("POST", &url, Some(json!({}))).await.map(|_| ())
}
