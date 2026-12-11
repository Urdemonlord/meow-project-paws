use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use paws_core::{AgentStatus, MemoryStore, TaskStatus, WorkspaceStore};

use crate::app::{SessionUser, SseConnected};
use crate::components::{active_project_id, assignee_is_session, session_identity, Icon};

/// Hero button label. With no project the button goes to Projects,
/// so it must not promise a project to continue.
fn continue_label(has_project: bool) -> &'static str {
    if has_project {
        "Continue Project"
    } else {
        "View Projects"
    }
}

/// Dashboard, FigCraft v52 phase 1. Every number and row comes from
/// the real store, which syncs with `/api/state`. No sample data from
/// the mockup enters this page. English UI.
#[component]
pub fn Dashboard() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let sse_connected = use_context::<SseConnected>()
        .map(|s| s.0)
        .unwrap_or_else(|| RwSignal::new(false));
    let navigate = use_navigate();
    let session_user = use_context::<SessionUser>()
        .map(|u| u.0)
        .unwrap_or_else(|| RwSignal::new(String::new()));
    let display_name = move || store.with(|s| session_identity(s, &session_user.get()).0);

    let is_empty = move || store.with(|s| s.projects().is_empty());
    let active_projects = move || {
        store.with(|s| {
            s.projects()
                .into_iter()
                .filter(|p| matches!(p.status.to_lowercase().as_str(), "aktif" | "active"))
                .count()
        })
    };
    let completed_tasks = move || {
        store.with(|s| {
            s.tasks()
                .into_iter()
                .filter(|t| t.status == TaskStatus::Done)
                .count()
        })
    };
    let active_agents = move || {
        store.with(|s| {
            s.agents()
                .into_iter()
                .filter(|a| a.status == AgentStatus::Active)
                .count()
        })
    };
    let documents = move || store.with(|s| s.documents().len());

    // Continue Working: real projects with their real open-task
    // count. The store has no project updated-at field, so order is
    // store order; no fake relative time is shown.
    let continue_working = move || {
        store.with(|s| {
            s.projects()
                .into_iter()
                .take(3)
                .map(|p| {
                    let open = s
                        .tasks_for_project(&p.id)
                        .into_iter()
                        .filter(|t| t.status != TaskStatus::Done)
                        .count();
                    (p, open)
                })
                .collect::<Vec<_>>()
        })
    };
    // My Focus: real open tasks assigned to the session user.
    // the list, so the checkbox only completes; the change persists
    // through sync.
    let my_focus = move || {
        store.with(|s| {
            let username = session_user.get();
            let mut tasks: Vec<_> = s
                .tasks()
                .into_iter()
                .filter(|t| {
                    t.status != TaskStatus::Done && assignee_is_session(s, &username, &t.assignee)
                })
                .collect();
            tasks.truncate(5);
            tasks
        })
    };
    // Agent Activity: newest real activity events.
    let activity = move || {
        store.with(|s| {
            let mut events = s.activity_events();
            events.reverse();
            events.truncate(3);
            events
        })
    };
    // Continue Project opens the active project (decision O-2: last
    // project opened in this browser, validated). With none stored
    // it falls back to the first project, then to Projects.
    let continue_href = move || {
        store.with(|s| {
            active_project_id(s, "/dashboard")
                .or_else(|| s.projects().into_iter().next().map(|p| p.id))
                .map(|id| format!("/project/{id}"))
                .unwrap_or_else(|| "/projects".to_string())
        })
    };
    let new_project = {
        let navigate = navigate.clone();
        move |_| {
            let mut id = String::new();
            store.update(|s| id = s.add_project("New project"));
            navigate(&format!("/project/{id}"), Default::default());
        }
    };

    view! {
        <div class="page">
            <section class="dash-hero">
                <div class="dash-hero-text">
                    <p class="dash-welcome">"Welcome back,"</p>
                    <h2 class="dash-name">{move || format!("{}.", display_name())}</h2>
                    <p class="dash-sub">"Let's continue your work today."</p>
                    <A href=continue_href attr:class="btn btn-primary dash-continue">
                        <Icon name="play" size=18/><span>{move || continue_label(!is_empty())}</span>
                    </A>
                </div>
                <img class="dash-mochi" src="/assets/thinking.png" alt="Mochi, the Paws mascot" width=150 height=150/>
            </section>

            <Show when=move || is_empty() fallback=|| ()>
                <section class="panel empty-state">
                    <img src="/assets/thinking.png" alt="" width=96 height=96/>
                    <h2>"Your workspace is empty"</h2>
                    <p>"No projects yet. Create the first one and Paws will keep its rooms, board, documents, and agents together."</p>
                    <button class="btn btn-primary new-project-btn" on:click=new_project.clone()>"New project"</button>
                </section>
            </Show>

            <section class="stat-grid" aria-label="Workspace summary">
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-projects"><Icon name="folder" size=22/></span>
                        <span>"Active Projects"</span>
                    </div>
                    <p class="stat-value">{move || active_projects().to_string()}</p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-tasks"><Icon name="check" size=20/></span>
                        <span>"Completed Tasks"</span>
                    </div>
                    <p class="stat-value">{move || completed_tasks().to_string()}</p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-agents"><Icon name="bot" size=22/></span>
                        <span>"Active Agents"</span>
                    </div>
                    <p class="stat-value">{move || active_agents().to_string()}</p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-documents"><Icon name="file-text" size=22/></span>
                        <span>"Documents"</span>
                    </div>
                    <p class="stat-value">{move || documents().to_string()}</p>
                </div>
            </section>

            <div class="dash-panels">
                <section class="panel">
                    <div class="panel-head">
                        <h2>"Continue Working"</h2>
                        <A href="/projects" attr:class="view-all">"View all"</A>
                    </div>
                    <For
                        each=continue_working
                        key=|(p, _)| p.id.clone()
                        children=move |(project, _open)| {
                            // Keyed rows are built once, so name and
                            // count read the store by id on every
                            // change instead of the captured snapshot.
                            let id = project.id.clone();
                            let href = format!("/project/{id}");
                            let name = {
                                let id = id.clone();
                                let fallback = project.name.clone();
                                move || {
                                    store.with(|s| {
                                        s.project(&id)
                                            .map(|p| p.name)
                                            .unwrap_or_else(|| fallback.clone())
                                    })
                                }
                            };
                            let meta = move || {
                                let open = store.with(|s| {
                                    s.tasks_for_project(&id)
                                        .into_iter()
                                        .filter(|t| t.status != TaskStatus::Done)
                                        .count()
                                });
                                if open == 1 {
                                    "1 active task".to_string()
                                } else {
                                    format!("{open} active tasks")
                                }
                            };
                            view! {
                                <div class="dash-row">
                                    <span class="dash-row-tile"><Icon name="folder" size=20/></span>
                                    <div class="dash-row-main">
                                        <p class="dash-row-title"><A href=href>{name}</A></p>
                                        <p class="dash-row-meta">{meta}</p>
                                    </div>
                                </div>
                            }
                        }
                    />
                    <Show when=move || continue_working().is_empty() fallback=|| ()>
                        <p class="muted">"No projects yet."</p>
                    </Show>
                </section>

                <section class="panel">
                    <div class="panel-head">
                        <h2>"My Focus"</h2>
                        <A href="/tasks" attr:class="view-all">"View all"</A>
                    </div>
                    <For
                        each=my_focus
                        key=|t| t.id.clone()
                        children=move |task| {
                            // Reactive by id: title and done state
                            // follow the store, not the snapshot the
                            // keyed row was built from.
                            let id = task.id.clone();
                            let current = {
                                let id = id.clone();
                                let fallback = task.clone();
                                move || {
                                    store.with(|s| {
                                        s.tasks()
                                            .into_iter()
                                            .find(|t| t.id == id)
                                            .unwrap_or_else(|| fallback.clone())
                                    })
                                }
                            };
                            let done = {
                                let current = current.clone();
                                move || current().status == TaskStatus::Done
                            };
                            let href = {
                                let current = current.clone();
                                move || format!("/project/{}/board", current().project_id)
                            };
                            let label = {
                                let current = current.clone();
                                move || format!("Mark {} as done", current().title)
                            };
                            let title = move || current().title;
                            let done_class = done.clone();
                            view! {
                                <div class="dash-row">
                                    <input
                                        class="dash-check"
                                        type="checkbox"
                                        aria-label=label
                                        prop:checked=done
                                        on:change=move |ev| {
                                            let checked = event_target_checked(&ev);
                                            store.update(|s| {
                                                s.move_task(
                                                    &id,
                                                    if checked { TaskStatus::Done } else { TaskStatus::Todo },
                                                );
                                            });
                                        }
                                    />
                                    <div class="dash-row-main">
                                        <p class="dash-row-title" class:done=done_class><A href=href>{title}</A></p>
                                    </div>
                                </div>
                            }
                        }
                    />
                    <Show when=move || my_focus().is_empty() fallback=|| ()>
                        <p class="muted">"No tasks assigned to you."</p>
                    </Show>
                </section>

                <section class="panel">
                    <div class="panel-head">
                        <h2>"Agent Activity"</h2>
                        <Show when=move || sse_connected.get() fallback=|| ()>
                            <span class="live-label">"Live"</span>
                        </Show>
                    </div>
                    <For
                        each=activity
                        key=|e| e.id.clone()
                        children=move |event| {
                            let id = event.id.clone();
                            let current = move || {
                                store.with(|s| {
                                    s.activity_events()
                                        .into_iter()
                                        .find(|e| e.id == id)
                                        .unwrap_or_else(|| event.clone())
                                })
                            };
                            let actor = {
                                let current = current.clone();
                                move || current().actor
                            };
                            let text = {
                                let current = current.clone();
                                move || current().text
                            };
                            let time = move || current().time;
                            view! {
                                <div class="dash-row">
                                    <span class="dash-row-tile"><Icon name="bot" size=20/></span>
                                    <div class="dash-row-main">
                                        <p class="dash-row-title">{actor}</p>
                                        <p class="dash-row-meta">{text}</p>
                                    </div>
                                    <span class="dash-row-meta">{time}</span>
                                </div>
                            }
                        }
                    />
                    <Show when=move || activity().is_empty() fallback=|| ()>
                        <p class="muted">"No agent activity yet."</p>
                    </Show>
                </section>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::continue_label;

    #[test]
    fn continue_label_is_honest_when_workspace_is_empty() {
        assert_eq!(continue_label(true), "Continue Project");
        assert_eq!(continue_label(false), "View Projects");
    }
}
