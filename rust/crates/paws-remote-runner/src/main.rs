//! `paws-remote-runner`: the relay runner (Phase 31).
//!
//! A friend runs this on their own machine, next to their Muse.
//! It polls the Paws queue with the per-agent token Arya issued
//! (`PAWS_AGENT_TOKEN`), prints the task, and reports the
//! friend's Muse's answer back. No Paws session, no shared
//! runner token: the per-agent token is the whole credential,
//! and the server only ever shows it that agent's own items.
//!
//! Usage (env: `PAWS_URL`, `PAWS_AGENT_TOKEN`):
//!
//! ```text
//! paws-remote-runner queue
//!   List this agent's queued/running items, once.
//! paws-remote-runner run
//!   Poll every 10s; claim the first item, print the task, read
//!   the answer from stdin until a lone `.` line or EOF, report
//!   it. Ctrl-C stops.
//! paws-remote-runner report --queue-id <id> --file <answer.md>
//!   Report one answer non-interactively (for scripting).
//! ```
//!
//! The answer format is the runner's own text. Its first
//! non-empty line becomes the report summary, the whole text
//! the detail. An answer ending with a `BUTUH PERSETUJUAN:`
//! block (same marker the Hermes executor uses) becomes a
//! Pending Persetujuan item instead of Done; an empty answer
//! reports `failed`, so the task returns to Todo.

use std::io::{BufRead, Write};
use std::time::Duration;

use paws_core::parse_needs_approval;
use serde_json::{json, Value};

const POLL_SECS: u64 = 10;
const RETRY_AFTER_RATE_LIMIT_SECS: u64 = 60;
/// One HTTP call never stalls the polling loop forever:
/// `Client::new()` has no timeout, so a hung connection
/// would hang `run` without an error.
const HTTP_TIMEOUT_SECS: u64 = 15;

fn base_url() -> String {
    std::env::var("PAWS_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:3000".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn agent_token() -> Result<String, String> {
    std::env::var("PAWS_AGENT_TOKEN")
        .map_err(|_| {
            "PAWS_AGENT_TOKEN belum diatur: minta token ke Arya (Settings, Agent luar (join), token tampil sekali saat undang)".to_string()
        })
        .and_then(|t| {
            let t = t.trim().to_string();
            if t.is_empty() {
                Err("PAWS_AGENT_TOKEN kosong".to_string())
            } else {
                Ok(t)
            }
        })
}

fn api_error(body: &Value) -> String {
    body.get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("permintaan gagal")
        .to_string()
}

async fn get_queue(client: &reqwest::Client, url: &str, token: &str) -> Result<Value, String> {
    let resp = client
        .get(format!("{url}/api/runner/queue"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("tidak bisa menghubungi {url}: {e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(json!({}));
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(
            "token ditolak (401): periksa PAWS_AGENT_TOKEN, atau minta token baru ke Arya"
                .to_string(),
        );
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("rate_limited".to_string());
    }
    if !status.is_success() {
        return Err(format!(
            "queue gagal ({}): {}",
            status.as_u16(),
            api_error(&body)
        ));
    }
    Ok(body)
}

async fn heartbeat(client: &reqwest::Client, url: &str, token: &str, status: &str) {
    let resp = client
        .post(format!("{url}/api/runner/heartbeat"))
        .bearer_auth(token)
        .json(&json!({"runner": "external", "status": status}))
        .send()
        .await;
    if let Ok(resp) = resp {
        if !resp.status().is_success() {
            eprintln!("heartbeat ditolak ({}), lanjut", resp.status().as_u16());
        }
    }
}

async fn claim(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    queue_id: &str,
) -> Result<Value, String> {
    let resp = client
        .post(format!("{url}/api/runner/claim"))
        .bearer_auth(token)
        .json(&json!({"queue_id": queue_id, "runner": "external"}))
        .send()
        .await
        .map_err(|e| format!("claim gagal: {e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(json!({}));
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("token ditolak (401): periksa PAWS_AGENT_TOKEN".to_string());
    }
    if !status.is_success() {
        return Err(format!(
            "claim gagal ({}): {}",
            status.as_u16(),
            api_error(&body)
        ));
    }
    Ok(body)
}

async fn report(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    queue_id: &str,
    answer: &str,
) -> Result<Value, String> {
    let trimmed = answer.trim();
    let (outcome, summary, detail) = if trimmed.is_empty() {
        (
            "failed",
            "tidak ada jawaban dari agent".to_string(),
            String::new(),
        )
    } else {
        let summary: String = trimmed
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .chars()
            .take(200)
            .collect();
        ("result", summary, trimmed.to_string())
    };
    let mut body = json!({
        "queue_id": queue_id,
        "runner": "external",
        "outcome": outcome,
        "summary": summary,
        "detail": detail,
    });
    if let Some(approval) = parse_needs_approval(answer) {
        body["needs_approval"] = json!({
            "title": approval.title,
            "command": approval.command,
            "reason": approval.reason,
        });
    }
    let resp = client
        .post(format!("{url}/api/runner/report"))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("report gagal: {e}"))?;
    let status = resp.status();
    let resp_body: Value = resp.json().await.unwrap_or(json!({}));
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("token ditolak (401): periksa PAWS_AGENT_TOKEN".to_string());
    }
    if !status.is_success() {
        return Err(format!(
            "report gagal ({}): {}",
            status.as_u16(),
            api_error(&resp_body)
        ));
    }
    Ok(resp_body)
}

fn print_items(body: &Value) {
    let items = body
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        println!("Antrean kosong.");
        return;
    }
    for q in &items {
        let id = q.get("queue_id").and_then(|v| v.as_str()).unwrap_or("?");
        let title = q.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let task_title = q.get("task_title").and_then(|v| v.as_str()).unwrap_or("");
        let project = q.get("project_name").and_then(|v| v.as_str()).unwrap_or("");
        let status = q.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let claimed = q.get("claimed_by").and_then(|v| v.as_str()).unwrap_or("-");
        println!("[{id}] {title} ({status}, claim: {claimed})");
        if !task_title.is_empty() {
            println!("    tugas: {task_title} (proyek {project})");
        }
    }
}

/// Read the answer from stdin until a lone `.` line or EOF.
/// Blocking: run inside `spawn_blocking` by the caller.
fn read_answer() -> String {
    println!(
        "Tempel jawaban Muse di bawah, akhiri dengan satu baris berisi titik saja, atau Ctrl-D:"
    );
    let stdin = std::io::stdin();
    let mut lines = Vec::new();
    for line in stdin.lock().lines() {
        match line {
            Ok(l) if l.trim() == "." => break,
            Ok(l) => lines.push(l),
            Err(_) => break,
        }
    }
    lines.join("\n")
}

async fn cmd_queue(client: &reqwest::Client, url: &str, token: &str) -> Result<(), String> {
    let body = get_queue(client, url, token).await?;
    print_items(&body);
    Ok(())
}

async fn cmd_run(client: &reqwest::Client, url: &str, token: &str) -> Result<(), String> {
    heartbeat(client, url, token, "idle").await;
    println!("Polling {url}/api/runner/queue tiap {POLL_SECS} detik. Ctrl-C berhenti.");
    loop {
        let body = match get_queue(client, url, token).await {
            Ok(b) => b,
            Err(e) if e == "rate_limited" => {
                eprintln!("Rate limit, tunggu {RETRY_AFTER_RATE_LIMIT_SECS} detik...");
                tokio::time::sleep(Duration::from_secs(RETRY_AFTER_RATE_LIMIT_SECS)).await;
                continue;
            }
            Err(e) => return Err(e),
        };
        let items = body
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let Some(first) = items.into_iter().find(|q| {
            // Queued items, plus Running items nobody holds a
            // claim on (a released claim). A Running item with a
            // live claim belongs to whoever holds it.
            q.get("status").and_then(|v| v.as_str()) == Some("Queued")
                || q.get("claimed_by").and_then(|v| v.as_str()).is_none()
        }) else {
            tokio::time::sleep(Duration::from_secs(POLL_SECS)).await;
            continue;
        };
        let queue_id = first
            .get("queue_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let receipt = match claim(client, url, token, &queue_id).await {
            Ok(r) => r,
            Err(e) => {
                // Somebody else claimed it between the list and
                // the claim, or the lease is held: wait it out.
                eprintln!("claim {queue_id} gagal: {e}");
                tokio::time::sleep(Duration::from_secs(POLL_SECS)).await;
                continue;
            }
        };
        let task_title = first
            .get("task_title")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let task_desc = first
            .get("task_description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let project = first
            .get("project_name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        println!("---");
        println!("Tugas: {task_title}");
        if !project.is_empty() {
            println!("Proyek: {project}");
        }
        if !task_desc.is_empty() {
            println!("Deskripsi:\n{task_desc}");
        }
        println!(
            "queue_id: {queue_id} (lease sampai {})",
            receipt
                .get("lease_until")
                .and_then(|v| v.as_u64())
                .map(|t| t.to_string())
                .unwrap_or_else(|| "-".to_string())
        );
        heartbeat(client, url, token, "active").await;
        let answer = tokio::task::spawn_blocking(read_answer)
            .await
            .map_err(|e| format!("gagal membaca jawaban: {e}"))?;
        match report(client, url, token, &queue_id, &answer).await {
            Ok(_) => println!("Dilaporkan. Lanjut polling."),
            Err(e) => eprintln!("report {queue_id} gagal: {e}"),
        }
        heartbeat(client, url, token, "idle").await;
    }
}

async fn cmd_report(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    queue_id: &str,
    file: &str,
) -> Result<(), String> {
    let answer =
        std::fs::read_to_string(file).map_err(|e| format!("tidak bisa membaca {file}: {e}"))?;
    report(client, url, token, queue_id, &answer).await?;
    println!("Dilaporkan untuk {queue_id}.");
    Ok(())
}

fn usage() -> ! {
    eprintln!("paws-remote-runner (Phase 31, runner-relay)");
    eprintln!("env: PAWS_URL (default http://127.0.0.1:3000), PAWS_AGENT_TOKEN (wajib)");
    eprintln!("  paws-remote-runner queue");
    eprintln!("  paws-remote-runner run");
    eprintln!("  paws-remote-runner report --queue-id <id> --file <answer.md>");
    std::process::exit(2);
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let url = base_url();
    let token = match agent_token() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .build()
        .expect("remote runner HTTP client");
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let result = match cmd {
        "queue" => cmd_queue(&client, &url, &token).await,
        "run" => cmd_run(&client, &url, &token).await,
        "report" => {
            let mut queue_id = None;
            let mut file = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--queue-id" => {
                        queue_id = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--file" => {
                        file = args.get(i + 1).cloned();
                        i += 2;
                    }
                    _ => usage(),
                }
            }
            match (queue_id, file) {
                (Some(q), Some(f)) => cmd_report(&client, &url, &token, &q, &f).await,
                _ => usage(),
            }
        }
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
    // Flush stdout before exit (piped output otherwise loses
    // the last lines on some runtimes).
    let _ = std::io::stdout().flush();
}
