use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use paws_core::{MemoryStore, SearchHit, SearchKind, WorkspaceStore};

use crate::app::PaletteOpen;
use crate::components::Icon;
use wasm_bindgen::JsCast;

/// First project id, or create "Paws Rewrite" when the workspace
/// is still empty (Phase 10: fresh databases start empty, so the
/// palette CREATE actions must work without a seed project).
fn ensure_project(store: RwSignal<MemoryStore>) -> String {
    if let Some(p) = store.with(|s| s.projects().into_iter().next()) {
        return p.id;
    }
    let mut id = String::new();
    store.update(|s| id = s.add_project("Paws Rewrite"));
    id
}

/// First project id, if any (read-only; never creates).
fn first_project(store: RwSignal<MemoryStore>) -> Option<String> {
    store.with(|s| s.projects().into_iter().next().map(|p| p.id))
}

/// One CREATE action from the palette CREATE section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreateKind {
    Project,
    Room,
    Document,
    Task,
    AskAgent,
}

impl CreateKind {
    fn label(self) -> &'static str {
        match self {
            CreateKind::Project => "New project",
            CreateKind::Room => "New room",
            CreateKind::Document => "New document",
            CreateKind::Task => "New task",
            CreateKind::AskAgent => "Ask an agent",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            CreateKind::Project => "folder-plus",
            CreateKind::Room => "message-square-plus",
            CreateKind::Document => "file-plus",
            CreateKind::Task => "square-plus",
            CreateKind::AskAgent => "bot",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            CreateKind::Project => "Create new project",
            CreateKind::Room => "Create a room in the first project",
            CreateKind::Document => "Create a document in the first project",
            CreateKind::Task => "Create a task in the first project",
            CreateKind::AskAgent => "Open delegate panel",
        }
    }
}

/// One selectable row in the palette, with the section header it belongs
/// under. Sections change with the query: empty query shows TERAKHIR,
/// CREATE, and HALAMAN; a query shows matching CREATE and HALAMAN rows
/// first, then content hits grouped by kind.
#[derive(Clone, Debug)]
struct Entry {
    section: &'static str,
    item: EntryItem,
}

#[derive(Clone, Debug)]
enum EntryItem {
    Page {
        // Owned so project/channel pages can carry the project or
        // agent name in the label ("Board · Paws", "Channel · mus").
        label: String,
        href: String,
        icon: &'static str,
    },
    Create(CreateKind),
    Hit(SearchHit),
}

fn kind_section(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::Task => "Task",
        SearchKind::Document => "Documents",
        SearchKind::Room => "Room",
        SearchKind::Message => "Messages",
        SearchKind::Agent => "Agent",
        SearchKind::Member => "Members",
    }
}

fn kind_icon(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::Task => "square-check-big",
        SearchKind::Document => "file-text",
        SearchKind::Room => "message-square",
        SearchKind::Message => "message-circle",
        SearchKind::Agent => "bot",
        SearchKind::Member => "user",
    }
}

/// Lightweight subsequence fuzzy match: every query character must
/// appear in the target in order. Used for action and page names only;
/// content search goes through `store.global_search`.
fn fuzzy_match(query: &str, target: &str) -> bool {
    let query = query.to_lowercase();
    let target = target.to_lowercase();
    if query.is_empty() {
        return true;
    }
    let mut chars = target.chars();
    query.chars().all(|c| chars.by_ref().any(|t| t == c))
}

/// Static page hits, matched by name when a query is typed.
/// Project pages (Board, Notes, Room) are built live from every
/// project in `entries()`; they are not listed here, because a
/// fresh workspace has no seed project to point at.
/// H6 (Phase 18): Tasks, Mail, Sosial and Transfer are in the
/// sidebar but were missing here, so typing "mail" or "transfer"
/// in ⌘K never jumped to those pages.
const PAGES: [(&str, &str, &str); 19] = [
    ("Slack", "/", "home"),
    ("Dashboard", "/dashboard", "layout-dashboard"),
    ("Majelis", "/majelis", "message-square"),
    ("Agent Connections", "/agents/connections", "plug"),
    ("Agent Directory", "/agents", "users"),
    ("Tasks", "/tasks", "check-square"),
    ("Approvals", "/approvals", "square-check-big"),
    ("Routines", "/routines", "clock"),
    ("Skills & Memory", "/skills", "book-open"),
    ("Delegate a task", "/delegate", "bot"),
    ("Mail", "/mail", "mail"),
    ("Sosial", "/social", "share-2"),
    ("Transfer", "/transfers", "send"),
    ("Settings", "/settings", "settings"),
    ("Projects", "/projects", "folder"),
    ("Archived projects", "/archived-projects", "archive"),
    ("Documents", "/documents", "file-text"),
    ("Repository", "/repository", "git-branch"),
    ("Notifications", "/notifications", "bell"),
];

/// Project pages for EVERY project: Board, Notes, and each of its
/// rooms, labelled with the project name so two projects stay
/// apart. H5 (Phase 18): the palette used to know only the first
/// project's pages.
fn project_pages(store: RwSignal<MemoryStore>) -> Vec<Entry> {
    let mut out = Vec::new();
    for project in store.with(|s| s.projects()) {
        let pid = project.id;
        let name = project.name;
        out.push(Entry {
            section: "PAGES",
            item: EntryItem::Page {
                label: format!("Board · {name}"),
                href: format!("/project/{pid}/board"),
                icon: "square-kanban",
            },
        });
        out.push(Entry {
            section: "PAGES",
            item: EntryItem::Page {
                label: format!("Notes · {name}"),
                href: format!("/project/{pid}/notes"),
                icon: "file-text",
            },
        });
        for room in store.with(|s| s.rooms_for_project(&pid)) {
            out.push(Entry {
                section: "PAGES",
                item: EntryItem::Page {
                    label: format!("Room {} · {name}", room.name),
                    href: format!("/project/{pid}/room/{}", room.id),
                    icon: "message-square",
                },
            });
        }
    }
    out
}

/// One 1:1 channel entry per agent. H2 (Phase 18): `/channel/:agent`
/// was reachable only from a button on /agents or an agent profile,
/// and was listed nowhere in the palette.
fn channel_pages(store: RwSignal<MemoryStore>) -> Vec<Entry> {
    store
        .with(|s| s.agents())
        .into_iter()
        .map(|agent| Entry {
            section: "CHANNEL",
            item: EntryItem::Page {
                label: format!("Channel · {}", agent.name),
                href: format!("/channel/{}", agent.id),
                icon: "message-square",
            },
        })
        .collect()
}

const CREATES: [CreateKind; 5] = [
    CreateKind::Project,
    CreateKind::Room,
    CreateKind::Document,
    CreateKind::Task,
    CreateKind::AskAgent,
];

/// Command palette (FigCraft v2/v11, AFD sections 10 and 11).
///
/// Opens with Ctrl+K / Cmd+K from anywhere, closes on Esc. Typing
/// filters actions by name and content via `store.global_search`.
/// CREATE actions really create in the store and then navigate.
/// "Ask an agent" opens the delegation panel (`/delegate`): that is
/// the Phase 04 answer to AFD open question 10, replacing the Phase
/// 03 answer (navigate to the Agent Directory). The palette itself
/// opens with no animation (Gerak spec, DESIGN.md v13).
#[component]
pub fn CommandPalette() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let open = use_context::<PaletteOpen>().expect("palette context").0;
    // StoredValue is Copy, so the `run` closure built on it stays Copy
    // too. That matters: the palette view lives inside `<Show>`, whose
    // children closure must be `Fn`, and any handler inside it may only
    // move Copy values out of the component scope.
    let navigate = StoredValue::new(use_navigate());
    let query = RwSignal::new(String::new());
    let selected = RwSignal::new(0usize);
    let input_ref = NodeRef::<leptos::html::Input>::new();

    // Focus returns to the opener on close (decision v55-3).
    let opener: RwSignal<Option<web_sys::HtmlElement>> = RwSignal::new(None);
    let close = move || {
        open.set(false);
        query.set(String::new());
        selected.set(0);
        if let Some(el) = opener.get_untracked() {
            let _ = el.focus();
        }
    };

    // Flat selectable list for the current query. Recomputed on demand
    // so arrow keys, Enter, and rendering always agree.
    let entries = move || -> Vec<Entry> {
        let q = query.get();
        let trimmed = q.trim();
        if trimmed.is_empty() {
            let mut list = Vec::new();
            // TERAKHIR: recent rooms and documents from the store. The
            // store keeps no recency timestamp, so store order is used.
            let rooms = store.with(|s| s.rooms());
            for room in rooms.iter().take(3) {
                let project_name = store.with(|s| {
                    s.project(&room.project_id)
                        .map(|p| p.name)
                        .unwrap_or_default()
                });
                list.push(Entry {
                    section: "RECENT",
                    item: EntryItem::Hit(SearchHit {
                        kind: SearchKind::Room,
                        id: room.id.clone(),
                        title: room.name.clone(),
                        subtitle: format!("Room, {project_name}"),
                    }),
                });
            }
            for doc in store.with(|s| s.documents()).iter().take(3) {
                list.push(Entry {
                    section: "RECENT",
                    item: EntryItem::Hit(SearchHit {
                        kind: SearchKind::Document,
                        id: doc.id.clone(),
                        title: doc.title.clone(),
                        subtitle: format!("Document, {}", doc.tag),
                    }),
                });
            }
            for kind in CREATES {
                list.push(Entry {
                    section: "CREATE",
                    item: EntryItem::Create(kind),
                });
            }
            list.extend(project_pages(store));
            for (label, href, icon) in PAGES {
                list.push(Entry {
                    section: "PAGES",
                    item: EntryItem::Page {
                        label: label.to_string(),
                        href: href.to_string(),
                        icon,
                    },
                });
            }
            list.extend(channel_pages(store));
            list
        } else {
            let mut list = Vec::new();
            // CREATE stays reachable with a query: the query doubles as
            // the new item's title (run uses it), so filtering CREATE by
            // the query would hide "New task" exactly when the user has
            // typed a task title. Pages and content hits still filter.
            for kind in CREATES {
                list.push(Entry {
                    section: "CREATE",
                    item: EntryItem::Create(kind),
                });
            }
            for (label, href, icon) in PAGES {
                if fuzzy_match(trimmed, label) {
                    list.push(Entry {
                        section: "PAGES",
                        item: EntryItem::Page {
                            label: label.to_string(),
                            href: href.to_string(),
                            icon,
                        },
                    });
                }
            }
            // Project pages and channels are searchable too, not just
            // listed on an empty query (H2/H5).
            for entry in project_pages(store) {
                if let EntryItem::Page { label, .. } = &entry.item {
                    if fuzzy_match(trimmed, label) {
                        list.push(entry);
                    }
                }
            }
            for entry in channel_pages(store) {
                if let EntryItem::Page { label, .. } = &entry.item {
                    if fuzzy_match(trimmed, label) || fuzzy_match(trimmed, "channel") {
                        list.push(entry);
                    }
                }
            }
            for hit in store.with(|s| s.global_search(trimmed)) {
                let section = kind_section(hit.kind);
                list.push(Entry {
                    section,
                    item: EntryItem::Hit(hit),
                });
            }
            list
        }
    };

    // Page-level jump-to for a content hit. Opening the specific task
    // drawer or document reader from a hit is a later refinement.
    let hit_href = move |hit: &SearchHit| -> String {
        match hit.kind {
            SearchKind::Task => {
                let pid = store
                    .with(|s| s.task(&hit.id).map(|t| t.project_id))
                    .or_else(|| first_project(store));
                match pid {
                    Some(pid) => format!("/project/{pid}/board"),
                    None => "/".to_string(),
                }
            }
            SearchKind::Document => {
                let pid = store
                    .with(|s| s.document(&hit.id).map(|d| d.project_id))
                    .or_else(|| first_project(store));
                match pid {
                    Some(pid) => format!("/project/{pid}/notes"),
                    None => "/".to_string(),
                }
            }
            SearchKind::Room => {
                let pid = store
                    .with(|s| s.room(&hit.id).map(|r| r.project_id))
                    .or_else(|| first_project(store));
                match pid {
                    Some(pid) => format!("/project/{pid}/room/{}", hit.id),
                    None => "/".to_string(),
                }
            }
            SearchKind::Message => {
                let room_id = store.with(|s| s.message(&hit.id).map(|m| m.room_id));
                match room_id {
                    Some(rid) => {
                        let pid = store
                            .with(|s| s.room(&rid).map(|r| r.project_id))
                            .or_else(|| first_project(store));
                        match pid {
                            Some(pid) => format!("/project/{pid}/room/{rid}"),
                            None => "/".to_string(),
                        }
                    }
                    None => "/".to_string(),
                }
            }
            SearchKind::Agent | SearchKind::Member => "/agents".to_string(),
        }
    };

    let run = move |entry: Entry| {
        let title = query.get().trim().to_string();
        match entry.item {
            EntryItem::Page { href, .. } => {
                close();
                navigate.get_value()(&href, Default::default());
            }
            EntryItem::Hit(hit) => {
                let href = hit_href(&hit);
                close();
                navigate.get_value()(&href, Default::default());
            }
            EntryItem::Create(kind) => {
                let href = match kind {
                    CreateKind::Task => {
                        let name = if title.is_empty() {
                            "New task".to_string()
                        } else {
                            title
                        };
                        let pid = ensure_project(store);
                        store.update(|s| {
                            s.add_task(&pid, &name);
                        });
                        format!("/project/{pid}/board")
                    }
                    CreateKind::Document => {
                        let name = if title.is_empty() {
                            "New document".to_string()
                        } else {
                            title
                        };
                        let pid = ensure_project(store);
                        store.update(|s| {
                            s.add_document(&pid, &name);
                        });
                        format!("/project/{pid}/notes")
                    }
                    CreateKind::Project => {
                        let name = if title.is_empty() {
                            "New project".to_string()
                        } else {
                            title
                        };
                        let mut id = String::new();
                        store.update(|s| id = s.add_project(&name));
                        format!("/project/{id}")
                    }
                    CreateKind::Room => {
                        let name = if title.is_empty() {
                            "New room".to_string()
                        } else {
                            title
                        };
                        let pid = ensure_project(store);
                        let mut id = String::new();
                        store.update(|s| id = s.add_room(&pid, &name));
                        if id.is_empty() {
                            format!("/project/{pid}/board")
                        } else {
                            format!("/project/{pid}/room/{id}")
                        }
                    }
                    // Phase 04: "Ask an agent" opens the delegation
                    // panel. AFD open question 10 answered: the
                    // palette action opens the delegate panel.
                    CreateKind::AskAgent => "/delegate".to_string(),
                };
                close();
                navigate.get_value()(&href, Default::default());
            }
        }
    };

    let run_for_selected = run.clone();
    let run_selected = move || {
        if let Some(entry) = entries().into_iter().nth(selected.get()) {
            run_for_selected(entry);
        }
    };

    let move_selection = move |delta: isize| {
        let len = entries().len() as isize;
        if len == 0 {
            return;
        }
        let next = (selected.get() as isize + delta).rem_euclid(len);
        selected.set(next as usize);
    };

    // Global shortcut: Ctrl+K / Cmd+K toggles from anywhere, Esc
    // closes. The callback runs outside the reactive owner, so it only
    // touches signals captured here, never use_context.
    let open_signal = open;
    let close_signal = close;
    let shortcut = window_event_listener(leptos::ev::keydown, move |ev| {
        if (ev.ctrl_key() || ev.meta_key()) && ev.key().to_lowercase() == "k" {
            ev.prevent_default();
            open_signal.update(|v| *v = !*v);
        } else if ev.key() == "Escape" && open_signal.get() {
            close_signal();
        }
    });
    on_cleanup(move || shortcut.remove());

    // When the palette opens, clear the query and focus the input.
    Effect::new(move |_| {
        if open.get() {
            if let Some(active) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.active_element())
            {
                opener.set(active.dyn_into::<web_sys::HtmlElement>().ok());
            }
            query.set(String::new());
            selected.set(0);
            if let Some(el) = input_ref.get() {
                let _ = el.focus();
            }
        }
    });

    let run_selected_key = run_selected.clone();
    let rows = move || {
        let list = entries();
        let sel = selected.get();
        let mut last_section: Option<&'static str> = None;
        let mut out = Vec::new();
        for (i, entry) in list.iter().enumerate() {
            if last_section != Some(entry.section) {
                last_section = Some(entry.section);
                let section = entry.section;
                out.push(
                    view! {
                        <p role="presentation" style="margin: 12px 12px 4px; font-size: 11px; font-weight: 700; letter-spacing: 0.06em; color: var(--muted);">{section}</p>
                    }
                    .into_any(),
                );
            }
            let (icon, label, sub) = match &entry.item {
                EntryItem::Page { label, icon, .. } => (*icon, label.to_string(), String::new()),
                EntryItem::Create(kind) => (
                    kind.icon(),
                    kind.label().to_string(),
                    kind.hint().to_string(),
                ),
                EntryItem::Hit(hit) => {
                    (kind_icon(hit.kind), hit.title.clone(), hit.subtitle.clone())
                }
            };
            let is_selected = i == sel;
            let entry_clone = entry.clone();
            let run_row = run.clone();
            let row_style = if is_selected {
                "display: flex; align-items: center; gap: 10px; width: 100%; padding: 8px 12px; border: none; background: var(--surface-warm); color: var(--ink); text-align: left; cursor: pointer; font: inherit;"
            } else {
                "display: flex; align-items: center; gap: 10px; width: 100%; padding: 8px 12px; border: none; background: transparent; color: var(--ink); text-align: left; cursor: pointer; font: inherit;"
            };
            out.push(
                view! {
                    <button
                        type="button"
                        id=format!("palette-option-{i}")
                        tabindex="-1"
                        role="option"
                        aria-selected=is_selected.to_string()
                        style=row_style
                        on:click=move |_| run_row(entry_clone.clone())
                        on:mouseenter=move |_| selected.set(i)
                    >
                        <Icon name=icon size=16/>
                        <span style="flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{label}</span>
                        {(!sub.is_empty()).then(|| view! {
                            <span style="font-size: 12px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{sub}</span>
                        })}
                    </button>
                }
                .into_any(),
            );
        }
        if list.is_empty() {
            let q = query.get();
            out.push(
                view! {
                    <p role="presentation" style="margin: 12px; color: var(--muted);">{format!("No results for '{}'.", q.trim())}</p>
                }
                .into_any(),
            );
        }
        out.collect_view()
    };

    view! {
        <Show when=move || open.get()>
            <div
                style="position: fixed; inset: 0; z-index: 100; display: flex; align-items: flex-start; justify-content: center; padding: 12vh 16px 16px; background: rgba(34, 29, 23, 0.5);"
                on:click=move |_| close()
            >
                <div
                    role="dialog"
                    aria-modal="true"
                    aria-label="Command palette"
                    style="width: 100%; max-width: 560px; max-height: 70vh; overflow-y: auto; background: var(--surface); border: 1px solid var(--border); border-radius: 8px; box-shadow: 0 16px 48px rgba(34, 29, 23, 0.25);"
                    on:click=move |ev| ev.stop_propagation()
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                        // Tab stays inside the modal palette. The
                        // combobox input is the only tabbable
                        // element; options are reached by arrows
                        // through aria-activedescendant.
                        if ev.key() == "Tab" {
                            ev.prevent_default();
                            if let Some(el) = input_ref.get() {
                                let _ = el.focus();
                            }
                        }
                    }
                >
                    <div class="palette-search" style="display: flex; align-items: center; gap: 8px; padding: 12px; border-bottom: 1px solid var(--border);">
                        <Icon name="search" size=16/>
                        <input
                            node_ref=input_ref
                            type="search"
                            role="combobox"
                            aria-label="Search pages, commands, or members"
                            aria-expanded="true"
                            aria-controls="palette-listbox"
                            aria-autocomplete="list"
                            aria-activedescendant=move || {
                                let count = entries().len();
                                if count == 0 {
                                    None
                                } else {
                                    Some(format!(
                                        "palette-option-{}",
                                        selected.get().min(count - 1)
                                    ))
                                }
                            }
                            placeholder="Search pages, commands, or members..."
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                query.set(event_target_value(&ev));
                                selected.set(0);
                            }
                            on:keydown=move |ev| {
                                match ev.key().as_str() {
                                    "ArrowDown" => {
                                        ev.prevent_default();
                                        move_selection(1);
                                    }
                                    "ArrowUp" => {
                                        ev.prevent_default();
                                        move_selection(-1);
                                    }
                                    "Enter" => {
                                        ev.prevent_default();
                                        run_selected_key();
                                    }
                                    "Escape" => {
                                        ev.prevent_default();
                                        close();
                                    }
                                    _ => {}
                                }
                            }
                            style="flex: 1; min-width: 0; border: none; outline: none; background: transparent; color: var(--ink); font: inherit;"
                        />
                        <kbd>"⌘K"</kbd>
                    </div>
                    <div id="palette-listbox" role="listbox" aria-label="Results" style="padding-bottom: 8px;">
                        {rows}
                    </div>
                    <div style="display: flex; gap: 16px; padding: 8px 12px; border-top: 1px solid var(--border); font-size: 12px; color: var(--muted);">
                        <span>"↑↓ choose"</span>
                        <span>"Enter to run"</span>
                        <span>"Esc close"</span>
                    </div>
                </div>
            </div>
        </Show>
    }
}
