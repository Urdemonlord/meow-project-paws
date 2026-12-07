use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{AgentStatus, MemoryStore, Task, TaskStatus, WorkspaceStore};

use crate::app::NowMs;
use crate::components::{Avatar, Badge, ConfirmModal, PageHeader};
use leptos_router::hooks::use_navigate;

/// Project overview, built from the shared store: rooms, board
/// summary, documents, agents, and activity derived from room messages
/// and board tasks. No hardcoded lists; counts come from the store.
#[component]
pub fn ProjectPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // Phase 32: ticking clock for relative message ages (see
    // `NowMs` in `app.rs`).
    let now = use_context::<NowMs>()
        .map(|n| n.0)
        .unwrap_or_else(|| RwSignal::new(js_sys::Date::now() as i64));
    let params = use_params_map();
    let project_id = move || {
        params
            .read()
            .get("id")
            .unwrap_or("paws-rewrite".to_string())
    };
    let project = move || {
        let pid = project_id();
        store.with(|s| s.project(&pid).or_else(|| s.projects().into_iter().next()))
    };
    let has_project = move || project().is_some();
    let navigate = use_navigate();
    // The empty-state fallback closure below takes its own clone:
    // `use_navigate` is Clone but not Copy.
    let navigate_empty = navigate.clone();
    let delete_show = RwSignal::new(false);
    let new_room_name = RwSignal::new(String::new());
    let new_task_title = RwSignal::new(String::new());
    let new_doc_title = RwSignal::new(String::new());
    let rooms = move || store.with(|s| s.rooms_for_project(&project_id()));
    let tasks = move || store.with(|s| s.tasks_for_project(&project_id()));
    let docs = move || {
        let pid = project_id();
        store.with(|s| {
            s.documents()
                .into_iter()
                .filter(|d| d.project_id == pid)
                .collect::<Vec<_>>()
        })
    };
    let agents = move || store.with(|s| s.agents());
    let count = move |status: TaskStatus| tasks().iter().filter(|t| t.status == status).count();
    let progress = move || {
        let all = tasks();
        if all.is_empty() {
            0
        } else {
            let done = all.iter().filter(|t| t.status == TaskStatus::Done).count();
            (done * 100 / all.len()) as u8
        }
    };
    let active_agents = move || {
        agents()
            .iter()
            .filter(|a| a.status == AgentStatus::Active)
            .count()
    };
    // First five board tasks for the summary. Typed explicitly so the
    // view macro never sees a turbofish in an attribute value.
    let first_tasks = move || {
        let mut v: Vec<Task> = tasks();
        v.truncate(5);
        v
    };

    // Activity derived from shared state: recent messages from the
    // project's rooms (newest first), then the project's board tasks.
    // This is not an event log; message ages render from `created_at`
    // via `format_relative_time` (Phase 32).
    let activity = move || {
        let pid = project_id();
        store.with(|s| {
            let mut items: Vec<(String, String, String)> = Vec::new();
            let mut messages = Vec::new();
            for room in s.rooms_for_project(&pid) {
                for m in s.messages_for_room(&room.id) {
                    messages.push((m, room.name.to_string()));
                }
            }
            messages.reverse();
            for (m, room_name) in messages.into_iter().take(5) {
                let text: String = m.text.chars().take(80).collect();
                items.push((
                    format!("{} di #{}: {}", m.sender, room_name, text),
                    paws_core::format_relative_time(m.created_at, now.get()),
                    m.id.clone(),
                ));
            }
            for t in s.tasks_for_project(&pid).into_iter().take(5) {
                let meta = if t.due.is_empty() {
                    t.status.label().to_string()
                } else {
                    format!("{} | jatuh tempo {}", t.status.label(), t.due)
                };
                items.push((format!("Task \"{}\"", t.title), meta, t.id.clone()));
            }
            items
        })
    };

    view! {
        <div class="page">
            <Show when=move || !has_project() fallback=move || {
                let name = project().map(|p| p.name).unwrap_or_default();
                view! { <PageHeader title=name subtitle="Project overview. Rooms, board, dokumen, agent, dan aktivitas dari store bersama."/> }
            }>
                <PageHeader title="Belum ada proyek" subtitle="Buat proyek pertama dari Dashboard atau dari tombol di bawah."/>
                <section class="card">
                    <p class="muted">"Workspace masih kosong. Proyek, room, dan task pertama dibuat dari sini."</p>
                    <button class="btn btn-primary" on:click={
                        let navigate = navigate_empty.clone();
                        move |_| {
                            let mut id = String::new();
                            store.update(|s| id = s.add_project("Proyek baru"));
                            navigate(&format!("/project/{id}"), Default::default());
                        }
                    }>"Buat proyek pertama"</button>
                </section>
            </Show>

            <Show when=move || has_project() fallback=|| ()>
            <section class="card project-hero">
                <div class="project-hero-row">
                    <span><strong>"Pemilik: "</strong>{move || project().map(|p| p.owner).unwrap_or_default()}</span>
                    {move || {
                        let status = project().map(|p| p.status).unwrap_or_default();
                        view! { <Badge text=status tone="success"/> }
                    }}
                    <span><strong>"Todo: "</strong>{move || count(TaskStatus::Todo)}</span>
                    <span><strong>"Selesai: "</strong>{move || count(TaskStatus::Done)}</span>
                    <span><strong>"Rooms: "</strong>{move || rooms().len()}</span>
                </div>
                <span class="progress progress-wide">
                    <span class="progress-bar" style=move || format!("width: {}%", progress())/>
                </span>
                <span>{move || format!("{}% selesai", progress())}</span>
            </section>
            </Show>

            <div class="grid-2">
                <section class="card">
                    <h2 class="panel-title">"Rooms"</h2>
                    <p class="muted">{move || format!("{} room di proyek ini", rooms().len())}</p>
                    <For
                        each=rooms
                        key=|r| r.id.clone()
                        children=move |room| {
                            let href = format!("/project/{}/room/{}", project_id(), room.id);
                            let name = room.name.to_string();
                            view! {
                                <div class="list-row">
                                    <span class="list-row-title"><A href=href>{name}</A></span>
                                </div>
                            }
                        }
                    />
                    <Show when=move || rooms().is_empty()>
                        <p class="muted">"Belum ada room di proyek ini."</p>
                    </Show>
                </section>

                <section class="card">
                    <h2 class="panel-title">"Board"</h2>
                    <p class="muted">
                        {move || format!(
                            "Todo {} | In Progress {} | Review {} | Done {}",
                            count(TaskStatus::Todo),
                            count(TaskStatus::InProgress),
                            count(TaskStatus::Review),
                            count(TaskStatus::Done)
                        )}
                    </p>
                    <For
                        each=first_tasks
                        key=|t| t.id.clone()
                        children=move |task| {
                            let tone = match task.status {
                                TaskStatus::Todo => "",
                                TaskStatus::InProgress => "info",
                                TaskStatus::Review => "warning",
                                TaskStatus::Done => "success",
                            };
                            let meta = if task.due.is_empty() {
                                task.assignee.clone()
                            } else if task.assignee.is_empty() {
                                task.due.clone()
                            } else {
                                format!("{} | {}", task.assignee, task.due)
                            };
                            view! {
                                <div class="list-row">
                                    <span class="list-row-title">{task.title}</span>
                                    <Badge text=task.status.label() tone=tone/>
                                    <span class="list-row-meta">{meta}</span>
                                </div>
                            }
                        }
                    />
                    <Show when=move || tasks().is_empty()>
                        <p class="muted">"Belum ada task di proyek ini."</p>
                    </Show>
                    <p class="panel-foot">
                        {move || {
                            let href = format!("/project/{}/board", project_id());
                            view! { <A href=href>"Buka board"</A> }
                        }}
                    </p>
                </section>
            </div>

            <div class="grid-2">
                <section class="card">
                    <h2 class="panel-title">"Documents"</h2>
                    <p class="muted">{move || format!("{} dokumen di proyek ini", docs().len())}</p>
                    <For
                        each=docs
                        key=|d| d.id.clone()
                        children=move |doc| {
                            let href = format!("/project/{}/notes", project_id());
                            let title = doc.title.clone();
                            let meta = format!("{} | {}", doc.tag, doc.updated);
                            view! {
                                <div class="list-row">
                                    <span class="list-row-title"><A href=href>{title}</A></span>
                                    <span class="list-row-meta">{meta}</span>
                                </div>
                            }
                        }
                    />
                    <Show when=move || docs().is_empty()>
                        <p class="muted">"Belum ada dokumen di proyek ini."</p>
                    </Show>
                    <p class="panel-foot">
                        {move || {
                            let href = format!("/project/{}/notes", project_id());
                            view! { <A href=href>"Buka dokumen"</A> }
                        }}
                    </p>
                </section>

            </div>

            <div class="grid-2">
                <section class="card">
                    <h2 class="panel-title">"Buat room"</h2>
                    <div style="display: flex; gap: 8px;">
                        <input
                            type="text"
                            placeholder="Nama room baru..."
                            prop:value=move || new_room_name.get()
                            on:input=move |ev| new_room_name.set(event_target_value(&ev))
                            style="flex: 1; min-width: 0; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                        />
                        <button class="btn btn-primary" on:click={
                        let navigate = navigate.clone();
                        move |_| {
                            let name = new_room_name.get().trim().to_string();
                            if name.is_empty() { return; }
                            let pid = project_id();
                            let mut id = String::new();
                            store.update(|s| id = s.add_room(&pid, &name));
                            new_room_name.set(String::new());
                            navigate(&format!("/project/{pid}/room/{id}"), Default::default());
                        }}>"Buat room"</button>
                    </div>
                    <h2 class="panel-title panel-title-spaced">"Buat task"</h2>
                    <div style="display: flex; gap: 8px;">
                        <input
                            type="text"
                            placeholder="Judul task baru..."
                            prop:value=move || new_task_title.get()
                            on:input=move |ev| new_task_title.set(event_target_value(&ev))
                            style="flex: 1; min-width: 0; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                        />
                        <button class="btn btn-primary" on:click={
                        let navigate = navigate.clone();
                        move |_| {
                            let title = new_task_title.get().trim().to_string();
                            if title.is_empty() { return; }
                            let pid = project_id();
                            store.update(|s| { s.add_task(&pid, &title); });
                            new_task_title.set(String::new());
                            navigate(&format!("/project/{pid}/board"), Default::default());
                        }}>"Buat task"</button>
                    </div>
                    <h2 class="panel-title panel-title-spaced">"Buat dokumen"</h2>
                    <div style="display: flex; gap: 8px;">
                        <input
                            type="text"
                            placeholder="Judul dokumen baru..."
                            prop:value=move || new_doc_title.get()
                            on:input=move |ev| new_doc_title.set(event_target_value(&ev))
                            style="flex: 1; min-width: 0; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                        />
                        <button class="btn btn-primary" on:click={
                        let navigate = navigate.clone();
                        move |_| {
                            let title = new_doc_title.get().trim().to_string();
                            if title.is_empty() { return; }
                            let pid = project_id();
                            store.update(|s| { s.add_document(&pid, &title); });
                            new_doc_title.set(String::new());
                            navigate(&format!("/project/{pid}/notes"), Default::default());
                        }}>"Buat dokumen"</button>
                    </div>
                </section>

                <section class="card">
                    <h2 class="panel-title">"Hapus proyek"</h2>
                    <p class="muted">"Menghapus proyek beserta semua room, task, dan dokumennya. Tindakan ini tidak bisa dibatalkan."</p>
                    <button class="btn" on:click=move |_| delete_show.set(true)>"Hapus proyek"</button>
                </section>
            </div>

            <section class="card">
                <h2 class="panel-title">"Agents"</h2>
                <p class="muted">{move || format!("{} agent, {} aktif", agents().len(), active_agents())}</p>
                <div class="agent-grid">
                    <For
                        each=agents
                        key=|a| a.id
                        children=move |agent| {
                            let tone = match agent.status {
                                AgentStatus::Active => "success",
                                AgentStatus::Idle => "warning",
                            };
                            let edge = format!("border-left: 4px solid {}", agent.color);
                            view! {
                                <article class="card agent-card" style=edge>
                                    <div class="agent-head">
                                        <Avatar name=agent.name color=agent.color size=26/>
                                        <div>
                                            <strong>{agent.name}</strong>
                                            <br/>
                                            <span class="muted">{agent.specialty}</span>
                                        </div>
                                    </div>
                                    <Badge text=agent.status.label() tone=tone/>
                                    <p class="muted">{agent.current_task}</p>
                                    {agent.progress.map(|p| view! {
                                        <span class="progress progress-wide">
                                            <span class="progress-bar" style=format!("width: {p}%")/>
                                        </span>
                                    })}
                                </article>
                            }
                        }
                    />
                </div>
                <p class="panel-foot"><A href="/agents">"Buka Agent Directory"</A></p>
            </section>

            <section class="card">
                <h2 class="panel-title">"Aktivitas"</h2>
                <p class="muted">"Diturunkan dari pesan room dan task di store bersama, bukan log kejadian."</p>
                <For
                    each=activity
                    key=|(_, _, id)| id.clone()
                    children=move |(text, meta, _)| {
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">{text}</span>
                                <span class="list-row-meta">{meta}</span>
                            </div>
                        }
                    }
                />
                <Show when=move || activity().is_empty()>
                    <p class="muted">"Belum ada aktivitas di proyek ini."</p>
                </Show>
            </section>

            <p class="muted">"Data di halaman ini dibaca dari store bersama. Perubahan tersimpan di server (SQLite) dan tetap ada setelah reload."</p>

            <ConfirmModal
                show=delete_show
                title="Hapus proyek ini?"
                body="Proyek beserta semua room, task, pesan, dan dokumennya dihapus permanen."
                confirm_label="Hapus"
                on_confirm=Callback::new({
                    let navigate = navigate.clone();
                    move |_| {
                        let pid = project_id();
                        store.update(|s| { s.delete_project(&pid); });
                        navigate("/", Default::default());
                    }
                })
            />
        </div>
    }
}
