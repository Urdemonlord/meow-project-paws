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
                    children=move |(project, open, rooms)| {
                        let href = format!("/project/{}", project.id);
                        let meta = format!(
                            "{} active {} · {} {} · {}",
                            open,
                            if open == 1 { "task" } else { "tasks" },
                            rooms,
                            if rooms == 1 { "room" } else { "rooms" },
                            project.owner,
                        );
                        view! {
                            <A href=href attr:class="project-row">
                                <span class="dash-row-tile"><Icon name="folder" size=20/></span>
                                <span class="project-row-main">
                                    <span class="project-row-name">{project.name}</span>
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
                    children=move |(doc, project_name)| {
                        let href = format!("/project/{}/notes", doc.project_id);
                        let meta = if doc.updated.is_empty() {
                            project_name
                        } else {
                            format!("{project_name} · {}", doc.updated)
                        };
                        view! {
                            <A href=href attr:class="project-row">
                                <span class="dash-row-tile"><Icon name="file-text" size=20/></span>
                                <span class="project-row-main">
                                    <span class="project-row-name">{doc.title}</span>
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
                        let id = notification.id.clone();
                        let read = notification.read;
                        view! {
                            <div
                                class="project-row"
                                style="cursor: pointer;"
                                on:click=move |_| {
                                    store.update(|s| { s.mark_notification_read(&id); });
                                }
                            >
                                <span class="dash-row-tile"><Icon name="bell" size=20/></span>
                                <span class="project-row-main">
                                    <span
                                        class="project-row-name"
                                        style=if read { "font-weight: 400;" } else { "font-weight: 600;" }
                                    >
                                        {notification.title}
                                    </span>
                                    <span class="project-row-meta" style="display: block;">{notification.body}</span>
                                </span>
                                <Show when=move || !read fallback=|| ()>
                                    <span class="nav-badge nav-badge-notifications">"New"</span>
                                </Show>
                            </div>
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
