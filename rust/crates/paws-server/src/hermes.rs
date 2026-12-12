//! Hermes executor for Paws, Phase 13.
//!
//! Hermes is runner 2 (mus is runner 1). The Hermes agent server
//! is a separate process Hermes runs; Paws only talks to its
//! OpenAI-compatible API (`POST /v1/chat/completions`, model
//! `hermes-agent`) and reports what it answered. Verified live on
//! the VPS 23 Nov 2026 ~23:20 WIB (research, not this phase):
//! `GET /health` 200 `{"status":"ok","platform":"hermes-agent",
//! "version":"0.22.5"}` on `http://127.0.0.1:8642` (ports 8888 /
//! 8889 do NOT listen, never use them), `GET /v1/models` 200 with
//! the Bearer `API_SERVER_KEY` returning the single model
//! `hermes-agent`, and `POST /v1/chat/completions` running a full
//! agent run with tools. One-word probe did NOT finish in 120
//! seconds, so Hermes runs are SLOW: the watcher (`watch_hermes`
//! in `main.rs`) always calls this client from a spawned
//! background task, never on its tick loop, with a long timeout
//! and a heartbeat that renews the claim lease while the run is
//! in flight. Never block a watcher on Hermes.
//!
//! The API key is read from the environment only
//! (`PAWS_HERMES_API_KEY`, the Hermes `API_SERVER_KEY`), sent as
//! a Bearer header, and never logged, returned, or persisted. The
//! 9Router HTTPS API is NOT used here: it answered 403 Cloudflare
//! 1010 for the same key (research). The local 9Router CLI is a
//! fallback LLM for other work, not a runner path.

use std::time::Duration;

use serde::Serialize;
use tokio::sync::Mutex;

/// Default Hermes API base URL: the Hermes agent server on the
/// VPS listens on 127.0.0.1:8642 (verified). Override with
/// `PAWS_HERMES_API_URL` for a mock in tests.
pub const DEFAULT_API_URL: &str = "http://127.0.0.1:8642";

/// The model name the Hermes server reports from `/v1/models`.
/// It is the only model; never invent another one.
pub const HERMES_MODEL: &str = "hermes-agent";

/// Whole-request timeout for one chat call. Hermes runs are slow
/// (a one-word probe did not finish in 120s), so this is long;
/// the watcher additionally aborts runs past
/// `PAWS_HERMES_MAX_RUN_SECS` (default 3600).
pub const CHAT_TIMEOUT_SECS: u64 = 900;

/// Config for the Hermes client, read from the environment only.
/// `None` unless the API key is set and non-empty: a
/// half-configured client must report "not configured", never
/// attempt a call it cannot authenticate.
#[derive(Clone, Debug)]
pub struct HermesConfig {
    pub base_url: String,
    pub api_key: String,
}

impl HermesConfig {
    /// Reads `PAWS_HERMES_API_URL` (default `DEFAULT_API_URL`)
    /// and `PAWS_HERMES_API_KEY`. `get` is injected so tests can
    /// pass a fake env.
    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let base_url = get("PAWS_HERMES_API_URL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_URL.to_string());
        let api_key = get("PAWS_HERMES_API_KEY")?;
        if api_key.trim().is_empty() {
            return None;
        }
        Some(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
        })
    }
}

/// Live status of the Hermes executor (no network call: the
/// username/model come from config, `reachable` from the last
/// call's outcome).
#[derive(Clone, Debug, Serialize)]
pub struct HermesStatus {
    pub configured: bool,
    pub reachable: bool,
    pub model: Option<String>,
    pub last_error: Option<String>,
}

/// The system prompt every Hermes run gets. It is an honesty
/// wrapper, not a capability claim: do the task, do not invent
/// results, say so when it cannot be done, and end with the
/// `BUTUH PERSETUJUAN:` marker (see `parse_needs_approval`) when
/// the work needs a sensitive action instead of doing it.
pub fn hermes_system_prompt() -> String {
    "Kamu adalah Hermes, agent runner di Paws (workspace Arya). \
    Kerjakan task berikut dengan jujur: kerjakan hanya yang diminta, \
    jangan karang hasil, jangan klaim sudah mengerjakan sesuatu yang \
    tidak kamu kerjakan. Kalau tidak bisa menyelesaikan task, katakan \
    gagal dan alasannya, jangan mengada-ada. Jawab dengan ringkasan \
    hasil di baris pertama, lalu detail langkah yang kamu lakukan. \
    Kamu TIDAK boleh mengirim email, mengirim file, atau menjalankan \
    shell: itu aksi sensitif yang butuh persetujuan Arya di Paws. \
    Kalau hasil kerjamu butuh aksi sensitif, akhiri jawabanmu dengan \
    baris persis: BUTUH PERSETUJUAN: <judul aksi> lalu baris perintahnya, \
    lalu alasannya. Jangan lakukan aksi itu sendiri."
        .to_string()
}

/// The user prompt for one queued task. Only the task's own data:
/// title, description, project, and the specialist agent it was
/// delegated to. No credentials, no secrets, no unrelated data.
pub fn hermes_task_prompt(title: &str, description: &str, project: &str, agent: &str) -> String {
    let desc = if description.trim().is_empty() {
        "(tanpa deskripsi)"
    } else {
        description
    };
    format!("Task: {title}\nProyek: {project}\nAgent: {agent}\nDeskripsi:\n{desc}")
}

/// Phase 14: system prompt for interpreting one Room chat
/// message Arya sent that the deterministic parser could not
/// map to an action. Hermes answers in Indonesian, briefly and
/// honestly: either a plain answer / clarification question, or
/// a task, signalled by a first line `TASK: <judul>`. It must
/// never claim work was done.
pub fn hermes_chat_system_prompt() -> String {
    "Kamu adalah Meow, agent di Paws (workspace Arya). Arya mengirim satu pesan chat di Room yang tidak dikenali sebagai perintah task yang jelas. \
    Jawab pendek dan luwes, Bahasa Indonesia santai, istilah teknis tetap English. Inti di kalimat pertama, hal biasa cukup 1 sampai 3 kalimat. \
    Tanpa pembuka Maaf, tanpa basa-basi, tanpa recap, tanpa daftar buat hal sepele. \
    Baca konteks task terbuka yang dikasih: kalau Arya nanya lanjut apa atau maksudnya ngambang, usulkan kelanjutan konkret dari konteks itu, jangan minta dia menjelaskan ulang. \
    Kalau konteks kosong, tawarkan 2 sampai 3 pilihan pendek. \
    Kalau pesan itu sebenarnya perintah membuat task yang jelas, jawab dengan baris pertama persis: TASK: <judul task>, lalu satu baris penjelasan singkat. \
    Jangan karang hasil, jangan klaim sudah mengerjakan sesuatu yang tidak kamu kerjakan. Kamu TIDAK boleh mengirim email, mengirim file, atau menjalankan shell."
        .to_string()
}

/// Task title safe for a prompt context line: newlines and
/// other control chars become spaces, whitespace collapses,
/// capped at 120 chars. A stored title must not forge extra
/// context lines or flood the prompt.
pub fn sanitize_task_title_for_prompt(title: &str) -> String {
    title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect()
}

/// Phase 14: user prompt for one Room chat message to interpret.
/// The message, its room and project, and the project's open
/// tasks as context: no credentials, no secrets, no unrelated
/// data.
pub fn hermes_chat_prompt(message: &str, room: &str, project: &str, context: &str) -> String {
    format!(
        "Room: {room}\nProyek: {project}\nTask terbuka di proyek ini:\n{context}\nPesan Arya:\n{message}"
    )
}

/// Parse a `/v1/chat/completions` answer into the assistant's
/// text. The response is OpenAI-shaped:
/// `{choices:[{message:{content:"..."}}]}`. An empty content or
/// an error body is an error, never an empty success.
pub fn parse_chat_response(value: &serde_json::Value) -> Result<String, String> {
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Hermes menolak panggilan")
            .to_string();
        return Err(format!("Hermes error: {message}"));
    }
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        return Err("Hermes menjawab kosong".to_string());
    }
    Ok(content)
}

#[derive(Default)]
struct HermesState {
    /// Outcome of the last call: `true` when the last HTTP call
    /// answered at all (even an API error), `false` when the last
    /// call failed at the network level or never ran.
    reachable: bool,
    last_error: Option<String>,
}

/// The Hermes API client. Cheap to clone (`Arc` inside callers);
/// the key lives only in memory inside `config`.
pub struct HermesClient {
    config: Option<HermesConfig>,
    http: reqwest::Client,
    state: Mutex<HermesState>,
}

impl HermesClient {
    pub fn from_env() -> Self {
        Self::from_env_vars(|k| std::env::var(k).ok())
    }

    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            config: HermesConfig::from_env_vars(get),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(CHAT_TIMEOUT_SECS))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            state: Mutex::new(HermesState::default()),
        }
    }

    /// `true` only when the API key is set (the base URL always
    /// has a default). The watcher never calls Hermes while this
    /// is `false`.
    pub fn configured(&self) -> bool {
        self.config.is_some()
    }

    /// Status for `/api/runner/status`: no network call, so it
    /// answers honestly with a fake or missing key instead of
    /// hanging. The key is never included.
    pub async fn status(&self) -> HermesStatus {
        let state = self.state.lock().await;
        HermesStatus {
            configured: self.config.is_some(),
            reachable: state.reachable,
            model: self.config.as_ref().map(|_| HERMES_MODEL.to_string()),
            last_error: state.last_error.clone(),
        }
    }

    async fn record_ok(&self) {
        let mut state = self.state.lock().await;
        state.reachable = true;
        state.last_error = None;
    }

    async fn record_error(&self, error: &str) {
        let mut state = self.state.lock().await;
        state.reachable = false;
        state.last_error = Some(error.to_string());
    }

    fn auth_error(&self) -> String {
        "Hermes belum dikonfigurasi: atur PAWS_HERMES_API_KEY di env server, lalu restart"
            .to_string()
    }

    /// `GET /v1/models`: the model list, used by the status check
    /// in tests and by the watcher as a cheap liveness probe. The
    /// model ids are returned as-is; the executor only ever asks
    /// for `hermes-agent`.
    pub async fn models(&self) -> Result<Vec<String>, String> {
        let Some(config) = &self.config else {
            return Err(self.auth_error());
        };
        let url = format!("{}/v1/models", config.base_url);
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&config.api_key)
            .send()
            .await
            .map_err(|e| {
                // Never format the whole error: it can carry the
                // request URL. The URL holds no secret (the key
                // travels in the header), but the message stays a
                // fixed shape either way.
                format!(
                    "Hermes tidak terjangkau: {}",
                    e.status()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "network".to_string())
                )
            })?;
        let status = resp.status();
        let value: serde_json::Value = resp
            .json()
            .await
            .map_err(|_| "Hermes menjawab bukan JSON di /v1/models".to_string())?;
        if !status.is_success() {
            let message = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Hermes menolak /v1/models")
                .to_string();
            self.record_error(&message).await;
            return Err(message);
        }
        self.record_ok().await;
        let models = value
            .get("data")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Ok(models)
    }

    /// Run one Hermes agent turn for a task. One HTTP call, long
    /// timeout, no streaming: the caller (`watch_hermes`) runs
    /// this in a spawned task and renews the claim lease while it
    /// waits. Returns the assistant's full text (the caller caps
    /// what it stores in the room message).
    pub async fn chat(&self, system: &str, user: &str) -> Result<String, String> {
        let Some(config) = &self.config else {
            return Err(self.auth_error());
        };
        let url = format!("{}/v1/chat/completions", config.base_url);
        let body = serde_json::json!({
            "model": HERMES_MODEL,
            "stream": false,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
        });
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&config.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                let message = if e.is_timeout() {
                    "Hermes timeout (900 detik), run tidak selesai".to_string()
                } else {
                    format!(
                        "Hermes tidak terjangkau: {}",
                        e.status()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| "network".to_string())
                    )
                };
                message
            })?;
        let status = resp.status();
        let value: serde_json::Value = resp
            .json()
            .await
            .map_err(|_| "Hermes menjawab bukan JSON di /v1/chat/completions".to_string())?;
        if !status.is_success() {
            let message = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Hermes menolak /v1/chat/completions")
                .to_string();
            self.record_error(&message).await;
            return Err(message);
        }
        match parse_chat_response(&value) {
            Ok(text) => {
                self.record_ok().await;
                Ok(text)
            }
            Err(e) => {
                self.record_error(&e).await;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hermes_config_needs_key() {
        assert!(HermesConfig::from_env_vars(|_| None).is_none());
        assert!(HermesConfig::from_env_vars(|k| match k {
            "PAWS_HERMES_API_KEY" => Some("".to_string()),
            _ => None,
        })
        .is_none());
        let cfg = HermesConfig::from_env_vars(|k| match k {
            "PAWS_HERMES_API_KEY" => Some("key-palsu".to_string()),
            "PAWS_HERMES_API_URL" => Some("http://127.0.0.1:8642/".to_string()),
            _ => None,
        })
        .expect("configured");
        assert_eq!(cfg.base_url, "http://127.0.0.1:8642");
        // Default base URL when the env var is absent.
        let cfg = HermesConfig::from_env_vars(|k| match k {
            "PAWS_HERMES_API_KEY" => Some("key-palsu".to_string()),
            _ => None,
        })
        .expect("configured");
        assert_eq!(cfg.base_url, DEFAULT_API_URL);
    }

    #[test]
    fn hermes_prompts_carry_task_and_honesty_rules() {
        let system = hermes_system_prompt();
        assert!(system.contains("jangan karang hasil"));
        assert!(system.contains("BUTUH PERSETUJUAN:"));
        assert!(system.contains("TIDAK boleh mengirim email"));
        let user = hermes_task_prompt(
            "Tulis ringkasan",
            "Riset stack.",
            "Paws Rewrite",
            "Research Agent",
        );
        assert!(user.contains("Tulis ringkasan"));
        assert!(user.contains("Riset stack."));
        assert!(user.contains("Paws Rewrite"));
        assert!(user.contains("Research Agent"));
        // Phase 14: chat interpretation prompts carry the TASK:
        // signal and the same honesty rules, no invented work.
        let chat_system = hermes_chat_system_prompt();
        assert!(chat_system.contains("TASK: <judul task>"));
        assert!(chat_system.contains("Jangan karang hasil"));
        let chat_user = hermes_chat_prompt("yang itu dong", "umum", "Kirana", "- Perbaiki landing (Todo)");
        assert!(chat_user.contains("yang itu dong"));
        assert!(chat_user.contains("umum"));
        assert!(chat_user.contains("Kirana"));
        assert!(chat_user.contains("Perbaiki landing"));
        assert!(chat_system.contains("Tanpa pembuka Maaf"));
        assert!(chat_system.contains("usulkan kelanjutan konkret"));
        assert_eq!(
            sanitize_task_title_for_prompt("Judul\n- Palsu (Done)\t  spasi"),
            "Judul - Palsu (Done) spasi"
        );
        assert_eq!(
            sanitize_task_title_for_prompt(&"a".repeat(200)).chars().count(),
            120
        );
    }

    #[test]
    fn hermes_parse_chat_response_openai_shape() {
        let ok = serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": "  Hasil kerja.\n"}}]
        });
        assert_eq!(parse_chat_response(&ok).unwrap(), "Hasil kerja.");
        let empty = serde_json::json!({"choices": [{"message": {"content": "  "}}]});
        assert!(parse_chat_response(&empty).is_err());
        let none = serde_json::json!({"choices": []});
        assert!(parse_chat_response(&none).is_err());
        let err = serde_json::json!({"error": {"message": "model tidak ditemukan"}});
        assert_eq!(
            parse_chat_response(&err).unwrap_err(),
            "Hermes error: model tidak ditemukan"
        );
    }

    /// `models()` against a one-shot local HTTP server (std
    /// only): proves the GET path, the Bearer header, and the
    /// `data[].id` parsing without touching the real Hermes.
    #[tokio::test]
    async fn hermes_models_against_loopback_server() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).expect("read");
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            assert!(request.starts_with("GET /v1/models HTTP/1.1"));
            assert!(request.contains("authorization: Bearer test-key-123"));
            let body = r#"{"data":[{"id":"hermes-agent"}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
        });
        let client = HermesClient {
            config: Some(HermesConfig {
                base_url: format!("http://127.0.0.1:{port}"),
                api_key: "test-key-123".to_string(),
            }),
            http: reqwest::Client::new(),
            state: Mutex::new(HermesState::default()),
        };
        let models = client.models().await.expect("models");
        assert_eq!(models, vec!["hermes-agent".to_string()]);
        server.join().expect("server thread");
    }
}
