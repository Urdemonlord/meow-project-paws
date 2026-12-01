use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{
    screen_research_draft, AgentStatus, MemoryStore, PermissionKey, TaskUpdate, VerificationReport,
    VerificationVerdict, WorkspaceStore,
};

use crate::components::{agent_pose, Badge, PageHeader};

/// One permission toggle row: label, subtext, store key, current value.
fn permission_rows(
    agent_id: &str,
    store: RwSignal<MemoryStore>,
) -> Vec<(&'static str, &'static str, PermissionKey, bool)> {
    let permission = store.with(|s| s.agent_permission(agent_id));
    let (move_todo, prioritize, send, delete) = match permission {
        Some(p) => (
            p.move_todo,
            p.prioritize,
            p.send_without_approval,
            p.delete_task,
        ),
        None => (false, false, false, false),
    };
    vec![
        (
            "Boleh memindahkan todo sendiri",
            "pindahkan kartu begitu kerjaan berubah",
            PermissionKey::MoveTodo,
            move_todo,
        ),
        (
            "Boleh memberi prioritas",
            "tandai task Tinggi / Sedang / Rendah",
            PermissionKey::Prioritize,
            prioritize,
        ),
        (
            "Boleh mengirim pesan tanpa persetujuan",
            "pesan agent langsung tampil di room",
            PermissionKey::SendWithoutApproval,
            send,
        ),
        (
            "Boleh menghapus task",
            "hapus kartu dari Board",
            PermissionKey::DeleteTask,
            delete,
        ),
    ]
}

/// Agent profile page, `/agents/:id`. Header, capabilities, tools,
/// instructions, permissions (live store toggles), work history,
/// reports, workspace, live assigned tasks, and the delegation log.
/// Phase 10: capabilities, tools, and instructions live in the
/// stored agent definition (editable here, persisted); history and
/// reports are computed from live delegations, tasks, and queue.
#[component]
pub fn AgentProfilePage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let params = use_params_map();
    let agent_id = move || {
        params
            .read()
            .get("id")
            .unwrap_or_else(|| "task-agent".to_string())
    };
    let agent = move || store.with(|s| s.agent(&agent_id()));
    // Phase 11 (A19): the fast research-draft screen, Research
    // Agent only. Stateless: the report is computed on demand
    // and never stored.
    let verifier_draft = RwSignal::new(String::new());
    let verifier_sources = RwSignal::new(String::new());
    let verifier_report: RwSignal<Option<VerificationReport>> = RwSignal::new(None);
    // Profile editing: capabilities one per line, tools comma
    // separated, instructions free text. Saved to the stored
    // agent definition via `update_agent_profile`.
    let profile_editing = RwSignal::new(false);
    let edit_caps = RwSignal::new(String::new());
    let edit_tools = RwSignal::new(String::new());
    let edit_instructions = RwSignal::new(String::new());

    view! {
        <div class="page">
            {move || {
                let Some(agent) = agent() else {
                    return view! {
                        <div class="page">
                            <PageHeader title="Agent tidak ditemukan" subtitle="Periksa kembali tautan dari Agent Directory."/>
                            <p class="muted">"Tidak ada agent dengan id itu. Kembali ke " <A href="/agents">"Agent Directory"</A> "."</p>
                        </div>
                    }
                    .into_any();
                };
                let status_tone = if agent.status == AgentStatus::Active { "success" } else { "" };
                let delegate_href = format!("/delegate?agent={}", agent.id);
                // Copy closures (StoredValue + RwSignal are Copy), so
                // the nested For/Show closures below can move them on
                // every re-render without turning this closure FnOnce.
                let agent_name_value = StoredValue::new(agent.name.to_string());
                let agent_id_value = StoredValue::new(agent.id.to_string());
                let assigned_tasks = move || {
                    let name = agent_name_value.get_value();
                    store.with(|s| s.tasks_for_agent(&name))
                };
                let delegation_log = move || {
                    let name = agent_name_value.get_value();
                    store.with(|s| {
                        s.delegations()
                            .into_iter()
                            .filter(|d| d.agent == name)
                            .collect::<Vec<_>>()
                    })
                };
                let assigned_count = assigned_tasks().len();
                view! {
                    <div class="page">
                        <PageHeader title=format!("Agent Profile, {}", agent.name) subtitle=format!("Agent Directory / {} · panggil dengan @{} di Room", agent.name, agent.name)/>
                        <section class="card">
                            <div class="agent-head">
                                <img src=format!("/assets/{}.png", agent_pose(agent.id)) alt=format!("Pose Mochi {}", agent.name) width=64 height=64 style="width: 64px; height: 64px; object-fit: contain; flex-shrink: 0;"/>
                                <div style="flex: 1; min-width: 0;">
                                    <h2 class="panel-title" style="font-size: 22px;">{agent.name}</h2>
                                    <div style="display: flex; gap: 4px; margin: 4px 0;">
                                        <Badge text=agent.status.label() tone=status_tone/>
                                    </div>
                                    <p class="muted">{agent.specialty}</p>
                                    <p class="muted">{move || {
                                        let name = agent_name_value.get_value();
                                        let assigned = store.with(|s| s.tasks_for_agent(&name).len());
                                        let done = store.with(|s| s.tasks_for_agent(&name).into_iter().filter(|t| t.status == paws_core::TaskStatus::Done).count());
                                        let log = store.with(|s| s.delegations().into_iter().filter(|d| d.agent == name).count());
                                        format!("{} tugas ditugaskan · {} selesai · {} delegasi", assigned, done, log)
                                    }}</p>
                                </div>
                                <div style="display: flex; gap: 8px;">
                                    <A href=delegate_href attr:class="btn btn-primary">"Beri tugas"</A>
                                    <A href=format!("/channel/{}", agent.id) attr:class="btn">"Buka channel 1:1"</A>
                                </div>
                            </div>
                        </section>

                        <section class="card">
                            <h2 class="panel-title">"8 permukaan"</h2>
                            <p class="muted">"Conversations, Routines, Memory, Skills, Apps, Computer, Approvals, Activity (CopilotKit). Tiap permukaan memetakan ke modul Paws yang sudah ada."</p>
                            <div style="display: flex; gap: 6px; flex-wrap: wrap;">
                                {move || {
                                    let href = store.with(|st| {
                                        st.rooms().into_iter().next().map(|r| format!("/project/{}/room/{}", r.project_id, r.id)).unwrap_or_else(|| "/".to_string())
                                    });
                                    view! { <A href=href attr:class="chip">"Conversations"</A> }
                                }}
                                <A href="/routines" attr:class="chip">"Routines"</A>
                                <A href="/skills" attr:class="chip">"Memory"</A>
                                <A href="/skills" attr:class="chip">"Skills"</A>
                                <A href="/agents" attr:class="chip">"Apps"</A>
                                <a href="#ruang-kerja" class="chip">"Computer"</a>
                                <A href="/approvals" attr:class="chip">"Approvals"</A>
                                <a href="#aktivitas" class="chip">"Activity"</a>
                            </div>
                            {move || {
                                let inbox = store.with(|s| s.inbox_count(&agent_id_value.get_value()));
                                view! {
                                    <p class="muted" style="margin-top: 8px;">
                                        {format!("Inbox: {} belum dibaca.", inbox)}
                                    </p>
                                }
                            }}
                        </section>

                        <div class="grid-2">
                            <div>
                                <section class="card">
                                    <h2 class="panel-title">"Kemampuan"</h2>
                                    <Show
                                        when=move || !profile_editing.get()
                                        fallback=move || view! {
                                            <div style="display: flex; flex-direction: column; gap: 8px;">
                                                <label class="muted">"Satu kemampuan per baris"</label>
                                                <textarea
                                                    rows=6
                                                    prop:value=move || edit_caps.get()
                                                    on:input=move |ev| edit_caps.set(event_target_value(&ev))
                                                    style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                />
                                                <label class="muted">"Tools, dipisah koma"</label>
                                                <input
                                                    type="text"
                                                    prop:value=move || edit_tools.get()
                                                    on:input=move |ev| edit_tools.set(event_target_value(&ev))
                                                    style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                />
                                                <label class="muted">"Instruksi"</label>
                                                <textarea
                                                    rows=6
                                                    prop:value=move || edit_instructions.get()
                                                    on:input=move |ev| edit_instructions.set(event_target_value(&ev))
                                                    style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                />
                                                <div style="display: flex; gap: 8px;">
                                                    <button class="btn btn-primary" on:click=move |_| {
                                                        let id = agent_id_value.get_value();
                                                        let caps: Vec<String> = edit_caps.get().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                                                        let tools: Vec<String> = edit_tools.get().split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
                                                        let instructions = edit_instructions.get();
                                                        store.update(|st| { st.update_agent_profile(&id, caps, tools, &instructions); });
                                                        profile_editing.set(false);
                                                    }>"Simpan profil"</button>
                                                    <button class="btn" on:click=move |_| profile_editing.set(false)>"Batal"</button>
                                                </div>
                                            </div>
                                        }
                                    >
                                        <div>
                                            <ul class="agent-list">
                                                <For
                                                    each=move || {
                                                        let def = store.with(|st| st.agent_definition(&agent_id_value.get_value()));
                                                        def.capabilities
                                                    }
                                                    key=|c| c.clone()
                                                    children=move |item| view! { <li>{item}</li> }
                                                />
                                            </ul>
                                            <button class="btn" on:click=move |_| {
                                                let def = store.with(|st| st.agent_definition(&agent_id_value.get_value()));
                                                edit_caps.set(def.capabilities.join("\n"));
                                                edit_tools.set(def.tools.join(", "));
                                                edit_instructions.set(def.instructions.clone());
                                                profile_editing.set(true);
                                            }>"Ubah profil"</button>
                                        </div>
                                    </Show>
                                </section>
                                <section class="card">
                                    <h2 class="panel-title">"Tools"</h2>
                                    <p>
                                        <For
                                            each=move || {
                                                let def = store.with(|st| st.agent_definition(&agent_id_value.get_value()));
                                                def.tools
                                            }
                                            key=|t| t.clone()
                                            children=move |tool| view! { <span class="chip">{tool}</span> }
                                        />
                                    </p>
                                    <p class="muted">"Tools adalah modul Paws yang boleh dipakai agent ini, diatur di Permission di kanan."</p>
                                </section>
                                <section class="card">
                                    <h2 class="panel-title">"Instruksi"</h2>
                                    <p class="muted">{move || {
                                        let def = store.with(|st| st.agent_definition(&agent_id_value.get_value()));
                                        def.instructions
                                    }}</p>
                                </section>
                            </div>
                            <div>
                                <section class="card">
                                    <h2 class="panel-title">"Permission"</h2>
                                    <p class="muted">"Hanya Founder yang boleh mengubah permission."</p>
                                    <For
                                        each=move || {
                                            let id = agent_id_value.get_value();
                                            permission_rows(&id, store)
                                        }
                                        key=|(label, _, _, _)| *label
                                        children=move |(label, sub, key, value)| {
                                            let agent_id_toggle = agent_id_value.get_value();
                                            view! {
                                                <label class="toggle-row" style="cursor: pointer">
                                                    <input
                                                        type="checkbox"
                                                        checked=value
                                                        on:change=move |ev| {
                                                            let checked = event_target_checked(&ev);
                                                            store.update(|s| {
                                                                s.set_agent_permission(&agent_id_toggle, key, checked);
                                                            });
                                                        }
                                                    />
                                                    <span class="list-row-title"><strong>{label}</strong><br/><span class="muted">{sub}</span></span>
                                                </label>
                                            }
                                        }
                                    />
                                </section>
                                <section class="card">
                                    <h2 class="panel-title">"Riwayat pekerjaan"</h2>
                                    <p class="muted">"Delegasi terbaru ke agent ini, dari log delegasi."</p>
                                    <For
                                        each=move || {
                                            let name = agent_name_value.get_value();
                                            let mut log = store.with(|st| st.delegations().into_iter().filter(|d| d.agent == name).collect::<Vec<_>>());
                                            log.reverse();
                                            log.truncate(6);
                                            log
                                        }
                                        key=|d| d.id.clone()
                                        children=move |entry| {
                                            view! {
                                                <div class="list-row">
                                                    <span class="list-row-meta" style="min-width: 64px;">{entry.time}</span>
                                                    <span class="list-row-title">{entry.task_title}</span>
                                                    <Badge text=entry.result tone="info"/>
                                                </div>
                                            }
                                        }
                                    />
                                    <Show when=move || delegation_log().is_empty() fallback=|| ()>
                                        <p class="muted">"Belum ada riwayat pekerjaan untuk agent ini."</p>
                                    </Show>
                                </section>
                            </div>
                        </div>

                        <section class="card" id="ruang-kerja">
                            <h2 class="panel-title">"Ruang kerja (Computer)"</h2>
                            <p><strong>{move || {
                                let tasks = store.with(|st| st.tasks().len());
                                let docs = store.with(|st| st.documents().len());
                                let rooms = store.with(|st| st.rooms().len());
                                format!("Folder kerja: {} task, {} dokumen, {} room", tasks, docs, rooms)
                            }}</strong></p>
                            <p>"Komputer: VPS Meow Labs, dipakai bersama semua agent (bukan satu komputer per agent)"</p>
                            {move || {
                                let def = store.with(|s| s.agent_definition(&agent_id_value.get_value()));
                                view! {
                                    <div>
                                        <h3 class="panel-subtitle">"DEFINISI 3 LAPIS"</h3>
                                        <p class="muted">{format!("Runtime: {}", def.runtime)}</p>
                                        <p class="muted">{format!("Jalur workspace: {}", def.workspace_path)}</p>
                                        <p class="muted">{format!("Identitas: pose {}, warna {}", def.pose, def.colour)}</p>
                                        <p class="muted">{format!("Instruksi: {}", def.instructions)}</p>
                                        <p class="muted">{format!("Instruksi repo (AGENTS.md): {}", def.repo_instructions)}</p>
                                    </div>
                                }
                            }}
                            <p class="muted">"Setiap agent punya folder dan tools sendiri di atas komputer workspace yang sama."</p>
                        </section>

                        <Show when=move || agent_id_value.get_value() == "research-agent" fallback=|| ()>
                            <section class="card">
                                <h2 class="panel-title">"Periksa draf riset (layar verifikasi)"</h2>
                                <p class="muted">"Layar cepat sebelum jawaban riset atau browser masuk ke room: menolak frasa instruksi yang terselip di teks tidak tepercaya, menandai klaim berangka tanpa sumber, dan menyamarkan kredensial yang bocor di tampilan. Ini penyaring heuristik, bukan audit model: 'Lolos' berarti tidak ada pola yang ketemu, bukan berarti klaimnya benar. Tidak memakai provider luar dan tidak menyimpan apa pun."</p>
                                <div style="display: flex; flex-direction: column; gap: 8px;">
                                    <textarea
                                        rows=6
                                        placeholder="Tempel draf jawaban riset di sini..."
                                        style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                                        prop:value=move || verifier_draft.get()
                                        on:input=move |ev| verifier_draft.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder="Sumber, dipisah koma (mis. laporan riset, dokumen arsitektur)"
                                        style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                                        prop:value=move || verifier_sources.get()
                                        on:input=move |ev| verifier_sources.set(event_target_value(&ev))
                                    />
                                    <div>
                                        <button class="btn btn-primary" on:click=move |_| {
                                            let draft = verifier_draft.get();
                                            let sources: Vec<String> = verifier_sources.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                            verifier_report.set(Some(screen_research_draft(&draft, &sources)));
                                        }>"Periksa draf"</button>
                                    </div>
                                </div>
                                <Show when=move || verifier_report.get().is_some() fallback=|| ()>
                                    {move || {
                                        let report = verifier_report.get().unwrap_or_else(|| screen_research_draft("", &[]));
                                        let tone = match report.verdict {
                                            VerificationVerdict::Pass => "success",
                                            VerificationVerdict::Review => "warning",
                                            VerificationVerdict::Blocked => "danger",
                                        };
                                        let findings = report.findings.clone();
                                        let findings_empty = findings.is_empty();
                                        let findings_for_list = findings.clone();
                                        view! {
                                            <div style="margin-top: 12px;">
                                                <Badge text=report.verdict.label().to_string() tone=tone/>
                                                <For
                                                    each=move || findings_for_list.clone()
                                                    key=|f| f.detail.clone()
                                                    children=move |finding| {
                                                        view! {
                                                            <p class="muted">{format!("{}: {}", finding.kind, finding.detail)}</p>
                                                        }
                                                    }
                                                />
                                                <Show when=move || findings_empty fallback=|| ()>
                                                    <p class="muted">"Tidak ada pola injeksi, klaim tanpa sumber, atau kredensial yang ketemu."</p>
                                                </Show>
                                                <p class="muted" style="white-space: pre-wrap;">{report.redacted_text.clone()}</p>
                                            </div>
                                        }
                                    }}
                                </Show>
                            </section>
                        </Show>

                        <section class="card" id="aktivitas">
                            <h2 class="panel-title">"Activity"</h2>
                            <p class="muted">"Log aktivitas agent ini: pengiriman, antrean, pengambilan, status run, penyelesaian, serah terima."</p>
                            {move || {
                                let name = agent_name_value.get_value();
                                let events = store.with(|s| s.activity_for_agent(&name));
                                if events.is_empty() {
                                    view! { <p class="muted">"Belum ada aktivitas tercatat untuk agent ini."</p> }.into_any()
                                } else {
                                    view! {
                                        <div>
                                            <For
                                                each=move || {
                                                    let n = agent_name_value.get_value();
                                                    store.with(|s| s.activity_for_agent(&n))
                                                }
                                                key=|e| e.id.clone()
                                                children=move |event| {
                                                    view! {
                                                        <div class="list-row">
                                                            <span class="list-row-meta">{event.time}</span>
                                                            <span class="list-row-title">{format!("{} · {}", event.kind.label(), event.text)}</span>
                                                        </div>
                                                    }
                                                }
                                            />
                                        </div>
                                    }.into_any()
                                }
                            }}
                        </section>

                        <section class="card">
                            <h2 class="panel-title">{format!("Tugas yang ditugaskan ({})", assigned_count)}</h2>
                            <Show when=move || !assigned_tasks().is_empty() fallback=|| view! { <p class="muted">"Belum ada task yang ditugaskan ke agent ini di sesi ini."</p> }>
                                <For
                                    each=assigned_tasks
                                    key=|t| t.id.clone()
                                    children=move |task| {
                                        let board_href = format!("/project/{}/board", task.project_id);
                                        let task_status = task.status.label().to_string();
                                        let cancel_id = task.id.clone();
                                        view! {
                                            <div class="list-row">
                                                <span class="list-row-title"><strong>{task.title}</strong> <span class="muted">{format!("· {}", task_status)}</span></span>
                                                <A href=board_href attr:class="btn">"Lihat di Board"</A>
                                                <button class="btn" on:click=move |_| {
                                                    store.update(|s| {
                                                        s.update_task(&cancel_id, TaskUpdate { assignee: Some(String::new()), ..Default::default() });
                                                    });
                                                }>"Batalkan delegasi"</button>
                                            </div>
                                        }
                                    }
                                />
                            </Show>
                            <p class="muted">"Delegasi bisa dibatalkan dari sini; task-nya tetap ada di Board tanpa assignee."</p>
                        </section>
                    </div>
                }
                .into_any()
            }}
        </div>
    }
}
