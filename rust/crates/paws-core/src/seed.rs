//! Phase 10: a fresh database starts EMPTY. The FigCraft v11 sample
//! content (3 projects, 12 tasks, 6 documents, 3 messages, 3
//! notifications, 6 approvals, 5 routines, 4 skills, 4 memories)
//! was removed: it rendered as real data. What stays as system
//! definitions, not user content: the 3 members, the 6 specialist
//! agents, the per-agent permission defaults, the Phase 09 policy
//! rules / MCP registry / commands (seeded in `phase09.rs`).
//!
//! The seed ids below are kept as constants so Settings can offer
//! "Bersihkan data contoh": it deletes only rows whose id is
//! exactly one of these, never user-created rows.

use std::sync::LazyLock;

use crate::{
    Agent, AgentPermission, AgentSkill, AgentStatus, Approval, Document, Member, MemoryEntry,
    Message, Presence, Project, Room, Routine, Task,
};

/// Ids of the removed FigCraft sample content, kept so the live
/// database (which still holds them) can be cleaned by exact id.
pub const SEED_PROJECT_IDS: &[&str] = &["paws-rewrite", "waras-fase-4", "zapsend"];
pub const SEED_ROOM_IDS: &[&str] = &["paws-rewrite", "roadmap-v1", "waras-umum", "zapsend-umum"];
pub const SEED_TASK_IDS: &[&str] = &[
    "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10", "t11", "t12",
];
pub const SEED_MESSAGE_IDS: &[&str] = &["m1", "m2", "m3"];
pub const SEED_DOCUMENT_IDS: &[&str] = &["d1", "d2", "d3", "d4", "d5", "d6"];
pub const SEED_NOTIFICATION_IDS: &[&str] = &["n1", "n2", "n3"];
pub const SEED_APPROVAL_IDS: &[&str] = &["ap1", "ap2", "ap3", "ap4", "ap5", "ap6"];
pub const SEED_ROUTINE_IDS: &[&str] = &["r1", "r2", "r3", "r4", "r5"];
pub const SEED_SKILL_IDS: &[&str] = &["s1", "s2", "s3", "s4"];
pub const SEED_MEMORY_IDS: &[&str] = &["mem1", "mem2", "mem3", "mem4"];

/// True when `id` is exactly one of the removed FigCraft sample ids.
pub fn is_seed_content_id(id: &str) -> bool {
    SEED_PROJECT_IDS.contains(&id)
        || SEED_ROOM_IDS.contains(&id)
        || SEED_TASK_IDS.contains(&id)
        || SEED_MESSAGE_IDS.contains(&id)
        || SEED_DOCUMENT_IDS.contains(&id)
        || SEED_NOTIFICATION_IDS.contains(&id)
        || SEED_APPROVAL_IDS.contains(&id)
        || SEED_ROUTINE_IDS.contains(&id)
        || SEED_SKILL_IDS.contains(&id)
        || SEED_MEMORY_IDS.contains(&id)
}

pub const MEMBERS: &[Member] = &[
    Member {
        id: "arya",
        name: "Arya",
        role: "Founder",
        color: "#B45309",
        presence: Presence::Online,
    },
    Member {
        id: "mus",
        name: "mus",
        role: "Agent",
        color: "#0B7285",
        presence: Presence::Working,
    },
    Member {
        id: "meow",
        name: "Meow",
        role: "Agent",
        color: "#C84870",
        presence: Presence::Away,
    },
];

pub static PROJECTS: LazyLock<Vec<Project>> = LazyLock::new(Vec::new);

pub static ROOMS: LazyLock<Vec<Room>> = LazyLock::new(Vec::new);

/// Phase 10: fresh workspaces start empty. User content is created
/// through the store API (`add_project`, `add_task`, ...), never seeded.
pub static TASKS: LazyLock<Vec<Task>> = LazyLock::new(Vec::new);

pub static MESSAGES: LazyLock<Vec<Message>> = LazyLock::new(Vec::new);

pub static DOCUMENTS: LazyLock<Vec<Document>> = LazyLock::new(Vec::new);

/// Phase 10: approvals, routines, skills, and memories start
/// empty. Approvals only ever come from a real action (a social
/// draft, a transfer draft, a mail send); routines, skills, and
/// memories are created by Arya or an agent through the store API.
pub static APPROVALS: LazyLock<Vec<Approval>> = LazyLock::new(Vec::new);

pub static ROUTINES: LazyLock<Vec<Routine>> = LazyLock::new(Vec::new);

pub static SKILLS: LazyLock<Vec<AgentSkill>> = LazyLock::new(Vec::new);

pub static MEMORIES: LazyLock<Vec<MemoryEntry>> = LazyLock::new(Vec::new);

/// Phase 04 seed: the four permission toggles per agent. Defaults
/// match the Task Agent profile frame (FigCraft v5/v8): move and
/// prioritize on, send without approval and delete off.
pub static PERMISSIONS: LazyLock<Vec<AgentPermission>> = LazyLock::new(|| {
    [
        "task-agent",
        "research-agent",
        "code-agent",
        "knowledge-agent",
        "pm-agent",
        "qa-agent",
    ]
    .iter()
    .map(|id| AgentPermission {
        agent_id: id.to_string(),
        move_todo: true,
        prioritize: true,
        send_without_approval: false,
        delete_task: false,
    })
    .collect()
});

pub const AGENTS: &[Agent] = &[
    Agent {
        id: "task-agent",
        name: "Task Agent",
        specialty: "Membuat, mengatur, memprioritaskan, dan menyelesaikan task",
        color: "#0B7285",
        status: AgentStatus::Active,
        responsibilities: [
            "Membuat, mengatur, dan memprioritaskan task",
            "Menyelesaikan task yang didelegasikan",
            "Melaporkan progres ke Project Manager Agent",
        ],
        tools: &["Board", "Notifikasi", "Activity", "Search", "Room"],
        current_task: "Memproses 1 task",
        progress: Some(65),
    },
    Agent {
        id: "research-agent",
        name: "Research Agent",
        specialty: "Riset teknis, browsing, analisis kompetitor, dan pengumpulan referensi",
        color: "#1D4ED8",
        status: AgentStatus::Active,
        responsibilities: [
            "Riset teknis dan browsing",
            "Analisis kompetitor",
            "Mengumpulkan referensi",
        ],
        tools: &["Search", "Room", "Dokumen"],
        current_task: "Riset stack frontend Rust, 3 dari 5",
        progress: Some(60),
    },
    Agent {
        id: "code-agent",
        name: "Code Agent",
        specialty: "Menulis kode, memperbaiki bug, review, dan mengelola repository",
        color: "#15803D",
        status: AgentStatus::Idle,
        responsibilities: [
            "Menulis kode dan memperbaiki bug",
            "Review kode",
            "Mengelola repository",
        ],
        tools: &["Repository", "Board", "Room"],
        current_task: "Menunggu tugas",
        progress: None,
    },
    Agent {
        id: "knowledge-agent",
        name: "Knowledge Agent",
        specialty: "Mengelola dokumen, Markdown, backlink, dan knowledge base",
        color: "#B45309",
        status: AgentStatus::Active,
        responsibilities: [
            "Mengelola dokumen dan Markdown",
            "Menjaga backlink dan knowledge base",
            "Menjawab dari dokumen",
        ],
        tools: &["Dokumen", "Search", "Room"],
        current_task: "Merangkum 12 pesan terakhir",
        progress: Some(80),
    },
    Agent {
        id: "pm-agent",
        name: "Project Manager Agent",
        specialty: "Mengawasi progres, membagi pekerjaan, dan membuat roadmap",
        color: "#C84870",
        status: AgentStatus::Active,
        responsibilities: [
            "Mengawasi progres proyek",
            "Membagi pekerjaan ke agent",
            "Membuat roadmap",
        ],
        tools: &["Board", "Activity", "Room"],
        current_task: "Menyusun roadmap Paws v1",
        progress: Some(40),
    },
    Agent {
        id: "qa-agent",
        name: "QA Agent",
        specialty: "Testing, validasi, mendeteksi bug, dan memastikan kualitas",
        color: "#9A3050",
        status: AgentStatus::Idle,
        responsibilities: [
            "Testing dan validasi",
            "Mendeteksi bug",
            "Memastikan kualitas rilis",
        ],
        tools: &["Board", "Room", "Activity"],
        current_task: "Menunggu rilis berikutnya",
        progress: None,
    },
];
