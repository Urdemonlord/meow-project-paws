//! Phase 23: per-user AI accounts (BYO, ala 9Router).
//!
//! The security shape, stated plainly (see `docs/PHASE23-DESIGN.md`
//! §2-§3):
//!
//! - Accounts live in `user_ai_accounts`, read DIRECTLY through
//!   the pool like `users`/`sessions` in `auth.rs`. They are NEVER
//!   part of the workspace snapshot, never synced to browsers, and
//!   no endpoint ever returns the key. Every query is scoped to
//!   the calling username (`LOWER(username) = LOWER(?)`); asking
//!   for another user's id answers "not found", never "forbidden",
//!   so existence does not leak.
//! - The key is stored encrypted (ChaCha20-Poly1305 via `ring`,
//!   already in the lockfile as a rustls transitive dep; random
//!   12-byte nonce prepended, base64). The encryption key comes
//!   from `PAWS_AI_CREDENTIALS_KEY` (SHA-256 of the env string)
//!   else a 0600 file `.paws_ai_credentials_key` next to the DB
//!   (32 random bytes, created once, same pattern as
//!   `load_or_create_secret` in `auth.rs`). No key at all means
//!   the account endpoints refuse with 503: fail-closed, never
//!   plaintext storage.
//! - Decryption happens only inside the handler that needs the env
//!   (account test, connection test, turn), and the plaintext
//!   lives only in that handler's memory for the spawn. Nothing
//!   here logs a key, a base URL with credentials, or a
//!   decryption error that could carry key material.
//! - What this does NOT protect against: an agent process reading
//!   the DB file and the key file, because the agent runs as the
//!   same OS user as the server (same limit as Phase 22's
//!   `fs/*` note). Encryption protects against DB-file theft,
//!   not against the agent process itself.

use std::path::Path;

use base64::Engine;
use paws_core::phase23::{
    env_for_account, key_last4, validate_ai_account, AiAccountStatus, AiProvider, UserAiAccount,
};
use paws_core::phase24::AuthType;
use rand::RngCore;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqlitePool;

const KEY_FILE: &str = ".paws_ai_credentials_key";

/// Load the credentials key: `PAWS_AI_CREDENTIALS_KEY` first
/// (any non-empty string; SHA-256 makes it exactly 32 bytes),
/// then the file next to the database (created once, mode 0600),
/// else `None` (the caller refuses account work with 503).
/// The file holds 32 random bytes; a file of any other length is
/// SHA-256-hashed instead of rejected, so an operator-pasted key
/// still works.
pub fn load_or_create_credentials_key(db_path: &Path) -> Option<Vec<u8>> {
    if let Ok(env) = std::env::var("PAWS_AI_CREDENTIALS_KEY") {
        if !env.is_empty() {
            return Some(Sha256::digest(env.as_bytes()).to_vec());
        }
    }
    let dir = db_path.parent().unwrap_or_else(|| Path::new("."));
    let file = dir.join(KEY_FILE);
    if let Ok(bytes) = std::fs::read(&file) {
        if bytes.len() == 32 {
            return Some(bytes);
        }
        if !bytes.is_empty() {
            return Some(Sha256::digest(&bytes).to_vec());
        }
    }
    let mut key = vec![0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        // Create with mode 0600 from the first byte: `fs::write`
        // followed by `set_permissions` leaves a window where the
        // file has the default (umask) mode. `create_new` also
        // makes a concurrent creator lose cleanly instead of
        // overwriting the key: re-read what the winner wrote.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
        {
            Ok(mut f) => {
                if f.write_all(&key).is_err() {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return match std::fs::read(&file) {
                    Ok(bytes) if bytes.len() == 32 => Some(bytes),
                    Ok(bytes) if !bytes.is_empty() => Some(Sha256::digest(&bytes).to_vec()),
                    _ => None,
                };
            }
            Err(_) => return None,
        }
    }
    #[cfg(not(unix))]
    {
        if std::fs::write(&file, &key).is_err() {
            return None;
        }
    }
    Some(key)
}

fn seal_key(key: &[u8]) -> LessSafeKey {
    let mut fixed = [0u8; 32];
    if key.len() == 32 {
        fixed.copy_from_slice(key);
    } else {
        fixed.copy_from_slice(&Sha256::digest(key));
    }
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &fixed).expect("32-byte key"))
}

/// Encrypt one API key: `base64(nonce || ciphertext+tag)`.
/// The nonce is fresh random per encryption.
pub fn encrypt_api_key(key: &[u8], api_key: &str) -> String {
    let sealing = seal_key(key);
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut data = api_key.as_bytes().to_vec();
    sealing
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut data)
        .expect("seal cannot fail with a fixed key");
    let mut out = nonce_bytes.to_vec();
    out.extend_from_slice(&data);
    base64::engine::general_purpose::STANDARD.encode(out)
}

/// Decrypt a stored value. `None` on any failure: bad base64,
/// short input, bad tag, or non-UTF8 plaintext. The caller must
/// never log the input.
pub fn decrypt_api_key(key: &[u8], stored: &str) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(stored)
        .ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes.try_into().ok()?);
    let sealing = seal_key(key);
    let mut data = ciphertext.to_vec();
    let plain = sealing.open_in_place(nonce, Aad::empty(), &mut data).ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

fn now_unix() -> i64 {
    paws_core::now_unix() as i64
}

fn row_to_account(
    id: String,
    username: String,
    provider: String,
    label: String,
    base_url: Option<String>,
    model: Option<String>,
    last4: String,
    auth_type: String,
    email: Option<String>,
    status: String,
    last_checked: Option<i64>,
    created_at: i64,
) -> Option<UserAiAccount> {
    Some(UserAiAccount {
        id,
        username,
        provider: AiProvider::parse(&provider)?,
        label,
        base_url,
        model,
        last4,
        auth_type: AuthType::parse(&auth_type).unwrap_or(AuthType::ApiKey),
        email,
        status: AiAccountStatus::parse(&status).unwrap_or(AiAccountStatus::Unknown),
        last_checked,
        created_at,
    })
}

/// The caller's own accounts, non-secret fields only, in creation
/// order. Empty when the user has none.
pub async fn list_accounts(
    pool: &SqlitePool,
    username: &str,
) -> Result<Vec<UserAiAccount>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String, String, String, Option<String>, Option<String>, String, String, Option<String>, String, Option<i64>, i64)>(
        "SELECT id, username, provider, label, base_url, model, last4, auth_type, email, status, last_checked, created_at FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) ORDER BY created_at, id",
    )
    .bind(username)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, username, provider, label, base_url, model, last4, auth_type, email, status, last_checked, created_at)| {
                row_to_account(
                    id,
                    username,
                    provider,
                    label,
                    base_url,
                    model,
                    last4,
                    auth_type,
                    email,
                    status,
                    last_checked,
                    created_at,
                )
            },
        )
        .collect())
}

/// One account by id, only when it belongs to this username.
/// `None` covers "no such id" and "someone else's id" alike.
pub async fn get_account(
    pool: &SqlitePool,
    username: &str,
    id: &str,
) -> Result<Option<UserAiAccount>, sqlx::Error> {
    let row = sqlx::query_as::<_, (String, String, String, String, Option<String>, Option<String>, String, String, Option<String>, String, Option<i64>, i64)>(
        "SELECT id, username, provider, label, base_url, model, last4, auth_type, email, status, last_checked, created_at FROM user_ai_accounts WHERE id = ? AND LOWER(username) = LOWER(?)",
    )
    .bind(id)
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(
        |(id, username, provider, label, base_url, model, last4, auth_type, email, status, last_checked, created_at)| {
            row_to_account(
                id,
                username,
                provider,
                label,
                base_url,
                model,
                last4,
                auth_type,
                email,
                status,
                last_checked,
                created_at,
            )
        },
    ))
}

/// Why account creation failed. `Duplicate` is the
/// one-account-per-provider rule; the caller maps it to 409.
#[derive(Debug, PartialEq, Eq)]
pub enum CreateAccountError {
    Validation(String),
    Duplicate,
    /// The database message, not the error itself: `sqlx::Error`
    /// has no `PartialEq`, and the message is all the caller
    /// needs (it answers a generic 500 either way).
    Db(String),
}

/// True when a `sqlx` error is a SQLite UNIQUE-constraint
/// failure: extended code 2067 (`SQLITE_CONSTRAINT_UNIQUE`),
/// primary code 19 (`SQLITE_CONSTRAINT`), or the message text
/// as a last resort. The code is the authority; the message
/// only covers a sqlx version that reports the code differently.
fn is_unique_violation(e: &sqlx::Error) -> bool {
    match e {
        sqlx::Error::Database(db) => {
            matches!(db.code().as_deref(), Some("2067") | Some("19"))
                || db.message().contains("UNIQUE constraint failed")
        }
        _ => false,
    }
}

/// Create one account for this user. The key is encrypted before
/// it reaches the database; the returned id is `uaa-<unix>-<rand>`.
/// A second account for the same provider is refused (delete the
/// old one first).
pub async fn create_account(
    pool: &SqlitePool,
    key: &[u8],
    username: &str,
    provider: AiProvider,
    label: &str,
    base_url: Option<&str>,
    model: Option<&str>,
    api_key: &str,
) -> Result<String, CreateAccountError> {
    validate_ai_account(provider, label, base_url, model, api_key)
        .map_err(CreateAccountError::Validation)?;
    let base_url = base_url.map(str::trim).filter(|u| !u.is_empty());
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT id FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) AND provider = ?",
    )
    .bind(username)
    .bind(provider.slug())
    .fetch_optional(pool)
    .await
    .map_err(|e| CreateAccountError::Db(e.to_string()))?;
    if existing.is_some() {
        return Err(CreateAccountError::Duplicate);
    }
    let mut rand_bytes = [0u8; 4];
    rand::rngs::OsRng.fill_bytes(&mut rand_bytes);
    let id = format!("uaa-{}-{:08x}", now_unix(), u32::from_be_bytes(rand_bytes));
    let enc = encrypt_api_key(key, api_key);
    sqlx::query(
        "INSERT INTO user_ai_accounts (id, username, provider, label, base_url, model, credential_enc, last4, auth_type, status, last_checked, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'api_key', 'Unknown', NULL, ?)",
    )
    .bind(&id)
    .bind(username)
    .bind(provider.slug())
    .bind(label.trim())
    .bind(base_url)
    .bind(model)
    .bind(enc)
    .bind(key_last4(api_key))
    .bind(now_unix())
    .execute(pool)
    .await
    .map_err(|e| {
        // The SELECT above is only a fast path: two concurrent
        // creates can both pass it, and the second INSERT then
        // hits the UNIQUE(username, provider) constraint. That
        // is a duplicate, not a 500: map it to `Duplicate`
        // (the caller answers 409).
        if is_unique_violation(&e) {
            CreateAccountError::Duplicate
        } else {
            CreateAccountError::Db(e.to_string())
        }
    })?;
    Ok(id)
}

/// Delete one of the caller's own accounts. `false` when the id
/// is unknown or belongs to someone else (the caller answers
/// 404 either way).
pub async fn delete_account(
    pool: &SqlitePool,
    username: &str,
    id: &str,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query(
        "DELETE FROM user_ai_accounts WHERE id = ? AND LOWER(username) = LOWER(?)",
    )
    .bind(id)
    .bind(username)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// The spawn env for the caller's account of this provider, if
/// one exists. `Ok(None)` means "no account"; `Err` means the
/// stored key could not be decrypted (the server key changed, or
/// the row was hand-edited) — the caller answers 503, never a
/// silent fallback.
///
/// Phase 24: OAuth rows branch here. Claude OAuth resolves to
/// the same env shape with the ACCESS token as
/// `ANTHROPIC_AUTH_TOKEN` (design §7.1). Codex OAuth resolves
/// to an EMPTY env: the subscription login is delivered as a
/// `$CODEX_HOME/auth.json` file, not env vars, so Codex turns
/// and tests must use `oauth::resolve_account_runtime`
/// instead — an empty env here is not a fallback, it is the
/// honest "this function cannot express a Codex OAuth
/// account" answer. This function does NOT refresh: lazy
/// refresh lives in `oauth::resolve_account_runtime`, which
/// owns the refresh locks.
pub async fn account_env(
    pool: &SqlitePool,
    key: &[u8],
    username: &str,
    provider: AiProvider,
) -> Result<Option<Vec<(String, String)>>, String> {
    let row: Option<(Option<String>, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT base_url, model, credential_enc, auth_type FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) AND provider = ?",
    )
    .bind(username)
    .bind(provider.slug())
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some((base_url, model, enc, auth_type)) = row else {
        return Ok(None);
    };
    if AuthType::parse(&auth_type).unwrap_or(AuthType::ApiKey) == AuthType::OAuth {
        let Some(tokens) = get_oauth_tokens(pool, key, username, provider).await? else {
            return Err(
                "token OAuth akun tidak bisa dibaca (kunci server berubah atau data rusak)"
                    .to_string(),
            );
        };
        return match provider {
            AiProvider::ClaudeCode => Ok(Some(env_for_account(
                provider,
                base_url.as_deref(),
                &tokens.access_token,
                model.as_deref(),
            ))),
            // Codex OAuth: no env vars carry the login (see the
            // doc comment above); the runtime path owns it.
            _ => Ok(Some(vec![])),
        };
    }
    let Some(enc) = enc else {
        return Err(
            "kredensial akun tidak bisa didekripsi (kunci server berubah atau data rusak)"
                .to_string(),
        );
    };
    let Some(api_key) = decrypt_api_key(key, &enc) else {
        return Err(
            "kredensial akun tidak bisa didekripsi (kunci server berubah atau data rusak)"
                .to_string(),
        );
    };
    Ok(Some(env_for_account(
        provider,
        base_url.as_deref(),
        &api_key,
        model.as_deref(),
    )))
}

/// Phase 24: one OAuth account's decrypted tokens. Plaintext
/// lives only in the caller's memory, for the spawn or the
/// refresh that needs it.
#[derive(Clone, Debug)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_at: Option<i64>,
    pub last_refresh_at: Option<i64>,
    pub email: Option<String>,
    pub provider_data_json: Option<String>,
}

/// The caller's OAuth tokens for this provider, decrypted.
/// `Ok(None)` means "no row, or the row is an API-key
/// account". `Err` means the row claims to be OAuth but a
/// token cannot be decrypted: the caller answers 503, never
/// a silent fallback to another credential.
pub async fn get_oauth_tokens(
    pool: &SqlitePool,
    key: &[u8],
    username: &str,
    provider: AiProvider,
) -> Result<Option<OAuthTokens>, String> {
    let row: Option<(
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT auth_type, access_token_enc, refresh_token_enc, id_token_enc, expires_at, last_refresh_at, email, provider_data_json FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) AND provider = ?",
    )
    .bind(username)
    .bind(provider.slug())
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some((auth_type, access_enc, refresh_enc, id_enc, expires_at, last_refresh_at, email, provider_data_json)) = row else {
        return Ok(None);
    };
    if AuthType::parse(&auth_type).unwrap_or(AuthType::ApiKey) != AuthType::OAuth {
        return Ok(None);
    }
    let decrypt_field = |enc: &Option<String>| -> Result<Option<String>, String> {
        match enc {
            None => Ok(None),
            Some(stored) => decrypt_api_key(key, stored).ok_or_else(|| {
                "token OAuth akun tidak bisa didekripsi (kunci server berubah atau data rusak)"
                    .to_string()
            }).map(Some),
        }
    };
    let Some(access_token) = decrypt_field(&access_enc)? else {
        return Err(
            "token OAuth akun tidak bisa dibaca (access token hilang)".to_string(),
        );
    };
    Ok(Some(OAuthTokens {
        access_token,
        refresh_token: decrypt_field(&refresh_enc)?,
        id_token: decrypt_field(&id_enc)?,
        expires_at,
        last_refresh_at,
        email,
        provider_data_json,
    }))
}

/// Phase 24: atomically replace one OAuth account's tokens.
/// One UPDATE statement, so two writers cannot interleave a
/// half-old half-new token pair (the Codex rotation hazard:
/// a rotated refresh token reused revokes the whole session).
/// A `None` refresh/id token KEEPS the stored value
/// (`COALESCE`): a refresh response that brings no new refresh
/// token must not erase the old one (9Router
/// `mergeRefreshedCredentials`). Returns `false` when the row
/// is unknown or belongs to someone else.
#[allow(clippy::too_many_arguments)]
pub async fn update_oauth_tokens(
    pool: &SqlitePool,
    key: &[u8],
    username: &str,
    provider: AiProvider,
    tokens: &OAuthTokens,
    status: AiAccountStatus,
) -> Result<bool, String> {
    let access_enc = encrypt_api_key(key, &tokens.access_token);
    let refresh_enc = tokens
        .refresh_token
        .as_deref()
        .map(|t| encrypt_api_key(key, t));
    let id_enc = tokens
        .id_token
        .as_deref()
        .map(|t| encrypt_api_key(key, t));
    let done = sqlx::query(
        "UPDATE user_ai_accounts SET access_token_enc = ?, refresh_token_enc = COALESCE(?, refresh_token_enc), id_token_enc = COALESCE(?, id_token_enc), expires_at = ?, email = COALESCE(?, email), provider_data_json = COALESCE(?, provider_data_json), last_refresh_at = ?, last_checked = ?, status = ? WHERE LOWER(username) = LOWER(?) AND provider = ? AND auth_type = 'oauth'",
    )
    .bind(access_enc)
    .bind(refresh_enc)
    .bind(id_enc)
    .bind(tokens.expires_at)
    .bind(&tokens.email)
    .bind(&tokens.provider_data_json)
    .bind(tokens.last_refresh_at)
    .bind(now_unix())
    .bind(match status {
        AiAccountStatus::Unknown => "Unknown",
        AiAccountStatus::Connected => "Connected",
        AiAccountStatus::Failed => "Failed",
    })
    .bind(username)
    .bind(provider.slug())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(done.rows_affected() > 0)
}

/// Phase 24: create or refresh one OAuth account (one row per
/// (username, provider), design §5.4). A re-login of the same
/// account UPDATES the row (label/model kept unless the caller
/// passes new ones); a first login INSERTs it with
/// `credential_enc` NULL. Returns the account id. A lost
/// INSERT race (two logins at once) falls back to UPDATE
/// instead of answering 500.
pub async fn upsert_oauth_account(
    pool: &SqlitePool,
    key: &[u8],
    username: &str,
    provider: AiProvider,
    label: &str,
    model: Option<&str>,
    tokens: &OAuthTokens,
) -> Result<String, String> {
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT id FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) AND provider = ?",
    )
    .bind(username)
    .bind(provider.slug())
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let now = now_unix();
    if let Some(id) = existing {
        let label = label.trim();
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        let updated = update_oauth_tokens(pool, key, username, provider, tokens, AiAccountStatus::Connected).await?;
        if !updated {
            return Err("akun OAuth tidak ditemukan saat memperbarui".to_string());
        }
        sqlx::query(
            "UPDATE user_ai_accounts SET label = COALESCE(NULLIF(?, ''), label), model = COALESCE(?, model) WHERE id = ?",
        )
        .bind(label)
        .bind(model)
        .bind(&id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        return Ok(id);
    }
    let mut rand_bytes = [0u8; 4];
    rand::rngs::OsRng.fill_bytes(&mut rand_bytes);
    let id = format!("uaa-{}-{:08x}", now, u32::from_be_bytes(rand_bytes));
    let access_enc = encrypt_api_key(key, &tokens.access_token);
    let refresh_enc = tokens
        .refresh_token
        .as_deref()
        .map(|t| encrypt_api_key(key, t));
    let id_enc = tokens
        .id_token
        .as_deref()
        .map(|t| encrypt_api_key(key, t));
    let label = if label.trim().is_empty() {
        provider.label().to_string()
    } else {
        label.trim().to_string()
    };
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let inserted = sqlx::query(
        "INSERT INTO user_ai_accounts (id, username, provider, label, base_url, model, credential_enc, last4, auth_type, access_token_enc, refresh_token_enc, id_token_enc, expires_at, email, provider_data_json, last_refresh_at, status, last_checked, created_at) VALUES (?, ?, ?, ?, NULL, ?, NULL, ?, 'oauth', ?, ?, ?, ?, ?, ?, ?, 'Connected', ?, ?)",
    )
    .bind(&id)
    .bind(username)
    .bind(provider.slug())
    .bind(&label)
    .bind(model)
    .bind(key_last4(&tokens.access_token))
    .bind(access_enc)
    .bind(refresh_enc)
    .bind(id_enc)
    .bind(tokens.expires_at)
    .bind(&tokens.email)
    .bind(&tokens.provider_data_json)
    .bind(tokens.last_refresh_at)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await;
    match inserted {
        Ok(_) => Ok(id),
        Err(e) if is_unique_violation(&e) => {
            // Lost the race: the other login created the row.
            // Update it instead of failing.
            update_oauth_tokens(pool, key, username, provider, tokens, AiAccountStatus::Connected).await?;
            let id2: Option<String> = sqlx::query_scalar(
                "SELECT id FROM user_ai_accounts WHERE LOWER(username) = LOWER(?) AND provider = ?",
            )
            .bind(username)
            .bind(provider.slug())
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
            id2.ok_or_else(|| "akun OAuth tidak ditemukan sesudah login".to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Write one account's test outcome. `false` when the id is
/// unknown or belongs to someone else.
pub async fn set_account_status(
    pool: &SqlitePool,
    username: &str,
    id: &str,
    status: AiAccountStatus,
    last_checked: i64,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query(
        "UPDATE user_ai_accounts SET status = ?, last_checked = ? WHERE id = ? AND LOWER(username) = LOWER(?)",
    )
    .bind(match status {
        AiAccountStatus::Unknown => "Unknown",
        AiAccountStatus::Connected => "Connected",
        AiAccountStatus::Failed => "Failed",
    })
    .bind(last_checked)
    .bind(id)
    .bind(username)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_sqlite::SqliteStore;

    fn test_key() -> Vec<u8> {
        vec![7u8; 32]
    }

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai-accounts.db");
        let _ = Box::leak(Box::new(dir));
        tokio::task::spawn_blocking(move || {
            let store = SqliteStore::open(&path).unwrap();
            store.pool().clone()
        })
        .await
        .unwrap()
    }

    #[test]
    fn encrypt_decrypt_round_trip() {
        let key = test_key();
        let stored = encrypt_api_key(&key, "test-api-key-12345678");
        assert_ne!(stored, "test-api-key-12345678");
        assert!(!stored.contains("test-api-key"));
        assert_eq!(
            decrypt_api_key(&key, &stored).as_deref(),
            Some("test-api-key-12345678")
        );
        // A different key cannot open it.
        assert_eq!(decrypt_api_key(&vec![8u8; 32], &stored), None);
        // Tampered base64 / short input fails, never panics.
        assert_eq!(decrypt_api_key(&key, "!!!"), None);
        assert_eq!(decrypt_api_key(&key, ""), None);
        // Two encryptions of the same key differ (fresh nonce).
        assert_ne!(
            encrypt_api_key(&key, "test-api-key-12345678"),
            encrypt_api_key(&key, "test-api-key-12345678")
        );
    }

    #[tokio::test]
    async fn create_list_delete_are_scoped_per_user() {
        let pool = test_pool().await;
        let key = test_key();
        let id = create_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun pribadi",
            Some("http://127.0.0.1:20129"),
            Some("kr/claude-sonnet-4.5"),
            "test-api-key-12345678",
        )
        .await
        .unwrap();
        // The list shows the account, without the key.
        let mine = list_accounts(&pool, "arya").await.unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].id, id);
        assert_eq!(mine[0].username, "Arya");
        assert_eq!(mine[0].last4, "5678");
        // Another user sees nothing, and cannot delete it: the
        // id is simply "not found" for them.
        assert!(list_accounts(&pool, "Budi").await.unwrap().is_empty());
        assert!(!delete_account(&pool, "Budi", &id).await.unwrap());
        assert_eq!(list_accounts(&pool, "Arya").await.unwrap().len(), 1);
        // One account per provider: a second Claude account is
        // refused, a different provider is fine.
        assert_eq!(
            create_account(
                &pool,
                &key,
                "Arya",
                AiProvider::ClaudeCode,
                "Kedua",
                None,
                None,
                "test-api-key-87654321"
            )
            .await,
            Err(CreateAccountError::Duplicate)
        );
        create_account(
            &pool,
            &key,
            "Arya",
            AiProvider::Codex,
            "Akun Codex",
            None,
            None,
            "test-api-key-13572468",
        )
        .await
        .unwrap();
        assert_eq!(list_accounts(&pool, "Arya").await.unwrap().len(), 2);
        // The owner can delete their own.
        assert!(delete_account(&pool, "Arya", &id).await.unwrap());
        assert_eq!(list_accounts(&pool, "Arya").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn account_env_resolves_only_with_the_right_key() {
        let pool = test_pool().await;
        let key = test_key();
        create_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun",
            Some("http://127.0.0.1:20129"),
            Some("kr/claude-sonnet-4.5"),
            "test-api-key-12345678",
        )
        .await
        .unwrap();
        let env = account_env(&pool, &key, "Arya", AiProvider::ClaudeCode)
            .await
            .unwrap()
            .expect("account exists");
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:20129"));
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("test-api-key-12345678"));
        // No account for this provider: None, not an error.
        assert!(account_env(&pool, &key, "Arya", AiProvider::Codex)
            .await
            .unwrap()
            .is_none());
        // A wrong server key fails loudly (503 upstream), never a
        // silent empty env.
        assert!(account_env(&pool, &vec![9u8; 32], "Arya", AiProvider::ClaudeCode)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn create_account_validation_is_enforced() {
        let pool = test_pool().await;
        let key = test_key();
        assert!(matches!(
            create_account(
                &pool,
                &key,
                "Arya",
                AiProvider::ClaudeCode,
                " ",
                None,
                None,
                "test-api-key-12345678"
            )
            .await,
            Err(CreateAccountError::Validation(_))
        ));
        assert!(matches!(
            create_account(
                &pool,
                &key,
                "Arya",
                AiProvider::Opencode,
                "Akun",
                Some("http://x.example"),
                None,
                "test-api-key-12345678"
            )
            .await,
            Err(CreateAccountError::Validation(_))
        ));
    }

    #[test]
    fn credentials_key_file_is_created_mode_0600() {
        // The env var wins over the file: clear it so this test
        // exercises the file path.
        std::env::remove_var("PAWS_AI_CREDENTIALS_KEY");
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test.db");
        let first = load_or_create_credentials_key(&db_path).expect("key created");
        assert_eq!(first.len(), 32);
        // A second load returns the same key (no overwrite).
        let second = load_or_create_credentials_key(&db_path).expect("key reloaded");
        assert_eq!(first, second);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(KEY_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[tokio::test]
    async fn concurrent_create_for_same_provider_is_duplicate_not_500() {
        let pool = test_pool().await;
        let key = test_key();
        // Both SELECTs can pass before either INSERT lands; the
        // loser must come back Duplicate (409 upstream), never
        // a generic Db error (500 upstream). Either task may win.
        let (a, b) = tokio::join!(
            create_account(
                &pool,
                &key,
                "Arya",
                AiProvider::ClaudeCode,
                "Satu",
                None,
                None,
                "test-api-key-11111111"
            ),
            create_account(
                &pool,
                &key,
                "Arya",
                AiProvider::ClaudeCode,
                "Dua",
                None,
                None,
                "test-api-key-22222222"
            ),
        );
        let results = [a, b];
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .any(|r| r == &Err(CreateAccountError::Duplicate)),
            "loser must be Duplicate, got {results:?}"
        );
        assert_eq!(list_accounts(&pool, "Arya").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn unique_username_is_case_insensitive() {
        // The migration constrains UNIQUE(username COLLATE
        // NOCASE, provider): "Arya" and "ARYA" are the same user
        // for this rule, matching the LOWER() lookups. Proved at
        // the SQL level, below the SELECT fast path.
        let pool = test_pool().await;
        let enc = encrypt_api_key(&test_key(), "test-api-key-12345678");
        sqlx::query(
            "INSERT INTO user_ai_accounts (id, username, provider, label, credential_enc, last4, status, created_at) VALUES ('uaa-1', 'Arya', 'claude-code', 'Satu', ?, '5678', 'Unknown', 1)",
        )
        .bind(&enc)
        .execute(&pool)
        .await
        .unwrap();
        let second = sqlx::query(
            "INSERT INTO user_ai_accounts (id, username, provider, label, credential_enc, last4, status, created_at) VALUES ('uaa-2', 'ARYA', 'claude-code', 'Dua', ?, '5678', 'Unknown', 1)",
        )
        .bind(&enc)
        .execute(&pool)
        .await;
        assert!(second.is_err(), "ARYA must collide with Arya");
        assert!(is_unique_violation(&second.unwrap_err()));
        // A different provider for the same user is still fine.
        sqlx::query(
            "INSERT INTO user_ai_accounts (id, username, provider, label, credential_enc, last4, status, created_at) VALUES ('uaa-3', 'ARYA', 'codex', 'Tiga', ?, '5678', 'Unknown', 1)",
        )
        .bind(&enc)
        .execute(&pool)
        .await
        .unwrap();
    }
}
