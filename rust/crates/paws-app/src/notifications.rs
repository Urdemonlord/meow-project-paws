use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use paws_core::{MemoryStore, Notification, NotificationTarget, WorkspaceStore};

use crate::components::{focus_selector, Icon};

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
        ""
    } else {
        "background: var(--surface-warm);"
    };
    let row_label = if read {
        title.clone()
    } else {
        format!("Unread: {title}")
    };
    let title_style = if read {
        "font-weight: 400;"
    } else {
        "font-weight: 600;"
    };

    view! {
        <button type="button" class="list-row bell-row" style=row_style aria-label=row_label on:click=move |_| {
            store.update(|s| { s.mark_notification_read(&id); });
            open.set(false);
            navigate(&href, Default::default());
        }>
            <Show
                when=move || !read
                fallback=|| view! { <span style="width: 8px; flex-shrink: 0;"/> }
            >
                <span aria-hidden="true" style="width: 8px; height: 8px; border-radius: 50%; background: var(--accent-text); flex-shrink: 0; margin-top: 6px;"/>
            </Show>
            <span class="list-row-title">
                <span style=title_style>{title}</span>
                <Show when=move || !body_empty>
                    <span class="muted" style="display: block;">{body.clone()}</span>
                </Show>
            </span>
        </button>
    }
}

/// Bell button with dropdown panel. The panel
/// groups notifications under TODAY and YESTERDAY from the store
/// `group` field; any other group renders under OTHER.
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

    Effect::new(move |_| {
        if open.get() {
            focus_selector(".bell-mark-read");
        }
    });

    view! {
        <div style="position: relative;">
            <button
                type="button"
                id="notifications-bell-button"
                class="icon-button bell"
                aria-label="Alerts"
                aria-haspopup="dialog"
                aria-expanded=move || open.get().to_string()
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
                    class="card bell-panel"
                    role="dialog"
                    aria-label="Notifications"
                    style="position: absolute; top: 48px; right: 0; max-height: 420px; overflow-y: auto; z-index: 50; padding: 0;"
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                        if ev.key() == "Escape" {
                            ev.prevent_default();
                            open.set(false);
                            focus_selector("#notifications-bell-button");
                        }
                    }
                >
                    <div style="display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 12px 16px; border-bottom: 1px solid var(--border);">
                        <span class="panel-title">"Notifications"</span>
                        <button
                            type="button"
                            class="btn bell-mark-read"
                            on:click=move |_| {
                                store.update(|s| s.mark_all_notifications_read());
                            }
                        >
                            "Mark all read"
                        </button>
                    </div>
                    <Show
                        when=move || notifications().is_empty()
                        fallback=move || view! {
                            <div style="padding: 4px 16px 12px;">
                                <Show when=has_today>
                                    <p class="panel-subtitle">"TODAY"</p>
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
                                    <p class="panel-subtitle">"YESTERDAY"</p>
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
                                    <p class="panel-subtitle">"OTHER"</p>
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
                            "No notifications yet."
                        </p>
                    </Show>
                </div>
            </Show>
        </div>
    }
}
