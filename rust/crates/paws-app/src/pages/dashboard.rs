use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use paws_core::{MemoryStore, TaskStatus, WorkspaceStore};

use crate::app::PaletteOpen;
use crate::components::{
    Icon, PawsBadge, PawsButton, PawsCard, PawsCardContent, PawsCardHeader, PawsCardTitle,
    PawsCheckbox, PawsTable, PawsTableBody, PawsTableCell, PawsTableHead, PawsTableHeader,
    PawsTableRow,
};

/// First project id, or create "Paws Rewrite" when the workspace
/// is still empty (Phase 10: fresh databases start empty, so the
/// quick actions must work without a seed project).
fn ensure_project(store: RwSignal<MemoryStore>) -> String {
    if let Some(p) = store.with(|s| s.projects().into_iter().next()) {
        return p.id;
    }
    let mut id = String::new();
    store.update(|s| id = s.add_project("Paws Rewrite"));
    id
}

/// Time-of-day greeting in Bahasa Indonesia, from the local clock
/// (P3: the old "Good morning, Arya." showed at any hour).
fn greeting() -> &'static str {
    match js_sys::Date::new_0().get_hours() {
        4..=10 => "Selamat pagi, Arya.",
        11..=14 => "Selamat siang, Arya.",
        15..=18 => "Selamat sore, Arya.",
        _ => "Selamat malam, Arya.",
    }
}

/// Honest badge tone for a project status string (P9): only an
/// active project is green. A finished project reads info, a
/// paused one warning, and anything unrecognised falls back to
/// neutral, never success.
fn project_status_tone(status: &str) -> &'static str {
    match status.to_lowercase().as_str() {
        "aktif" | "active" => "success",
        "selesai" | "done" | "complete" | "completed" => "info",
        "jeda" | "ditunda" | "paused" | "on hold" => "warning",
        _ => "",
    }
}

/// Dashboard, Phase 10: every number and list is read live from
/// the store. A fresh workspace shows an honest empty state; the
/// quick actions create real projects, rooms, documents, and tasks.
/// Phase 18: cards, table, badges, and quick actions render through
/// the shared `Paws*` wrappers (singlestage 0.4.1).
#[component]
pub fn Dashboard() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let navigate = use_navigate();

    let is_empty = move || store.with(|s| s.projects().is_empty());

    // `use_navigate` is Clone but not Copy: each handler takes
    // its own clone.
    let new_project = {
        let navigate = navigate.clone();
        move |_| {
            let mut id = String::new();
            store.update(|s| id = s.add_project("Proyek baru"));
            navigate(&format!("/project/{id}"), Default::default());
        }
    };
    let new_room = {
        let navigate = navigate.clone();
        move |_| {
            let pid = ensure_project(store);
            let mut id = String::new();
            store.update(|s| id = s.add_room(&pid, "Room baru"));
            navigate(&format!("/project/{pid}/room/{id}"), Default::default());
        }
    };
    let new_document = {
        let navigate = navigate.clone();
        move |_| {
            let pid = ensure_project(store);
            store.update(|s| {
                s.add_document(&pid, "Dokumen baru");
            });
            navigate(&format!("/project/{pid}/notes"), Default::default());
        }
    };
    let new_task = {
        let navigate = navigate.clone();
        move |_| {
            let pid = ensure_project(store);
            store.update(|s| {
                s.add_task(&pid, "Task baru");
            });
            navigate(&format!("/project/{pid}/board"), Default::default());
        }
    };
    let ask_agent = {
        let navigate = navigate.clone();
        move |_| {
            navigate("/delegate", Default::default());
        }
    };

    // Continue Working: Arya's newest open tasks first (D13: the
    // task is the thing most often picked back up), then the newest
    // documents and rooms.
    let continue_working = move || {
        store.with(|s| {
            let mut items: Vec<(String, String, String)> = Vec::new();
            let mut tasks = s.tasks();
            tasks.reverse();
            for t in tasks
                .into_iter()
                .filter(|t| t.assignee == "Arya" && t.status != TaskStatus::Done)
                .take(3)
            {
                items.push((
                    t.title,
                    "Task".to_string(),
                    format!("/project/{}/board", t.project_id),
                ));
            }
            let mut docs = s.documents();
            docs.reverse();
            for d in docs.into_iter().take(3) {
                items.push((
                    d.title,
                    "Dokumen".to_string(),
                    format!("/project/{}/notes", d.project_id),
                ));
            }
            let mut rooms = s.rooms();
            rooms.reverse();
            for r in rooms.into_iter().take(2) {
                items.push((
                    format!("#{}", r.name),
                    "Room".to_string(),
                    format!("/project/{}/room/{}", r.project_id, r.id),
                ));
            }
            items
        })
    };
    // My Focus: tasks assigned to Arya. The checkbox moves the
    // task to Done and back, and the change persists.
    let my_focus = move || {
        store.with(|s| {
            s.tasks()
                .into_iter()
                .filter(|t| t.assignee == "Arya")
                .collect::<Vec<_>>()
        })
    };
    let focus_open = move || {
        my_focus()
            .iter()
            .filter(|t| t.status != TaskStatus::Done)
            .count()
    };
    // Phase 15 (v19): the subtitle counts Arya's open focus tasks
    // live, instead of a hardcoded "1 hal butuh kamu".
    let needs_count = move || {
        store.with(|s| {
            s.tasks()
                .into_iter()
                .filter(|t| t.assignee == "Arya" && t.status != TaskStatus::Done)
                .count()
        })
    };
    let palette_open = use_context::<PaletteOpen>().expect("palette context").0;
    // Live activity: the newest activity events, newest first.
    let activity = move || {
        store.with(|s| {
            let mut events = s.activity_events();
            events.reverse();
            events.truncate(8);
            events
        })
    };

    view! {
        <div class="page">
            <header class="page-header">
                <h1 class="page-title">{greeting()}</h1>
                <p class="page-subtitle">{move || format!("Ringkasan harimu · {} hal butuh kamu", needs_count())}</p>
            </header>

            <section class="hero">
                <p class="hero-eyebrow">"Meow Labs"</p>
                <div class="hero-search" role="button" on:click=move |_| palette_open.set(true)>
                    <Icon name="search" size=16/>
                    <span class="hero-search-text">"Cari apa pun di workspace..."</span>
                    <kbd>"⌘K"</kbd>
                </div>
                <div class="quick-actions">
                    <PawsButton variant="primary" on_click=Callback::new(new_project)>"Proyek baru"</PawsButton>
                    <PawsButton variant="secondary" on_click=Callback::new(new_room)>"Room baru"</PawsButton>
                    <PawsButton variant="secondary" on_click=Callback::new(new_document)>"Dokumen baru"</PawsButton>
                    <PawsButton variant="secondary" on_click=Callback::new(new_task)>"Task baru"</PawsButton>
                    <PawsButton variant="secondary" on_click=Callback::new(ask_agent)>"Tanya agent"</PawsButton>
                </div>
            </section>

            <Show when=move || is_empty() fallback=|| ()>
                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Workspace masih kosong"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <p class="muted">"Belum ada proyek, room, dokumen, atau task. Buat yang pertama dari tombol di atas, atau minta agent mengerjakannya dari Tanya agent."</p>
                    </PawsCardContent>
                </PawsCard>
            </Show>

            <div class="grid-2">
                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Lanjutkan kerja"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <For
                            each=continue_working
                            key=|(title, kind, _)| format!("{kind}:{title}")
                            children=move |(title, kind, href)| {
                                view! {
                                    <div class="list-row">
                                        <span class="list-row-title"><A href=href>{title}</A></span>
                                        <PawsBadge text=kind tone="info"/>
                                    </div>
                                }
                            }
                        />
                        <Show when=move || continue_working().is_empty() fallback=|| ()>
                            <p class="muted">"Belum ada yang dikerjakan. Buat dokumen, room, atau task dari tombol di atas."</p>
                        </Show>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Fokus saya"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <For
                            each=my_focus
                            key=|t| t.id.clone()
                            children=move |task| {
                                let done = task.status == TaskStatus::Done;
                                let meta = if task.due.is_empty() {
                                    task.status.label().to_string()
                                } else {
                                    format!("jatuh tempo {}", task.due)
                                };
                                let board_href = format!("/project/{}/board", task.project_id);
                                let title = task.title.clone();
                                // Phase 18: the checkbox is `PawsCheckbox`,
                                // two-way bound to this row-local signal.
                                // The effect persists flips to the store,
                                // and only flips: on mount the signal
                                // already matches the store, so it is a
                                // no-op, and the row re-renders from the
                                // store when the status changes elsewhere.
                                let checked = RwSignal::new(done);
                                let id_write = task.id.clone();
                                Effect::new(move |_| {
                                    let c = checked.get();
                                    store.update(|s| {
                                        if let Some(t) = s.task(&id_write) {
                                            let is_done = t.status == TaskStatus::Done;
                                            if is_done != c {
                                                s.move_task(
                                                    &id_write,
                                                    if c { TaskStatus::Done } else { TaskStatus::Todo },
                                                );
                                            }
                                        }
                                    });
                                });
                                view! {
                                    <div class="list-row">
                                        <PawsCheckbox checked=checked aria_label=format!("Tandai {} selesai", title)/>
                                        <span class="list-row-title" class:done=done><A href=board_href>{task.title}</A></span>
                                        <span class="list-row-meta">{meta}</span>
                                    </div>
                                }
                            }
                        />
                        <Show when=move || my_focus().is_empty() fallback=|| ()>
                            <p class="muted">"Tidak ada task yang ditugaskan ke Arya."</p>
                        </Show>
                        <p class="panel-foot">{move || format!("Hari ini, {} task", focus_open())}</p>
                    </PawsCardContent>
                </PawsCard>
            </div>

            <div class="grid-2">
                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Proyek"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <PawsTable>
                            <PawsTableHeader>
                                <PawsTableRow>
                                    <PawsTableHead>"Proyek"</PawsTableHead>
                                    <PawsTableHead>"Pemilik"</PawsTableHead>
                                    <PawsTableHead>"Progres"</PawsTableHead>
                                    <PawsTableHead>"Status"</PawsTableHead>
                                </PawsTableRow>
                            </PawsTableHeader>
                            <PawsTableBody>
                                <For
                                    each=move || store.with(|s| s.projects())
                                    key=|p| p.id.clone()
                                    children=move |project| {
                                        let href = format!("/project/{}", project.id);
                                        let pid = project.id.clone();
                                        let progress = move || {
                                            let pid = pid.clone();
                                            store.with(|s| {
                                                let tasks = s.tasks_for_project(&pid);
                                                if tasks.is_empty() {
                                                    0
                                                } else {
                                                    let done = tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
                                                    (done * 100 / tasks.len()) as u8
                                                }
                                            })
                                        };
                                        // The closure is used twice (bar
                                        // width + label), so it is cloned.
                                        let progress_text = progress.clone();
                                        let tone = project_status_tone(&project.status);
                                        view! {
                                            <PawsTableRow>
                                                <PawsTableCell><A href=href>{project.name}</A></PawsTableCell>
                                                <PawsTableCell>{project.owner}</PawsTableCell>
                                                <PawsTableCell>
                                                    <span class="progress">
                                                        <span class="progress-bar" style=move || format!("width: {}%", progress())/>
                                                    </span>
                                                    {move || format!("{}%", progress_text())}
                                                </PawsTableCell>
                                                <PawsTableCell><PawsBadge text=project.status tone=tone/></PawsTableCell>
                                            </PawsTableRow>
                                        }
                                    }
                                />
                            </PawsTableBody>
                        </PawsTable>
                        <Show when=move || store.with(|s| s.projects()).is_empty() fallback=|| ()>
                            <p class="muted">"Belum ada proyek."</p>
                        </Show>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Aktivitas"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <For
                            each=activity
                            key=|e| e.id.clone()
                            children=move |event| {
                                view! {
                                    <div class="list-row">
                                        <span class="list-row-title"><strong>{event.actor}</strong> {format!(" {}", event.text)}</span>
                                        <span class="list-row-meta">{event.time}</span>
                                    </div>
                                }
                            }
                        />
                        <Show when=move || activity().is_empty() fallback=|| ()>
                            <p class="muted">"Belum ada aktivitas tercatat."</p>
                        </Show>
                        <h2 class="panel-title panel-title-spaced">"Aktivitas agent"</h2>
                        {move || {
                            let cards = store.with(|s| s.progress_cards());
                            if cards.is_empty() {
                                view! { <p class="muted">"Belum ada aktivitas agent."</p> }.into_any()
                            } else {
                                view! {
                                    <div>
                                        <For
                                            each=move || {
                                                let mut c = store.with(|s| s.progress_cards());
                                                c.reverse();
                                                c.truncate(3);
                                                c
                                            }
                                            key=|c| c.id.clone()
                                            children=move |card| {
                                                let done = card.steps.iter().filter(|s| s.state == paws_core::ProgressStepState::Done).count();
                                                let total = card.steps.len();
                                                view! {
                                                    <div class="list-row">
                                                        <span class="list-row-title"><strong>{card.agent}</strong> {format!(" {}", card.title)}</span>
                                                        <span class="list-row-meta">{format!("{done} dari {total} · {}", card.state.label())}</span>
                                                    </div>
                                                }
                                            }
                                        />
                                    </div>
                                }
                                .into_any()
                            }
                        }}
                    </PawsCardContent>
                </PawsCard>
            </div>
        </div>
    }
}
