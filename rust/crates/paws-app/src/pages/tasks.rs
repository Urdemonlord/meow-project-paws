use std::collections::HashSet;

use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{
    ApprovalStatus, MemoryStore, ProgressState, QueueStatus, TaskStatus, WorkspaceStore,
};

use crate::components::{agent_pose, PageHeader};

/// One row in a Tasks group: title, one honest detail line, the
/// owning agent, and exactly one action (v19: judul, status, satu
/// aksi). `agent_id` is only used for the Mochi pose.
#[derive(Clone)]
struct TaskRow {
    title: String,
    detail: String,
    agent_id: String,
    href: String,
    action: &'static str,
}

fn agent_id_for(store: &MemoryStore, name: &str) -> String {
    store
        .agents()
        .into_iter()
        .find(|a| a.name == name)
        .map(|a| a.id.to_string())
        .unwrap_or_default()
}

fn board_href(project_id: &str) -> String {
    format!("/project/{project_id}/board")
}

/// The three groups, computed from live store data only (FigCraft
/// v19 "Tasks — Butuh kamu"):
/// - Butuh kamu: pending approvals, tasks in Review, held handoffs.
/// - Sedang jalan: Running queue items, Running progress cards,
///   In Progress tasks with an agent assignee.
/// - Menunggu: Queued/Paused queue items, Todo tasks with an agent
///   assignee.
/// A task that already appears as a queue item (same `task_id`)
/// is shown once, as the queue row.
fn groups(store: &MemoryStore) -> (Vec<TaskRow>, Vec<TaskRow>, Vec<TaskRow>) {
    let mut needs: Vec<TaskRow> = Vec::new();
    let mut running: Vec<TaskRow> = Vec::new();
    let mut waiting: Vec<TaskRow> = Vec::new();
    let mut seen_tasks: HashSet<String> = HashSet::new();

    for approval in store.approvals() {
        if approval.status != ApprovalStatus::Pending {
            continue;
        }
        needs.push(TaskRow {
            title: approval.title,
            detail: format!(
                "{} · menunggu keputusanmu · {}",
                approval.agent, approval.time
            ),
            agent_id: agent_id_for(store, &approval.agent),
            href: "/approvals".to_string(),
            action: "Tinjau",
        });
    }

    for task in store.tasks() {
        match task.status {
            TaskStatus::Review => needs.push(TaskRow {
                title: task.title.clone(),
                detail: format!("{} · Review", task.assignee),
                agent_id: agent_id_for(store, &task.assignee),
                href: board_href(&task.project_id),
                action: "Lihat di Board",
            }),
            _ => {}
        }
    }

    for room in store.rooms() {
        if let Some(handoff) = store.handoff_for_room(&room.id) {
            if let Some(held_to) = handoff.held_to {
                needs.push(TaskRow {
                    title: format!("Handoff ke {held_to} ditahan"),
                    detail: format!(
                        "#{} · agent sibuk · {}",
                        room.name,
                        handoff.held_text.unwrap_or_default()
                    ),
                    agent_id: agent_id_for(store, &held_to),
                    href: format!("/project/{}/room/{}", room.project_id, room.id),
                    action: "Buka Room",
                });
            }
        }
    }

    for item in store.queue_items() {
        if let Some(task_id) = &item.task_id {
            seen_tasks.insert(task_id.clone());
        }
        let agent_id = agent_id_for(store, &item.agent);
        let href = match &item.task_id {
            Some(task_id) => match store.task(task_id) {
                Some(task) => board_href(&task.project_id),
                None => format!("/channel/{agent_id}"),
            },
            None => format!("/channel/{agent_id}"),
        };
        match item.status {
            QueueStatus::Running => running.push(TaskRow {
                title: item.title,
                detail: format!("{} · Berjalan", item.agent),
                agent_id,
                href,
                action: "Lihat",
            }),
            QueueStatus::Queued => waiting.push(TaskRow {
                title: item.title,
                detail: format!("{} · Menunggu", item.agent),
                agent_id,
                href,
                action: "Lihat",
            }),
            QueueStatus::Paused => waiting.push(TaskRow {
                title: item.title,
                detail: format!("{} · Dijeda", item.agent),
                agent_id,
                href,
                action: "Lihat",
            }),
            _ => {}
        }
    }

    for card in store.progress_cards() {
        if card.state != ProgressState::Running {
            continue;
        }
        let done = card
            .steps
            .iter()
            .filter(|s| s.state == paws_core::ProgressStepState::Done)
            .count();
        let room = store.room(&card.room_id);
        let href = match &room {
            Some(room) => format!("/project/{}/room/{}", room.project_id, room.id),
            None => "/agents".to_string(),
        };
        running.push(TaskRow {
            title: card.title,
            detail: format!(
                "{} · {} dari {} langkah",
                card.agent,
                done,
                card.steps.len()
            ),
            agent_id: agent_id_for(store, &card.agent),
            href,
            action: "Lihat progres",
        });
    }

    for task in store.tasks() {
        if seen_tasks.contains(&task.id) || task.assignee.is_empty() {
            continue;
        }
        match task.status {
            TaskStatus::InProgress => running.push(TaskRow {
                title: task.title.clone(),
                detail: format!("{} · In Progress", task.assignee),
                agent_id: agent_id_for(store, &task.assignee),
                href: board_href(&task.project_id),
                action: "Lihat di Board",
            }),
            TaskStatus::Todo => waiting.push(TaskRow {
                title: task.title.clone(),
                detail: format!("{} · Todo", task.assignee),
                agent_id: agent_id_for(store, &task.assignee),
                href: board_href(&task.project_id),
                action: "Lihat di Board",
            }),
            _ => {}
        }
    }

    (needs, running, waiting)
}

/// One group column: header with a live count, rows, or the honest
/// empty state (v19: a sentence, never an empty card or a bare 0).
/// Rows are recomputed from the store on every render (the `For`
/// pattern used across this app), so the group always reflects
/// live queue / approval / task state.
#[derive(Clone, Copy, PartialEq)]
enum GroupKind {
    Needs,
    Running,
    Waiting,
}

#[component]
fn TaskGroup(title: &'static str, which: GroupKind, #[prop(into)] empty: String) -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let rows = move || {
        let (needs, running, waiting) = store.with(|s| groups(&s));
        match which {
            GroupKind::Needs => needs,
            GroupKind::Running => running,
            GroupKind::Waiting => waiting,
        }
    };
    view! {
        <section class="card">
            <h2 class="panel-title">{move || format!("{title} · {}", rows().len())}</h2>
            <Show when=move || !rows().is_empty() fallback=move || view! {
                <p class="muted">{empty.clone()}</p>
            }>
                <For
                    each=rows
                    key=|row| format!("{}|{}", row.title, row.href)
                    children=move |row| {
                        let pose = agent_pose(&row.agent_id);
                        view! {
                            <div class="list-row" style="align-items: flex-start;">
                                <img src=format!("/assets/{pose}.png") alt="Blob" width=28 height=28 style="width: 28px; height: 28px; object-fit: contain; flex-shrink: 0;"/>
                                <div style="flex: 1; min-width: 0;">
                                    <span class="list-row-title">{row.title}</span>
                                    <br/>
                                    <span class="list-row-meta tasks-row-detail">{row.detail}</span>
                                </div>
                                <A href=row.href attr:class="btn">{row.action}</A>
                            </div>
                        }
                    }
                />
            </Show>
        </section>
    }
}

/// Tasks page (FigCraft v19, Phase 15.1): "Serahkan kerjanya.
/// Kembali untuk jawabannya." The composer delegates like
/// "Tanya agent" (task + FIFO queue item, runner Otomatis); the
/// three groups below it are live views of the same store.
#[component]
pub fn TasksPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let title = RwSignal::new(String::new());
    let agent_id = RwSignal::new("task-agent".to_string());
    let done = RwSignal::new(None::<(String, String, String, String)>);

    let submit = move || {
        let task_title = title.get().trim().to_string();
        if task_title.is_empty() {
            return;
        }
        let agent = agent_id.get();
        let agent_name = store
            .with(|s| s.agent(&agent).map(|a| a.name.to_string()))
            .unwrap_or_else(|| agent.clone());
        let mut new_id = String::new();
        let mut project_id = String::new();
        store.update(|s| {
            project_id = s
                .projects()
                .into_iter()
                .next()
                .map(|p| p.id)
                .unwrap_or_else(|| s.add_project("Paws Rewrite"));
            new_id = s.add_task(&project_id, &task_title);
            s.delegate_task_with_runner(&new_id, &agent_name, None);
        });
        done.set(Some((new_id, agent_name, project_id, task_title)));
        title.set(String::new());
    };

    view! {
        <div class="page">
            <PageHeader title="Tasks" subtitle="Serahkan kerjanya, kembali untuk jawabannya"/>
            <p>
                <A href="/approvals" attr:class="btn">
                    {move || {
                        let pending = store.with(|s| {
                            s.approvals()
                                .into_iter()
                                .filter(|a| a.status == ApprovalStatus::Pending)
                                .count()
                        });
                        if pending == 0 {
                            "Review approvals".to_string()
                        } else {
                            format!("Review approvals ({pending} waiting)")
                        }
                    }}
                </A>
            </p>
            <h2 style="font-size: 22px; margin: 4px 0 2px;">"Serahkan kerjanya."</h2>
            <p style="font-size: 22px; margin: 0 0 8px; color: var(--accent-text);">"Kembali untuk jawabannya."</p>
            <p class="muted">"Agentmu bekerja berdampingan. Setiap jawaban menunggumu di sini."</p>

            <section class="card">
                <div style="display: flex; gap: 8px; align-items: center; flex-wrap: wrap;">
                    <img src=format!("/assets/{}.png", agent_pose(&agent_id.get())) alt="Blob agent dipilih" width=32 height=32 style="width: 32px; height: 32px; object-fit: contain; flex-shrink: 0;"/>
                    <input
                        type="text"
                        aria-label="Mau dikerjakan apa?"
                        placeholder="Mau dikerjakan apa?"
                        prop:value=move || title.get()
                        on:input=move |ev| title.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                submit();
                            }
                        }
                        style="flex: 1; min-width: 200px; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                    />
                    <button class="btn btn-primary" on:click=move |_| submit()>"Serahkan"</button>
                </div>
                <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 12px;">
                    <For
                        each=move || store.with(|s| s.agents())
                        key=|a| a.id
                        children=move |agent| {
                            let id = agent.id.to_string();
                            let id_for_class = id.clone();
                            let id_for_click = id.clone();
                            view! {
                                <button
                                    class="pill"
                                    class:pill-primary=move || agent_id.get() == id_for_class
                                    on:click=move |_| agent_id.set(id_for_click.clone())
                                >
                                    <img src=format!("/assets/{}.png", agent_pose(agent.id)) alt=format!("Blob {}", agent.name) width=20 height=20 style="width: 20px; height: 20px; object-fit: contain; vertical-align: -5px; margin-right: 4px;"/>
                                    {agent.name}
                                </button>
                            }
                        }
                    />
                </div>
                <Show when=move || done.get().is_some() fallback=|| ()>
                    <p style="margin: 12px 0 0;">
                        {move || {
                            let (task_id, agent_name, project_id, submitted) = done.get().unwrap_or_default();
                            let _ = task_id;
                            view! {
                                <span>
                                    {format!("\"{submitted}\" diserahkan ke {agent_name}. ")}
                                    <A href=board_href(&project_id)>"Lihat di Board"</A>
                                </span>
                            }
                        }}
                    </p>
                </Show>
            </section>

            <div class="tasks-grid">
                <TaskGroup title="Butuh kamu" which=GroupKind::Needs empty="Semua sudah diputuskan, tidak ada yang menunggu."/>
                <TaskGroup title="Sedang jalan" which=GroupKind::Running empty="Tidak ada yang sedang berjalan saat ini."/>
                <TaskGroup title="Menunggu" which=GroupKind::Waiting empty="Tidak ada yang menunggu giliran saat ini."/>
            </div>
            <p class="muted">"Kalau grup kosong, tampil kalimat di atas. Bukan angka nol, bukan kartu kosong."</p>
        </div>
    }
}
