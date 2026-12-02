//! Password-session auth for Paws, Phase 05.
//!
//! The house pattern, following the WARAS live precedent: password
//! sessions, Argon2id hashing, a signed HttpOnly session cookie. No
//! hardcoded password anywhere, no seed password committed: the
//! founder sets the password once through first-run `/setup`, and
//! the route closes after the first user exists. The founder
//! account is Arya.
//!
//! Sessions live in the same SQLite database as the workspace
//! (migration 009: `users`, `sessions`). Only the SHA-256 of a
//! session token is stored; the raw token travels in the cookie as
//! `token.hmac`, where the HMAC is keyed by a server secret. The
//! secret comes from `PAWS_SESSION_SECRET`, else from a file
//! `.paws_session_secret` next to the database (created once, mode
//! 0600, so sessions survive a server restart), else an ephemeral
//! random secret (sessions die on restart, and the server logs it).
//!
//! There are no roles yet: every logged-in session is the founder.
//! Permission toggles labelled Founder-only in Phase 04 are still
//! not enforced beyond "logged in as founder".

use std::path::Path;

use argon2::{
    password_hash::{rand_core::OsRng, SaltString},
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
};
use axum::http::{header, HeaderMap, HeaderValue};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqlitePool;

pub const COOKIE_NAME: &str = "paws_session";
/// 30 days, in seconds.
pub const SESSION_TTL_SECS: i64 = 30 * 24 * 3600;
const SECRET_FILE: &str = ".paws_session_secret";

/// Hash a password with Argon2id (the crate default). Returns the
/// PHC string (`$argon2id$...`), which carries its own salt and
/// parameters.
pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

/// Constant-shape check: a bad hash or a wrong password both return
/// `false`, never an error.
pub fn verify_password(hash: &str, password: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn sha256_hex(data: &str) -> String {
    hex::encode(Sha256::digest(data.as_bytes()))
}

fn hmac_hex(secret: &[u8], token: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC key");
    mac.update(token.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time string equality: the comparison time does not
/// depend on where the first difference is, so a timing probe
/// cannot learn the HMAC one byte at a time. Same shape as
/// `valid_bearer_token` in a2a.rs.
fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// The cookie value for a raw token: `token.hmac`.
pub fn cookie_value(secret: &[u8], token: &str) -> String {
    format!("{token}.{}", hmac_hex(secret, token))
}

/// Split a cookie value back into its raw token, verifying the
/// HMAC. `None` on any mismatch: wrong shape, wrong HMAC, wrong
/// secret.
pub fn verify_cookie(secret: &[u8], value: &str) -> Option<String> {
    let (token, mac) = value.rsplit_once('.')?;
    if !ct_eq(&hmac_hex(secret, token), mac) {
        return None;
    }
    Some(token.to_string())
}

/// Whether this request arrived over HTTPS, from the header the
/// fronting proxy sets. Paws binds 127.0.0.1 only (main.rs), so the
/// only caller that can reach it is nginx, which overwrites
/// `X-Forwarded-Proto` with `$scheme`; a client cannot spoof it.
/// Plain localhost dev sends no such header, so the cookie stays
/// usable there.
pub fn request_is_secure(headers: &HeaderMap) -> bool {
    let Some(value) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    value
        .split(',')
        .next()
        .map(str::trim)
        .is_some_and(|proto| proto.eq_ignore_ascii_case("https"))
}

/// The `Set-Cookie` header for a fresh session: HttpOnly, same-site
/// lax, path `/`, 30 days, plus `Secure` when the request arrived
/// over HTTPS (live, behind nginx) so the cookie is never sent over
/// plain HTTP. Localhost dev stays plain HTTP and keeps working.
pub fn set_cookie_header(secret: &[u8], token: &str, secure: bool) -> HeaderValue {
    let value = format!(
        "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}{}",
        cookie_value(secret, token),
        if secure { "; Secure" } else { "" }
    );
    HeaderValue::from_str(&value).expect("cookie header")
}

/// Expire the session cookie. Carries the same `Secure` flag as the
/// cookie being cleared, or the browser may keep the secure one.
pub fn clear_cookie_header(secure: bool) -> HeaderValue {
    let value = format!(
        "{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    );
    HeaderValue::from_str(&value).expect("cookie header")
}

/// Read the raw session token from a request's `Cookie` header.
pub fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix(&format!("{COOKIE_NAME}=")) {
            return Some(value.to_string());
        }
    }
    None
}

/// Load the signing secret: `PAWS_SESSION_SECRET` first (at least
/// 16 characters), then the file next to the database, else an
/// ephemeral random secret. The file is created once with mode
/// 0600, so a server restart keeps sessions alive.
pub fn load_or_create_secret(db_path: &Path) -> Vec<u8> {
    if let Ok(env) = std::env::var("PAWS_SESSION_SECRET") {
        if env.len() >= 16 {
            return env.into_bytes();
        }
        tracing::warn!("PAWS_SESSION_SECRET is shorter than 16 characters, ignoring it");
    }
    let dir = db_path.parent().unwrap_or_else(|| Path::new("."));
    let file = dir.join(SECRET_FILE);
    if let Ok(bytes) = std::fs::read(&file) {
        if bytes.len() >= 16 {
            return bytes;
        }
    }
    let mut secret = vec![0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::write(&file, &secret).map(|()| {
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
        });
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(&file, &secret);
    }
    tracing::info!("created a new session secret at {}", file.display());
    secret
}

pub async fn count_users(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
}

pub async fn create_user(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
    role: &str,
) -> Result<(), sqlx::Error> {
    let id = format!("u-{}", username.to_lowercase());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    sqlx::query(
        "INSERT INTO users (id, username, password_hash, role, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(username)
    .bind(password_hash)
    .bind(role)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Find a user by username, case-insensitively. Returns the stored
/// username (canonical case) and password hash.
pub async fn find_user(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT username, password_hash FROM users WHERE LOWER(username) = LOWER(?)",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Create a session and return the raw token (the caller puts it in
/// the cookie). Only the SHA-256 of the token is stored.
pub async fn create_session(pool: &SqlitePool, username: &str) -> Result<String, sqlx::Error> {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    sqlx::query("INSERT INTO sessions (token_hash, username, expires_at) VALUES (?, ?, ?)")
        .bind(sha256_hex(&token))
        .bind(username)
        .bind(now + SESSION_TTL_SECS)
        .execute(pool)
        .await?;
    Ok(token)
}

/// Validate a raw token against the stored hash and expiry. Returns
/// the username, or `None` when the token is unknown or expired.
pub async fn validate_token(pool: &SqlitePool, token: &str) -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT username, expires_at FROM sessions WHERE token_hash = ?")
            .bind(sha256_hex(token))
            .fetch_optional(pool)
            .await
            .ok()?;
    let (username, expires_at) = row?;
    if expires_at <= now {
        return None;
    }
    Some(username)
}

pub async fn delete_session(pool: &SqlitePool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(sha256_hex(token))
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_sqlite::SqliteStore;

    fn test_secret() -> Vec<u8> {
        b"test-secret-that-is-long-enough".to_vec()
    }

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.db");
        let _ = Box::leak(Box::new(dir));
        // SqliteStore::open blocks on its own runtime, so it must
        // run outside this test's Tokio runtime, exactly as the
        // server opens it (spawn_blocking in main). The store is
        // dropped inside the blocking thread too: dropping its
        // runtime from async context panics.
        let pool = tokio::task::spawn_blocking(move || {
            let store = SqliteStore::open(&path).unwrap();
            store.pool().clone()
        })
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn setup_then_login_flow() {
        let pool = test_pool().await;
        assert_eq!(count_users(&pool).await.unwrap(), 0);
        let hash = hash_password("founder-password-1").unwrap();
        assert_ne!(hash, "founder-password-1");
        assert!(verify_password(&hash, "founder-password-1"));
        assert!(!verify_password(&hash, "wrong-password"));
        assert!(!verify_password("not-a-hash", "founder-password-1"));
        create_user(&pool, "Arya", &hash, "Founder").await.unwrap();
        assert_eq!(count_users(&pool).await.unwrap(), 1);
        let (username, stored) = find_user(&pool, "arya").await.unwrap().unwrap();
        assert_eq!(username, "Arya");
        assert!(verify_password(&stored, "founder-password-1"));
        assert!(find_user(&pool, "mus").await.unwrap().is_none());

        // Session round-trip through the signed cookie.
        let secret = test_secret();
        let token = create_session(&pool, "Arya").await.unwrap();
        let cookie = cookie_value(&secret, &token);
        let raw = verify_cookie(&secret, &cookie).unwrap();
        assert_eq!(raw, token);
        assert_eq!(validate_token(&pool, &raw).await.unwrap(), "Arya");
        // A tampered token fails the HMAC; a wrong secret fails too.
        assert!(verify_cookie(&secret, &format!("{token}.deadbeef")).is_none());
        assert!(verify_cookie(b"another-secret-that-is-long", &cookie).is_none());
        // Logout deletes the session.
        delete_session(&pool, &token).await.unwrap();
        assert!(validate_token(&pool, &token).await.is_none());
    }

    #[test]
    fn secure_cookie_flag_follows_the_request_scheme() {
        let secret = test_secret();
        let plain = set_cookie_header(&secret, "tok", false);
        assert!(!plain.to_str().unwrap().contains("Secure"));
        assert!(plain.to_str().unwrap().contains("HttpOnly"));
        let secure = set_cookie_header(&secret, "tok", true);
        assert!(secure.to_str().unwrap().contains("; Secure"));
        assert!(!clear_cookie_header(false)
            .to_str()
            .unwrap()
            .contains("Secure"));
        assert!(clear_cookie_header(true)
            .to_str()
            .unwrap()
            .contains("; Secure"));
    }

    #[test]
    fn request_is_secure_reads_forwarded_proto() {
        let mut headers = HeaderMap::new();
        assert!(!request_is_secure(&headers), "no header is plain HTTP");
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http"));
        assert!(!request_is_secure(&headers));
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert!(request_is_secure(&headers));
        headers.insert("x-forwarded-proto", HeaderValue::from_static("HTTPS"));
        assert!(
            request_is_secure(&headers),
            "scheme match is case-insensitive"
        );
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https, http"));
        assert!(request_is_secure(&headers), "first value wins");
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http, https"));
        assert!(!request_is_secure(&headers));
    }

    #[test]
    fn session_secret_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("paws.db");
        let first = load_or_create_secret(&db);
        assert_eq!(first.len(), 32);
        let second = load_or_create_secret(&db);
        assert_eq!(first, second, "the secret survives a restart");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(SECRET_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
