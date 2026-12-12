//! Phase 14: UX chat-to-task di Room (OpenBot / Grok Bot).
//!
//! Arya, 24 Nov 2026 ~14:38 WIB: "aku pengen cara kerjanya kek
//! openbot atau grokbot secara ux gitu jadi aku ketik botnya yg
//! otomatis bikin task dll". Bukti masalah: Arya kirim "hai" di
//! Room live "Aksaria" (room-6), pesan masuk ke DB tapi tidak ada
//! balasan apa pun, karena Room chat bukan task dan runner Phase
//! 13 hanya mengambil queue item dari Delegasikan.
//!
//! Cara kerja: watcher server (`watch_chat`) memindai pesan Room
//! yang belum diproses, dan modul ini menafsirkannya dalam dua
//! lapis, seperti `ask_human` OpenBot (regnull):
//!
//! 1. Parser deterministik dulu (heuristik Bahasa Indonesia,
//!    tanpa LLM): pola "buatkan task X", @mention agent atau nama
//!    agent sebagai assignee, kata prioritas, due date ("besok",
//!    "hari ini", tanggal "25 Nov", "minggu depan").
//! 2. Kalau parser tidak yakin atau pesan ambigu, JANGAN menebak:
//!    pesan klarifikasi ke Room, dan jangan buat task. Kalau
//!    eksekutor Hermes aktif, Hermes boleh menafsirkan pesan yang
//!    parser tidak kenali; jawaban Hermes yang tidak bisa
//!    dipetakan ke aksi jelas juga jadi klarifikasi, bukan task
//!    asal.
//!
//! Hard rules:
//! - HANYA pesan Room dari Arya (pengirim manusia) yang memicu.
//!   Pesan dari agent (mus/Meow/agent) TIDAK PERNAH memicu, dan
//!   setiap pesan diproses maksimal sekali (tandai di
//!   `chat_intents`, dedupe by message id). Tidak ada loop
//!   balasan: balasan agent selalu tercatat sebagai `Ignored`
//!   bila dipindai lagi.
//! - Balasan harus jujur: jangan tulis "sudah dikerjakan"
//!   sebelum report runner, jangan tulis task selesai kalau
//!   belum. Task yang dibuat hanya dijanjikan sebagai "dibuat
//!   dan ditugaskan", progresnya mengikuti jalur runner Phase
//!   13 yang sudah ada.
//! - Aksi sensitif (email, kirim file, hapus, bayar) TIDAK
//!   dieksekusi diam-diam: task dibuat di Review + item
//!   Persetujuan Pending (policy gateway Phase 09 + A4 tetap di
//!   depan semua aksi), tanpa queue item runner.
//! - Tidak ada auto-reply hardcoded yang pura-pura mengerti:
//!   sapaan dibalas sapaan singkat + tawaran bantuan, pertanyaan
//!   umum yang tidak bisa dijawab langsung dijawab jujur begitu,
//!   bukan dengan jawaban karangan.
//!
//! Phase 17 (25 Nov 2026): routing @mention ke runner. Pesan
//! yang menyebut mus (@mus) di-route ke runner mus meskipun
//! pesannya bukan perintah task yang jelas (Question /
//! Ambiguous): jadi task + queue item runner mus, bukan
//! dilempar ke Hermes. Sebelumnya cabang Question|Ambiguous
//! mengabaikan `ParsedChat.handler` dan selalu `NeedsHermes`
//! kalau eksekutor Hermes menyala, jadi "@mus woi mus" dijawab
//! Meow dan mus tidak pernah dapat giliran. @meow / @hermes
//! tetap ke Hermes (jalur NeedsHermes yang sudah ada), tanpa
//! mention perilaku tidak berubah (runner None, first claimer).

use serde::{Deserialize, Serialize};

use crate::{
    Approval, ApprovalStatus, MemoryStore, Priority, RiskLevel, RunnerId, TaskStatus, TaskUpdate,
    WorkspaceStore,
};

/// What a Room chat message turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatIntentKind {
    CreateTask,
    Greeting,
    Question,
    Ambiguous,
    Ignored,
}

impl ChatIntentKind {
    pub fn label(&self) -> &'static str {
        match self {
            ChatIntentKind::CreateTask => "create_task",
            ChatIntentKind::Greeting => "greeting",
            ChatIntentKind::Question => "question",
            ChatIntentKind::Ambiguous => "ambiguous",
            ChatIntentKind::Ignored => "ignored",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "create_task" => Some(ChatIntentKind::CreateTask),
            "greeting" => Some(ChatIntentKind::Greeting),
            "question" => Some(ChatIntentKind::Question),
            "ambiguous" => Some(ChatIntentKind::Ambiguous),
            "ignored" => Some(ChatIntentKind::Ignored),
            _ => None,
        }
    }
}

/// Where one processed chat message stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatIntentStatus {
    /// A task was created (and queued, unless sensitive).
    Done,
    /// Answered in the Room (greeting, clarification, or an
    /// honest "cannot answer directly").
    Answered,
    /// Parser could not decide; handed to Hermes for
    /// interpretation. The server resolves this with
    /// `resolve_chat_with_hermes`.
    PendingHermes,
    /// Not a human trigger (agent message, or not from Arya).
    Ignored,
}

impl ChatIntentStatus {
    pub fn label(&self) -> &'static str {
        match self {
            ChatIntentStatus::Done => "done",
            ChatIntentStatus::Answered => "answered",
            ChatIntentStatus::PendingHermes => "pending_hermes",
            ChatIntentStatus::Ignored => "ignored",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "done" => Some(ChatIntentStatus::Done),
            "answered" => Some(ChatIntentStatus::Answered),
            "pending_hermes" => Some(ChatIntentStatus::PendingHermes),
            "ignored" => Some(ChatIntentStatus::Ignored),
            _ => None,
        }
    }
}

/// One processed Room chat message: the dedupe record. Keyed by
/// message id (unique): a message is never processed twice, so a
/// restart or a second watcher tick cannot create a second task
/// or a second reply from one message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatIntentRecord {
    pub message_id: String,
    pub room_id: String,
    pub intent: ChatIntentKind,
    pub status: ChatIntentStatus,
    pub task_id: Option<String>,
    pub queue_id: Option<String>,
    pub reply_message_id: Option<String>,
}

/// What the deterministic parser made of one chat text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedChat {
    pub kind: ChatIntentKind,
    /// Task title after trigger, mention, priority, and due
    /// phrases are stripped; empty unless `kind` is CreateTask.
    pub title: String,
    /// Specialist agent the message names ("Task Agent", "Code
    /// Agent", ...), or `None` for the default (Task Agent).
    pub agent: Option<String>,
    /// Runner the message names directly: `mus` or `Meow` /
    /// `Hermes` by name. `None` means "route by executor
    /// availability" (see `resolve_chat_runner`).
    pub handler: Option<RunnerId>,
    pub priority: Option<Priority>,
    pub due: Option<String>,
    /// The message asks for a sensitive action (send mail/file,
    /// delete, pay): it still becomes a task, but Review +
    /// Persetujuan, never a queued runner job.
    pub sensitive: bool,
    /// Why the parser decided this way (shown in tests and in
    /// the clarification reply for ambiguous messages).
    pub reason: String,
}

/// Which runner works a chat-created task. A directly named
/// handler wins; otherwise Hermes when its executor is
/// configured and on, else unrouted (Otomatis: the mus cron
/// from Phase 13 picks it up, or the first runner to claim).
pub fn resolve_chat_runner(handler: Option<RunnerId>, hermes_available: bool) -> Option<RunnerId> {
    match handler {
        Some(runner) => Some(runner),
        None => {
            if hermes_available {
                Some(RunnerId::Hermes)
            } else {
                None
            }
        }
    }
}

/// The Room sender name for a chat reply: Meow when Hermes
/// handles it, mus otherwise.
pub fn chat_reply_sender(runner: Option<RunnerId>) -> &'static str {
    match runner {
        Some(RunnerId::Hermes) => "Meow",
        _ => "mus",
    }
}

// ----------------------------------------------------------------
// Dates: "today" comes in as (year, month, day) so the parser is
// pure and unit-testable; the server computes it from the clock
// with `today_from_unix` below (no chrono dependency in core).
// ----------------------------------------------------------------

const MONTHS_ID: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
];

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Add `days` to a civil date (small positive offsets only:
/// "besok", "lusa", "minggu depan", "bulan depan").
pub fn add_days(date: (i32, u32, u32), days: u32) -> (i32, u32, u32) {
    let (mut y, mut m, mut d) = date;
    let mut left = days;
    while left > 0 {
        let dim = days_in_month(y, m);
        let step = (dim - d + 1).min(left);
        d += step;
        left -= step;
        if d > dim {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
    }
    (y, m, d)
}

pub fn format_date_id(date: (i32, u32, u32)) -> String {
    let (y, m, d) = date;
    format!("{} {} {}", d, MONTHS_ID[(m - 1) as usize], y)
}

/// Civil date from Unix seconds (Howard Hinnant's algorithm).
/// The server passes `now_unix()`; tests pass fixed values.
pub fn today_from_unix(secs: u64) -> (i32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y } as i32, m, d)
}

/// Indonesian + English month names to month numbers.
fn month_number(token: &str) -> Option<u32> {
    match token {
        "jan" | "januari" | "january" => Some(1),
        "feb" | "februari" | "february" => Some(2),
        "mar" | "maret" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "mei" | "may" => Some(5),
        "jun" | "juni" | "june" => Some(6),
        "jul" | "juli" | "july" => Some(7),
        "agu" | "agustus" | "august" => Some(8),
        "sep" | "september" => Some(9),
        "okt" | "oktober" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "des" | "desember" | "december" => Some(12),
        _ => None,
    }
}

// ----------------------------------------------------------------
// Token helpers (no regex crate in core).
// ----------------------------------------------------------------

/// Split text into words, keeping the original casing for the
/// title; `low` is the same list lowercased with surrounding
/// punctuation stripped, for matching.
fn tokenize(text: &str) -> (Vec<String>, Vec<String>) {
    let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let low: Vec<String> = words
        .iter()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '@')
                .to_lowercase()
        })
        .collect();
    (words, low)
}

/// Find a phrase (consecutive lowercased tokens) in `low`.
fn find_phrase(low: &[String], phrase: &[&str]) -> Option<usize> {
    if phrase.is_empty() || phrase.len() > low.len() {
        return None;
    }
    low.windows(phrase.len())
        .position(|w| w.iter().map(String::as_str).eq(phrase.iter().copied()))
}

/// Remove the token range [at, at+len) from both lists.
fn remove_range(words: &mut Vec<String>, low: &mut Vec<String>, at: usize, len: usize) {
    words.drain(at..at + len);
    low.drain(at..at + len);
}

const AGENT_PHRASES: &[(&[&str], &str, Option<RunnerId>)] = &[
    (
        &["project", "manager", "agent"],
        "Project Manager Agent",
        None,
    ),
    (&["project", "manager"], "Project Manager Agent", None),
    (&["task", "agent"], "Task Agent", None),
    (&["research", "agent"], "Research Agent", None),
    (&["code", "agent"], "Code Agent", None),
    (&["knowledge", "agent"], "Knowledge Agent", None),
    (&["qa", "agent"], "QA Agent", None),
    (&["riset"], "Research Agent", None),
    (&["meow"], "Task Agent", Some(RunnerId::Hermes)),
    (&["hermes"], "Task Agent", Some(RunnerId::Hermes)),
    (&["mus"], "Task Agent", Some(RunnerId::Mus)),
];

const TRIGGER_PHRASES: &[&[&str]] = &[
    &["buatkan", "task"],
    &["buat", "task"],
    &["tambah", "task"],
    &["tambahkan", "task"],
    &["bikin", "task"],
    &["bikinin", "task"],
    &["buatin", "task"],
    &["buatkan", "tugas"],
    &["buat", "tugas"],
    &["tambah", "tugas"],
    &["tambahkan", "tugas"],
    &["bikin", "tugas"],
    &["buatin", "tugas"],
    &["tolong", "buatkan"],
    &["tolong", "buatin"],
    &["jadikan", "task"],
    &["jadikan", "tugas"],
    &["catat", "task"],
    &["buatkan"],
    &["buatin"],
];

const IMPERATIVES: &[&str] = &[
    "perbaiki",
    "buat",
    "tulis",
    "riset",
    "cek",
    "update",
    "rancang",
    "siapkan",
    "kerjakan",
    "review",
    "uji",
    "test",
    "cari",
    "kumpulkan",
    "rapikan",
    "tambahkan",
    "tambah",
    "selesaikan",
];

const QUESTION_STARTERS: &[&str] = &[
    "apa",
    "kapan",
    "bagaimana",
    "gimana",
    "berapa",
    "dimana",
    "mana",
    "mengapa",
    "kenapa",
    "siapa",
    "apakah",
    "bisakah",
    "adakah",
    "bolehkah",
];

const GREETINGS: &[&str] = &[
    "hai",
    "halo",
    "hi",
    "hello",
    "selamat pagi",
    "selamat siang",
    "selamat sore",
    "selamat malam",
    "hai mus",
    "hai meow",
    "halo mus",
    "halo meow",
    "pagi",
    "siang",
    "sore",
    "malam",
];

const SENSITIVE_PHRASES: &[&str] = &[
    "kirim email",
    "email ke",
    "kirim file",
    "hapus",
    "delete",
    "bayar",
    "transfer",
    "kirim uang",
    "kirim pesan ke",
];

const VAGUE_TITLES: &[&str] = &[
    "itu",
    "yang itu",
    "ini",
    "tersebut",
    "dong",
    "ya",
    "aja",
    "yang tadi",
    "itu dong",
    "yang itu dong",
    "tadi",
    "sana",
    "sini",
    "yang itu ya",
];

/// The deterministic two-layer parser, layer (a). Pure: no I/O,
/// no clock except the `today` the caller passes in.
pub fn parse_chat_message(text: &str, today: (i32, u32, u32)) -> ParsedChat {
    let trimmed = text.trim();
    let (mut words, mut low) = tokenize(trimmed);
    let norm = low.join(" ");
    let sensitive = SENSITIVE_PHRASES.iter().any(|p| norm.contains(p));

    // Greeting first: a bare "hai" must never become a task.
    if GREETINGS.contains(&norm.as_str())
        || (!low.is_empty()
            && ["hai", "halo", "hi", "hello"].contains(&low[0].as_str())
            && low.len() <= 4
            && !TRIGGER_PHRASES
                .iter()
                .any(|p| find_phrase(&low, p).is_some()))
    {
        return ParsedChat {
            kind: ChatIntentKind::Greeting,
            title: String::new(),
            agent: None,
            handler: None,
            priority: None,
            due: None,
            sensitive: false,
            reason: "sapaan".to_string(),
        };
    }

    // @mentions and bare agent names: record + strip.
    let mut agent: Option<String> = None;
    let mut handler: Option<RunnerId> = None;
    let mut mentioned = false;
    let mut i = 0;
    while i < words.len() {
        if let Some(name) = low[i].strip_prefix('@') {
            mentioned = true;
            let mut len = 1;
            let mut target = name.to_string();
            if i + 1 < low.len() && low[i + 1] == "agent" {
                target.push_str(" agent");
                len = 2;
            }
            let target_low: Vec<String> = target.split_whitespace().map(str::to_string).collect();
            for (phrase, name, run) in AGENT_PHRASES {
                if target_low
                    .iter()
                    .map(String::as_str)
                    .eq(phrase.iter().copied())
                    || (phrase.len() == 1 && target_low.len() == 1 && target_low[0] == phrase[0])
                {
                    // Phase 17: a named specialist wins over the
                    // "Task Agent" default that a mus/meow mention
                    // carries (same rule as the bare-name pass
                    // below). First mention still wins between two
                    // specialists, and the runner handler below is
                    // first-mention-wins.
                    if agent.is_none()
                        || (agent.as_deref() == Some("Task Agent") && *name != "Task Agent")
                    {
                        agent = Some(name.to_string());
                    }
                    if handler.is_none() {
                        handler = *run;
                    }
                }
            }
            // A lone "@pm" / "@qa" is an agent mention too.
            if target == "pm" {
                agent = Some("Project Manager Agent".to_string());
            } else if target == "qa" {
                agent = Some("QA Agent".to_string());
            }
            remove_range(&mut words, &mut low, i, len);
            continue;
        }
        i += 1;
    }
    // Bare agent names (no @): longest phrase first.
    let mut phrases: Vec<(&[&str], &str, Option<RunnerId>)> = AGENT_PHRASES.to_vec();
    phrases.sort_by_key(|(p, _, _)| std::cmp::Reverse(p.len()));
    for (phrase, name, run) in phrases {
        if let Some(at) = find_phrase(&low, phrase) {
            if agent.is_none() || name != "Task Agent" {
                // A named specialist wins over the "Task Agent"
                // default that "meow"/"mus" carry.
                if agent.is_none() || agent.as_deref() == Some("Task Agent") {
                    agent = Some(name.to_string());
                }
            }
            if handler.is_none() {
                handler = run;
            }
            remove_range(&mut words, &mut low, at, phrase.len());
            break;
        }
    }

    // Task trigger?
    let mut triggered = false;
    let mut trigger_phrases: Vec<&[&str]> = TRIGGER_PHRASES.to_vec();
    trigger_phrases.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for phrase in trigger_phrases {
        if let Some(at) = find_phrase(&low, phrase) {
            triggered = true;
            remove_range(&mut words, &mut low, at, phrase.len());
            break;
        }
    }
    if !triggered && mentioned && low.iter().any(|w| IMPERATIVES.contains(&w.as_str())) {
        triggered = true;
    }

    // Priority.
    let mut priority: Option<Priority> = None;
    for (phrase, prio) in [
        (&["penting", "banget"][..], Priority::High),
        (&["mendesak"][..], Priority::High),
        (&["urgent"][..], Priority::High),
        (&["penting"][..], Priority::High),
        (&["segera"][..], Priority::High),
        (&["nanti", "saja"][..], Priority::Low),
        (&["tidak", "buru-buru"][..], Priority::Low),
        (&["nanti"][..], Priority::Low),
        (&["santai"][..], Priority::Low),
    ] {
        if let Some(at) = find_phrase(&low, phrase) {
            priority = Some(prio);
            remove_range(&mut words, &mut low, at, phrase.len());
            break;
        }
    }

    // Due date.
    let mut due: Option<String> = None;
    for (phrase, days) in [
        (&["hari", "ini"][..], 0u32),
        (&["besok"][..], 1),
        (&["lusa"][..], 2),
        (&["minggu", "depan"][..], 7),
        (&["bulan", "depan"][..], 30),
    ] {
        if let Some(at) = find_phrase(&low, phrase) {
            due = Some(format_date_id(add_days(today, days)));
            remove_range(&mut words, &mut low, at, phrase.len());
            break;
        }
    }
    if due.is_none() {
        // Explicit date: "25 Nov" / "25/11" / "25-11".
        let mut at: Option<(usize, usize, (i32, u32, u32))> = None;
        for (idx, tok) in low.iter().enumerate() {
            if let Some((d, m)) = parse_slash_date(tok) {
                at = Some((idx, 1, (today.0, m, d)));
                break;
            }
            if let Ok(d) = tok.parse::<u32>() {
                if (1..=31).contains(&d) {
                    if let Some(next) = low.get(idx + 1).and_then(|t| month_number(t)) {
                        at = Some((idx, 2, (today.0, next, d)));
                        break;
                    }
                }
            }
        }
        if let Some((idx, len, date)) = at {
            due = Some(format_date_id(date));
            remove_range(&mut words, &mut low, idx, len);
        }
    }

    // Title: what is left, tidied.
    let mut title = words.join(" ");
    title = title
        .trim()
        .trim_start_matches(|c: char| c == ':' || c == ',' || c == '-')
        .trim()
        .to_string();
    while let Some(first) = title.split_whitespace().next() {
        if ["tolong", "dong", "ya", "aja"].contains(&first.to_lowercase().as_str()) {
            title = title[first.len()..].trim_start().to_string();
        } else {
            break;
        }
    }
    while title.ends_with(|c: char| c == '.' || c == '!' || c == '?' || c == ',') {
        title.pop();
        title = title.trim_end().to_string();
    }
    // Collapse inner double spaces left by removals.
    title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !title.is_empty() {
        let mut chars = title.chars();
        let first_up: String = chars.next().unwrap().to_uppercase().collect();
        title = format!("{}{}", first_up, chars.as_str());
    }

    if triggered {
        if title.is_empty()
            || title.chars().count() < 3
            || VAGUE_TITLES.contains(&title.to_lowercase().as_str())
        {
            return ParsedChat {
                kind: ChatIntentKind::Ambiguous,
                title: String::new(),
                agent,
                handler,
                priority,
                due,
                sensitive,
                reason: "perintah task tanpa judul yang jelas".to_string(),
            };
        }
        return ParsedChat {
            kind: ChatIntentKind::CreateTask,
            title,
            agent,
            handler,
            priority,
            due,
            sensitive,
            reason: "pola perintah task".to_string(),
        };
    }

    // Question: ends with "?" or starts with a question word.
    if trimmed.ends_with('?') || (!low.is_empty() && QUESTION_STARTERS.contains(&low[0].as_str())) {
        return ParsedChat {
            kind: ChatIntentKind::Question,
            title: String::new(),
            agent,
            handler,
            priority,
            due,
            sensitive,
            reason: "pertanyaan umum".to_string(),
        };
    }

    ParsedChat {
        kind: ChatIntentKind::Ambiguous,
        title: String::new(),
        agent,
        handler,
        priority,
        due,
        sensitive,
        reason: "pesan tidak dikenali sebagai perintah task".to_string(),
    }
}

/// "25/11", "25-11", "25/11/2026": day + month (+ year ignored,
/// the task due display uses this year).
fn parse_slash_date(token: &str) -> Option<(u32, u32)> {
    let sep = if token.contains('/') {
        '/'
    } else if token.contains('-') {
        '-'
    } else {
        return None;
    };
    let parts: Vec<&str> = token.split(sep).collect();
    if parts.len() < 2 {
        return None;
    }
    let d: u32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    if (1..=31).contains(&d) && (1..=12).contains(&m) {
        Some((d, m))
    } else {
        None
    }
}

/// A Hermes chat answer that maps to a task starts with a line
/// `TASK: <judul>` (the chat system prompt tells Hermes so).
/// Anything else is a plain answer / clarification, never a
/// task. `None` when the first line is not a TASK line.
pub fn parse_hermes_task_answer(text: &str) -> Option<String> {
    let first = text.lines().next()?.trim();
    let rest = first
        .strip_prefix("TASK:")
        .or_else(|| first.strip_prefix("Task:"))?;
    // One line, capped like every other task title: a Hermes
    // answer must not file a newline-stuffed or endless title.
    let title: String = rest
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect();
    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

/// Phase 17: title for a @mus follow-up task from an unclear
/// message. The runner mention (@mus / @meow / @hermes) and
/// bare runner names are stripped, the rest is tidied like a
/// parser title and capped at 120 chars. Empty when nothing is
/// left (a bare "@mus" summons, answered in the Room instead
/// of a junk task on the Board). "@musik" is NOT a mention:
/// only a whole token equal to a runner name matches.
pub fn chat_followup_title(text: &str) -> String {
    let (words, low) = tokenize(text);
    let mut kept: Vec<String> = Vec::new();
    for (word, low_word) in words.iter().zip(low.iter()) {
        let name = low_word.strip_prefix('@').unwrap_or(low_word.as_str());
        if ["mus", "meow", "hermes"].contains(&name) {
            continue;
        }
        kept.push(word.clone());
    }
    let mut title = kept.join(" ");
    title = title
        .trim()
        .trim_start_matches(|c: char| c == ':' || c == ',' || c == '-')
        .trim()
        .to_string();
    while title.ends_with(|c: char| c == '.' || c == '!' || c == '?' || c == ',') {
        title.pop();
        title = title.trim_end().to_string();
    }
    title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(120).collect();
    if title.is_empty() {
        return title;
    }
    let mut chars = title.chars();
    let first_up: String = chars.next().unwrap().to_uppercase().collect();
    format!("{}{}", first_up, chars.as_str())
}

/// Arya, 13 Dec 2026: "bagusnya nerusin apa nih" got a stiff
/// "Maaf, aku belum paham..." template. Asking what to continue
/// is its own intent: the agent reads the room project context
/// and proposes a concrete next step instead of asking Arya to
/// explain again. Specific phrases only, so a real question
/// like "bagusnya pakai Postgres atau MySQL" is not hijacked.
pub fn asks_what_next(text: &str) -> bool {
    let low = text.to_lowercase();
    [
        "nerusin apa",
        "terusin apa",
        "lanjut apa",
        "lanjutnya apa",
        "lanjut ke mana",
        "terus apa",
        // Bare "mending apa" / "kerja apa" / "ngapain" hijack
        // real questions ("mending apa, Postgres atau MySQL?",
        // "kerja apa yang paling berat?", "ngapain pakai itu?"),
        // so only the what-should-we-do forms count.
        "mending apa nih",
        "mending apa ya",
        "mending lanjut apa",
        "mending nerusin apa",
        "mending ngapain",
        "kerja apa nih",
        "kerja apa ya",
        "sekarang kerja apa",
        "habis ini kerja apa",
        "kita ngapain",
        "enaknya ngapain",
        "bagusnya ngapain",
        "sekarang ngapain",
        "habis ini ngapain",
        "mulai dari mana",
        "what next",
        "next apa",
    ]
    .iter()
    .any(|phrase| contains_phrase(&low, phrase))
}

/// Substring match on word boundaries, so "kerja apa ya"
/// does not fire inside "kerja apa yang paling berat".
fn contains_phrase(text: &str, phrase: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = text[from..].find(phrase) {
        let start = from + pos;
        let end = start + phrase.len();
        let before_ok = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = text[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// Short display form of a stored task title, for Room
/// replies and prompt context. A stored title can hold a whole
/// brief (Arya, 13 Dec 2026: the top Todo title carried the
/// full Weblab critique brief with URLs and proof, and
/// `unclear_reply` pasted it whole into the Room). Keep the
/// first sentence, drop URL tokens, collapse whitespace and
/// control chars, cap at 80 chars on a word boundary. Detail
/// stays on the Board card, never in a chat reply.
pub fn short_task_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|w| {
            let low = w.to_lowercase();
            !low.starts_with("http://")
                && !low.starts_with("https://")
                && !low.starts_with("www.")
        })
        .collect();
    let mut text = words.join(" ");
    // First sentence only, when it ends soon enough to be a
    // title. "v0.8" is safe: its dot has no space after it.
    if let Some(end) = text.find(". ") {
        if end <= 80 {
            text.truncate(end);
        }
    }
    let text = text.trim().trim_end_matches(['.', ',', ';', ':']).trim();
    if text.is_empty() {
        return "Untitled task".to_string();
    }
    if text.chars().count() <= 80 {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(80).collect();
    if let Some(space) = cut.rfind(' ') {
        cut.truncate(space);
    }
    format!("{}…", cut.trim_end())
}

/// Arya, 13 Dec 2026: "yang di board itu lo kan ada to do"
/// fell into the unclear template. Asking what is on the
/// Board is its own intent, answered with a short title list.
/// Board plus a question word, or a todo/task list phrase, so
/// "taruh di board dong" is not hijacked. Create-task commands
/// never reach this check (they match earlier).
pub fn asks_board_todos(text: &str) -> bool {
    let low = text.to_lowercase();
    let todo_phrase = [
        "ada to do",
        "ada todo",
        "to do apa",
        "todo apa",
        "todo-nya apa",
        "task apa aja",
        "task apa saja",
        "ada task apa",
        "daftar task",
        "daftar todo",
        "list task",
        "list todo",
        "isi board",
        "board ada apa",
    ]
    .iter()
    .any(|phrase| contains_phrase(&low, phrase));
    if todo_phrase {
        return true;
    }
    contains_phrase(&low, "board")
        && ["ada", "apa", "mana", "lihat", "cek", "todo", "to do"]
            .iter()
            .any(|word| contains_phrase(&low, word))
}

/// What processing one Room message did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatAction {
    /// Agent message, non-Arya sender, or already processed:
    /// nothing was created or replied.
    Ignored,
    /// Task created + queued for a runner + agent reply posted.
    CreatedTask {
        task_id: String,
        queue_id: Option<String>,
        reply_id: String,
    },
    /// Sensitive task: created in Review + Persetujuan Pending,
    /// no queue item, agent reply posted.
    SensitiveTask {
        task_id: String,
        approval_id: String,
        reply_id: String,
    },
    /// A reply was posted, no task (greeting / clarification /
    /// honest "cannot answer directly").
    Replied { reply_id: String },
    /// Parser could not decide and the Hermes executor is
    /// available: the server must interpret it via Hermes
    /// (record is `PendingHermes` until resolved).
    NeedsHermes { message_id: String, text: String },
    /// The message id does not exist.
    NotFound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatProcessOutcome {
    pub message_id: String,
    pub action: ChatAction,
}

impl MemoryStore {
    /// All processed-chat records, in processing order.
    pub fn chat_intents(&self) -> Vec<ChatIntentRecord> {
        self.chat_intents.clone()
    }

    pub fn chat_intent_for(&self, message_id: &str) -> Option<ChatIntentRecord> {
        self.chat_intents
            .iter()
            .find(|r| r.message_id == message_id)
            .cloned()
    }

    fn record_chat_intent(&mut self, record: ChatIntentRecord) {
        self.chat_intents.push(record);
    }

    /// Create the board task + queue item for one parsed chat
    /// message, with the sensitive-action branch (Review +
    /// Persetujuan, no queue item) shared by the Phase 14
    /// CreateTask arm and the Phase 17 @mus follow-up arm, so
    /// the runner resolution stays identical in both. `title`
    /// is the task title: `parsed.title` for a clear command,
    /// the mention-stripped message text for an ambiguous @mus
    /// follow-up. The intent record keeps the parser's
    /// classification (`intent`): an ambiguous @mus message
    /// that becomes a task is recorded as ambiguous/done, not
    /// re-labelled create_task. Returns the action; the caller
    /// wraps it in its outcome.
    #[allow(clippy::too_many_arguments)]
    fn create_chat_task(
        &mut self,
        message_id: &str,
        room_id: &str,
        project_id: &str,
        project_name: &str,
        room_name: &str,
        message_text: &str,
        parsed: &ParsedChat,
        title: &str,
        intent: ChatIntentKind,
        hermes_available: bool,
    ) -> ChatAction {
        let agent_name = parsed
            .agent
            .clone()
            .unwrap_or_else(|| "Task Agent".to_string());
        let task_id = self.add_task(project_id, title);
        let mut description = format!(
            "Dari Room {} ({}): \"{}\"\nDibuat otomatis dari chat oleh mus.",
            room_name, room_id, message_text
        );
        if intent != ChatIntentKind::CreateTask {
            description.push_str(
                "\n(Pesan ambigu/pertanyaan yang di-tag @mus; judul diambil dari teks pesan.)",
            );
        }
        self.update_task(
            &task_id,
            TaskUpdate {
                description: Some(description),
                priority: parsed.priority,
                due: parsed.due.clone(),
                assignee: Some(agent_name.clone()),
                related_room: Some(Some(room_id.to_string())),
                ..Default::default()
            },
        );
        if parsed.sensitive {
            self.move_task(&task_id, TaskStatus::Review);
            let approval_id = format!("ap-chat-{message_id}");
            self.approvals.push(Approval {
                id: approval_id.clone(),
                agent: agent_name.clone(),
                time: "just now".to_string(),
                title: format!("Aksi sensitif: {}", title),
                reason: format!(
                    "Pesan Room {}: \"{}\"\nAksi sensitif butuh persetujuan Arya sebelum dikerjakan.",
                    room_name, message_text
                ),
                risk: RiskLevel::High,
                status: ApprovalStatus::Pending,
                decided: String::new(),
                command: message_text.to_string(),
            });
            let reply = format!(
                "Task \"{}\" ({}) dibuat di Board {} dan masuk Review. Aksinya sensitif, jadi belum kujalankan. Setujui di Persetujuan kalau mau lanjut.",
                title, task_id, project_name
            );
            let reply_id = self.add_message(room_id, "mus", &reply, Some(message_id));
            self.record_chat_intent(ChatIntentRecord {
                message_id: message_id.to_string(),
                room_id: room_id.to_string(),
                intent,
                status: ChatIntentStatus::Done,
                task_id: Some(task_id.clone()),
                queue_id: None,
                reply_message_id: Some(reply_id.clone()),
            });
            return ChatAction::SensitiveTask {
                task_id,
                approval_id,
                reply_id,
            };
        }
        let runner = resolve_chat_runner(parsed.handler, hermes_available);
        self.delegate_task_with_runner(&task_id, &agent_name, runner);
        let queue_id = self
            .queue_items
            .iter()
            .rev()
            .find(|q| q.task_id.as_deref() == Some(task_id.as_str()))
            .map(|q| q.id.clone());
        let sender = chat_reply_sender(runner);
        let mut reply = format!(
            "Task dibuat: \"{}\" ({}) di Board {}. {} yang kerjakan, progresnya muncul di Room ini.",
            title, task_id, project_name, agent_name
        );
        if let Some(due) = &parsed.due {
            reply.push_str(&format!(" Due {}.", due));
        }
        if let Some(prio) = parsed.priority {
            reply.push_str(&format!(" Prioritas {}.", prio.label()));
        }
        let reply_id = self.add_message(room_id, sender, &reply, Some(message_id));
        self.record_chat_intent(ChatIntentRecord {
            message_id: message_id.to_string(),
            room_id: room_id.to_string(),
            intent,
            status: ChatIntentStatus::Done,
            task_id: Some(task_id.clone()),
            queue_id: queue_id.clone(),
            reply_message_id: Some(reply_id.clone()),
        });
        ChatAction::CreatedTask {
            task_id,
            queue_id,
            reply_id,
        }
    }

    /// Open tasks of one project, most relevant first: In
    /// Progress, then Review, then Todo, newest first inside
    /// each status. This is the context a what-next, board, or
    /// unclear reply proposes from, never invented work. Short
    /// title, status, priority only: the description never
    /// enters a Room reply, and a brief-length stored title is
    /// cut by `short_task_title` before it can flood the Room.
    fn open_tasks(&self, project_id: &str) -> Vec<(String, TaskStatus, Priority)> {
        let rank = |status: TaskStatus| match status {
            TaskStatus::InProgress => 0,
            TaskStatus::Review => 1,
            TaskStatus::Todo => 2,
            TaskStatus::Done => 3,
        };
        let mut open: Vec<(usize, String, TaskStatus, Priority)> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.project_id == project_id && t.status != TaskStatus::Done)
            .map(|(i, t)| (i, short_task_title(&t.title), t.status, t.priority))
            .collect();
        open.sort_by(|a, b| rank(a.2).cmp(&rank(b.2)).then(b.0.cmp(&a.0)));
        open.into_iter()
            .map(|(_, title, status, priority)| (title, status, priority))
            .collect()
    }

    /// Short Board list for "yang di board itu lo kan ada to
    /// do": titles only, with status and priority, top five.
    /// No description, no URL, no proof dump. Detail only when
    /// Arya asks for it explicitly, and then from the card.
    fn board_todos_reply(&self, project_id: &str, project_name: &str) -> String {
        let open = self.open_tasks(project_id);
        if open.is_empty() {
            return format!(
                "Board {project_name} kosong, belum ada todo yang belum beres."
            );
        }
        let mut reply = format!("Ada. Yang belum beres di Board {project_name}:");
        for (title, status, priority) in open.iter().take(5) {
            reply.push_str(&format!(
                "\n- {title} ({}, prioritas {})",
                status.label(),
                priority.label()
            ));
        }
        if open.len() > 5 {
            reply.push_str(&format!("\n+{} lagi di Board.", open.len() - 5));
        }
        reply
    }

    /// Concrete continuation proposal for "bagusnya nerusin
    /// apa nih": name the open work, offer the alternative,
    /// keep it to two short sentences. Empty context offers
    /// three short starting points instead.
    fn what_next_reply(&self, project_id: &str, project_name: &str) -> String {
        let open = self.open_tasks(project_id);
        let state = |status: TaskStatus| match status {
            TaskStatus::InProgress => "lagi jalan",
            TaskStatus::Review => "tinggal review",
            _ => "masih antre",
        };
        match open.as_slice() {
            [] => format!(
                "Di {project_name} belum ada task jalan. Mulai dari mana: bikin task baru, rapikan Board, atau cek dokumen terakhir?"
            ),
            [(title, _, _)] => format!(
                "Nerusin \"{title}\" aja, itu satu-satunya yang belum beres di {project_name}. Gas kubuatkan task lanjutannya?"
            ),
            [(first, first_status, _), (second, second_status, _), ..] => format!(
                "Nerusin \"{first}\" aja, itu {}. Alternatifnya \"{second}\" yang {}. Mau yang mana?",
                state(*first_status),
                state(*second_status)
            ),
        }
    }

    /// Unclear message reply: short, no apology opener, no
    /// generic example. Points at the real open work when
    /// there is any, else offers short choices.
    fn unclear_reply(&self, project_id: &str, question: bool) -> String {
        let open = self.open_tasks(project_id);
        match (question, open.first()) {
            (true, Some((title, _, _))) => format!(
                "Itu belum bisa kujawab langsung dari Room. Kubuatkan task buat dicek, atau bahas \"{title}\" dulu?"
            ),
            (true, None) => {
                "Itu belum bisa kujawab langsung dari Room. Kubuatkan task buat dicek?".to_string()
            }
            (false, Some((title, _, _))) => {
                format!("Belum nangkep. Ini soal \"{title}\", atau hal baru?")
            }
            (false, None) => {
                "Belum nangkep. Mau bikin task, nanya status, atau lanjutin yang terakhir?"
                    .to_string()
            }
        }
    }

    /// Process one Room message, at most once. Called by the
    /// server chat watcher (`watch_chat`); the browser never
    /// calls this directly. `today` is the civil date for due
    /// resolution; `hermes_available` is true only when the
    /// Hermes executor is configured AND switched on.
    pub fn process_chat_message(
        &mut self,
        message_id: &str,
        today: (i32, u32, u32),
        hermes_available: bool,
    ) -> ChatProcessOutcome {
        let outcome = |action: ChatAction| ChatProcessOutcome {
            message_id: message_id.to_string(),
            action,
        };
        if self.chat_intent_for(message_id).is_some() {
            return outcome(ChatAction::Ignored);
        }
        let Some(message) = self.messages.iter().find(|m| m.id == message_id).cloned() else {
            return outcome(ChatAction::NotFound);
        };
        let room_id = message.room_id.clone();
        // Trigger rule: only Arya's own human messages. Agent
        // messages (is_agent, mus/Meow, or any specialist agent)
        // and Telegram-originated senders never trigger.
        if message.is_agent || message.sender != "Arya" {
            self.record_chat_intent(ChatIntentRecord {
                message_id: message_id.to_string(),
                room_id,
                intent: ChatIntentKind::Ignored,
                status: ChatIntentStatus::Ignored,
                task_id: None,
                queue_id: None,
                reply_message_id: None,
            });
            return outcome(ChatAction::Ignored);
        }
        let parsed = parse_chat_message(&message.text, today);
        let room_name = self
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| room_id.clone());
        let project_id = self
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .map(|r| r.project_id.clone())
            .unwrap_or_default();
        let project_name = self
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| project_id.clone());
        match parsed.kind {
            ChatIntentKind::CreateTask => {
                let title = parsed.title.clone();
                let action = self.create_chat_task(
                    message_id,
                    &room_id,
                    &project_id,
                    &project_name,
                    &room_name,
                    &message.text,
                    &parsed,
                    &title,
                    ChatIntentKind::CreateTask,
                    hermes_available,
                );
                outcome(action)
            }
            ChatIntentKind::Greeting => {
                let reply = "Hai Arya. Mau kerjakan apa?".to_string();
                let reply_id = self.add_message(&room_id, "mus", &reply, Some(message_id));
                self.record_chat_intent(ChatIntentRecord {
                    message_id: message_id.to_string(),
                    room_id,
                    intent: ChatIntentKind::Greeting,
                    status: ChatIntentStatus::Answered,
                    task_id: None,
                    queue_id: None,
                    reply_message_id: Some(reply_id.clone()),
                });
                outcome(ChatAction::Replied { reply_id })
            }
            ChatIntentKind::Question | ChatIntentKind::Ambiguous => {
                // "Yang di board itu lo kan ada to do": list the
                // open titles short, never dump a task brief
                // into the Room. Runs before the @mus task path
                // and Hermes, same as what-next below.
                if asks_board_todos(&message.text) && !parsed.sensitive {
                    let reply = self.board_todos_reply(&project_id, &project_name);
                    let sender = if parsed.handler == Some(RunnerId::Hermes) {
                        "Meow"
                    } else {
                        "mus"
                    };
                    let reply_id =
                        self.add_message(&room_id, sender, &reply, Some(message_id));
                    self.record_chat_intent(ChatIntentRecord {
                        message_id: message_id.to_string(),
                        room_id,
                        intent: parsed.kind,
                        status: ChatIntentStatus::Answered,
                        task_id: None,
                        queue_id: None,
                        reply_message_id: Some(reply_id.clone()),
                    });
                    return outcome(ChatAction::Replied { reply_id });
                }
                // "Bagusnya nerusin apa nih": propose from the
                // project context, never ask Arya to explain
                // again and never file a junk task for it. Runs
                // before the @mus task path and Hermes, so every
                // handler gets the same concrete answer.
                if asks_what_next(&message.text) && !parsed.sensitive {
                    let reply = self.what_next_reply(&project_id, &project_name);
                    let sender = if parsed.handler == Some(RunnerId::Hermes) {
                        "Meow"
                    } else {
                        "mus"
                    };
                    let reply_id =
                        self.add_message(&room_id, sender, &reply, Some(message_id));
                    self.record_chat_intent(ChatIntentRecord {
                        message_id: message_id.to_string(),
                        room_id,
                        intent: parsed.kind,
                        status: ChatIntentStatus::Answered,
                        task_id: None,
                        queue_id: None,
                        reply_message_id: Some(reply_id.clone()),
                    });
                    return outcome(ChatAction::Replied { reply_id });
                }
                // Phase 17: a message that names mus goes to mus,
                // even when it is not a clear task command. The
                // old path sent every unclear message to Hermes
                // whenever its executor was on, so "@mus woi mus"
                // was answered by Meow and mus never got a turn.
                // @meow / @hermes keep the Hermes path below;
                // without a mention nothing changes.
                if parsed.handler == Some(RunnerId::Mus) {
                    let followup = chat_followup_title(&message.text);
                    if followup.is_empty() {
                        // Bare summons ("@mus" alone): acknowledge
                        // as mus in the Room, no junk task on the
                        // Board.
                        let reply = "Hai Arya, aku di sini. Mau kerjakan apa?".to_string();
                        let reply_id = self.add_message(&room_id, "mus", &reply, Some(message_id));
                        self.record_chat_intent(ChatIntentRecord {
                            message_id: message_id.to_string(),
                            room_id,
                            intent: parsed.kind,
                            status: ChatIntentStatus::Answered,
                            task_id: None,
                            queue_id: None,
                            reply_message_id: Some(reply_id.clone()),
                        });
                        return outcome(ChatAction::Replied { reply_id });
                    }
                    let action = self.create_chat_task(
                        message_id,
                        &room_id,
                        &project_id,
                        &project_name,
                        &room_name,
                        &message.text,
                        &parsed,
                        &followup,
                        parsed.kind,
                        hermes_available,
                    );
                    return outcome(action);
                }
                if hermes_available {
                    self.record_chat_intent(ChatIntentRecord {
                        message_id: message_id.to_string(),
                        room_id,
                        intent: parsed.kind,
                        status: ChatIntentStatus::PendingHermes,
                        task_id: None,
                        queue_id: None,
                        reply_message_id: None,
                    });
                    return outcome(ChatAction::NeedsHermes {
                        message_id: message_id.to_string(),
                        text: message.text.clone(),
                    });
                }
                let reply = self.unclear_reply(
                    &project_id,
                    parsed.kind == ChatIntentKind::Question,
                );
                let reply_id = self.add_message(&room_id, "mus", &reply, Some(message_id));
                self.record_chat_intent(ChatIntentRecord {
                    message_id: message_id.to_string(),
                    room_id,
                    intent: parsed.kind,
                    status: ChatIntentStatus::Answered,
                    task_id: None,
                    queue_id: None,
                    reply_message_id: Some(reply_id.clone()),
                });
                outcome(ChatAction::Replied { reply_id })
            }
            ChatIntentKind::Ignored => outcome(ChatAction::Ignored),
        }
    }

    /// Resolve a `PendingHermes` intent with Hermes's answer:
    /// post the answer as a Meow (or mus fallback) reply and mark
    /// the record Answered. Returns the reply id, or `None` when
    /// the message has no pending Hermes intent.
    pub fn resolve_chat_with_hermes(
        &mut self,
        message_id: &str,
        reply_text: &str,
        sender: &str,
    ) -> Option<String> {
        let idx = self.chat_intents.iter().position(|r| {
            r.message_id == message_id && r.status == ChatIntentStatus::PendingHermes
        })?;
        let room_id = self.chat_intents[idx].room_id.clone();
        let reply_id = self.add_message(&room_id, sender, reply_text, Some(message_id));
        self.chat_intents[idx].status = ChatIntentStatus::Answered;
        self.chat_intents[idx].reply_message_id = Some(reply_id.clone());
        Some(reply_id)
    }

    /// Hermes answered a pending message with `TASK: <judul>`:
    /// create that task (runner Hermes, agent Task Agent) and
    /// post a Meow reply naming it. Returns
    /// (task id, queue id, reply id), or `None` when the message
    /// has no pending Hermes intent.
    pub fn apply_hermes_task(
        &mut self,
        message_id: &str,
        title: &str,
        today: (i32, u32, u32),
    ) -> Option<(String, Option<String>, String)> {
        let _ = today;
        let idx = self.chat_intents.iter().position(|r| {
            r.message_id == message_id && r.status == ChatIntentStatus::PendingHermes
        })?;
        let room_id = self.chat_intents[idx].room_id.clone();
        let project_id = self
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .map(|r| r.project_id.clone())
            .unwrap_or_default();
        let project_name = self
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| project_id.clone());
        let title = title.trim().to_string();
        if title.is_empty() {
            return None;
        }
        let task_id = self.add_task(&project_id, &title);
        self.update_task(
            &task_id,
            TaskUpdate {
                description: Some(format!(
                    "Dari Room ({}), ditafsirkan Hermes dari pesan chat.",
                    room_id
                )),
                assignee: Some("Task Agent".to_string()),
                related_room: Some(Some(room_id.clone())),
                ..Default::default()
            },
        );
        self.delegate_task_with_runner(&task_id, "Task Agent", Some(RunnerId::Hermes));
        let queue_id = self
            .queue_items
            .iter()
            .rev()
            .find(|q| q.task_id.as_deref() == Some(task_id.as_str()))
            .map(|q| q.id.clone());
        let reply = format!(
            "Task dibuat: \"{}\" ({}) di Board {}. Task Agent yang kerjakan, progresnya muncul di Room ini.",
            title, task_id, project_name
        );
        let reply_id = self.add_message(&room_id, "Meow", &reply, Some(message_id));
        self.chat_intents[idx].status = ChatIntentStatus::Done;
        self.chat_intents[idx].task_id = Some(task_id.clone());
        self.chat_intents[idx].queue_id = queue_id.clone();
        self.chat_intents[idx].reply_message_id = Some(reply_id.clone());
        Some((task_id, queue_id, reply_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkspaceStore;

    const TODAY: (i32, u32, u32) = (2026, 11, 24);

    fn parsed(text: &str) -> ParsedChat {
        parse_chat_message(text, TODAY)
    }

    #[test]
    fn today_from_unix_known_date() {
        // 2026-11-24 00:00:00 UTC.
        assert_eq!(today_from_unix(1_795_478_400), (2026, 11, 24));
        assert_eq!(today_from_unix(0), (1970, 1, 1));
    }

    #[test]
    fn add_days_crosses_month() {
        assert_eq!(add_days((2026, 11, 30), 1), (2026, 12, 1));
        assert_eq!(add_days((2026, 11, 24), 7), (2026, 12, 1));
        assert_eq!(format_date_id((2026, 12, 1)), "1 Des 2026");
    }

    #[test]
    fn parse_create_task_with_due_tomorrow() {
        let p = parsed("buatkan task perbaiki landing Kirana besok");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Perbaiki landing Kirana");
        assert_eq!(p.due.as_deref(), Some("25 Nov 2026"));
        assert_eq!(p.agent, None);
        assert!(!p.sensitive);
    }

    #[test]
    fn parse_create_task_explicit_date_and_priority() {
        let p = parsed("buatkan task rilis v2 tanggal 25 Nov, ini penting");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Rilis v2 tanggal ini");
        assert_eq!(p.due.as_deref(), Some("25 Nov 2026"));
        assert_eq!(p.priority, Some(Priority::High));
    }

    #[test]
    fn parse_create_task_slash_date() {
        let p = parsed("tambah task audit 30/11");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Audit");
        assert_eq!(p.due.as_deref(), Some("30 Nov 2026"));
    }

    #[test]
    fn parse_create_task_low_priority_next_week() {
        let p = parsed("buatkan tugas rapikan arsip nanti saja, minggu depan");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Rapikan arsip");
        assert_eq!(p.priority, Some(Priority::Low));
        assert_eq!(p.due.as_deref(), Some("1 Des 2026"));
    }

    #[test]
    fn parse_mention_agent_as_assignee() {
        let p = parsed("@Code Agent buatkan task perbaiki bug login");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Perbaiki bug login");
        assert_eq!(p.agent.as_deref(), Some("Code Agent"));
        let p = parsed("buatkan task riset kompetitor, @Research Agent");
        assert_eq!(p.agent.as_deref(), Some("Research Agent"));
    }

    #[test]
    fn parse_mention_agent_imperative_without_buatkan() {
        let p = parsed("@Code Agent perbaiki bug login");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Perbaiki bug login");
        assert_eq!(p.agent.as_deref(), Some("Code Agent"));
    }

    #[test]
    fn parse_mention_mus_and_meow_set_handler() {
        let p = parsed("@mus buatkan task cek antrean");
        assert_eq!(p.handler, Some(RunnerId::Mus));
        let p = parsed("@Meow buatkan task ringkas inbox");
        assert_eq!(p.handler, Some(RunnerId::Hermes));
        assert_eq!(p.agent.as_deref(), Some("Task Agent"));
    }

    // Phase 17: mention routing. First mention wins between
    // the two runners; a lookalike handle is not a mention.
    #[test]
    fn parse_mention_routing_first_mention_wins() {
        let p = parsed("@mus @meow lanjut kerja");
        assert_eq!(p.handler, Some(RunnerId::Mus));
        let p = parsed("@meow @mus lanjut kerja");
        assert_eq!(p.handler, Some(RunnerId::Hermes));
        let p = parsed("@hermes lanjut kerja");
        assert_eq!(p.handler, Some(RunnerId::Hermes));
        let p = parsed("@MUS lanjut kerja");
        assert_eq!(p.handler, Some(RunnerId::Mus));
    }

    #[test]
    fn parse_mention_musik_is_not_mus() {
        // Word boundary: only a whole token equal to a runner
        // name matches. The imperative still triggers a normal
        // unrouted task.
        let p = parsed("@musik perbaiki bug login");
        assert_eq!(p.handler, None);
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert_eq!(p.title, "Perbaiki bug login");
        let p = parsed("@musik lanjut kerja");
        assert_eq!(p.handler, None);
        assert_eq!(p.kind, ChatIntentKind::Ambiguous);
    }

    #[test]
    fn parse_mention_mus_ambiguous_and_question_keep_handler() {
        // The live 25 Nov case: "@mus woi mus" is ambiguous
        // but names mus, and must not be handed to Hermes.
        let p = parsed("@mus woi mus");
        assert_eq!(p.kind, ChatIntentKind::Ambiguous);
        assert_eq!(p.handler, Some(RunnerId::Mus));
        let p = parsed("@mus apa itu Paws?");
        assert_eq!(p.kind, ChatIntentKind::Question);
        assert_eq!(p.handler, Some(RunnerId::Mus));
        let p = parsed("@meow lanjut kerja");
        assert_eq!(p.kind, ChatIntentKind::Ambiguous);
        assert_eq!(p.handler, Some(RunnerId::Hermes));
    }

    #[test]
    fn parse_mention_specialist_overrides_task_agent_default() {
        // "@mus @Code Agent ...": mus routes the runner, the
        // specialist is the assignee (same rule as bare names).
        let p = parsed("@mus @Code Agent perbaiki bug login");
        assert_eq!(p.handler, Some(RunnerId::Mus));
        assert_eq!(p.agent.as_deref(), Some("Code Agent"));
        // First specialist still wins between two specialists.
        let p = parsed("@Code Agent @Research Agent buatkan task riset");
        assert_eq!(p.agent.as_deref(), Some("Code Agent"));
    }

    #[test]
    fn chat_followup_title_strips_runner_mentions() {
        assert_eq!(chat_followup_title("@mus woi mus"), "Woi");
        assert_eq!(
            chat_followup_title("@mus lanjut kerjain fitur interviewnya"),
            "Lanjut kerjain fitur interviewnya"
        );
        assert_eq!(chat_followup_title("@mus apa itu Paws?"), "Apa itu Paws");
        assert_eq!(chat_followup_title("@mus"), "");
        assert_eq!(
            chat_followup_title("@mus, tolong cek antrean."),
            "Tolong cek antrean"
        );
        // A specialist mention is kept in the follow-up title;
        // only runner mentions are stripped.
        assert_eq!(
            chat_followup_title("@mus tanya @Code Agent soal bug"),
            "Tanya @Code Agent soal bug"
        );
    }

    #[test]
    fn parse_ambiguous_vague_title() {
        let p = parsed("buatkan yang itu dong");
        assert_eq!(p.kind, ChatIntentKind::Ambiguous);
        assert!(p.title.is_empty());
        let p = parsed("buatkan task");
        assert_eq!(p.kind, ChatIntentKind::Ambiguous);
    }

    #[test]
    fn parse_greeting_variants() {
        for text in ["hai", "Halo", "hai mus", "selamat pagi"] {
            assert_eq!(parsed(text).kind, ChatIntentKind::Greeting, "{text}");
        }
        // "hai" plus a task still becomes a task.
        assert_eq!(
            parsed("hai, buatkan task cek email").kind,
            ChatIntentKind::CreateTask
        );
    }

    #[test]
    fn parse_question() {
        assert_eq!(
            parsed("kapan deadline Kirana?").kind,
            ChatIntentKind::Question
        );
        assert_eq!(parsed("apa itu Paws?").kind, ChatIntentKind::Question);
        assert_eq!(
            parsed("ini kenapa gagal terus").kind,
            ChatIntentKind::Ambiguous
        );
    }

    #[test]
    fn parse_sensitive_action() {
        let p = parsed("buatkan task kirim email ke klien besok");
        assert_eq!(p.kind, ChatIntentKind::CreateTask);
        assert!(p.sensitive);
        assert_eq!(p.title, "Kirim email ke klien");
    }

    #[test]
    fn parse_bare_imperative_without_mention_is_ambiguous() {
        // No trigger, no @mention: never guess it is a task.
        assert_eq!(
            parsed("perbaiki landing Kirana").kind,
            ChatIntentKind::Ambiguous
        );
    }

    #[test]
    fn parse_hermes_task_answer_cases() {
        assert_eq!(
            parse_hermes_task_answer("TASK: Perbaiki landing Kirana\nDetail..."),
            Some("Perbaiki landing Kirana".to_string())
        );
        assert_eq!(parse_hermes_task_answer("TASK:   "), None);
        assert_eq!(parse_hermes_task_answer("Maksudmu task yang mana?"), None);
        let long = format!("TASK: {}\r\nDetail", "a".repeat(200));
        assert_eq!(parse_hermes_task_answer(&long).unwrap().chars().count(), 120);
    }

    #[test]
    fn resolve_chat_runner_routing() {
        assert_eq!(resolve_chat_runner(None, true), Some(RunnerId::Hermes));
        assert_eq!(resolve_chat_runner(None, false), None);
        assert_eq!(
            resolve_chat_runner(Some(RunnerId::Mus), true),
            Some(RunnerId::Mus)
        );
        assert_eq!(
            resolve_chat_runner(Some(RunnerId::Hermes), false),
            Some(RunnerId::Hermes)
        );
    }

    fn store_with_room() -> (MemoryStore, String, String) {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Kirana");
        let rid = store.add_room(&pid, "umum");
        (store, pid, rid)
    }

    #[test]
    fn process_creates_task_queue_and_reply() {
        let (mut store, pid, rid) = store_with_room();
        let mid = store.add_message(
            &rid,
            "Arya",
            "buatkan task perbaiki landing Kirana besok",
            None,
        );
        let out = store.process_chat_message(&mid, TODAY, false);
        let (task_id, queue_id, reply_id) = match out.action {
            ChatAction::CreatedTask {
                task_id,
                queue_id,
                reply_id,
            } => (task_id, queue_id, reply_id),
            other => panic!("unexpected {other:?}"),
        };
        let task = store.task(&task_id).expect("task");
        assert_eq!(task.title, "Perbaiki landing Kirana");
        assert_eq!(task.project_id, pid);
        assert_eq!(task.due, "25 Nov 2026");
        assert_eq!(task.assignee, "Task Agent");
        assert_eq!(task.related_room.as_deref(), Some(rid.as_str()));
        let q = store
            .queue_items()
            .into_iter()
            .find(|q| q.id == *queue_id.as_ref().expect("queue"))
            .expect("queue item");
        assert_eq!(q.task_id.as_deref(), Some(task_id.as_str()));
        assert_eq!(q.runner, None);
        let reply = store.message(&reply_id).expect("reply");
        assert_eq!(reply.sender, "mus");
        assert!(reply.is_agent);
        assert!(reply.text.contains("Perbaiki landing Kirana"));
        assert!(reply.text.contains(&task_id));
        assert_eq!(reply.reply_to.as_deref(), Some(mid.as_str()));
        let record = store.chat_intent_for(&mid).expect("record");
        assert_eq!(record.intent, ChatIntentKind::CreateTask);
        assert_eq!(record.status, ChatIntentStatus::Done);
        assert_eq!(record.task_id.as_deref(), Some(task_id.as_str()));
    }

    #[test]
    fn process_hermes_available_routes_to_hermes() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "buatkan task riset kompetitor", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::CreatedTask { task_id, .. } => {
                let q = store
                    .queue_items()
                    .into_iter()
                    .find(|q| q.task_id.as_deref() == Some(task_id.as_str()))
                    .expect("queue");
                assert_eq!(q.runner, Some(RunnerId::Hermes));
                let reply = store
                    .messages_for_room(&rid)
                    .into_iter()
                    .find(|m| m.is_agent)
                    .expect("reply");
                assert_eq!(reply.sender, "Meow");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    // Phase 17: an ambiguous / question message that names
    // mus becomes a task queued for mus, even when Hermes is
    // available. It must NOT come back as NeedsHermes (the old
    // path answered it as Meow).
    #[test]
    fn process_ambiguous_mus_mention_queues_for_mus() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "@mus woi mus", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::CreatedTask {
                task_id,
                queue_id,
                reply_id,
            } => {
                let task = store.task(&task_id).unwrap();
                assert_eq!(task.title, "Woi");
                let q = store
                    .queue_items()
                    .into_iter()
                    .find(|q| q.id == *queue_id.as_ref().expect("queue"))
                    .expect("queue item");
                assert_eq!(q.runner, Some(RunnerId::Mus));
                let reply = store.message(&reply_id).unwrap();
                assert_eq!(reply.sender, "mus");
                let record = store.chat_intent_for(&mid).unwrap();
                assert_eq!(record.intent, ChatIntentKind::Ambiguous);
                assert_eq!(record.status, ChatIntentStatus::Done);
                assert_eq!(record.task_id.as_deref(), Some(task_id.as_str()));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_question_mus_mention_queues_for_mus() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "@mus apa itu Paws?", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::CreatedTask {
                task_id, queue_id, ..
            } => {
                assert_eq!(store.task(&task_id).unwrap().title, "Apa itu Paws");
                let q = store
                    .queue_items()
                    .into_iter()
                    .find(|q| q.id == *queue_id.as_ref().expect("queue"))
                    .expect("queue item");
                assert_eq!(q.runner, Some(RunnerId::Mus));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_bare_mus_summons_acknowledges_without_task() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "@mus", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::Replied { reply_id } => {
                assert!(store.tasks().is_empty());
                assert_eq!(store.message(&reply_id).unwrap().sender, "mus");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_ambiguous_meow_mention_still_goes_to_hermes() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "@meow lanjut kerja", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        assert!(matches!(out.action, ChatAction::NeedsHermes { .. }));
        assert!(store.tasks().is_empty());
        let record = store.chat_intent_for(&mid).unwrap();
        assert_eq!(record.status, ChatIntentStatus::PendingHermes);
    }

    #[test]
    fn process_ambiguous_without_mention_unchanged() {
        // No mention: the old behaviour (Hermes when available,
        // mus clarification otherwise) is untouched.
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "oke lanjut kerja", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        assert!(matches!(out.action, ChatAction::NeedsHermes { .. }));
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "oke lanjut kerja", None);
        let out = store.process_chat_message(&mid, TODAY, false);
        assert!(matches!(out.action, ChatAction::Replied { .. }));
        assert!(store.tasks().is_empty());
    }

    // Arya, 13 Dec 2026, exact example: "bagusnya nerusin apa
    // nih" must propose from the room project context, short
    // and casual. No apology opener, no generic example, no
    // junk task, even when Hermes is available.
    #[test]
    fn process_what_next_proposes_from_context() {
        let (mut store, pid, rid) = store_with_room();
        let running = store.add_task(&pid, "Perbaiki landing Kirana");
        store.move_task(&running, TaskStatus::InProgress);
        store.add_task(&pid, "Tulis soal tryout CPNS");
        let before = store.tasks().len();
        let mid = store.add_message(&rid, "Arya", "bagusnya nerusin apa nih", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::Replied { reply_id } => {
                assert_eq!(store.tasks().len(), before);
                let reply = store.message(&reply_id).unwrap();
                assert_eq!(reply.sender, "mus");
                assert!(reply.text.contains("Perbaiki landing Kirana"), "{}", reply.text);
                assert!(reply.text.contains("Tulis soal tryout CPNS"), "{}", reply.text);
                assert!(!reply.text.starts_with("Maaf"), "{}", reply.text);
                assert!(!reply.text.contains("Bisa dijelaskan"), "{}", reply.text);
                assert!(reply.text.chars().count() < 180, "{}", reply.text);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_what_next_empty_context_offers_choices() {
        let (mut store, _pid, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "bagusnya nerusin apa nih", None);
        let out = store.process_chat_message(&mid, TODAY, false);
        match out.action {
            ChatAction::Replied { reply_id } => {
                let reply = store.message(&reply_id).unwrap();
                assert!(reply.text.contains("bikin task baru"), "{}", reply.text);
                assert!(reply.text.contains("rapikan Board"), "{}", reply.text);
                assert!(reply.text.contains("cek dokumen terakhir"), "{}", reply.text);
                assert!(!reply.text.starts_with("Maaf"), "{}", reply.text);
            }
            other => panic!("unexpected {other:?}"),
        }
        // A real either-or question is not hijacked.
        assert!(!asks_what_next("bagusnya pakai Postgres atau MySQL?"));
        assert!(asks_what_next("bagusnya nerusin apa nih"));
        // Real questions with the same words are not hijacked.
        assert!(!asks_what_next("mending apa, Postgres atau MySQL?"));
        assert!(!asks_what_next("kerja apa yang paling berat minggu ini?"));
        assert!(!asks_what_next("ngapain pakai Postgres segala?"));
        assert!(!asks_what_next("dia lagi ngapain di kantor?"));
        // The what-should-we-do forms still count.
        assert!(asks_what_next("mending apa nih"));
        assert!(asks_what_next("sekarang kerja apa"));
        assert!(asks_what_next("kita ngapain habis ini"));
    }

    // Arya, 13 Dec 2026, exact example: "yang di board itu lo
    // kan ada to do" got a wall of text. The top Todo title
    // held the whole brief (URLs, proof, shortcomings) and
    // unclear_reply pasted it whole. Now: short title list,
    // no description, no URL, even with Hermes available.
    #[test]
    fn process_board_todos_lists_short_titles_only() {
        let (mut store, pid, rid) = store_with_room();
        let brief = "Kritik Weblab v0.8 dari sudut implementasi, tanpa pujian umum. \
            Weblab adalah skill pack buat AI agent: prompt in, design out. \
            Proof: landing Las Jaya Steel (live https://urdemonlord.github.io/las-jaya-steel/). \
            Kekurangan yang sudah diakui: gate ngukur kepatuhan bukan selera.";
        let task_id = store.add_task(&pid, brief);
        store.update_task(
            &task_id,
            TaskUpdate {
                description: Some(
                    "Deskripsi rahasia panjang https://contoh.invalid/deskripsi".to_string(),
                ),
                priority: Some(Priority::High),
                ..Default::default()
            },
        );
        store.add_task(&pid, "Rapikan Board Kirana");
        let before = store.tasks().len();
        let mid = store.add_message(&rid, "Arya", "yang di board itu lo kan ada to do", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::Replied { reply_id } => {
                assert_eq!(store.tasks().len(), before);
                let reply = store.message(&reply_id).unwrap();
                assert_eq!(reply.sender, "mus");
                assert!(
                    reply.text.contains(
                        "Kritik Weblab v0.8 dari sudut implementasi, tanpa pujian umum"
                    ),
                    "{}",
                    reply.text
                );
                assert!(reply.text.contains("Rapikan Board Kirana"), "{}", reply.text);
                assert!(reply.text.contains("prioritas High"), "{}", reply.text);
                assert!(!reply.text.contains("https://"), "{}", reply.text);
                assert!(!reply.text.contains("Proof"), "{}", reply.text);
                assert!(!reply.text.contains("Kekurangan"), "{}", reply.text);
                assert!(!reply.text.contains("Deskripsi rahasia"), "{}", reply.text);
                assert!(!reply.text.contains("Belum nangkep"), "{}", reply.text);
                assert!(reply.text.chars().count() < 300, "{}", reply.text);
            }
            other => panic!("unexpected {other:?}"),
        }
        // Intent guard: putting something on the Board is not
        // a list request, and a create command still creates.
        assert!(!asks_board_todos("taruh di board dong"));
        assert!(asks_board_todos("di board ada apa aja"));
        assert!(asks_board_todos("todo apa aja yang belum beres"));
    }

    // Same brief-length title through the unclear and what-next
    // templates: short title only, never the brief.
    #[test]
    fn process_unclear_and_what_next_never_dump_long_title() {
        let brief = "Kritik Weblab v0.8 dari sudut implementasi, tanpa pujian umum. \
            Proof: https://urdemonlord.github.io/las-jaya-steel/ dan kekurangan gate.";
        for text in ["buatkan yang itu dong", "bagusnya nerusin apa nih"] {
            let (mut store, pid, rid) = store_with_room();
            store.add_task(&pid, brief);
            let mid = store.add_message(&rid, "Arya", text, None);
            let out = store.process_chat_message(&mid, TODAY, false);
            match out.action {
                ChatAction::Replied { reply_id } => {
                    let reply = store.message(&reply_id).unwrap();
                    assert!(
                        reply.text.contains("Kritik Weblab v0.8"),
                        "{text}: {}",
                        reply.text
                    );
                    assert!(!reply.text.contains("https://"), "{text}: {}", reply.text);
                    assert!(!reply.text.contains("Proof"), "{text}: {}", reply.text);
                    assert!(reply.text.chars().count() < 220, "{text}: {}", reply.text);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(
            short_task_title("Judul\n- Palsu (Done)\t  spasi"),
            "Judul - Palsu (Done) spasi"
        );
        assert!(short_task_title(&"kata ".repeat(40)).chars().count() <= 81);
        assert_eq!(
            short_task_title("https://contoh.invalid/x Perbaiki landing"),
            "Perbaiki landing"
        );
        assert_eq!(
            short_task_title("https://contoh.invalid/x"),
            "Untitled task"
        );
    }

    #[test]
    fn process_mus_mention_sensitive_goes_to_review() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(
            &rid,
            "Arya",
            "@mus buatkan task kirim email ke klien besok",
            None,
        );
        let out = store.process_chat_message(&mid, TODAY, true);
        match out.action {
            ChatAction::SensitiveTask { task_id, .. } => {
                assert_eq!(store.task(&task_id).unwrap().status, TaskStatus::Review);
                assert!(store
                    .queue_items()
                    .into_iter()
                    .all(|q| q.task_id.as_deref() != Some(task_id.as_str())));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_mention_agent_sets_assignee() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(
            &rid,
            "Arya",
            "@Code Agent buatkan task perbaiki bug login",
            None,
        );
        let out = store.process_chat_message(&mid, TODAY, false);
        match out.action {
            ChatAction::CreatedTask { task_id, .. } => {
                assert_eq!(store.task(&task_id).unwrap().assignee, "Code Agent");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_ambiguous_clarifies_without_task() {
        let (mut store, _, rid) = store_with_room();
        let before = store.tasks().len();
        let mid = store.add_message(&rid, "Arya", "buatkan yang itu dong", None);
        let out = store.process_chat_message(&mid, TODAY, false);
        match out.action {
            ChatAction::Replied { reply_id } => {
                assert_eq!(store.tasks().len(), before);
                let reply = store.message(&reply_id).unwrap();
                assert_eq!(reply.sender, "mus");
                assert!(reply.text.contains("Belum nangkep"));
                assert!(!reply.text.starts_with("Maaf"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let record = store.chat_intent_for(&mid).unwrap();
        assert_eq!(record.intent, ChatIntentKind::Ambiguous);
        assert_eq!(record.status, ChatIntentStatus::Answered);
    }

    #[test]
    fn process_greeting_replies_without_task() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "hai", None);
        let out = store.process_chat_message(&mid, TODAY, false);
        match out.action {
            ChatAction::Replied { reply_id } => {
                assert!(store.tasks().is_empty());
                let reply = store.message(&reply_id).unwrap();
                assert!(reply.text.starts_with("Hai Arya"));
                assert!(reply.text.contains("Mau kerjakan apa?"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn process_agent_message_never_triggers() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "mus", "buatkan task palsu dari agent", None);
        let out = store.process_chat_message(&mid, TODAY, false);
        assert_eq!(out.action, ChatAction::Ignored);
        assert!(store.tasks().is_empty());
        assert_eq!(store.messages_for_room(&rid).len(), 1);
        let record = store.chat_intent_for(&mid).unwrap();
        assert_eq!(record.status, ChatIntentStatus::Ignored);
        // A Telegram-originated sender is not Arya either.
        let mid2 = store.add_message(&rid, "haryaafendi (Telegram)", "buatkan task palsu", None);
        let out2 = store.process_chat_message(&mid2, TODAY, false);
        assert_eq!(out2.action, ChatAction::Ignored);
        assert!(store.tasks().is_empty());
    }

    #[test]
    fn process_same_message_twice_creates_one_task() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "buatkan task cek antrean", None);
        let first = store.process_chat_message(&mid, TODAY, false);
        assert!(matches!(first.action, ChatAction::CreatedTask { .. }));
        let second = store.process_chat_message(&mid, TODAY, false);
        assert_eq!(second.action, ChatAction::Ignored);
        assert_eq!(store.tasks().len(), 1);
        assert_eq!(store.messages_for_room(&rid).len(), 2);
    }

    #[test]
    fn process_sensitive_task_goes_to_review_with_approval() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(
            &rid,
            "Arya",
            "buatkan task kirim email ke klien besok",
            None,
        );
        let out = store.process_chat_message(&mid, TODAY, false);
        let (task_id, approval_id, _) = match out.action {
            ChatAction::SensitiveTask {
                task_id,
                approval_id,
                reply_id,
            } => (task_id, approval_id, reply_id),
            other => panic!("unexpected {other:?}"),
        };
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.status, TaskStatus::Review);
        assert!(store
            .queue_items()
            .into_iter()
            .all(|q| q.task_id.as_deref() != Some(task_id.as_str())));
        let approval = store
            .approvals()
            .into_iter()
            .find(|a| a.id == approval_id)
            .expect("approval");
        assert_eq!(approval.status, ApprovalStatus::Pending);
        assert_eq!(approval.risk, RiskLevel::High);
        assert_eq!(approval.command, "buatkan task kirim email ke klien besok");
    }

    #[test]
    fn process_question_goes_pending_hermes_when_available() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "apa itu Paws?", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        assert_eq!(
            out.action,
            ChatAction::NeedsHermes {
                message_id: mid.clone(),
                text: "apa itu Paws?".to_string(),
            }
        );
        assert!(store.tasks().is_empty());
        let record = store.chat_intent_for(&mid).unwrap();
        assert_eq!(record.status, ChatIntentStatus::PendingHermes);
        // Hermes resolves it with a plain answer.
        let reply_id = store
            .resolve_chat_with_hermes(&mid, "Paws adalah workspace Arya.", "Meow")
            .expect("resolved");
        let reply = store.message(&reply_id).unwrap();
        assert_eq!(reply.sender, "Meow");
        assert_eq!(
            store.chat_intent_for(&mid).unwrap().status,
            ChatIntentStatus::Answered
        );
        // Resolving twice does nothing.
        assert!(store
            .resolve_chat_with_hermes(&mid, "lagi", "Meow")
            .is_none());
    }

    #[test]
    fn apply_hermes_task_creates_task_from_task_line() {
        let (mut store, _, rid) = store_with_room();
        let mid = store.add_message(&rid, "Arya", "yang itu, landing Kirana", None);
        let out = store.process_chat_message(&mid, TODAY, true);
        assert!(matches!(out.action, ChatAction::NeedsHermes { .. }));
        let (task_id, queue_id, reply_id) = store
            .apply_hermes_task(&mid, "Perbaiki landing Kirana", TODAY)
            .expect("task");
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.title, "Perbaiki landing Kirana");
        let q = store
            .queue_items()
            .into_iter()
            .find(|q| q.id == *queue_id.as_ref().expect("queue"))
            .unwrap();
        assert_eq!(q.runner, Some(RunnerId::Hermes));
        assert_eq!(store.message(&reply_id).unwrap().sender, "Meow");
        assert_eq!(
            store.chat_intent_for(&mid).unwrap().status,
            ChatIntentStatus::Done
        );
    }
}
