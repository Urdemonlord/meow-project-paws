use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use paws_core::{MemoryStore, TaskStatus, WorkspaceStore};

use crate::components::{active_project_id, Icon};

/// Projects, FigCraft v52 phase 1: real projects from the store.
/// No Archive button yet: the backend has no project archive or
/// restore (proven by grep, recorded in the v52 implementation
/// plan), and a dead button would lie. It ships with that backend.
#[component]
pub fn ProjectsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let navigate = use_navigate();
    let projects = move || {
        store.with(|s| {
            s.projects()
                .into_iter()
                .map(|p| {
                    let open = s
                        .tasks_for_project(&p.id)
                        .into_iter()
                        .filter(|t| t.status != TaskStatus::Done)
                        .count();
                    let rooms = s.rooms_for_project(&p.id).len();
                    (p, open, rooms)
                })
                .collect::<Vec<_>>()
        })
    };
    let new_project = move |_| {
        let mut id = String::new();
        store.update(|s| id = s.add_project("New project"));
        navigate(&format!("/project/{id}"), Default::default());
    };
    view! {
        <div class="page">
            <section class="panel project-panel">
                <div class="panel-head" style="padding-top: 12px;">
                    <h2>"Projects"</h2>
                </div>
                <For
                    each=projects
                    key=|(p, _, _)| p.id.clone()
                    children=move |(project, _open, _rooms)| {
                        // Keyed rows are built once, so name and meta
                        // read the store by id on every change.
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
                            store.with(|s| {
                                let open = s
                                    .tasks_for_project(&id)
                                    .into_iter()
                                    .filter(|t| t.status != TaskStatus::Done)
                                    .count();
                                let rooms = s.rooms_for_project(&id).len();
                                let owner = s
                                    .project(&id)
                                    .map(|p| p.owner)
                                    .unwrap_or_else(|| project.owner.clone());
                                format!(
                                    "{} active {} · {} {} · {}",
                                    open,
                                    if open == 1 { "task" } else { "tasks" },
                                    rooms,
                                    if rooms == 1 { "room" } else { "rooms" },
                                    owner,
                                )
                            })
                        };
                        view! {
                            <A href=href attr:class="project-row">
                                <span class="dash-row-tile"><Icon name="folder" size=20/></span>
                                <span class="project-row-main">
                                    <span class="project-row-name">{name}</span>
                                    <span class="project-row-meta" style="display: block;">{meta}</span>
                                </span>
                                <span class="project-chevron"><Icon name="chevron-right" size=18/></span>
                            </A>
                        }
                    }
                />
                <Show when=move || projects().is_empty() fallback=|| ()>
                    <div class="empty-state">
                        <img src="/assets/thinking.png" alt="Mochi, the Paws mascot"/>
                        <h2>"No projects yet"</h2>
                        <p>"Create your first project. Its rooms, board, documents, and agents will live together here."</p>
                    </div>
                </Show>
            </section>
            <button class="btn btn-primary new-project-btn" on:click=new_project>"New project"</button>
        </div>
    }
}

/// Archived projects, FigCraft v52 phase 1: honest empty state.
/// Decision O-3 (Archive and Restore) needs a backend that does not
/// exist yet, so there is no Restore button and no sample row.
#[component]
pub fn ArchivedProjectsPage() -> impl IntoView {
    view! {
        <div class="page">
            <section class="panel empty-state">
                <img src="/assets/thinking.png" alt="Mochi, the Paws mascot"/>
                <h2>"No archived projects"</h2>
                <p>"Archiving is not available yet. When it ships, projects you put away will wait here, ready to restore."</p>
                <A href="/projects" attr:class="btn btn-primary new-project-btn">"Open Projects"</A>
            </section>
        </div>
    }
}

/// Documents, FigCraft v52 phase 1: aggregate of real documents
/// across projects. Each row opens that project notes page, where
/// the document lives today.
#[component]
pub fn DocumentsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let documents = move || {
        store.with(|s| {
            s.documents()
                .into_iter()
                .map(|d| {
                    let project_name = s.project(&d.project_id).map(|p| p.name).unwrap_or_default();
                    (d, project_name)
                })
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="page">
            <section class="panel project-panel">
                <div class="panel-head" style="padding-top: 12px;">
                    <h2>"Documents"</h2>
                </div>
                <For
                    each=documents
                    key=|(d, _)| d.id.clone()
                    children=move |(doc, _project_name)| {
                        // Reactive by id, like the project rows above.
                        let id = doc.id.clone();
                        let current = {
                            let id = id.clone();
                            let fallback = doc.clone();
                            move || {
                                store.with(|s| {
                                    s.documents()
                                        .into_iter()
                                        .find(|d| d.id == id)
                                        .unwrap_or_else(|| fallback.clone())
                                })
                            }
                        };
                        let href = {
                            let current = current.clone();
                            move || format!("/project/{}/notes", current().project_id)
                        };
                        let title = {
                            let current = current.clone();
                            move || current().title
                        };
                        let meta = move || {
                            let doc = current();
                            let project_name = store.with(|s| {
                                s.project(&doc.project_id).map(|p| p.name).unwrap_or_default()
                            });
                            if doc.updated.is_empty() {
                                project_name
                            } else {
                                format!("{project_name} · {}", doc.updated)
                            }
                        };
                        view! {
                            <A href=href attr:class="project-row">
                                <span class="dash-row-tile"><Icon name="file-text" size=20/></span>
                                <span class="project-row-main">
                                    <span class="project-row-name">{title}</span>
                                    <span class="project-row-meta" style="display: block;">{meta}</span>
                                </span>
                                <span class="project-chevron"><Icon name="chevron-right" size=18/></span>
                            </A>
                        }
                    }
                />
                <Show when=move || documents().is_empty() fallback=|| ()>
                    <div class="empty-state">
                        <img src="/assets/thinking.png" alt="Mochi, the Paws mascot"/>
                        <h2>"No documents yet"</h2>
                        <p>"Documents you create inside a project will show up here."</p>
                    </div>
                </Show>
            </section>
        </div>
    }
}

/// Repository, FigCraft v52 phase 1: honest empty state. Paws has no
/// repository data model or GitHub integration yet, so nothing is
/// faked here. The integration is a product decision for Arya.
#[component]
pub fn RepositoryPage() -> impl IntoView {
    view! {
        <div class="page">
            <section class="panel empty-state">
                <img src="/assets/thinking.png" alt="Mochi, the Paws mascot"/>
                <h2>"No repository connected"</h2>
                <p>"Paws does not read your code repositories yet. When that integration ships, connected repositories will appear here."</p>
                <A href="/projects" attr:class="btn btn-primary new-project-btn">"Open Projects"</A>
            </section>
        </div>
    }
}

/// Notifications, FigCraft v52 phase 1: the real notification list.
/// Clicking a row marks it read; Mark all read clears the badge.
#[component]
pub fn NotificationsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let notifications = move || store.with(|s| s.notifications());
    view! {
        <div class="page">
            <section class="panel project-panel">
                <div class="panel-head" style="padding-top: 12px;">
                    <h2>"Notifications"</h2>
                    <button
                        class="btn"
                        on:click=move |_| store.update(|s| s.mark_all_notifications_read())
                    >
                        "Mark all read"
                    </button>
                </div>
                <For
                    each=notifications
                    key=|n| n.id.clone()
                    children=move |notification| {
                        // Reactive by id, and a real button so the
                        // row works with keyboard (Tab, Enter, Space),
                        // not mouse only.
                        let id = notification.id.clone();
                        let current = {
                            let id = id.clone();
                            let fallback = notification.clone();
                            move || {
                                store.with(|s| {
                                    s.notifications()
                                        .into_iter()
                                        .find(|n| n.id == id)
                                        .unwrap_or_else(|| fallback.clone())
                                })
                            }
                        };
                        let read = {
                            let current = current.clone();
                            move || current().read
                        };
                        let title = {
                            let current = current.clone();
                            move || current().title
                        };
                        let body = move || current().body;
                        let read_style = read.clone();
                        view! {
                            <button
                                type="button"
                                class="project-row notification-row"
                                on:click=move |_| {
                                    store.update(|s| { s.mark_notification_read(&id); });
                                }
                            >
                                <span class="dash-row-tile"><Icon name="bell" size=20/></span>
                                <span class="project-row-main">
                                    <span
                                        class="project-row-name"
                                        style=move || if read_style() { "font-weight: 400;" } else { "font-weight: 600;" }
                                    >
                                        {title}
                                    </span>
                                    <span class="project-row-meta" style="display: block;">{body}</span>
                                </span>
                                <Show when=move || !read() fallback=|| ()>
                                    <span class="nav-badge nav-badge-notifications">"New"</span>
                                </Show>
                            </button>
                        }
                    }
                />
                <Show when=move || notifications().is_empty() fallback=|| ()>
                    <div class="empty-state">
                        <img src="/assets/thinking.png" alt="Mochi, the Paws mascot"/>
                        <h2>"Nothing new"</h2>
                        <p>"When agents finish work or something needs you, it will show up here."</p>
                    </div>
                </Show>
            </section>
        </div>
    }
}

/// Decision O-2 redirect for direct visits to `/board` and `/list`:
/// with an active project, open its board or list; without one, go
/// to Projects first. The nav items link straight to the target, so
/// this only covers typed or bookmarked URLs.
#[component]
pub fn BoardRedirectPage(list: bool) -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let location = use_location();
    let navigate = use_navigate();
    Effect::new(move |_| {
        let path = location.pathname.get();
        let target = store.with(|s| match active_project_id(s, &path) {
            Some(id) if list => format!("/project/{id}/board?view=list"),
            Some(id) => format!("/project/{id}/board"),
            None => "/projects".to_string(),
        });
        navigate(&target, Default::default());
    });
    view! {
        <div class="page"><p class="muted">"Opening..."</p></div>
    }
}
