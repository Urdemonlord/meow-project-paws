use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use paws_core::{ActorKind, AgentStatus, MemoryStore, TaskStatus, WorkspaceStore};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::app::{SessionUser, SseConnected};
use crate::components::{active_project_id, assignee_is_session, session_identity, Icon};
use crate::motion::{reduced_motion, AvatarFanout, DecodeText, OdometerNumber, SwipeRow};

/// Hero button label. With no project the button goes to Projects,
/// so it must not promise a project to continue.
fn continue_label(has_project: bool) -> &'static str {
    if has_project {
        "Continue Project"
    } else {
        "View Projects"
    }
}

/// Activity heading (decision v55-2): agent actors only when the
/// store can classify actors. With no actor data at all the honest
/// label is plain Activity, never Agent Activity.
fn activity_heading(has_actor_data: bool) -> &'static str {
    if has_actor_data {
        "Agent Activity"
    } else {
        "Activity"
    }
}

/// Project status for display: the stored value, with the legacy
/// Indonesian active value shown in English. Nothing is invented.
fn status_label(status: &str) -> String {
    match status.to_lowercase().as_str() {
        "aktif" | "active" => "Active".to_string(),
        "" => "Not set".to_string(),
        _ => status.to_string(),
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
    // Real members for the hero avatar fan-out.
    let members = move || {
        store.with(|s| {
            s.members()
                .into_iter()
                .map(|m| (m.id.to_string(), m.name.to_string()))
                .collect::<Vec<_>>()
        })
    };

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
    // Activity (decision v55-2): newest events from agent actors
    // only. An actor counts as agent when it matches a store agent
    // or an actor record of kind Agent. When no event actor can be
    // classified at all, actor data is absent: show the events
    // under the honest Activity heading instead of dropping them.
    let activity_state = move || {
        store.with(|s| {
            let agent_names: Vec<String> = s
                .agents()
                .iter()
                .flat_map(|a| [a.name.to_lowercase(), a.id.to_lowercase()])
                .chain(
                    s.actors()
                        .into_iter()
                        .filter(|a| a.kind == ActorKind::Agent)
                        .flat_map(|a| [a.name.to_lowercase(), a.id.to_lowercase()]),
                )
                .collect();
            let known_names: Vec<String> = s
                .actors()
                .into_iter()
                .flat_map(|a| [a.name.to_lowercase(), a.id.to_lowercase()])
                .chain(agent_names.iter().cloned())
                .collect();
            let mut events = s.activity_events();
            events.reverse();
            let has_actor_data = events
                .iter()
                .any(|e| known_names.contains(&e.actor.to_lowercase()));
            if has_actor_data {
                events.retain(|e| agent_names.contains(&e.actor.to_lowercase()));
            }
            events.truncate(3);
            (events, has_actor_data)
        })
    };
    let activity = move || activity_state().0;
    let activity_title = move || activity_heading(activity_state().1);
    // My Focus undo (decision v55-5): the last completed task and
    // its previous status, offered back for a few seconds.
    let undo_task: RwSignal<Option<(String, String, TaskStatus)>> = RwSignal::new(None);
    let undo_generation = RwSignal::new(0u32);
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
                    <h2 class="dash-name"><DecodeText text=Signal::derive(move || format!("{}.", display_name()))/></h2>
                    <p class="dash-sub">"Let's continue your work today."</p>
                    <AvatarFanout members=Signal::derive(members)/>
                    <A href=continue_href attr:class="btn btn-primary dash-continue">
                        <Icon name="play" size=18/><span>{move || continue_label(!is_empty())}</span>
                    </A>
                </div>
                <img class="dash-mochi" src="/assets/thinking.png" alt="Mochi, the Paws mascot" width=150 height=150/>
            </section>

            <div class="quick-actions" aria-label="Quick actions">
                <button class="btn quick-action" on:click=new_project.clone()>
                    <Icon name="folder" size=16/><span>"New project"</span>
                </button>
                <A href="/approvals" attr:class="btn quick-action">
                    <Icon name="square-check-big" size=16/><span>"Review approvals"</span>
                </A>
                <A href="/agents/connections/new" attr:class="btn quick-action">
                    <Icon name="bot" size=16/><span>"Connect agent"</span>
                </A>
            </div>

            <Show when=move || is_empty() fallback=|| ()>
                <section class="panel empty-state">
                    <img src="/assets/thinking.png" alt="" width=96 height=96/>
                    <h2>"Your workspace is empty"</h2>
                    <p>"No projects yet. Create the first one."</p>
                    <button class="btn btn-primary new-project-btn" on:click=new_project.clone()>"New project"</button>
                </section>
            </Show>

            <section class="stat-grid" aria-label="Workspace summary">
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-projects"><Icon name="folder" size=22/></span>
                        <span>"Active Projects"</span>
                    </div>
                    <p class="stat-value"><OdometerNumber value=Signal::derive(active_projects)/></p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-tasks"><Icon name="check" size=20/></span>
                        <span>"Completed Tasks"</span>
                    </div>
                    <p class="stat-value"><OdometerNumber value=Signal::derive(completed_tasks)/></p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-agents"><Icon name="bot" size=22/></span>
                        <span>"Active Agents"</span>
                    </div>
                    <p class="stat-value"><OdometerNumber value=Signal::derive(active_agents)/></p>
                </div>
                <div class="stat-card">
                    <div class="stat-head">
                        <span class="stat-icon stat-icon-documents"><Icon name="file-text" size=22/></span>
                        <span>"Documents"</span>
                    </div>
                    <p class="stat-value"><OdometerNumber value=Signal::derive(documents)/></p>
                </div>
            </section>

            <div class="dash-panels">
                <section class="panel">
                    <div class="panel-head">
                        <h2>"Continue Working"</h2>
                        <A href="/projects" attr:class="view-all">"View all"</A>
                    </div>
                    <table class="dash-table">
                        <thead>
                            <tr><th>"Project"</th><th>"Owner"</th><th>"Progress"</th><th>"Status"</th></tr>
                        </thead>
                        <tbody>
                    <For
                        each=continue_working
                        key=|(p, _)| p.id.clone()
                        children=move |(project, _open)| {
                            // Keyed rows are built once, so every cell
                            // reads the store by id on every change
                            // instead of the captured snapshot.
                            let id = project.id.clone();
                            let href = format!("/project/{id}");
                            let fallback = project.clone();
                            let current = {
                                let id = id.clone();
                                move || {
                                    store.with(|s| {
                                        s.project(&id).unwrap_or_else(|| fallback.clone())
                                    })
                                }
                            };
                            let name = {
                                let current = current.clone();
                                move || current().name
                            };
                            let owner = {
                                let current = current.clone();
                                move || {
                                    let owner = current().owner;
                                    if owner.trim().is_empty() {
                                        "Not set".to_string()
                                    } else {
                                        owner
                                    }
                                }
                            };
                            let progress = {
                                let id = id.clone();
                                move || {
                                    store.with(|s| {
                                        let tasks = s.tasks_for_project(&id);
                                        if tasks.is_empty() {
                                            "No tasks".to_string()
                                        } else {
                                            let done = tasks
                                                .iter()
                                                .filter(|t| t.status == TaskStatus::Done)
                                                .count();
                                            format!("{done}/{} done", tasks.len())
                                        }
                                    })
                                }
                            };
                            let status = move || status_label(&current().status);
                            view! {
                                <tr>
                                    <td><A href=href>{name}</A></td>
                                    <td>{owner}</td>
                                    <td>{progress}</td>
                                    <td>{status}</td>
                                </tr>
                            }
                        }
                    />
                        </tbody>
                    </table>
                    <Show when=move || continue_working().is_empty() fallback=|| ()>
                        <p class="muted">"No projects yet."</p>
                    </Show>
                </section>

                <section class="panel">
                    <div class="panel-head">
                        <h2>"My Focus"</h2>
                        <A href="/tasks" attr:class="view-all">"View all"</A>
                    </div>
                    <Show when=move || undo_task.get().is_some() fallback=|| ()>
                        <div class="undo-bar" role="status" aria-live="polite">
                            <span>{move || undo_task.get().map(|(_, title, _)| format!("Done: {title}")).unwrap_or_default()}</span>
                            <button
                                type="button"
                                class="btn undo-button"
                                on:click=move |_| {
                                    if let Some((id, _, previous)) = undo_task.get_untracked() {
                                        store.update(|s| {
                                            s.move_task(&id, previous);
                                        });
                                    }
                                    undo_task.set(None);
                                }
                            >"Undo"</button>
                        </div>
                    </Show>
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
                            let done_check = done.clone();
                            // One complete path for the checkbox and
                            // the swipe action, so undo behaves the
                            // same however the task was finished.
                            // The checkmark draw needs a visible beat
                            // before the row leaves My Focus: hold the
                            // store update 450ms while the mark strokes
                            // in. Reduced motion completes at once.
                            // Unchecking during that beat cancels it:
                            // the generation moves on, so the delayed
                            // finish sees a stale generation and does
                            // not move the task to Done. The
                            // generation lives in an Arc<AtomicU32>, not a
                            // row signal, so it outlives the row:
                            // uncheck, then navigate away inside the
                            // beat, and the timer still sees the
                            // cancel instead of reviving Done.
                            let completing = RwSignal::new(false);
                            let complete_generation = Arc::new(AtomicU32::new(0));
                            let complete = {
                                let id = id.clone();
                                let complete_generation = complete_generation.clone();
                                move || {
                                    if completing.get_untracked() {
                                        return;
                                    }
                                    completing.set(true);
                                    let generation =
                                        complete_generation.fetch_add(1, Ordering::SeqCst) + 1;
                                    let id = id.clone();
                                    let complete_generation = complete_generation.clone();
                                    let finish = move || {
                                        // A stale generation means the
                                        // user unchecked during the
                                        // beat, even if they then
                                        // navigated away. No cancel
                                        // plus navigation still
                                        // completes, only the undo
                                        // bar is gone.
                                        if complete_generation.load(Ordering::SeqCst)
                                            != generation
                                        {
                                            return;
                                        }
                                        let previous = store.with(|s| {
                                            s.tasks()
                                                .into_iter()
                                                .find(|t| t.id == id)
                                                .map(|t| (t.title, t.status))
                                        });
                                        store.update(|s| {
                                            s.move_task(&id, TaskStatus::Done);
                                        });
                                        completing.try_set(false);
                                        if let Some((title, status)) = previous {
                                            // try_set returns the value
                                            // back only when disposed.
                                            if undo_task
                                                .try_set(Some((id.clone(), title, status)))
                                                .is_none()
                                            {
                                                let generation = undo_generation
                                                    .try_get_untracked()
                                                    .unwrap_or(0)
                                                    + 1;
                                                undo_generation.try_set(generation);
                                                set_timeout(
                                                    move || {
                                                        if undo_generation
                                                            .try_get_untracked()
                                                            == Some(generation)
                                                        {
                                                            undo_task.try_set(None);
                                                        }
                                                    },
                                                    Duration::from_secs(6),
                                                );
                                            }
                                        }
                                    };
                                    if reduced_motion() {
                                        finish();
                                    } else {
                                        set_timeout(finish, Duration::from_millis(450));
                                    }
                                }
                            };
                            let complete_check = complete.clone();
                            let checked = {
                                let done = done.clone();
                                move || done() || completing.get()
                            };
                            let uncomplete_id = id.clone();
                            view! {
                                <SwipeRow
                                    action_label="Done".to_string()
                                    on_action=Callback::new(move |_| complete())
                                >
                                <div class="dash-row">
                                    <label class="check-draw">
                                        <input
                                            class="dash-check"
                                            type="checkbox"
                                            aria-label=label
                                            prop:checked=checked
                                            on:change=move |ev| {
                                                if event_target_checked(&ev) {
                                                    complete_check();
                                                } else {
                                                    // Cancel a pending
                                                    // checkmark finish. Only
                                                    // an already done task
                                                    // reopens to Todo; a
                                                    // cancelled pending
                                                    // completion keeps its
                                                    // status, InProgress and
                                                    // Review included.
                                                    complete_generation
                                                        .fetch_add(1, Ordering::SeqCst);
                                                    completing.set(false);
                                                    let was_done = store.with(|s| {
                                                        s.tasks().into_iter().any(|t| {
                                                            t.id == uncomplete_id
                                                                && t.status
                                                                    == TaskStatus::Done
                                                        })
                                                    });
                                                    if was_done {
                                                        store.update(|s| {
                                                            s.move_task(
                                                                &uncomplete_id,
                                                                TaskStatus::Todo,
                                                            );
                                                        });
                                                    }
                                                    undo_task.set(None);
                                                }
                                            }
                                        />
                                        <svg class="check-svg" viewBox="0 0 24 24" aria-hidden="true">
                                            <circle class="check-ring" cx="12" cy="12" r="10"/>
                                            <path class="check-mark" d="M7 12.5 L10.5 16 L17 8.5"/>
                                        </svg>
                                        <span class="sr-only">{move || if done_check() { "Done" } else { "Not done" }}</span>
                                    </label>
                                    <div class="dash-row-main">
                                        <p class="dash-row-title" class:done=done_class><A href=href>{title}</A></p>
                                    </div>
                                </div>
                                </SwipeRow>
                            }
                        }
                    />
                    <Show when=move || my_focus().is_empty() fallback=|| ()>
                        <p class="muted">"No tasks assigned to you."</p>
                    </Show>
                </section>

                <section class="panel">
                    <div class="panel-head">
                        <h2>{activity_title}</h2>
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
                        <p class="muted">{move || if activity_state().1 { "No agent activity yet." } else { "No activity yet." }}</p>
                    </Show>
                </section>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{activity_heading, continue_label, status_label};

    #[test]
    fn continue_label_is_honest_when_workspace_is_empty() {
        assert_eq!(continue_label(true), "Continue Project");
        assert_eq!(continue_label(false), "View Projects");
    }

    #[test]
    fn activity_heading_is_honest_without_actor_data() {
        assert_eq!(activity_heading(true), "Agent Activity");
        assert_eq!(activity_heading(false), "Activity");
    }

    #[test]
    fn status_label_maps_legacy_active_only() {
        assert_eq!(status_label("Aktif"), "Active");
        assert_eq!(status_label("active"), "Active");
        assert_eq!(status_label(""), "Not set");
        assert_eq!(status_label("Paused"), "Paused");
    }
}
