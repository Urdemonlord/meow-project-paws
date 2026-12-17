use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use paws_core::{MemoryStore, Notification, NotificationTarget, WorkspaceStore};

use crate::components::{focus_selector, Icon};
use crate::motion::OdometerNumber;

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
    let id = notification.id.clone();
    // Reactive by id, like the Dashboard and Projects rows: the
    // keyed `For` builds this row once, so read state, title, and
    // body must follow the store or Mark all read leaves the row
    // looking unread until the panel remounts.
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
    let row_style = {
        let read = read.clone();
        move || {
            if read() {
                ""
            } else {
                "background: var(--surface-warm);"
            }
        }
    };
    let row_label = {
        let current = current.clone();
        move || {
            let n = current();
            if n.read {
                n.title
            } else {
                format!("Unread: {}", n.title)
            }
        }
    };
    let title_style = {
        let read = read.clone();
        move || {
            if read() {
                "font-weight: 400;"
            } else {
                "font-weight: 600;"
            }
        }
    };
    let title = {
        let current = current.clone();
        move || current().title
    };
    // Memo is Copy, so the `Show` children closure below can
    // render it on every toggle without moving a closure out.
    let body = {
        let current = current.clone();
        Memo::new(move |_| current().body)
    };
    let has_body = {
        let current = current.clone();
        move || !current().body.is_empty()
    };
    let unread = move || !read();

    view! {
        <button type="button" class="list-row bell-row" style=row_style aria-label=row_label on:click=move |_| {
            let href = store.with(|s| target_href(s, &current().target));
            store.update(|s| { s.mark_notification_read(&id); });
            open.set(false);
            navigate(&href, Default::default());
        }>
            <Show
                when=unread
                fallback=|| view! { <span style="width: 8px; flex-shrink: 0;"/> }
            >
                <span aria-hidden="true" style="width: 8px; height: 8px; border-radius: 50%; background: var(--accent-text); flex-shrink: 0; margin-top: 6px;"/>
            </Show>
            <span class="list-row-title">
                <span style=title_style>{title}</span>
                <Show when=has_body>
                    <span class="muted" style="display: block;">{move || body.get()}</span>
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
    // Same unread count as the drawer Notifications badge
    // (store.unread_count), so the two signals never disagree.
    let unread = move || store.with(|s| s.unread_count());
    let bell_label = move || {
        let n = unread();
        if n == 0 {
            "Alerts".to_string()
        } else {
            format!("Alerts, {n} unread")
        }
    };
    let has_today = move || notifications().iter().any(|n| n.group == "Today");
    let has_yesterday = move || notifications().iter().any(|n| n.group == "Yesterday");
    let has_other = move || {
        notifications()
            .iter()
            .any(|n| n.group != "Today" && n.group != "Yesterday")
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
                aria-label=bell_label
                aria-haspopup="dialog"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|v| *v = !*v)
            >
                <Icon name="bell" size=18/>
                <Show when=move || { unread() > 0 }>
                    <span class="nav-badge nav-badge-notifications bell-badge" aria-hidden="true"><OdometerNumber value=Signal::derive(unread)/></span>
                </Show>
            </button>
            <Show when=move || open.get()>
                <div
                    style="position: fixed; inset: 0; z-index: 49;"
                    on:click=move |_| open.set(false)
                />
                <div
                    class="card bell-panel"
                    role="dialog"
                    aria-modal="false"
                    aria-label="Notifications"
                    style="position: absolute; top: 48px; right: 0; max-height: 420px; overflow-y: auto; z-index: 50; padding: 0;"
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                        if ev.key() == "Escape" {
                            ev.prevent_default();
                            open.set(false);
                            focus_selector("#notifications-bell-button");
                        } else if ev.key() == "Tab" {
                            if let Some(target) = ev.current_target() {
                                if let Ok(el) =
                                    wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(target)
                                {
                                    crate::components::trap_tab_within(&el, &ev);
                                }
                            }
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
                                                .filter(|n| n.group == "Today")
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
                                                .filter(|n| n.group == "Yesterday")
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
                                                    n.group != "Today" && n.group != "Yesterday"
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

#[cfg(test)]
mod tests {
    use super::target_href;
    use paws_core::{MemoryStore, NotificationTarget};

    #[test]
    fn target_href_routes_page_and_email_targets() {
        let store = MemoryStore::new();
        assert_eq!(
            target_href(&store, &NotificationTarget::Page("/tasks".to_string())),
            "/tasks"
        );
        assert_eq!(
            target_href(&store, &NotificationTarget::Email("mail-1".to_string())),
            "/mail"
        );
    }
}
