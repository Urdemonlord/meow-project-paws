use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{
    redact_secrets, ApprovalStatus, InitiatorKind, MemoryStore, PolicyDecision, RiskLevel,
    WorkspaceStore,
};
use serde_json::json;

use crate::components::{
    PageHeader, PawsBadge, PawsButton, PawsCard, PawsCardContent, PawsCardHeader, PawsCardTitle,
    PawsDialog, PawsInput, PawsSelect,
};
use crate::sync::{delete_policy_rule, post_policy_rule, put_policy_rule};

fn risk_tone(risk: RiskLevel) -> &'static str {
    match risk {
        RiskLevel::Low => "success",
        RiskLevel::Medium => "warning",
        RiskLevel::High => "danger",
    }
}

/// One-line consequence shown in the confirmation modal (audit v11
/// D2). Each pending item is a destructive or outward action, so
/// approving it always asks first. Phase 07: a social draft's
/// approval (`ap-social-<draft id>`) is the publish gate: approving
/// sends the draft to Sebarin, which publishes it to the chosen
/// accounts at the scheduled time. Nothing is published before
/// this decision. Phase 08: a Zapsend draft's approval
/// (`ap-zapsend-<transfer id>`) is the send gate the same way:
/// approving sends the file to the chosen device through the
/// Zapsend CLI, and a sent file cannot be pulled back. Phase 10:
/// a manual mail send (`ap-mail-<n>`) is recorded here as decided
/// history, never pending: Arya's own sends do not wait for an
/// approval, agent and routine mail always does.
fn consequence(id: &str) -> String {
    if let Some(draft) = id.strip_prefix("ap-social-") {
        return format!(
            "Draft {draft} akan dikirim ke Sebarin dan dipublikasikan ke akun yang dipilih pada jadwalnya. Tindakan ini tidak bisa dibatalkan."
        );
    }
    if let Some(transfer) = id.strip_prefix("ap-zapsend-") {
        return format!(
            "Transfer {transfer} akan dikirim ke perangkat tujuan lewat Zapsend. File yang sudah terkirim tidak bisa ditarik kembali."
        );
    }
    if let Some(mail) = id.strip_prefix("ap-mail-") {
        return format!(
            "Email {mail} dikirim manual oleh Arya lewat IRIS. Tindakan ini tidak bisa dibatalkan."
        );
    }
    "Tindakan ini akan dijalankan dan tidak bisa dibatalkan.".to_string()
}

/// Persetujuan (FigCraft v8): one queue of risky agent actions
/// waiting for Arya, with reason and risk per item, plus the
/// decision history on the same page. Approving or rejecting really
/// updates the store, and the sidebar badge counts live pending
/// items. No mascot on this page (FigCraft v9 rule: no character on
/// permission/approval screens).
#[component]
pub fn ApprovalsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // Id awaiting confirmation in the modal, if any, plus a
    // sequence number bumped on every "Setujui" click. The modal
    // is rebuilt whenever this signal changes (see below), which
    // is what makes reopening work around the singlestage 0.4.1
    // gap: closing the native <dialog> with Esc or a backdrop
    // click does NOT reset the dialog's `show` signal, so a
    // second `set(true)` on the same mounted dialog would not
    // reopen it. A fresh mount always opens.
    let confirming = RwSignal::new(None::<(String, u64)>);
    let confirm_seq = RwSignal::new(0u64);
    // `show` for the PawsDialog. Button closes (Batal / Ya,
    // setujui) reset it; Esc/backdrop closes do not, which is
    // why the rebuild above exists.
    let confirm_show = RwSignal::new(false);
    // Last decided item, for the undo toast: (id, was_approved).
    let last_decision = RwSignal::new(None::<(String, bool)>);

    // Phase 20 (D3): the Policy rule form. The rules were
    // read-only in the UI until now (pol10 had to be added
    // through the DB + a restart), so the form posts to the
    // server endpoints instead of a snapshot push: the server
    // validates, audits the change, and broadcasts
    // `policy.updated`, and the app re-fetches. `editing_id`
    // is Some while the form edits an existing rule; None
    // means "tambah aturan baru". `confirm_delete` is the
    // two-step delete: first click arms it, second click
    // deletes. Empty optional fields are sent as null, which
    // the server reads as "semua".
    let form_name = RwSignal::new(String::new());
    let form_tool = RwSignal::new(String::new());
    let form_intent = RwSignal::new(String::new());
    let form_agent = RwSignal::new(String::new());
    let form_initiator = RwSignal::new(String::new());
    let form_pattern = RwSignal::new(String::new());
    let form_project = RwSignal::new(String::new());
    let form_effect = RwSignal::new("Allow".to_string());
    let editing_id = RwSignal::new(None::<String>);
    let form_error = RwSignal::new(None::<String>);
    let form_busy = RwSignal::new(false);
    let confirm_delete = RwSignal::new(None::<String>);
    let agent_options = Signal::derive(move || {
        let mut opts = vec![("".to_string(), "Semua agent".to_string())];
        for a in store.with(|s| s.agents()) {
            opts.push((a.name.to_string(), a.name.to_string()));
        }
        opts
    });
    let project_options = Signal::derive(move || {
        let mut opts = vec![("".to_string(), "Semua proyek".to_string())];
        for p in store.with(|s| s.projects()) {
            opts.push((p.id.clone(), p.name.clone()));
        }
        opts
    });
    let clear_form = move || {
        form_name.set(String::new());
        form_tool.set(String::new());
        form_intent.set(String::new());
        form_agent.set(String::new());
        form_initiator.set(String::new());
        form_pattern.set(String::new());
        form_project.set(String::new());
        form_effect.set("Allow".to_string());
        editing_id.set(None);
        form_error.set(None);
    };
    let submit_rule = move |_| {
        if form_busy.get() {
            return;
        }
        let opt = |v: String| {
            let v = v.trim().to_string();
            if v.is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::Value::String(v)
            }
        };
        let body = json!({
            "name": form_name.get(),
            "tool": form_tool.get(),
            "intent": opt(form_intent.get()),
            "agent": opt(form_agent.get()),
            "initiator": opt(form_initiator.get()),
            "pattern": opt(form_pattern.get()),
            "project": opt(form_project.get()),
            "effect": form_effect.get(),
        });
        let id = editing_id.get();
        form_busy.set(true);
        form_error.set(None);
        leptos::task::spawn_local(async move {
            let result = match &id {
                Some(id) => put_policy_rule(id, body).await.map(|_| ()),
                None => post_policy_rule(body).await.map(|_| ()),
            };
            form_busy.set(false);
            match result {
                Ok(()) => clear_form(),
                Err(e) => form_error.set(Some(e)),
            }
        });
    };

    let decide = move |id: String, approved: bool| {
        store.update(|s| {
            s.decide_approval(&id, approved);
        });
        last_decision.set(Some((id, approved)));
        confirming.set(None);
    };

    view! {
        <div class="page">
            <PageHeader title="Persetujuan" subtitle="Tindakan agent yang menunggu keputusan Arya."/>
            <p class="muted">"Keputusan tersimpan di server (SQLite). Semua tindakan berisiko (hapus, kirim, merge, bayar) selalu berhenti di sini, tidak ada yang jalan otomatis. Tiap kartu menunjukkan perintah persisnya, dan Policy gateway menilai tiap aksi berisiko SEBELUM masuk ke antrean ini (deny menang atas allow)."</p>

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Policy gateway"</PawsCardTitle>
                </PawsCardHeader>
                <PawsCardContent>
                <p class="muted">"Gateway fail-closed di depan Persetujuan: tiap aksi berisiko (kirim email, publish sosial, kirim transfer, shell) dinilai dan dicatat di audit SEBELUM dijalankan. Aturan kosong/rusak = Failed (ditolak). Tidak ada aturan cocok = Refused. Deny menang atas Allow."</p>
                <h3 class="panel-subtitle">"ATURAN"</h3>
                <p class="muted">"Aturan dibaca gateway sebelum tiap aksi berisiko. Deny menang atas Allow; tiap perubahan (tambah, ubah, hapus) tercatat di audit log di bawah. Aturan kosong/rusak = Failed (ditolak). Selalu-izinkan yang dibuat dari kartu di bawah tetap terpisah dan tidak diubah dari form ini."</p>
                <div style="display: grid; gap: 8px; margin-bottom: 12px;">
                    <PawsInput value=form_name placeholder="Nama aturan, mis. Routine boleh kirim email" aria_label="Nama aturan".to_string()/>
                    <PawsInput value=form_tool placeholder="Tool, mis. send_mail" aria_label="Tool".to_string()/>
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <div style="flex: 1; min-width: 140px;">
                            <PawsSelect value=form_effect options=Signal::derive(move || vec![("Allow".to_string(), "Izinkan".to_string()), ("Deny".to_string(), "Tolak".to_string())]) aria_label="Effect".to_string()/>
                        </div>
                        <div style="flex: 1; min-width: 140px;">
                            <PawsSelect value=form_initiator options=Signal::derive(move || vec![("".to_string(), "Semua pemicu".to_string()), ("Person".to_string(), "person".to_string()), ("Routine".to_string(), "routine".to_string()), ("Agent".to_string(), "agent".to_string())]) aria_label="Pemicu".to_string()/>
                        </div>
                    </div>
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <div style="flex: 1; min-width: 140px;">
                            <PawsSelect value=form_agent options=agent_options aria_label="Agent".to_string()/>
                        </div>
                        <div style="flex: 1; min-width: 140px;">
                            <PawsSelect value=form_project options=project_options aria_label="Proyek".to_string()/>
                        </div>
                    </div>
                    <PawsInput value=form_intent placeholder="Intent (opsional), mis. kirim-laporan" aria_label="Intent".to_string()/>
                    <PawsInput value=form_pattern placeholder="Pola perintah (opsional), mis. kirim ke tim" aria_label="Pola perintah".to_string()/>
                    <div style="display: flex; gap: 8px; align-items: center;">
                        <PawsButton disabled=form_busy on_click=Callback::new(submit_rule)>{move || if form_busy.get() { "Menyimpan…" } else if editing_id.get().is_some() { "Simpan perubahan" } else { "Tambah aturan" }}</PawsButton>
                        <Show when=move || editing_id.get().is_some() fallback=|| ()>
                            <PawsButton variant="secondary" on_click=Callback::new(move |_| clear_form())>"Batal"</PawsButton>
                        </Show>
                        <Show when=move || form_error.get().is_some() fallback=|| ()>
                            <span style="color: var(--danger);">{move || form_error.get().unwrap_or_default()}</span>
                        </Show>
                    </div>
                </div>
                <For
                    each=move || store.with(|s| s.policy_rules())
                    key=|r| r.id.clone()
                    children=move |rule| {
                        let always = if rule.always_allow { " · Always-allow".to_string() } else { String::new() };
                        let agent_text = rule.agent.clone().unwrap_or_else(|| "semua agent".to_string());
                        let init_text = match rule.initiator {
                            Some(InitiatorKind::Person) => "person",
                            Some(InitiatorKind::Routine) => "routine",
                            Some(InitiatorKind::Agent) => "agent",
                            None => "semua pemicu",
                        };
                        let edit_rule = rule.clone();
                        let delete_id = rule.id.clone();
                        let delete_id2 = rule.id.clone();
                        let delete_id3 = rule.id.clone();
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">{format!("{} · {}: {:?} {} untuk {} · pemicu {}{}", rule.name, rule.id, rule.effect, rule.tool, agent_text, init_text, always)}</span>
                                <span class="list-row-meta">{rule.pattern.clone().unwrap_or_default()}</span>
                                <span style="display: flex; gap: 4px;">
                                    <PawsButton variant="secondary" size="sm" on_click=Callback::new(move |_| {
                                        form_name.set(edit_rule.name.clone());
                                        form_tool.set(edit_rule.tool.clone());
                                        form_intent.set(edit_rule.intent.clone().unwrap_or_default());
                                        form_agent.set(edit_rule.agent.clone().unwrap_or_default());
                                        form_initiator.set(match edit_rule.initiator {
                                            Some(InitiatorKind::Person) => "Person".to_string(),
                                            Some(InitiatorKind::Routine) => "Routine".to_string(),
                                            Some(InitiatorKind::Agent) => "Agent".to_string(),
                                            None => String::new(),
                                        });
                                        form_pattern.set(edit_rule.pattern.clone().unwrap_or_default());
                                        form_project.set(edit_rule.project.clone().unwrap_or_default());
                                        form_effect.set(format!("{:?}", edit_rule.effect));
                                        editing_id.set(Some(edit_rule.id.clone()));
                                        form_error.set(None);
                                        confirm_delete.set(None);
                                    })>"Ubah"</PawsButton>
                                    <PawsButton variant="danger" size="sm" on_click=Callback::new(move |_| {
                                        if confirm_delete.get().as_deref() == Some(delete_id.as_str()) {
                                            confirm_delete.set(None);
                                            let id = delete_id2.clone();
                                            leptos::task::spawn_local(async move {
                                                if delete_policy_rule(&id).await.is_err() {
                                                    form_error.set(Some("Gagal menghapus aturan.".to_string()));
                                                }
                                            });
                                        } else {
                                            confirm_delete.set(Some(delete_id.clone()));
                                        }
                                    })>{move || if confirm_delete.get().as_deref() == Some(delete_id3.as_str()) { "Yakin hapus?" } else { "Hapus" }}</PawsButton>
                                </span>
                            </div>
                        }
                    }
                />
                <h3 class="panel-subtitle">"AUDIT LOG"</h3>
                <For
                    each=move || {
                        let mut audit = store.with(|s| s.policy_audit());
                        audit.reverse();
                        audit
                    }
                    key=|a| a.id.clone()
                    children=move |entry| {
                        let tone = match entry.decision {
                            PolicyDecision::Permitted => "success",
                            PolicyDecision::Refused => "warning",
                            PolicyDecision::Failed => "danger",
                        };
                        view! {
                            <div class="list-row">
                                <PawsBadge text=entry.decision.label().to_string() tone=tone/>
                                <span class="list-row-title">{format!("{} · {:?} · {} · {}", entry.tool, entry.initiator, redact_secrets(&entry.command).0, redact_secrets(&entry.reason).0)}</span>
                                <span class="list-row-meta">{format!("aturan: {} · {}", entry.rule_id.clone().unwrap_or_default(), entry.time)}</span>
                            </div>
                        }
                    }
                />
                </PawsCardContent>
            </PawsCard>

            <p class="muted">
                {move || {
                    let n = store.with(|s| s.pending_approval_count());
                    format!("{n} menunggu keputusan")
                }}
            </p>

            <div class="stagger">
                <For
                    each=move || {
                        store.with(|s| {
                            s.approvals()
                                .into_iter()
                                .filter(|a| a.status == ApprovalStatus::Pending)
                                .collect::<Vec<_>>()
                        })
                    }
                    key=|a| a.id.clone()
                    children=move |approval| {
                        let id_approve = approval.id.clone();
                        let id_reject = approval.id.clone();
                        let risk_label = format!("Risiko: {}", approval.risk.label());
                        view! {
                            <PawsCard>
                                <PawsCardContent>
                                <div style="display: flex; gap: 8px; align-items: center;">
                                    <strong>{approval.agent}</strong>
                                    <span class="muted">{format!("diminta {}", approval.time)}</span>
                                    <span style="flex: 1;"/>
                                    <PawsBadge text=risk_label tone=risk_tone(approval.risk)/>
                                </div>
                                <h2 class="panel-title" style="margin-top: 8px;">{approval.title}</h2>
                                <p class="muted">{approval.reason}</p>
                                <p class="muted">{"Perintah persis: "}<code>{redact_secrets(&approval.command).0}</code></p>
                                <div style="display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap;">
                                    <PawsButton on_click=Callback::new(move |_| {
                                        // Bump the sequence so the
                                        // confirm dialog below is
                                        // rebuilt (fresh mount) even
                                        // if it was closed with Esc
                                        // or a backdrop click before.
                                        confirm_seq.update(|n| *n += 1);
                                        let seq = confirm_seq.get_untracked();
                                        confirming.set(Some((id_approve.clone(), seq)));
                                        confirm_show.set(true);
                                    })>"Setujui"</PawsButton>
                                    <PawsButton variant="secondary" on_click=Callback::new(move |_| decide(id_reject.clone(), false))>"Tolak"</PawsButton>
                                    <PawsButton variant="secondary" title="Selalu izinkan (person; routine tetap ditolak)".to_string() on_click=Callback::new(move |_| {
                                        let cmd = approval.command.clone();
                                        let tool = if cmd.starts_with("zapsend") { "send_transfer" } else if cmd.starts_with("sebarin") { "publish_social" } else if cmd.contains("email") { "send_mail" } else { "create_task" };
                                        // Scope the rule to the first
                                        // live project, not the seed id.
                                        let pid = store.with(|st| st.projects().into_iter().next().map(|p| p.id).unwrap_or_default());
                                        store.update(|s| { s.set_always_allow(tool, &cmd, &pid); });
                                    })>"Selalu izinkan"</PawsButton>
                                </div>
                                </PawsCardContent>
                            </PawsCard>
                        }
                    }
                />
            </div>
            <Show when=move || store.with(|s| s.pending_approval_count()) == 0 fallback=|| ()>
                <PawsCard>
                    <PawsCardContent>
                    <p style="margin: 0;">"Tidak ada tindakan menunggu persetujuan."</p>
                    <p class="muted">"Antrean ini hanya terisi dari aksi nyata: draft sosial yang dibuat di " <A href="/social">"Sosial"</A> ", transfer yang dibuat di " <A href="/transfers">"Transfer"</A> ", atau email yang dikirim agent/routine lewat " <A href="/mail">"Mail"</A> ". Keputusan yang sudah dibuat tercatat di riwayat di bawah."</p>
                    </PawsCardContent>
                </PawsCard>
            </Show>

            {move || {
                // Rebuilt whenever `confirming` changes, so the
                // dialog always mounts fresh with `show` true (see
                // the note on `confirming` above). The dialog's
                // own buttons reset `show`; Esc/backdrop closes
                // leave it true, and the next "Setujui" click
                // bumps the sequence, which rebuilds this block.
                let Some((id, _)) = confirming.get() else {
                    return view! { <></> }.into_any();
                };
                let approval = store.with(|s| s.approvals().into_iter().find(|a| a.id == id));
                match approval {
                    Some(item) => {
                        let confirm_id = item.id.clone();
                        let title = format!("Setujui: {}?", item.title);
                        let body = consequence(&item.id);
                        view! {
                            <PawsDialog
                                show=confirm_show
                                title=title
                                body=body
                                confirm_label="Ya, setujui"
                                on_confirm=Callback::new(move |_| decide(confirm_id.clone(), true))
                            />
                        }
                        .into_any()
                    }
                    None => view! { <p>"Item tidak ditemukan."</p> }.into_any(),
                }
            }}

            <Show when=move || last_decision.get().is_some() fallback=|| ()>
                <div class="toast" role="status" aria-live="polite">
                    {move || {
                        let (id, approved) = last_decision.get().unwrap_or_default();
                        let label = if approved { "Disetujui." } else { "Ditolak." };
                        view! {
                            <span style="flex: 1;">{label} " Keputusan tercatat di riwayat."</span>
                            <button class="btn" on:click=move |_| {
                                store.update(|s| { s.undo_approval(&id); });
                                last_decision.set(None);
                            }>"Urungkan"</button>
                            <button class="btn" on:click=move |_| last_decision.set(None)>"Tutup"</button>
                        }
                    }}
                </div>
            </Show>

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Riwayat keputusan"</PawsCardTitle>
                </PawsCardHeader>
                <PawsCardContent>
                <For
                    each=move || {
                        store.with(|s| {
                            s.approvals()
                                .into_iter()
                                .filter(|a| a.status != ApprovalStatus::Pending)
                                .collect::<Vec<_>>()
                        })
                    }
                    key=|a| a.id.clone()
                    children=move |approval| {
                        let tone = if approval.status == ApprovalStatus::Approved {
                            "success"
                        } else {
                            "danger"
                        };
                        view! {
                            <div class="list-row">
                                <span class="list-row-meta" style="min-width: 64px;">{approval.decided}</span>
                                <span class="list-row-title">{approval.title}</span>
                                <PawsBadge text=approval.status.label() tone=tone/>
                            </div>
                        }
                    }
                />
                </PawsCardContent>
            </PawsCard>
        </div>
    }
}
