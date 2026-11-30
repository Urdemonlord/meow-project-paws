use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use paws_core::{MemoryStore, Notification, NotificationTarget, WorkspaceStore};

use crate::components::Icon;

/// Target route for a notification, per the Phase 03 scope. Task and
/// Document navigate to their page only; the specific task or document
/// is not auto-selected. Project ids come from the store (Phase 10:
/// the old version hardcoded the seed project).
fn target_href(store: &MemoryStore, target: &NotificationTarget) -> String {
    let first_project = || {
        store
            .projects()
            .into_iter()
            .next()
            .map(|p| p.id)
            .unwrap_or_default()
    };
    match target {
        NotificationTarget::Task(id) => {
            let pid = store
                .task(id)
                .map(|t| t.project_id)
                .unwrap_or_else(first_project);
            format!("/project/{pid}/board")
        }
        NotificationTarget::Document(id) => {
            let pid = store
                .document(id)
                .map(|d| d.project_id)
                .unwrap_or_else(first_project);
            format!("/project/{pid}/notes")
        }
        NotificationTarget::Room(id) => {
            let pid = store
                .room(id)
                .map(|r| r.project_id)
                .unwrap_or_else(first_project);
            format!("/project/{pid}/room/{id}")
        }
        NotificationTarget::Page(path) => path.clone(),
        // Phase 06: a new-mail notification opens the Mail page;
        // the specific message is picked from the list there.
        NotificationTarget::Email(_) => "/mail".to_string(),
    }
}

/// One notification row: title, body when non-empty, cyan dot and
/// warm background while unread. Clicking marks it read, closes the
/// panel, and navigates to its target.
#[component]
fn NotificationRow(notification: Notification, open: RwSignal<bool>) -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let navigate = use_navigate();
    let href = store.with(|s| target_href(s, &notification.target));
    let id = notification.id.clone();
    let title = notification.title.clone();
    let body = notification.body.clone();
    let body_empty = body.is_empty();
    let read = notification.read;
    let row_style = if read {
        "cursor: pointer;"
    } else {
        "cursor: pointer; background: var(--surface-warm);"
    };
    let title_style = if read {
        "font-weight: 400;"
    } else {
        "font-weight: 600;"
    };

    view! {
        <div class="list-row" style=row_style on:click=move |_| {
            store.update(|s| { s.mark_notification_read(&id); });
            open.set(false);
            navigate(&href, Default::default());
        }>
            <Show
                when=move || !read
                fallback=|| view! { <span style="width: 8px; flex-shrink: 0;"/> }
            >
                <span style="width: 8px; height: 8px; border-radius: 50%; background: var(--accent); flex-shrink: 0; margin-top: 6px;"/>
            </Show>
            <div class="list-row-title">
                <div style=title_style>{title}</div>
                <Show when=move || !body_empty>
                    <div class="muted">{body.clone()}</div>
                </Show>
            </div>
        </div>
    }
}

/// Bell button with dropdown panel. The panel
/// groups notifications under HARI INI and KEMARIN from the store
/// `group` field; any other group renders under LAINNYA.
#[component]
pub fn NotificationsBell() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let open = RwSignal::new(false);
    let notifications = move || store.with(|s| s.notifications());
    let has_today = move || notifications().iter().any(|n| n.group == "Hari ini");
    let has_yesterday = move || notifications().iter().any(|n| n.group == "Kemarin");
    let has_other = move || {
        notifications()
            .iter()
            .any(|n| n.group != "Hari ini" && n.group != "Kemarin")
    };

    view! {
        <div style="position: relative;">
            <button
                class="icon-button bell"
                aria-label="Notifikasi"
                on:click=move |_| open.update(|v| *v = !*v)
            >
                <Icon name="bell" size=18/>
            </button>
            <Show when=move || open.get()>
                <div
                    style="position: fixed; inset: 0; z-index: 49;"
                    on:click=move |_| open.set(false)
                />
                <div
                    class="card"
                    style="position: absolute; top: 40px; right: 0; width: 320px; max-height: 420px; overflow-y: auto; z-index: 50; padding: 0;"
                >
                    <div style="display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 12px 16px; border-bottom: 1px solid var(--border);">
                        <span class="panel-title">"Notifikasi"</span>
                        <button
                            class="btn"
                            style="font-size: 12px; padding: 4px 8px;"
                            on:click=move |_| {
                                store.update(|s| s.mark_all_notifications_read());
                            }
                        >
                            "Tandai semua dibaca"
                        </button>
                    </div>
                    <Show
                        when=move || notifications().is_empty()
                        fallback=move || view! {
                            <div style="padding: 4px 16px 12px;">
                                <Show when=has_today>
                                    <p class="panel-subtitle">"HARI INI"</p>
                                    <For
                                        each=move || {
                                            notifications()
                                                .into_iter()
                                                .filter(|n| n.group == "Hari ini")
                                                .collect::<Vec<_>>()
                                        }
                                        key=|n| n.id.clone()
                                        children=move |n| view! {
                                            <NotificationRow notification=n open=open/>
                                        }
                                    />
                                </Show>
                                <Show when=has_yesterday>
                                    <p class="panel-subtitle">"KEMARIN"</p>
                                    <For
                                        each=move || {
                                            notifications()
                                                .into_iter()
                                                .filter(|n| n.group == "Kemarin")
                                                .collect::<Vec<_>>()
                                        }
                                        key=|n| n.id.clone()
                                        children=move |n| view! {
                                            <NotificationRow notification=n open=open/>
                                        }
                                    />
                                </Show>
                                <Show when=has_other>
                                    <p class="panel-subtitle">"LAINNYA"</p>
                                    <For
                                        each=move || {
                                            notifications()
                                                .into_iter()
                                                .filter(|n| {
                                                    n.group != "Hari ini" && n.group != "Kemarin"
                                                })
                                                .collect::<Vec<_>>()
                                        }
                                        key=|n| n.id.clone()
                                        children=move |n| view! {
                                            <NotificationRow notification=n open=open/>
                                        }
                                    />
                                </Show>
                            </div>
                        }
                    >
                        <p class="muted" style="padding: 12px 16px; margin: 0;">
                            "Belum ada notifikasi."
                        </p>
                    </Show>
                </div>
            </Show>
        </div>
    }
}
