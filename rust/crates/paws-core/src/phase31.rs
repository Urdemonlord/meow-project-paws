//! Phase 31: External Agent Join v1 (runner-relay).
//!
//! Arya, 6 Des 2026: temannya punya Muse sendiri (instance Muse
//! terpisah). Muse itu tidak punya endpoint HTTP, jadi Paws tidak
//! bisa mendaftarkannya sebagai remote A2A dan tidak bisa
//! memanggilnya. Jalur yang jujur adalah runner-relay: teman
//! menjalankan runner kecil di mesinnya sendiri, runner itu
//! polling Runner API dengan token per-agent, teman menempelkan
//! task ke Muse-nya dan hasilnya kembali, lalu runner melaporkan
//! hasilnya ke Paws. Desain lengkap:
//! `docs/EXTERNAL-AGENT-JOIN-DESIGN.md`.
//!
//! Model (satu identitas agent luar = satu baris):
//! - `ExternalAgent` di Snapshot + tabel `external_agents`
//!   (migrasi 027). Token acak per-agent, hanya hash SHA-256 yang
//!   disimpan (`#[serde(skip)]`, seperti `auth_token` RemoteAgent:
//!   tidak pernah keluar lewat snapshot / `/api/state`).
//! - Delegasi lewat `delegate_task_external`: queue item di-route
//!   ke `RunnerId::External` dengan `remote_agent = ea<N>`.
//!   Watcher Hermes (hanya `None` / `Hermes`) dan watcher A2A
//!   (hanya `A2a`) tidak pernah menyentuh item itu, dan claim
//!   mus/Hermes atas item itu ditolak `WrongRunner` oleh core.
//!   Server tetap memeriksa `remote_agent == id agent pemegang
//!   token` sebelum claim/report/progress: dua agent luar berbagi
//!   nilai `RunnerId::External`, jadi pemisah per-agent yang
//!   sebenarnya adalah pemeriksaan server itu, bukan enum-nya.
//! - Scope ditegakkan di dua tempat: saat delegasi (tenant harus
//!   ada di allowlist agent, room task harus ada di scope room
//!   agent) dan saat baca antrean (server hanya menampilkan item
//!   milik agent itu yang room-nya di scope).
//! - Laporan hasil agent luar lewat Policy tool
//!   `external_agent_submit` (initiator Agent, audited): aturan
//!   Deny yang cocok, atau flag per-tool approval, menolak
//!   kiriman. Tanpa aturan Deny, kiriman diizinkan TAPI hasilnya
//!   tetap ditahan Persetujuan bila `require_approval` agent itu
//!   on (default on): task ke Review + item Persetujuan Pending,
//!   bukan Done. Itu default desainnya; Arya bisa mematikan
//!   `require_approval` per-agent, atau menutup keran dengan
//!   aturan Deny `external_agent_submit` per-agent dari
//!   Persetujuan.
//!
//! Yang TIDAK ada di v1: A2A server di sisi teman, tulis pesan
//! room langsung / presence oleh agent luar, multi-user D2,
//! webhook D8, eksekusi kode oleh agent luar.

use serde::{Deserialize, Serialize};

use crate::{
    InitiatorKind, MemoryStore, PolicyAudit, PolicyDecision, PolicyEffect, RunnerId, WorkspaceStore,
};

/// Policy tool for an external agent's submission (runner
/// report). Checked in `report_runner_result_named`: a matching
/// Deny rule, or the per-tool approval flag, refuses the report.
pub const EXTERNAL_AGENT_SUBMIT_TOOL: &str = "external_agent_submit";

/// Default tenant (specialist agent) an external agent may work
/// as. The create form offers this pre-selected; Arya can change
/// it per agent.
pub const DEFAULT_EXTERNAL_AGENT_TENANT: &str = "task-agent";

/// Prefix of a generated per-agent token. The full token is
/// `paws_ea_` + 64 hex chars (32 random bytes); only its SHA-256
/// hex is stored. The prefix lets a human tell an agent token
/// apart from the shared `PAWS_RUNNER_TOKEN` at a glance, and
/// guarantees a presented agent token never collides with it.
pub const EXTERNAL_AGENT_TOKEN_PREFIX: &str = "paws_ea_";

fn default_require_approval() -> bool {
    true
}

/// Lifecycle of an external agent invitation. Pending until the
/// token is used for the first claim; Revoked kills the token
/// immediately (auth refuses it, no grace period).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExternalAgentStatus {
    #[default]
    Pending,
    Active,
    Revoked,
}

impl ExternalAgentStatus {
    pub fn label(&self) -> &'static str {
        match self {
            ExternalAgentStatus::Pending => "Pending",
            ExternalAgentStatus::Active => "Aktif",
            ExternalAgentStatus::Revoked => "Dicabut",
        }
    }
}

/// One invited external agent (a friend's Muse, via the relay
/// runner). The token hash is server-only: `#[serde(skip)]` keeps
/// it out of every snapshot push / `/api/state` response, the
/// same way `RemoteAgent::auth_token` never leaves the server.
/// The Settings list and the delegate page only ever see the
/// public fields (see `external_agent_public_record` in the
/// server).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalAgent {
    pub id: String,
    pub name: String,
    /// SHA-256 hex of the token. Only the hash is stored, never
    /// the token itself; the token is shown once, at creation.
    #[serde(skip)]
    pub token_hash: String,
    /// Room ids this agent may read tasks from. Empty means no
    /// room: fail-closed, the agent sees nothing. The create
    /// form defaults to one room.
    #[serde(default)]
    pub rooms: Vec<String>,
    /// Specialist-agent ids (tenants) this agent may be
    /// delegated as, e.g. `task-agent`. Empty means no tenant:
    /// fail-closed, nothing can be delegated to this agent.
    #[serde(default)]
    pub tenants: Vec<String>,
    #[serde(default)]
    pub status: ExternalAgentStatus,
    /// Default-on: a Result report from this agent creates a
    /// Pending Persetujuan item and leaves the task in Review
    /// instead of marking it Done. Arya can switch it off
    /// per-agent once he trusts that friend's Muse.
    #[serde(default = "default_require_approval")]
    pub require_approval: bool,
    /// Unix seconds when the invitation was created.
    #[serde(default)]
    pub created_at: u64,
}

impl MemoryStore {
    /// All external agents, in insertion order. The rows carry
    /// their token hashes: server-side only, never serialized
    /// (see `ExternalAgent::token_hash`).
    pub fn external_agents(&self) -> Vec<ExternalAgent> {
        self.external_agents.clone()
    }

    pub fn external_agent(&self, id: &str) -> Option<ExternalAgent> {
        self.external_agents.iter().find(|a| a.id == id).cloned()
    }

    pub fn take_next_external_agent_num(&mut self) -> u32 {
        let n = self.next_external_agent_num.max(1);
        self.next_external_agent_num = n + 1;
        n
    }

    /// Add one invited agent. Returns the new `ea<N>` id. The
    /// caller (server) generates the token and passes only its
    /// SHA-256 hex; the raw token never reaches the store.
    /// Validation (non-empty name, known rooms/tenants) lives at
    /// the server boundary, like `add_remote_agent`.
    pub fn add_external_agent(
        &mut self,
        name: &str,
        token_hash: &str,
        rooms: Vec<String>,
        tenants: Vec<String>,
        require_approval: bool,
        created_at: u64,
    ) -> String {
        let ids: Vec<String> = self.external_agents.iter().map(|a| a.id.clone()).collect();
        let (id, next) = self.p9_id("ea", self.next_external_agent_num, &ids);
        self.next_external_agent_num = next;
        self.external_agents.push(ExternalAgent {
            id: id.clone(),
            name: name.to_string(),
            token_hash: token_hash.to_string(),
            rooms,
            tenants,
            status: ExternalAgentStatus::Pending,
            require_approval,
            created_at,
        });
        id
    }

    /// Revoke one agent: the token dies immediately (the server
    /// auth refuses revoked rows). The row stays, so the revoke
    /// itself is auditable and the agent is not silently
    /// re-created. `false` when the id is unknown.
    pub fn revoke_external_agent(&mut self, id: &str) -> bool {
        match self.external_agents.iter_mut().find(|a| a.id == id) {
            Some(agent) => {
                agent.status = ExternalAgentStatus::Revoked;
                true
            }
            None => false,
        }
    }

    /// Pending -> Active on the agent's first successful claim.
    /// `false` when unknown or not Pending (already Active, or
    /// Revoked: a revoked agent never comes back this way).
    pub fn activate_external_agent(&mut self, id: &str) -> bool {
        match self
            .external_agents
            .iter_mut()
            .find(|a| a.id == id && a.status == ExternalAgentStatus::Pending)
        {
            Some(agent) => {
                agent.status = ExternalAgentStatus::Active;
                true
            }
            None => false,
        }
    }

    /// Delegate a board task to an external agent: the same
    /// delegation as `delegate_task_with_runner`, routed to the
    /// `external` runner, with the external agent id recorded on
    /// the created queue item (`remote_agent = ea<N>`, the same
    /// field A2A remotes use for `ra<N>`; the runner value is
    /// what tells them apart). Returns the queue id, or `None`
    /// when the task is unknown, the agent is unknown/revoked,
    /// the tenant is not in the agent's allowlist, or the task's
    /// room is outside the agent's room scope. All four refusals
    /// are fail-closed: nothing is enqueued, nothing leaks.
    pub fn delegate_task_external(
        &mut self,
        task_id: &str,
        agent_name: &str,
        external_agent_id: &str,
        tenant: &str,
    ) -> Option<String> {
        let agent = self
            .external_agents
            .iter()
            .find(|a| a.id == external_agent_id)?;
        if agent.status == ExternalAgentStatus::Revoked {
            return None;
        }
        if !agent.tenants.iter().any(|t| t == tenant) {
            return None;
        }
        // Room scope: the task's room (its own `related_room`,
        // else the first room of its project) must be in scope.
        // A task with no room at all has nothing to scope
        // against, so it passes here; the server queue filter
        // applies the same rule, so it stays visible to the agent.
        if let Some(room) = self.run_room_for_task(Some(task_id)) {
            if !agent.rooms.iter().any(|r| r == &room) {
                return None;
            }
        }
        if !self.delegate_task_with_runner(task_id, agent_name, Some(RunnerId::External)) {
            return None;
        }
        let qid = self
            .queue_items
            .iter()
            .rev()
            .find(|q| q.task_id.as_deref() == Some(task_id))
            .map(|q| q.id.clone())?;
        if let Some(item) = self.queue_items.iter_mut().find(|q| q.id == qid) {
            item.remote_agent = Some(external_agent_id.to_string());
        }
        Some(qid)
    }

    /// Policy gate for one external-agent submission, tool
    /// `external_agent_submit`, initiator Agent. Deny-first like
    /// `evaluate_policy`, but default-ALLOW (not fail-closed):
    /// the fail-closed `evaluate_policy` would refuse every
    /// submission until Arya adds an Allow rule out-of-band, and
    /// v1 must work the moment the invitation is created. The
    /// holding gate is `require_approval` (results wait in
    /// Persetujuan), this gate is the kill-switch: a matching
    /// Deny rule, or the per-tool approval flag, refuses the
    /// report. The decision is audited before the caller acts,
    /// like every other Policy decision. Returns the decision and
    /// the matching rule id, if any.
    pub(crate) fn audit_external_agent_submit(
        &mut self,
        agent_name: &str,
        command: &str,
        project: Option<&str>,
    ) -> (PolicyDecision, Option<String>) {
        // Phase 11 (A4): a per-tool approval flag refuses the
        // call for every initiator except a person. An external
        // agent is never a person.
        if self.tool_requires_approval(EXTERNAL_AGENT_SUBMIT_TOOL) {
            let reason = format!(
                "Ditolak: tool {EXTERNAL_AGENT_SUBMIT_TOOL} ditandai perlu persetujuan (per-tool approval); hanya orang yang boleh memakainya langsung."
            );
            let (decision, rule_id) = (PolicyDecision::Refused, None);
            self.push_policy_audit(agent_name, command, decision, rule_id.clone(), reason);
            return (decision, rule_id);
        }
        // Deny is evaluated before allow, same as
        // `evaluate_policy`. Only Deny rules are consulted: no
        // matching Deny means permitted (see the doc above).
        for rule in &self.policy_rules {
            if rule.effect == PolicyEffect::Deny
                && MemoryStore::rule_matches(
                    rule,
                    EXTERNAL_AGENT_SUBMIT_TOOL,
                    None,
                    agent_name,
                    InitiatorKind::Agent,
                    command,
                    project,
                )
            {
                let rule_id = Some(rule.id.clone());
                let reason = format!("Ditolak oleh aturan {}.", rule.id);
                self.push_policy_audit(
                    agent_name,
                    command,
                    PolicyDecision::Refused,
                    rule_id.clone(),
                    reason,
                );
                return (PolicyDecision::Refused, rule_id);
            }
        }
        self.push_policy_audit(
            agent_name,
            command,
            PolicyDecision::Permitted,
            None,
            "Diizinkan: tidak ada aturan Deny untuk external_agent_submit; hasil tetap ditahan Persetujuan bila require_approval agent on."
                .to_string(),
        );
        (PolicyDecision::Permitted, None)
    }

    fn push_policy_audit(
        &mut self,
        agent_name: &str,
        command: &str,
        decision: PolicyDecision,
        rule_id: Option<String>,
        reason: String,
    ) {
        let ids: Vec<String> = self.policy_audit.iter().map(|a| a.id.clone()).collect();
        let (id, next) = self.p9_id("aud", self.next_audit_num, &ids);
        self.next_audit_num = next;
        self.policy_audit.push(PolicyAudit {
            id,
            time: "baru saja".to_string(),
            tool: EXTERNAL_AGENT_SUBMIT_TOOL.to_string(),
            intent: String::new(),
            agent: agent_name.to_string(),
            initiator: InitiatorKind::Agent,
            command: command.to_string(),
            decision,
            rule_id,
            reason,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{QueueStatus, ReportOutcome, TaskStatus};

    fn store_with_external() -> (MemoryStore, String, String, String, String) {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Proyek Relay");
        let rid = store.add_room(&pid, "room-relay");
        let tid = store.add_task(&pid, "Tugas relay");
        // Pin the task to the in-scope room explicitly: a task
        // without `related_room` resolves to the project's first
        // room, and the test must not depend on that.
        store.update_task(
            &tid,
            crate::TaskUpdate {
                related_room: Some(Some(rid.clone())),
                ..Default::default()
            },
        );
        let ea = store.add_external_agent(
            "Muse Budi",
            "hash-uji",
            vec![rid.clone()],
            vec![DEFAULT_EXTERNAL_AGENT_TENANT.to_string()],
            true,
            1_700_000_000,
        );
        (store, ea, tid, rid, pid)
    }

    fn delegate_external(store: &mut MemoryStore, tid: &str, ea: &str) -> Option<String> {
        store.delegate_task_external(tid, "Muse Budi", ea, DEFAULT_EXTERNAL_AGENT_TENANT)
    }

    #[test]
    fn phase31_add_external_agent_defaults_pending_and_requires_approval() {
        let (mut store, ea, _tid, _rid, _pid) = store_with_external();
        let agent = store.external_agent(&ea).unwrap();
        assert_eq!(agent.name, "Muse Budi");
        assert_eq!(agent.status, ExternalAgentStatus::Pending);
        assert!(agent.require_approval);
        assert_eq!(agent.token_hash, "hash-uji");
        assert_eq!(store.take_next_external_agent_num(), 2);
    }

    #[test]
    fn phase31_delegate_routes_to_external_runner_with_ea_id() {
        let (mut store, ea, tid, _rid, _pid) = store_with_external();
        let qid = delegate_external(&mut store, &tid, &ea).expect("delegated");
        let item = store
            .queue_items()
            .into_iter()
            .find(|q| q.id == qid)
            .unwrap();
        assert_eq!(item.runner, Some(RunnerId::External));
        assert_eq!(item.remote_agent.as_deref(), Some(ea.as_str()));
        assert_eq!(item.agent, "Muse Budi");
        assert_eq!(store.task(&tid).unwrap().assignee, "Muse Budi");
        // mus and Hermes cannot claim it: the core enforces the
        // routed runner before any server check runs.
        assert_eq!(
            store
                .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
                .unwrap_err(),
            crate::ClaimError::WrongRunner {
                expected: RunnerId::External
            }
        );
        assert!(store
            .claim_queue_item(&qid, RunnerId::External, 1_700_000_000, 900)
            .is_ok());
    }

    #[test]
    fn phase31_delegate_refuses_unknown_tenant_and_out_of_scope_room() {
        let (mut store, ea, tid, _rid, pid) = store_with_external();
        // Tenant outside the allowlist.
        assert!(store
            .delegate_task_external(&tid, "Muse Budi", &ea, "code-agent")
            .is_none());
        // Room outside the scope: a task pinned to a second room
        // of the same project.
        let other_room = store.add_room(&pid, "room-lain");
        let tid3 = store.add_task(&pid, "Tugas room luar");
        store.update_task(
            &tid3,
            crate::TaskUpdate {
                related_room: Some(Some(other_room)),
                ..Default::default()
            },
        );
        assert!(store
            .delegate_task_external(&tid3, "Muse Budi", &ea, DEFAULT_EXTERNAL_AGENT_TENANT)
            .is_none());
        // And the in-scope task still delegates.
        assert!(delegate_external(&mut store, &tid, &ea).is_some());
    }

    #[test]
    fn phase31_revoke_blocks_delegation_and_activation_never_revives() {
        let (mut store, ea, tid, _rid, _pid) = store_with_external();
        assert!(store.revoke_external_agent(&ea));
        assert_eq!(
            store.external_agent(&ea).unwrap().status,
            ExternalAgentStatus::Revoked
        );
        assert!(delegate_external(&mut store, &tid, &ea).is_none());
        assert!(!store.activate_external_agent(&ea));
        assert!(!store.revoke_external_agent("ea-tidak-ada"));
    }

    #[test]
    fn phase31_activation_pending_to_active_only() {
        let (mut store, ea, _tid, _rid, _pid) = store_with_external();
        assert!(store.activate_external_agent(&ea));
        assert_eq!(
            store.external_agent(&ea).unwrap().status,
            ExternalAgentStatus::Active
        );
        assert!(!store.activate_external_agent(&ea));
    }

    #[test]
    fn phase31_report_by_external_agent_goes_to_review_with_approval() {
        let (mut store, ea, tid, rid, _pid) = store_with_external();
        let qid = delegate_external(&mut store, &tid, &ea).expect("delegated");
        store
            .claim_queue_item(&qid, RunnerId::External, 1_700_000_000, 900)
            .expect("claim");
        store
            .report_runner_result_named(
                &qid,
                RunnerId::External,
                "Muse Budi",
                ReportOutcome::Result,
                "Riset selesai",
                "Detail riset.",
                None,
                1_700_000_100,
            )
            .expect("report");
        // Default require_approval: task Review (not Done) +
        // one Pending approval, and the room message is from the
        // agent's name, not "external".
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::Review);
        let approvals = store.approvals();
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].status, crate::ApprovalStatus::Pending);
        assert_eq!(approvals[0].agent, "Muse Budi");
        assert!(approvals[0].title.contains("Muse Budi"));
        let messages = store.messages_for_room(&rid);
        assert!(messages
            .iter()
            .any(|m| m.sender == "Muse Budi" && m.text.contains("Riset selesai")));
        // The report message carries the AGENT badge: it was
        // written by the external agent, not by a human.
        assert!(
            messages
                .iter()
                .find(|m| m.sender == "Muse Budi")
                .unwrap()
                .is_agent
        );
        assert!(messages.iter().all(|m| m.sender != "external"));
        // The submission was audited through Policy.
        assert!(store.policy_audit().iter().any(
            |a| a.tool == EXTERNAL_AGENT_SUBMIT_TOOL && a.decision == PolicyDecision::Permitted
        ));
    }

    #[test]
    fn phase31_external_agent_message_gets_agent_badge() {
        let (mut store, ea, _tid, rid, _pid) = store_with_external();
        // Pending (not yet claimed) still badges: the badge records
        // authorship, and a Pending agent's name is already a known
        // agent identity.
        let mid = store.add_message(&rid, "Muse Budi", "Halo dari luar", None);
        let msg = store.message(&mid).unwrap();
        assert!(msg.is_agent);
        // No FigCraft identity color exists for guests: the default
        // ink-2 color stays, the badge carries the distinction.
        assert_eq!(msg.sender_color, "#57534A");
        // Active badges the same way.
        assert!(store.activate_external_agent(&ea));
        let mid2 = store.add_message(&rid, "Muse Budi", "Sudah aktif", None);
        assert!(store.message(&mid2).unwrap().is_agent);
        // An unknown sender still does not badge.
        let mid3 = store.add_message(&rid, "Orang Asing", "Halo", None);
        let unknown = store.message(&mid3).unwrap();
        assert!(!unknown.is_agent);
        assert_eq!(unknown.sender_color, "#57534A");
    }

    #[test]
    fn phase31_from_snapshot_backfills_external_agent_badge() {
        let (store, _ea, _tid, rid, _pid) = store_with_external();
        // Messages stored before the fix: the sender is a known
        // external agent, but the flag is false (as the live Bud
        // rows are).
        let mut snap = store.snapshot();
        snap.messages.push(crate::Message {
            id: "m-lama".to_string(),
            room_id: rid.clone(),
            sender: "Muse Budi".to_string(),
            sender_color: "#57534A".to_string(),
            is_agent: false,
            text: "Pesan lama".to_string(),
            time: "baru saja".to_string(),
            created_at: 0,
            reply_to: None,
            pinned: false,
            saved: false,
        });
        // An unknown sender's old message must stay untouched.
        snap.messages.push(crate::Message {
            id: "m-asing".to_string(),
            room_id: rid.clone(),
            sender: "Orang Asing".to_string(),
            sender_color: "#57534A".to_string(),
            is_agent: false,
            text: "Bukan agent".to_string(),
            time: "baru saja".to_string(),
            created_at: 0,
            reply_to: None,
            pinned: false,
            saved: false,
        });
        let restored = MemoryStore::from_snapshot(snap);
        assert!(restored.message("m-lama").unwrap().is_agent);
        assert!(!restored.message("m-asing").unwrap().is_agent);
        // Idempotent: a second round-trip changes nothing.
        let again = MemoryStore::from_snapshot(restored.snapshot());
        assert!(again.message("m-lama").unwrap().is_agent);
        assert!(!again.message("m-asing").unwrap().is_agent);
    }

    #[test]
    fn phase31_revoked_agent_message_keeps_badge() {
        let (mut store, ea, _tid, rid, _pid) = store_with_external();
        let mid = store.add_message(&rid, "Muse Budi", "Sebelum dicabut", None);
        assert!(store.revoke_external_agent(&ea));
        // Revocation kills the token (relay auth refuses it before
        // any new message is written); it does not rewrite history,
        // so the old message keeps its badge through a reload.
        let restored = MemoryStore::from_snapshot(store.snapshot());
        assert!(restored.message(&mid).unwrap().is_agent);
    }

    #[test]
    fn phase31_external_agent_message_does_not_reset_hops() {
        let (mut store, _ea, _tid, rid, _pid) = store_with_external();
        let out = store.request_handoff(&rid, "Arya", "Task Agent", "x");
        assert_eq!(out, crate::HandoffOutcome::Delivered);
        assert_eq!(store.handoff_for_room(&rid).unwrap().hops, 1);
        // An external agent replying inside the chain is not a
        // human intervention: the hop count survives.
        store.add_message(&rid, "Muse Budi", "Lanjut dari sini", None);
        assert_eq!(store.handoff_for_room(&rid).unwrap().hops, 1);
        // A human message still resets it.
        store.add_message(&rid, "Arya", "Stop dulu.", None);
        assert_eq!(store.handoff_for_room(&rid).unwrap().hops, 0);
    }

    #[test]
    fn phase31_report_without_require_approval_completes_task() {
        let (mut store, ea, tid, _rid, _pid) = store_with_external();
        // Opt out of the holding gate for this agent.
        store
            .external_agents
            .iter_mut()
            .find(|a| a.id == ea)
            .unwrap()
            .require_approval = false;
        let qid = delegate_external(&mut store, &tid, &ea).expect("delegated");
        store
            .claim_queue_item(&qid, RunnerId::External, 1_700_000_000, 900)
            .expect("claim");
        store
            .report_runner_result_named(
                &qid,
                RunnerId::External,
                "Muse Budi",
                ReportOutcome::Result,
                "Riset selesai",
                "",
                None,
                1_700_000_100,
            )
            .expect("report");
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::Done);
        assert!(store.approvals().is_empty());
    }

    #[test]
    fn phase31_policy_deny_rule_refuses_external_report() {
        let (mut store, ea, tid, _rid, _pid) = store_with_external();
        // Arya closes the tap for this agent from Persetujuan.
        let _ = store.add_policy_rule_full(
            "Agent luar dilarang lapor",
            EXTERNAL_AGENT_SUBMIT_TOOL,
            None,
            Some("Muse Budi".to_string()),
            Some(InitiatorKind::Agent),
            None,
            None,
            PolicyEffect::Deny,
        );
        let qid = delegate_external(&mut store, &tid, &ea).expect("delegated");
        store
            .claim_queue_item(&qid, RunnerId::External, 1_700_000_000, 900)
            .expect("claim");
        let err = store
            .report_runner_result_named(
                &qid,
                RunnerId::External,
                "Muse Budi",
                ReportOutcome::Result,
                "Riset selesai",
                "",
                None,
                1_700_000_100,
            )
            .unwrap_err();
        assert!(matches!(err, crate::ReportError::PolicyRefused { .. }));
        // Nothing landed: task still In Progress, item still
        // Running, claim still held.
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::InProgress);
        assert_eq!(store.queue_items()[0].status, QueueStatus::Running);
        assert!(
            store
                .policy_audit()
                .iter()
                .any(|a| a.tool == EXTERNAL_AGENT_SUBMIT_TOOL
                    && a.decision == PolicyDecision::Refused)
        );
    }

    #[test]
    fn phase31_external_runner_round_trips_through_parse() {
        assert_eq!(RunnerId::parse("external"), Some(RunnerId::External));
        assert_eq!(RunnerId::External.label(), "external");
        // The HTTP Runner API never accepts it from a body: the
        // server derives External from the token instead.
        assert_eq!(RunnerId::parse_runner_api("external"), None);
    }
}
