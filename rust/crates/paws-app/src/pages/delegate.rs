use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_query_map;
use paws_core::{MemoryStore, OwnerState, Priority, RunnerId, TaskUpdate, WorkspaceStore};

use crate::components::{agent_pose, Badge, PageHeader};
use crate::sync;

const PRIORITIES: [(Priority, &str); 4] = [
    (Priority::Low, "Low"),
    (Priority::Medium, "Medium"),
    (Priority::High, "High"),
    (Priority::Urgent, "Urgent"),
];

/// Phase 13: which external runner should do the delegated work.
/// `None` is "Otomatis": whichever runner (mus or Hermes) claims
/// the queue item first. A routed item can only be claimed by
/// that runner.
const RUNNERS: [(Option<RunnerId>, &str); 3] = [
    (None, "Otomatis"),
    (Some(RunnerId::Mus), "mus"),
    (Some(RunnerId::Hermes), "Hermes (Meow)"),
];

/// Delegate panel: "Ask an agent" from the command palette and
/// "Beri tugas" from an agent profile both land here. Pick a task
/// title, an agent, and a priority; Delegasikan creates the task in
/// Paws Rewrite and assigns it to the agent. Assignment and working
/// status only: no agent reply text is ever fabricated, and the
/// agent does not start working for real in this phase.
#[component]
pub fn DelegatePage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let query_map = use_query_map();
    let preselected = query_map
        .read()
        .get("agent")
        .unwrap_or_else(|| "task-agent".to_string());

    let title = RwSignal::new(String::new());
    let agent_id = RwSignal::new(preselected);
    let priority = RwSignal::new(Priority::Medium);
    let runner = RwSignal::new(None::<RunnerId>);
    // Phase 16: a selected external A2A agent is (remote id,
    // remote name). While one is selected the local agent radio
    // is unchecked and the Runner picker does not apply: the
    // task is sent to the remote agent instead.
    let a2a_selected = RwSignal::new(None::<(String, String)>);
    let a2a_remotes = RwSignal::new(Vec::<serde_json::Value>::new());
    let a2a_remotes_error = RwSignal::new(None::<String>);
    // Phase 31: a selected invited external agent (relay) is
    // (agent id, agent name). Same exclusivity as the A2A pick:
    // while one is selected the local radio is unchecked and
    // the Runner picker does not apply. The specialist-agent
    // radio still matters: it is the tenant the task is
    // delegated under, and the agent's tenant allowlist must
    // contain it.
    let ext_selected = RwSignal::new(None::<(String, String)>);
    let ext_agents = RwSignal::new(Vec::<serde_json::Value>::new());
    let ext_agents_error = RwSignal::new(None::<String>);
    // Audit UI/UX 7 Des 2026 (#8): daftar agent luar dimuat async
    // saat halaman dibuka. Tanpa sinyal loading, daftar yang masih
    // kosong langsung dirender sebagai "Belum ada agent luar"
    // (false empty state). Sinyal ini dibaca fallback di bawah.
    let a2a_loading = RwSignal::new(true);
    let ext_loading = RwSignal::new(true);
    let delegate_error = RwSignal::new(None::<String>);
    let done = RwSignal::new(None::<(String, String, String)>);

    // Phase 16: registered remote agents, loaded once when the
    // page opens. A failed fetch is shown, never silently
    // treated as "no remotes".
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            match sync::fetch_a2a_remotes().await {
                Ok(value) => {
                    let remotes = value
                        .get("remotes")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    a2a_remotes.set(remotes);
                    a2a_remotes_error.set(None);
                }
                Err(e) => a2a_remotes_error.set(Some(e)),
            }
            a2a_loading.set(false);
        });
        // Phase 31: invited external agents, same load-on-open.
        leptos::task::spawn_local(async move {
            match sync::fetch_external_agents().await {
                Ok(value) => {
                    let agents = value
                        .get("agents")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    ext_agents.set(agents);
                    ext_agents_error.set(None);
                }
                Err(e) => ext_agents_error.set(Some(e)),
            }
            ext_loading.set(false);
        });
    });

    let delegate = move || {
        let task_title = title.get().trim().to_string();
        if task_title.is_empty() {
            return;
        }
        // Audit UI/UX 7 Des 2026 (#14): delegasi bersifat sinkron
        // (satu klik = satu task baru). Sesudah sukses, kartu "Tugas
        // didelegasikan" tampil tapi form tetap terpasang, jadi klik
        // kedua / Enter kedua membuat task duplikat dengan judul
        // sama. Tolak klik lanjutan sampai pengguna mengetik judul
        // baru (on:input di bawah membersihkan `done`).
        if done.get().is_some() {
            return;
        }
        delegate_error.set(None);
        let prio = priority.get();
        let mut new_id = String::new();
        let mut project_id = String::new();
        // Phase 31: an invited external agent (relay) is
        // delegated by NAME (so the board shows the agent name
        // as assignee) via delegate_task_external; the agent id
        // rides in the queue item and the specialist-agent radio
        // is the tenant. A `None` return means the delegation
        // was refused (tenant outside the allowlist, task room
        // outside scope, or agent revoked): the task itself was
        // already created above, so report it and stop instead
        // of showing a fake success.
        if let Some((ea_id, ea_name)) = ext_selected.get() {
            let tenant = agent_id.get();
            let mut delegated = false;
            store.update(|s| {
                project_id = s
                    .projects()
                    .into_iter()
                    .next()
                    .map(|p| p.id)
                    .unwrap_or_else(|| s.add_project("Paws Rewrite"));
                new_id = s.add_task(&project_id, &task_title);
                s.update_task(
                    &new_id,
                    TaskUpdate {
                        priority: Some(prio),
                        ..Default::default()
                    },
                );
                delegated = s
                    .delegate_task_external(&new_id, &ea_name, &ea_id, &tenant)
                    .is_some();
            });
            if delegated {
                delegate_error.set(None);
                done.set(Some((new_id, ea_name, project_id)));
            } else {
                delegate_error.set(Some(format!(
                    "Tugas dibuat, tapi tidak bisa didelegasikan ke {ea_name}: tenant di luar izin, room di luar scope, atau agent dicabut. Periksa undangan agent di Settings."
                )));
            }
            return;
        }
        // Phase 16: an external A2A remote is delegated by its
        // NAME (so the board shows the remote name as assignee)
        // via delegate_task_a2a; the remote id rides in the
        // queue item. Otherwise the existing local flow runs.
        if let Some((remote_id, remote_name)) = a2a_selected.get() {
            store.update(|s| {
                project_id = s
                    .projects()
                    .into_iter()
                    .next()
                    .map(|p| p.id)
                    .unwrap_or_else(|| s.add_project("Paws Rewrite"));
                new_id = s.add_task(&project_id, &task_title);
                s.update_task(
                    &new_id,
                    TaskUpdate {
                        priority: Some(prio),
                        ..Default::default()
                    },
                );
                s.delegate_task_a2a(&new_id, &remote_name, &remote_id);
            });
            done.set(Some((new_id, remote_name, project_id)));
            return;
        }
        let agent = agent_id.get();
        let agent_name = store
            .with(|s| s.agent(&agent).map(|a| a.name.to_string()))
            .unwrap_or_else(|| agent.clone());
        store.update(|s| {
            project_id = s
                .projects()
                .into_iter()
                .next()
                .map(|p| p.id)
                .unwrap_or_else(|| s.add_project("Paws Rewrite"));
            new_id = s.add_task(&project_id, &task_title);
            s.update_task(
                &new_id,
                TaskUpdate {
                    priority: Some(prio),
                    ..Default::default()
                },
            );
            s.delegate_task_with_runner(&new_id, &agent_name, runner.get());
        });
        done.set(Some((new_id, agent_name, project_id)));
    };

    view! {
        <div class="page">
            <PageHeader title="Delegasikan tugas" subtitle="Tanya agent · pilih agent, tulis tugasnya, delegasikan."/>
            <p class="muted">"Delegasi menugaskan task ke agent dan mencatatnya di log delegasi; agent tampil sebagai assignee dengan status bekerja. Delegasi masuk antrean FIFO agent (satu run per agent, bukan instan), dan satu tugas punya satu pemilik yang bisa di-Stop/Resume/Reassign/Archive. Agent tidak membalas di sini."</p>

            <section class="card">
                <h2 class="panel-title">"Tugas"</h2>
                <input
                    type="text"
                    placeholder="Tulis tugasnya..."
                    prop:value=move || title.get()
                    on:input=move |ev| {
                        title.set(event_target_value(&ev));
                        // Judul baru = delegasi baru: bersihkan kartu
                        // sukses sebelumnya supaya tombol aktif lagi
                        // (lihat guard `done` di delegate()).
                        done.set(None);
                    }
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            delegate();
                        }
                    }
                    style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                />

                <h2 class="panel-title panel-title-spaced">"Pilih agent"</h2>
                <div class="grid-3">
                    <For
                        each=move || store.with(|s| s.agents())
                        key=|a| a.id
                        children=move |agent| {
                            let id = agent.id.to_string();
                            let id_for_class = id.clone();
                            let id_for_checked = id.clone();
                            let id_for_change = id.clone();
                            view! {
                                <label class="card" style="cursor: pointer; display: flex; gap: 8px; align-items: center; padding: 12px;" class:selected-agent=move || agent_id.get() == id_for_class>
                                    <input
                                        type="radio"
                                        name="delegate-agent"
                                        value=id.clone()
                                        checked=move || a2a_selected.get().is_none() && ext_selected.get().is_none() && agent_id.get() == id_for_checked
                                        on:change=move |_| {
                                            a2a_selected.set(None);
                                            ext_selected.set(None);
                                            agent_id.set(id_for_change.clone());
                                        }
                                    />
                                    <img src=format!("/assets/{}.png", agent_pose(agent.id)) alt=format!("Blob {}", agent.name) width=32 height=32 style="width: 32px; height: 32px; object-fit: contain; flex-shrink: 0;"/>
                                    <span>
                                        <strong>{agent.name}</strong>
                                        <br/>
                                        <span class="muted">{agent.status.label()}</span>
                                    </span>
                                </label>
                            }
                        }
                    />
                </div>

                <h2 class="panel-title panel-title-spaced">"Runner"</h2>
                <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                    <For
                        each=move || RUNNERS.to_vec()
                        key=|(_, label)| *label
                        children=move |(value, label)| {
                            view! {
                                <button
                                    class="pill"
                                    class:pill-primary=move || runner.get() == value
                                    on:click=move |_| runner.set(value)
                                >{label}</button>
                            }
                        }
                    />
                </div>
                <p class="muted">"Otomatis: runner pertama yang claim (mus atau Hermes) yang mengerjakan. Pilih mus atau Hermes untuk mengunci tugas ke runner itu; runner lain tidak bisa claim. Status kedua runner ada di Settings, Agent Runner."</p>

                <h2 class="panel-title panel-title-spaced">"Agent A2A eksternal"</h2>
                <Show
                    when=move || a2a_remotes_error.get().is_some()
                    fallback=move || view! { <></> }
                >
                    <p class="muted">{move || a2a_remotes_error.get().unwrap_or_default()}</p>
                </Show>
                <Show
                    when=move || !a2a_remotes.get().is_empty()
                    fallback=move || view! {
                        <p class="muted">{if a2a_loading.get() { "Memuat agent luar…" } else { "Belum ada agent luar, tambah di Settings." }}</p>
                    }
                >
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <For
                            each=move || a2a_remotes.get()
                            key=|r| r.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                            children=move |remote| {
                                let id = remote.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = remote.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let id_for_class = id.clone();
                                let name_for_class = name.clone();
                                view! {
                                    <button
                                        class="pill"
                                        class:pill-primary=move || a2a_selected.get().as_ref().map(|(rid, _)| rid == &id_for_class).unwrap_or(false)
                                        on:click=move |_| {
                                            ext_selected.set(None);
                                            a2a_selected.set(Some((id.clone(), name.clone())));
                                        }
                                    >{name_for_class}</button>
                                }
                            }
                        />
                    </div>
                </Show>
                <Show
                    when=move || a2a_selected.get().is_some()
                    fallback=move || view! { <></> }
                >
                    <p class="muted">{move || {
                        let (id, name) = a2a_selected.get().unwrap_or_default();
                        let endpoint = a2a_remotes.get().into_iter()
                            .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                            .and_then(|r| r.get("endpoint_url").and_then(|v| v.as_str()).map(str::to_string))
                            .unwrap_or_default();
                        let binding = a2a_remotes.get().into_iter()
                            .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                            .and_then(|r| r.get("protocol_binding").and_then(|v| v.as_str()).map(str::to_string))
                            .unwrap_or_default();
                        format!("Mengirim ke {name} di {endpoint} ({binding}). Pilihan Runner di atas tidak berlaku untuk agent luar.")
                    }}</p>
                </Show>

                <h2 class="panel-title panel-title-spaced">"Agent luar (relay)"</h2>
                <Show
                    when=move || ext_agents_error.get().is_some()
                    fallback=move || view! { <></> }
                >
                    <p class="muted">{move || ext_agents_error.get().unwrap_or_default()}</p>
                </Show>
                <Show
                    when=move || !ext_agents.get().is_empty()
                    fallback=move || view! {
                        <p class="muted">{if ext_loading.get() { "Memuat agent luar…" } else { "Belum ada agent luar, undang di Settings." }}</p>
                    }
                >
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <For
                            each=move || ext_agents.get()
                            key=|a| a.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                            children=move |agent| {
                                let id = agent.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = agent.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let status = agent.get("status").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let revoked = status == "Dicabut";
                                let id_for_class = id.clone();
                                let name_for_class = name.clone();
                                view! {
                                    <button
                                        class="pill"
                                        disabled=revoked
                                        class:pill-primary=move || ext_selected.get().as_ref().map(|(aid, _)| aid == &id_for_class).unwrap_or(false)
                                        on:click=move |_| {
                                            a2a_selected.set(None);
                                            ext_selected.set(Some((id.clone(), name.clone())));
                                        }
                                    >{format!("{name_for_class}{}", if revoked { " (dicabut)" } else { "" })}</button>
                                }
                            }
                        />
                    </div>
                </Show>
                <Show
                    when=move || ext_selected.get().is_some()
                    fallback=move || view! { <></> }
                >
                    <p class="muted">{move || {
                        let (id, name) = ext_selected.get().unwrap_or_default();
                        let agent = ext_agents.get().into_iter()
                            .find(|a| a.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
                        let require_approval = agent
                            .as_ref()
                            .and_then(|a| a.get("require_approval"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        format!(
                            "Mengirim ke {name} lewat relay (runner external). Agent mengambil tugas dari antrean dengan tokennya. {}. Pilihan Runner di atas tidak berlaku; agent spesialis di atas adalah tenant tugas ini.",
                            if require_approval { "Hasilnya masuk Persetujuan dulu." } else { "Hasilnya langsung Done." }
                        )
                    }}</p>
                </Show>

                <h2 class="panel-title panel-title-spaced">"Prioritas"</h2>
                <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                    <For
                        each=move || PRIORITIES.to_vec()
                        key=|(_, label)| *label
                        children=move |(value, label)| {
                            view! {
                                <button
                                    class="pill"
                                    class:pill-primary=move || priority.get() == value
                                    on:click=move |_| priority.set(value)
                                >{label}</button>
                            }
                        }
                    />
                </div>

                <div style="display: flex; gap: 8px; margin-top: 16px;">
                    <button class="btn btn-primary" disabled=move || done.get().is_some() on:click=move |_| delegate()>"Delegasikan"</button>
                    <A href="/agents" attr:class="btn">"Batal"</A>
                </div>
                <Show
                    when=move || delegate_error.get().is_some()
                    fallback=move || view! { <></> }
                >
                    <p class="muted">{move || delegate_error.get().unwrap_or_default()}</p>
                </Show>
            </section>

            <Show when=move || done.get().is_some() fallback=|| ()>
                <section class="card">
                    {move || {
                        let (_task_id, agent_name, project_id) = done.get().unwrap_or_default();
                        view! {
                            <div>
                                <h2 class="panel-title">"Tugas didelegasikan"</h2>
                                <p>
                                    {format!("\"{}\" ditugaskan ke {}. ", title.get(), agent_name)}
                                    <Badge text="Agent sedang bekerja" tone="info"/>
                                </p>
                                <p class="muted">"Task muncul di Board dengan agent sebagai assignee, dan di log delegasi profil agent. Tugas masuk antrean FIFO agent (lihat Agent Directory), bukan dieksekusi instan. Tidak ada balasan agent yang dibuat."</p>
                                <div style="display: flex; gap: 8px;">
                                    <A href=format!("/project/{}/board", project_id.clone()) attr:class="btn btn-primary">"Lihat di Board"</A>
                                    <A href="/agents" attr:class="btn">"Agent Directory"</A>
                                </div>
                            </div>
                        }
                    }}
                </section>
            </Show>

            <section class="card">
                <h2 class="panel-title">"Pemilik tugas (satu pemilik per tugas)"</h2>
                <p class="muted">"Satu tugas, satu pemilik yang bertanggung jawab. Reassign memindahkan kepemilikan dan tercatat di log aktivitas."</p>
                {move || {
                    store.with(|s| s.task_owners())
                        .into_iter()
                        .map(|own| {
                        let tid_stop = own.task_id.clone();
                        let tid_resume = own.task_id.clone();
                        let tid_archive = own.task_id.clone();
                        let tid_reassign = own.task_id.clone();
                        let is_paused = own.state == OwnerState::Paused;
                        let is_archived = own.state == OwnerState::Archived;
                        view! {
                            <div class="list-row" style="align-items: flex-start;">
                                <div style="flex: 1; min-width: 0;">
                                    <span class="list-row-title">{format!("{} · pemilik {}", own.task_id, own.owner)}</span>
                                    <br/>
                                    <Badge text=own.state.label().to_string() tone=if is_archived { "" } else if is_paused { "warning" } else { "info" }/>
                                </div>
                                <span style="display: flex; gap: 6px; flex-wrap: wrap;">
                                    {(!is_paused && !is_archived).then(|| view! {
                                        <button class="btn" on:click=move |_| { let id = tid_stop.clone(); store.update(|s| { s.stop_task(&id); }); }>"Stop"</button>
                                    })}
                                    {is_paused.then(|| view! {
                                        <button class="btn" on:click=move |_| { let id = tid_resume.clone(); store.update(|s| { s.resume_task(&id); }); }>"Resume"</button>
                                    })}
                                    <button class="btn" on:click=move |_| {
                                        let id = tid_reassign.clone();
                                        let agents = store.with(|s| s.agents());
                                        let next = agents.into_iter().find(|a| a.name != own.owner).map(|a| a.name.to_string()).unwrap_or_else(|| "Task Agent".to_string());
                                        store.update(|s| { s.reassign_task(&id, &next); });
                                    }>"Reassign ke agent lain"</button>
                                    {(!is_archived).then(|| view! {
                                        <button class="btn" on:click=move |_| { let id = tid_archive.clone(); store.update(|s| { s.archive_task(&id); }); }>"Archive"</button>
                                    })}
                                </span>
                            </div>
                        }
                    })
                        .collect::<Vec<_>>()
                }}
            </section>

            <section class="card">
                <h2 class="panel-title">"Log delegasi sesi ini"</h2>
                <For
                    each=move || store.with(|s| s.delegations())
                    key=|d| d.id.clone()
                    children=move |entry| {
                        view! {
                            <div class="list-row">
                                <span class="list-row-meta">{entry.time}</span>
                                <span class="list-row-title"><strong>{entry.agent}</strong> {format!(" · {} · {}", entry.task_title, entry.result)}</span>
                            </div>
                        }
                    }
                />
                <Show when=move || store.with(|s| s.delegations()).is_empty() fallback=|| ()>
                    <p class="muted">"Belum ada delegasi di sesi ini."</p>
                </Show>
            </section>
        </div>
    }
}
