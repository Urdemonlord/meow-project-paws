use std::collections::HashSet;

use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{
    ApprovalStatus, MemoryStore, ProgressState, QueueStatus, TaskStatus, WorkspaceStore,
};

use crate::components::agent_pose;

/// One row in a Tasks group: title, one honest detail line, the
/// owning agent, and exactly one action. `agent_id` is only used
/// for the agent blob.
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

/// The three groups, computed from live store data only:
/// - Needs you: pending approvals, tasks in Review, held handoffs.
/// - Running: Running queue items, Running progress cards,
///   In Progress tasks with an agent assignee.
/// - Waiting: Queued/Paused queue items, Todo tasks with an agent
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
                "{} · waiting for your decision · {}",
                approval.agent, approval.time
            ),
            agent_id: agent_id_for(store, &approval.agent),
            href: "/approvals".to_string(),
            action: "Review",
        });
    }

    for task in store.tasks() {
        match task.status {
            TaskStatus::Review => needs.push(TaskRow {
                title: task.title.clone(),
                detail: format!("{} · Review", task.assignee),
                agent_id: agent_id_for(store, &task.assignee),
                href: board_href(&task.project_id),
                action: "View on Board",
            }),
            _ => {}
        }
    }

    for room in store.rooms() {
        if let Some(handoff) = store.handoff_for_room(&room.id) {
            if let Some(held_to) = handoff.held_to {
                needs.push(TaskRow {
                    title: format!("Handoff to {held_to} is held"),
                    detail: format!(
                        "#{} · agent busy · {}",
                        room.name,
                        handoff.held_text.unwrap_or_default()
                    ),
                    agent_id: agent_id_for(store, &held_to),
                    href: format!("/project/{}/room/{}", room.project_id, room.id),
                    action: "Open Room",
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
                detail: format!("{} · Running", item.agent),
                agent_id,
                href,
                action: "View",
            }),
            QueueStatus::Queued => waiting.push(TaskRow {
                title: item.title,
                detail: format!("{} · Waiting", item.agent),
                agent_id,
                href,
                action: "View",
            }),
            QueueStatus::Paused => waiting.push(TaskRow {
                title: item.title,
                detail: format!("{} · Paused", item.agent),
                agent_id,
                href,
                action: "View",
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
                "{} · {} of {} steps",
                card.agent,
                done,
                card.steps.len()
            ),
            agent_id: agent_id_for(store, &card.agent),
            href,
            action: "View progress",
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
                action: "View on Board",
            }),
            TaskStatus::Todo => waiting.push(TaskRow {
                title: task.title.clone(),
                detail: format!("{} · Todo", task.assignee),
                agent_id: agent_id_for(store, &task.assignee),
                href: board_href(&task.project_id),
                action: "View on Board",
            }),
            _ => {}
        }
    }

    (needs, running, waiting)
}

/// One group column: header with a live count when the group has
/// rows, rows, or the honest empty state (a sentence, never an
/// empty card or a bare 0 in the header).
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
            <h2 class="panel-title">{move || { let n = rows().len(); if n == 0 { title.to_string() } else { format!("{title} · {n}") } }}</h2>
            <Show when=move || !rows().is_empty() fallback=move || view! {
                <p class="muted">{empty.clone()}</p>
            }>
                <For
                    each=rows
                    key=|row| format!("{}|{}", row.title, row.href)
                    children=move |row| {
                        let pose = agent_pose(&row.agent_id);
                        view! {
                            <div class="list-row task-row">
                                <span class="agent-blob-tile"><img src=format!("/assets/{pose}.png") alt="" width=28 height=28/></span>
                                <div class="task-row-main">
                                    <span class="list-row-title">{row.title}</span>
                                    <br/>
                                    <span class="list-row-meta tasks-row-detail">{row.detail}</span>
                                </div>
                                <A href=row.href attr:class="btn task-row-action">{row.action}</A>
                            </div>
                        }
                    }
                />
            </Show>
        </section>
    }
}

/// Tasks page: hand off the work, come back for the answer. The
/// composer delegates (task plus FIFO queue item); the three
/// groups below it are live views of the same store.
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
            <h2 style="font-size: 22px; margin: 4px 0 2px;">"Hand off the work."</h2>
            <p style="font-size: 22px; margin: 0 0 8px; color: var(--accent-text);">"Come back for the answer."</p>
            <p class="muted">"Your agents work alongside you. Every answer waits for you here."</p>

            <section class="card">
                <label class="tasks-input-label" for="tasks-delegate-input">"What should the agent do?"</label>
                <div style="display: flex; gap: 8px; align-items: center; flex-wrap: wrap;">
                    <span class="agent-blob-tile agent-blob-tile-lg"><img src=format!("/assets/{}.png", agent_pose(&agent_id.get())) alt="" width=32 height=32/></span>
                    <input
                        id="tasks-delegate-input"
                        type="text"
                        placeholder="Describe the task"
                        prop:value=move || title.get()
                        on:input=move |ev| title.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                submit();
                            }
                        }
                        style="flex: 1; min-width: 200px; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                    />
                    <button class="btn btn-primary" on:click=move |_| submit()>"Hand off"</button>
                </div>
                <div class="agent-pills">
                    <For
                        each=move || store.with(|s| s.agents())
                        key=|a| a.id
                        children=move |agent| {
                            let id = agent.id.to_string();
                            let id_for_class = id.clone();
                            let id_for_click = id.clone();
                            view! {
                                <button
                                    class="pill agent-pill"
                                    class:pill-primary=move || agent_id.get() == id_for_class
                                    on:click=move |_| agent_id.set(id_for_click.clone())
                                >
                                    <span class="agent-blob-tile agent-blob-tile-sm"><img src=format!("/assets/{}.png", agent_pose(agent.id)) alt="" width=20 height=20/></span>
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
                                    {format!("\"{submitted}\" handed to {agent_name}. ")}
                                    <A href=board_href(&project_id)>"View on Board"</A>
                                </span>
                            }
                        }}
                    </p>
                </Show>
            </section>

            <div class="tasks-grid">
                <TaskGroup title="Needs you" which=GroupKind::Needs empty="All decided. Nothing is waiting on you."/>
                <TaskGroup title="Running" which=GroupKind::Running empty="Nothing is running right now."/>
                <TaskGroup title="Waiting" which=GroupKind::Waiting empty="Nothing is waiting its turn right now."/>
            </div>
        </div>
    }
}
