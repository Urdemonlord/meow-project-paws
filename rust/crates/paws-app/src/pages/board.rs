use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_params_map, use_query_map};
use leptos_router::NavigateOptions;
use paws_core::{MemoryStore, Priority, Task, TaskStatus, TaskUpdate, WorkspaceStore};

use crate::app::{NowMs, SessionUser};
use crate::components::{
    focus_selector, session_identity, ConfirmModal, PageHeader, PawsBadge, PawsButton, PawsInput,
    PawsSelect, PawsTable, PawsTableBody, PawsTableCell, PawsTableHead, PawsTableHeader,
    PawsTableRow, PawsTabs, PawsTabsContent, PawsTabsList, PawsTabsTrigger, PawsTextarea,
};
use crate::markdown::render_markdown_simple;
use crate::motion::reduced_motion;
use std::time::Duration;

/// The four kanban columns, in order.
const COLUMNS: [(TaskStatus, &str); 4] = [
    (TaskStatus::Todo, "Todo"),
    (TaskStatus::InProgress, "In Progress"),
    (TaskStatus::Review, "Review"),
    (TaskStatus::Done, "Done"),
];

/// Board, List, Timeline, Calendar, or Table: five views over
/// the same store tasks (Phase 11: Timeline/Calendar/Table are
/// real views now, not tabs showing the Board).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BoardView {
    Board,
    List,
    Timeline,
    Calendar,
    Table,
}

/// Parse a `YYYY-MM-DD` due date into (year, month, day).
/// Free-text dates never reach here: the drawer stores due dates
/// from a `type="date"` input (Phase 10).
///
/// Row key for every task `For` on this page: it changes when any
/// displayed field changes, so the `For` recreates the row instead
/// of reusing a row built from a stale snapshot. This matters since
/// Phase 18: `PawsTabsContent` keeps all five panels mounted (only
/// `hidden` flips), so rows are no longer rebuilt on view switch;
/// a plain id key would keep showing the old title/status/priority
/// after an edit made in another view (or in the drawer).
fn task_row_key(t: &Task) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        t.id,
        t.title,
        t.tag,
        t.assignee,
        t.due,
        t.status.label(),
        t.priority.label()
    )
}
fn parse_due(due: &str) -> Option<(i32, u32, u32)> {
    let parts: Vec<&str> = due.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let day: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Weekday of a date, 0 = Sunday .. 6 = Saturday (Zeller's
/// congruence). Pure, so the calendar grid needs no date
/// library.
fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let (y, m) = if month <= 2 {
        (year - 1, month + 12)
    } else {
        (year, month)
    };
    let q = day as i32;
    let k = y % 100;
    let j = y.div_euclid(100);
    let h = (q + (13 * (m as i32 + 1)) / 5 + k + k / 4 + j / 4 + 5 * j).rem_euclid(7);
    // Zeller: 0 = Saturday. Shift to 0 = Sunday.
    ((h + 6) % 7) as u32
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "Januari",
        2 => "Februari",
        3 => "Maret",
        4 => "April",
        5 => "Mei",
        6 => "Juni",
        7 => "Juli",
        8 => "Agustus",
        9 => "September",
        10 => "Oktober",
        11 => "November",
        12 => "Desember",
        _ => "",
    }
}

// style.css has no generic input rule, and board.rs must not edit it,
// so controls carry their own inline styling.
const CONTROL_STYLE: &str = "width: 100%; padding: 8px 12px; border: 1px solid var(--border-control); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;";
const TITLE_STYLE: &str = "width: 100%; padding: 8px 12px; border: 1px solid var(--border-control); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 15px; font-weight: 600;";
const DRAWER_STYLE: &str = "position: fixed; top: 0; right: 0; bottom: 0; width: min(440px, 92vw); background: var(--surface); border-left: 1px solid var(--border); z-index: 50; overflow-y: auto; padding: 16px; display: flex; flex-direction: column; gap: 12px;";
const BACKDROP_STYLE: &str =
    "position: fixed; inset: 0; background: rgba(34, 29, 23, 0.5); z-index: 45;";

/// Percent-encode one query key or value (RFC 3986 unreserved
/// characters stay literal, everything else becomes `%XX` over
/// the UTF-8 bytes). Query values come back from the router
/// decoded, so writing them raw would let a value containing
/// `&`, `=`, `#`, or a space corrupt the rewritten query.
fn percent_encode_query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn status_from_value(value: &str) -> Option<TaskStatus> {
    match value {
        "Todo" => Some(TaskStatus::Todo),
        "InProgress" => Some(TaskStatus::InProgress),
        "Review" => Some(TaskStatus::Review),
        "Done" => Some(TaskStatus::Done),
        _ => None,
    }
}

fn priority_from_value(value: &str) -> Option<Priority> {
    match value {
        "Low" => Some(Priority::Low),
        "Medium" => Some(Priority::Medium),
        "High" => Some(Priority::High),
        "Urgent" => Some(Priority::Urgent),
        _ => None,
    }
}

fn status_tone(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "",
        TaskStatus::InProgress => "info",
        TaskStatus::Review => "warning",
        TaskStatus::Done => "success",
    }
}

fn priority_tone(priority: Priority) -> &'static str {
    match priority {
        Priority::Low => "",
        Priority::Medium => "info",
        Priority::High => "warning",
        Priority::Urgent => "danger",
    }
}

/// Board and List over the store tasks for one project, with drag and
/// drop between columns and a task detail drawer.
#[component]
pub fn BoardPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // Phase 32: ticking clock for relative comment ages (see
    // `NowMs` in `app.rs`).
    let now = use_context::<NowMs>()
        .map(|n| n.0)
        .unwrap_or_else(|| RwSignal::new(js_sys::Date::now() as i64));
    let session_user = use_context::<SessionUser>()
        .map(|u| u.0)
        .unwrap_or_else(|| RwSignal::new(String::new()));
    let author_name = move || store.with(|s| session_identity(s, &session_user.get()).0);
    let params = use_params_map();
    let project_id = move || {
        params
            .read()
            .get("id")
            .unwrap_or_else(|| "paws-rewrite".to_string())
    };
    let project_name = move || {
        let id = project_id();
        store.with(|s| {
            s.project(&id)
                .map(|p| p.name.to_string())
                .or_else(|| s.projects().first().map(|p| p.name.to_string()))
                .unwrap_or_default()
        })
    };
    // One data source for both views.
    let tasks = move || {
        let id = project_id();
        store.with(|s| s.tasks_for_project(&id))
    };
    // Assignee options: the three members plus the six agents, from the store.
    let assignees = move || {
        store.with(|s| {
            let mut names: Vec<String> = s.members().iter().map(|m| m.name.to_string()).collect();
            names.extend(s.agents().iter().map(|a| a.name.to_string()));
            names
        })
    };
    // Agent names only, for the delegate picker in the task drawer.
    let agent_names = move || {
        store.with(|s| {
            s.agents()
                .iter()
                .map(|a| a.name.to_string())
                .collect::<Vec<String>>()
        })
    };
    // Delegate picker state: chosen agent, and the task id the last
    // delegation in this drawer session was for.
    let delegate_agent = RwSignal::new("Task Agent".to_string());
    let delegate_done = RwSignal::new(None::<String>);

    // FigCraft v52: the List nav item opens this page with
    // `?view=list`. The query and the tab strip stay in sync both
    // ways: clicking Board or List in the nav while already on this
    // page switches the tab, and picking a tab here rewrites the
    // query (replace, no history spam). `last_query_view` remembers
    // the query value this page last applied or wrote, so a write
    // from a tab click (Timeline drops `view=list`) is not read
    // back as a fresh instruction to show the Board.
    let query = use_query_map();
    let location = use_location();
    let navigate = use_navigate();
    let initial_query_view = query.read_untracked().get("view");
    let initial_view = if initial_query_view.as_deref() == Some("list") {
        "list"
    } else {
        "board"
    };
    let view_mode = RwSignal::new(if initial_view == "list" {
        BoardView::List
    } else {
        BoardView::Board
    });
    // Phase 18: the tab strip is `PawsTabs`, bound to a string id.
    let view_tab = RwSignal::new(initial_view.to_string());
    let last_query_view = RwSignal::new(initial_query_view);
    // Query to tab: only a query change from outside (nav click,
    // back button, pasted URL) moves the tab. The Board nav link
    // carries an explicit `view=board`, so clicking it from
    // Timeline, Calendar, or Table (where the query has no `view`)
    // is a real query change and lands here; the tab effect below
    // then rewrites the query without `view`.
    Effect::new(move |_| {
        let current = query.read().get("view");
        if current != last_query_view.get_untracked() {
            last_query_view.set(current.clone());
            view_tab.set(
                if current.as_deref() == Some("list") {
                    "list"
                } else {
                    "board"
                }
                .to_string(),
            );
        }
    });
    // Tab to view mode, plus tab to query: List writes `view=list`,
    // every other tab removes it. Other query parameters survive.
    Effect::new(move |_| {
        let tab = view_tab.get();
        view_mode.set(match tab.as_str() {
            "list" => BoardView::List,
            "timeline" => BoardView::Timeline,
            "calendar" => BoardView::Calendar,
            "table" => BoardView::Table,
            _ => BoardView::Board,
        });
        let desired = if tab == "list" {
            Some("list".to_string())
        } else {
            None
        };
        if query.read_untracked().get("view") != desired {
            last_query_view.set(desired.clone());
            let mut params: Vec<String> = query
                .read_untracked()
                .latest_values()
                .filter(|(k, _)| &***k != "view")
                .map(|(k, v)| {
                    format!(
                        "{}={}",
                        percent_encode_query_component(k),
                        percent_encode_query_component(v)
                    )
                })
                .collect();
            if let Some(view) = &desired {
                params.push(format!("view={view}"));
            }
            let path = location.pathname.get_untracked();
            let target = if params.is_empty() {
                path
            } else {
                format!("{path}?{}", params.join("&"))
            };
            navigate(
                &target,
                NavigateOptions {
                    replace: true,
                    scroll: false,
                    ..Default::default()
                },
            );
        }
    });
    // Phase 11 (Calendar): the month on display, starting at
    // the current month from the browser clock.
    let today = js_sys::Date::new_0();
    let cal_year = RwSignal::new(today.get_full_year() as i32);
    let cal_month = RwSignal::new(today.get_month() as u32 + 1);
    let filter_text = RwSignal::new(String::new());
    let filter_assignee = RwSignal::new(String::new());
    let filter_priority = RwSignal::new(String::new());
    let sort_by = RwSignal::new("due".to_string());
    // One filtered + sorted view of the project tasks, shared by
    // Board and List. Sort: due date (undated last), priority
    // (Urgent first), or title (A-Z).
    let visible_tasks = move || {
        let q = filter_text.get().trim().to_lowercase();
        let assignee = filter_assignee.get();
        let prio = filter_priority.get();
        let sort = sort_by.get();
        let sort = sort.as_str();
        let mut v: Vec<Task> = tasks()
            .into_iter()
            .filter(|t| {
                (q.is_empty()
                    || t.title.to_lowercase().contains(&q)
                    || t.tag.to_lowercase().contains(&q))
                    && (assignee.is_empty() || t.assignee == assignee)
                    && (prio.is_empty() || t.priority.label() == prio)
            })
            .collect();
        match sort {
            "priority" => v.sort_by_key(|t| match t.priority {
                Priority::Urgent => 0,
                Priority::High => 1,
                Priority::Medium => 2,
                Priority::Low => 3,
            }),
            "title" => v.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
            _ => v.sort_by(|a, b| match (a.due.is_empty(), b.due.is_empty()) {
                (true, true) => std::cmp::Ordering::Equal,
                (true, false) => std::cmp::Ordering::Greater,
                (false, true) => std::cmp::Ordering::Less,
                (false, false) => a.due.cmp(&b.due),
            }),
        }
        v
    };
    // Delete confirmation: the task id awaiting the modal, if any.
    let delete_target: RwSignal<Option<String>> = RwSignal::new(None);
    let delete_show = RwSignal::new(false);
    let selected = RwSignal::new(None::<String>);
    // Drag and drop carries the dragged task id in this signal instead
    // of the DataTransfer payload: leptos 0.8 does not enable the
    // web-sys DataTransfer feature, so ev.data_transfer() is unavailable.
    let dragged = RwSignal::new(None::<String>);
    // Task whose card is collapsing after a confirmed delete. The
    // store delete lands when the collapse finishes, so the card
    // shrinks out instead of vanishing. Reduced motion deletes at
    // once, no collapse.
    let collapsing = RwSignal::new(None::<String>);
    let drag_over = RwSignal::new(None::<TaskStatus>);
    let show_new = RwSignal::new(false);
    let desc_editing = RwSignal::new(false);
    let desc_draft = RwSignal::new(String::new());
    // Phase 18: the new-task / checklist / comment inputs are
    // `PawsInput` now, bound to these signals; Enter (via the
    // wrapper's `on_keydown` hook) and the action button both read
    // and clear the signal instead of a `NodeRef`.
    let new_task_title = RwSignal::new(String::new());
    let checklist_title = RwSignal::new(String::new());
    let comment_title = RwSignal::new(String::new());

    Effect::new(move |_| {
        if selected.get().is_some() {
            focus_selector(".task-drawer-close button");
        }
    });
    let drawer_task = move || selected.get().and_then(|id| store.with(|s| s.task(&id)));
    let drawer_opener: RwSignal<Option<web_sys::HtmlElement>> = RwSignal::new(None);
    let open_task = move |id: String| {
        if let Some(active) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.active_element())
        {
            drawer_opener.set(wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlElement>(active).ok());
        }
        selected.set(Some(id));
        desc_editing.set(false);
        delegate_done.set(None);
    };
    let close_drawer_plain = move || {
        selected.set(None);
        desc_editing.set(false);
        delegate_done.set(None);
        if let Some(el) = drawer_opener.get_untracked() {
            let _ = el.focus();
        }
    };
    let close_drawer = move |_| close_drawer_plain();
    let create_task = move || {
        let pid = project_id();
        let title = new_task_title.get().trim().to_string();
        if !title.is_empty() {
            // RwSignal::update returns (), so the new id is captured
            // through a local instead of the closure return value.
            let mut new_id = String::new();
            store.update(|s| new_id = s.add_task(&pid, &title));
            new_task_title.set(String::new());
            show_new.set(false);
            open_task(new_id);
        }
    };

    view! {
        <div class="page">
            <PageHeader title=format!("{} Board", project_name()) subtitle="All views share the same tasks. Click a task for details."/>

            <PawsTabs value=view_tab>
            <div class="board-toolbar">
                <PawsTabsList>
                    <PawsTabsTrigger value="board">"Board"</PawsTabsTrigger>
                    <PawsTabsTrigger value="list">"List"</PawsTabsTrigger>
                    <PawsTabsTrigger value="timeline">"Timeline"</PawsTabsTrigger>
                    <PawsTabsTrigger value="calendar">"Calendar"</PawsTabsTrigger>
                    <PawsTabsTrigger value="table">"Table"</PawsTabsTrigger>
                </PawsTabsList>
                <div class="board-actions">
                    <PawsButton on_click=Callback::new(move |_| show_new.set(true))>"New task"</PawsButton>
                </div>
            </div>

            <div class="card" style="display: flex; gap: 8px; flex-wrap: wrap; align-items: center;">
                <PawsInput value=filter_text placeholder="Search tasks..." input_type="search" aria_label="Search tasks".to_string()/>
                <PawsSelect
                    value=filter_assignee
                    aria_label="Filter assignee".to_string()
                    options=Signal::derive(move || {
                        let mut opts = vec![("".to_string(), "All assignees".to_string())];
                        opts.extend(assignees().into_iter().map(|n| (n.clone(), n)));
                        opts
                    })
                />
                <PawsSelect
                    value=filter_priority
                    aria_label="Filter by priority".to_string()
                    options=vec![
                        ("".to_string(), "All priorities".to_string()),
                        ("Low".to_string(), "Low".to_string()),
                        ("Medium".to_string(), "Medium".to_string()),
                        ("High".to_string(), "High".to_string()),
                        ("Urgent".to_string(), "Urgent".to_string()),
                    ]
                />
                <PawsSelect
                    value=sort_by
                    aria_label="Urutkan".to_string()
                    options=vec![
                        ("due".to_string(), "Sort: due date".to_string()),
                        ("priority".to_string(), "Sort: priority".to_string()),
                        ("title".to_string(), "Sort: title".to_string()),
                    ]
                />
                <span class="muted">{move || format!("{} tasks shown", visible_tasks().len())}</span>
            </div>

            <Show when=move || show_new.get() fallback=|| ()>
                <div class="card" style="display: flex; gap: 8px; align-items: center;">
                    <PawsInput
                        value=new_task_title
                        aria_label="New task title".to_string()
                        placeholder="New task title..."
                        on_keydown=Callback::new(move |ev: leptos::ev::KeyboardEvent| {
                            if ev.key() == "Enter" {
                                create_task();
                            }
                        })
                    />
                    <PawsButton on_click=Callback::new(move |_| create_task())>"Create task"</PawsButton>
                    <PawsButton variant="outline" on_click=Callback::new(move |_| show_new.set(false))>"Cancel"</PawsButton>
                </div>
            </Show>

            <PawsTabsContent value="board">
                <div class="kanban stagger">
                    <For
                        each=move || COLUMNS.to_vec()
                        key=|(_, label)| *label
                        children=move |(status, label)| {
                            let col_tasks = move || {
                                visible_tasks().into_iter().filter(|t| t.status == status).collect::<Vec<Task>>()
                            };
                            let col_count = move || visible_tasks().iter().filter(|t| t.status == status).count();
                            let col_empty = move || !visible_tasks().iter().any(|t| t.status == status);
                            let col_style = move || {
                                if drag_over.get() == Some(status) {
                                    "outline: 2px solid var(--accent-text); outline-offset: -2px;".to_string()
                                } else {
                                    String::new()
                                }
                            };
                            view! {
                                <section
                                    class="kanban-col"
                                    class:drag-over=move || drag_over.get() == Some(status)
                                    style=move || col_style()
                                    on:dragover=move |ev| {
                                        ev.prevent_default();
                                        drag_over.set(Some(status));
                                    }
                                    on:dragleave=move |_| drag_over.set(None)
                                    on:drop=move |ev| {
                                        ev.prevent_default();
                                        if let Some(task_id) = dragged.get() {
                                            store.update(|s| {
                                                s.move_task(&task_id, status);
                                            });
                                        }
                                        dragged.set(None);
                                        drag_over.set(None);
                                    }
                                >
                                    <h2 class="panel-title">{label} " " {move || col_count()}</h2>
                                    <For
                                        each=col_tasks
                                        key=task_row_key
                                        children=move |task| {
                                            let click_id = task.id.clone();
                                            let key_id = task.id.clone();
                                            let card_label = format!("Open task {}", task.title);
                                            let drag_id = task.id.clone();
                                            let lift_id = task.id.clone();
                                            let collapse_id = task.id.clone();
                                            let Task { title, tag, assignee, due, priority, .. } = task;
                                            view! {
                                                <article
                                                    class="kanban-card"
                                                    class:dragging=move || dragged.get().as_deref() == Some(lift_id.as_str())
                                                    class:collapsing=move || collapsing.get().as_deref() == Some(collapse_id.as_str())
                                                    draggable="true"
                                                    tabindex="0"
                                                    role="button"
                                                    aria-label=card_label
                                                    on:click=move |_| open_task(click_id.clone())
                                                    on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                                                        if ev.key() == "Enter" || ev.key() == " " {
                                                            ev.prevent_default();
                                                            open_task(key_id.clone());
                                                        }
                                                    }
                                                    on:dragstart=move |_| dragged.set(Some(drag_id.clone()))
                                                    on:dragend=move |_| {
                                                        dragged.set(None);
                                                        drag_over.set(None);
                                                    }
                                                >
                                                    <h3 class="kanban-title">{title}</h3>
                                                    <div style="display: flex; gap: 4px; flex-wrap: wrap; margin-bottom: 8px;">
                                                        <span class="task-tag">{tag}</span>
                                                        <PawsBadge text=priority.label() tone=priority_tone(priority)/>
                                                    </div>
                                                    <div class="kanban-meta">
                                                        <span>{if assignee.is_empty() { "No assignee".to_string() } else { assignee }}</span>
                                                        <span>{if due.is_empty() { "-".to_string() } else { due }}</span>
                                                    </div>
                                                </article>
                                            }
                                        }
                                    />
                                    <Show when=move || col_empty() fallback=|| ()>
                                        <p class="muted">"No tasks in this column yet."</p>
                                    </Show>
                                </section>
                            }
                        }
                    />
                </div>
            </PawsTabsContent>

            <PawsTabsContent value="list">
                <div class="card">
                    <For
                        each=move || COLUMNS.to_vec()
                        key=|(_, label)| *label
                        children=move |(status, label)| {
                            let col_tasks = move || {
                                visible_tasks().into_iter().filter(|t| t.status == status).collect::<Vec<Task>>()
                            };
                            let col_count = move || visible_tasks().iter().filter(|t| t.status == status).count();
                            let col_empty = move || !visible_tasks().iter().any(|t| t.status == status);
                            view! {
                                <h2 class="panel-title">{label} " (" {move || col_count()} ")"</h2>
                                <PawsTable class="table board-list-table">
                                    <PawsTableHeader>
                                        <PawsTableRow>
                                            <PawsTableHead>"Title"</PawsTableHead>
                                            <PawsTableHead>"Tag"</PawsTableHead>
                                            <PawsTableHead>"Assignee"</PawsTableHead>
                                            <PawsTableHead>"Priority"</PawsTableHead>
                                            <PawsTableHead>"Due"</PawsTableHead>
                                            <PawsTableHead>"Status"</PawsTableHead>
                                        </PawsTableRow>
                                    </PawsTableHeader>
                                    <PawsTableBody>
                                        <For
                                            each=col_tasks
                                            key=task_row_key
                                            children=move |task| {
                                                let task_id = task.id.clone();
                                                view! {
                                                    <PawsTableRow style="cursor: pointer" on_click=Callback::new(move |_| open_task(task_id.clone()))>
                                                        <PawsTableCell><button type="button" class="row-open-button">{task.title}</button></PawsTableCell>
                                                        <PawsTableCell><span class="task-tag">{task.tag}</span></PawsTableCell>
                                                        <PawsTableCell>{if task.assignee.is_empty() { "-".to_string() } else { task.assignee.clone() }}</PawsTableCell>
                                                        <PawsTableCell><PawsBadge text=task.priority.label() tone=priority_tone(task.priority)/></PawsTableCell>
                                                        <PawsTableCell>{if task.due.is_empty() { "-".to_string() } else { task.due.clone() }}</PawsTableCell>
                                                        <PawsTableCell><PawsBadge text=task.status.label() tone=status_tone(task.status)/></PawsTableCell>
                                                    </PawsTableRow>
                                                }
                                            }
                                        />
                                        <Show when=move || col_empty() fallback=|| ()>
                                            <PawsTableRow>
                                                <PawsTableCell colspan=6 class="muted">"No tasks yet."</PawsTableCell>
                                            </PawsTableRow>
                                        </Show>
                                    </PawsTableBody>
                                </PawsTable>
                            }
                        }
                    />
                </div>
            </PawsTabsContent>

            <PawsTabsContent value="timeline">
                <div class="card">
                    <h2 class="panel-title">"Timeline"</h2>
                    <p class="muted">"Sorted by due date. Click a task for details."</p>
                    <Show when=move || !visible_tasks().is_empty() fallback=|| view! { <p class="muted">"No tasks match the filter."</p> }>
                        <For
                            each=move || {
                                let mut dated: Vec<(String, Vec<Task>)> = Vec::new();
                                let mut undated: Vec<Task> = Vec::new();
                                for task in visible_tasks() {
                                    if task.due.is_empty() || parse_due(&task.due).is_none() {
                                        undated.push(task);
                                    } else if let Some((_, group)) = dated.iter_mut().find(|(d, _)| *d == task.due) {
                                        group.push(task);
                                    } else {
                                        dated.push((task.due.clone(), vec![task]));
                                    }
                                }
                                dated.sort_by(|a, b| a.0.cmp(&b.0));
                                let mut groups = dated;
                                if !undated.is_empty() {
                                    groups.push(("No due date".to_string(), undated));
                                }
                                groups
                            }
                            key=|group| group.0.clone()
                            children=move |(date, _group_tasks)| {
                                let label = date.clone();
                                view! {
                                    <h3 class="panel-subtitle">{label}</h3>
                                    <For
                                        each=move || {
                                            // Reactive: re-read the task
                                            // list so edits made in
                                            // another view (e.g. status
                                            // changed in Table) show up
                                            // here. Same mount-once trap
                                            // as the Calendar fix:
                                            // TabsContent keeps panels
                                            // mounted, so the group list
                                            // captured once at mount
                                            // would go stale.
                                            let group_date = date.clone();
                                            visible_tasks().into_iter().filter(|t| {
                                                if group_date == "No due date" {
                                                    t.due.is_empty() || parse_due(&t.due).is_none()
                                                } else {
                                                    t.due == group_date
                                                }
                                            }).collect::<Vec<Task>>()
                                        }
                                        key=task_row_key
                                        children=move |task| {
                                            let task_id = task.id.clone();
                                            view! {
                                                <button type="button" class="list-row timeline-row" on:click=move |_| open_task(task_id.clone())>
                                                    <span class="list-row-title">{task.title}</span>
                                                    <PawsBadge text=task.status.label() tone=status_tone(task.status)/>
                                                    <PawsBadge text=task.priority.label() tone=priority_tone(task.priority)/>
                                                    <span class="list-row-meta">{if task.assignee.is_empty() { "-".to_string() } else { task.assignee }}</span>
                                                </button>
                                            }
                                        }
                                    />
                                }
                            }
                        />
                    </Show>
                </div>
            </PawsTabsContent>

            <PawsTabsContent value="calendar">
                <div class="card">
                    <div style="display: flex; gap: 8px; align-items: center;">
                        <PawsButton variant="outline" aria_label="Previous month".to_string() on_click=Callback::new(move |_| {
                            let (y, m) = (cal_year.get(), cal_month.get());
                            if m == 1 { cal_year.set(y - 1); cal_month.set(12); } else { cal_month.set(m - 1); }
                        })>"‹"</PawsButton>
                        <h2 class="panel-title" style="flex: 1; margin: 0;">{move || format!("{} {}", month_name(cal_month.get()), cal_year.get())}</h2>
                        <PawsButton variant="outline" on_click=Callback::new(move |_| {
                            let t = js_sys::Date::new_0();
                            cal_year.set(t.get_full_year() as i32);
                            cal_month.set(t.get_month() as u32 + 1);
                        })>"This month"</PawsButton>
                        <PawsButton variant="outline" aria_label="Next month".to_string() on_click=Callback::new(move |_| {
                            let (y, m) = (cal_year.get(), cal_month.get());
                            if m == 12 { cal_year.set(y + 1); cal_month.set(1); } else { cal_month.set(m + 1); }
                        })>"›"</PawsButton>
                    </div>
                    <p class="muted">"Tasks sit on their due date. Click for details."</p>
                    <Show when=move || !visible_tasks().is_empty() fallback=|| view! { <p class="muted">"No tasks match the filter."</p> }>
                        <PawsTable class="table">
                            <PawsTableHeader>
                                <PawsTableRow>
                                    <PawsTableHead>"Min"</PawsTableHead>
                                    <PawsTableHead>"Sen"</PawsTableHead>
                                    <PawsTableHead>"Sel"</PawsTableHead>
                                    <PawsTableHead>"Rab"</PawsTableHead>
                                    <PawsTableHead>"Kam"</PawsTableHead>
                                    <PawsTableHead>"Jum"</PawsTableHead>
                                    <PawsTableHead>"Sab"</PawsTableHead>
                                </PawsTableRow>
                            </PawsTableHeader>
                            <PawsTableBody>
                                <For
                                    each=move || {
                                        let year = cal_year.get();
                                        let month = cal_month.get();
                                        let first = weekday(year, month, 1) as usize;
                                        let days = days_in_month(year, month);
                                        let mut weeks: Vec<Vec<Option<u32>>> = Vec::new();
                                        let mut week: Vec<Option<u32>> = vec![None; 7];
                                        let mut day = 1u32;
                                        let mut col = first;
                                        while day <= days {
                                            week[col] = Some(day);
                                            day += 1;
                                            col += 1;
                                            if col == 7 {
                                                weeks.push(week);
                                                week = vec![None; 7];
                                                col = 0;
                                            }
                                        }
                                        if col != 0 {
                                            weeks.push(week);
                                        }
                                        weeks
                                    }
                                    key=|week| week.iter().flatten().next().copied().unwrap_or(0)
                                    children=move |week| {
                                        view! {
                                            <tr>
                                                <For
                                                    each=move || week.clone()
                                                    key=|d| d.map(|n| n.to_string()).unwrap_or_else(|| "-".to_string())
                                                    children=move |day| {
                                                        view! {
                                                            <td style="vertical-align: top; min-width: 90px;">
                                                                {day.map(|d| d.to_string()).unwrap_or_default()}
                                                                <For
                                                                    each=move || {
                                                                        // Reactive: the list is
                                                                        // re-read every time the
                                                                        // store/filter changes.
                                                                        // This matters because
                                                                        // PawsTabsContent keeps
                                                                        // all five panels mounted
                                                                        // (only `hidden` flips),
                                                                        // so a list computed once
                                                                        // at mount would stay
                                                                        // empty for tasks created
                                                                        // afterwards.
                                                                        day.map(|d| {
                                                                            let date = format!("{:04}-{:02}-{:02}", cal_year.get(), cal_month.get(), d);
                                                                            visible_tasks().into_iter().filter(|t| t.due == date).collect::<Vec<Task>>()
                                                                        }).unwrap_or_default()
                                                                    }
                                                                    key=task_row_key
                                                                    children=move |task| {
                                                                        let task_id = task.id.clone();
                                                                        let title = task.title.clone();
                                                                        view! {
                                                                            <button class="btn" style="display: block; margin-top: 4px; text-align: left; font-size: 12px; padding: 4px 8px;" on:click=move |_| open_task(task_id.clone())>{title}</button>
                                                                        }
                                                                    }
                                                                />
                                                            </td>
                                                        }
                                                    }
                                                />
                                            </tr>
                                        }
                                    }
                                />
                            </PawsTableBody>
                        </PawsTable>
                    </Show>
                </div>
            </PawsTabsContent>

            <PawsTabsContent value="table">
                <div class="card">
                    <h2 class="panel-title">"Table"</h2>
                    <p class="muted">"All project tasks in one table. Click a row for details."</p>
                    <PawsTable class="table">
                        <PawsTableHeader>
                            <PawsTableRow>
                                <PawsTableHead>"Title"</PawsTableHead>
                                <PawsTableHead>"Status"</PawsTableHead>
                                <PawsTableHead>"Assignee"</PawsTableHead>
                                <PawsTableHead>"Priority"</PawsTableHead>
                                <PawsTableHead>"Due"</PawsTableHead>
                            </PawsTableRow>
                        </PawsTableHeader>
                        <PawsTableBody>
                            <For
                                each=visible_tasks
                                key=task_row_key
                                children=move |task| {
                                    let task_id = task.id.clone();
                                    view! {
                                        <PawsTableRow style="cursor: pointer" on_click=Callback::new(move |_| open_task(task_id.clone()))>
                                            <PawsTableCell><button type="button" class="row-open-button">{task.title}</button></PawsTableCell>
                                            <PawsTableCell><PawsBadge text=task.status.label() tone=status_tone(task.status)/></PawsTableCell>
                                            <PawsTableCell>{if task.assignee.is_empty() { "-".to_string() } else { task.assignee.clone() }}</PawsTableCell>
                                            <PawsTableCell><PawsBadge text=task.priority.label() tone=priority_tone(task.priority)/></PawsTableCell>
                                            <PawsTableCell>{if task.due.is_empty() { "-".to_string() } else { task.due.clone() }}</PawsTableCell>
                                        </PawsTableRow>
                                    }
                                }
                            />
                            <Show when=move || visible_tasks().is_empty() fallback=|| ()>
                                <PawsTableRow>
                                    <PawsTableCell colspan=5 class="muted">"No tasks match the filter."</PawsTableCell>
                                </PawsTableRow>
                            </Show>
                        </PawsTableBody>
                    </PawsTable>
                </div>
            </PawsTabsContent>
        </PawsTabs>

            <Show when=move || selected.get().is_some() fallback=|| ()>
                <div style=BACKDROP_STYLE on:click=close_drawer/>
                <aside
                    style=DRAWER_STYLE
                    role="dialog"
                    aria-modal="true"
                    aria-label="Task details"
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                        if ev.key() == "Escape" {
                            ev.prevent_default();
                            close_drawer_plain();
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
                    {move || {
                        drawer_task().map(|task| {
                            let Task {
                                id,
                                project_id: task_pid,
                                title,
                                tag,
                                assignee,
                                status,
                                due,
                                description,
                                priority,
                                checklist,
                                comments,
                                related_doc,
                                related_room,
                                ..
                            } = task;
                            let title_text_blur = title.clone();
                            let title_text_key = title.clone();
                            let title_id_blur = id.clone();
                            let title_id_key = id.clone();
                            let due_text_blur = due.clone();
                            let due_text_key = due.clone();
                            let due_id_blur = id.clone();
                            let due_id_key = id.clone();
                            let status_id = id.clone();
                            let priority_id = id.clone();
                            let assignee_id = id.clone();
                            let desc_id = id.clone();
                            let desc_source = description.clone();
                            let desc_html = render_markdown_simple(&description);
                            let desc_empty = description.trim().is_empty();
                            let has_relation = related_doc.is_some() || related_room.is_some();
                            let project_docs = store.with(|s| {
                                s.documents()
                                    .into_iter()
                                    .filter(|d| d.project_id == task_pid)
                                    .collect::<Vec<_>>()
                            });
                            let project_rooms = store.with(|s| s.rooms_for_project(&task_pid));
                            let doc_picker_id = id.clone();
                            let room_picker_id = id.clone();
                            let doc_href_pid = task_pid.clone();
                            let room_href_pid = task_pid.clone();
                            let delegate_task_id = id.clone();
                            let delegate_task_id_btn = id.clone();
                            let delegate_task_id_show = id.clone();
                            let assignee_is_agent = store.with(|s| {
                                s.agents().iter().any(|a| a.name == assignee)
                            });
                            let assignee_working =
                                assignee_is_agent && status != TaskStatus::Done;
                            let checklist_task_id = id.clone();
                            let comment_id_button = id.clone();
                            let comment_id_key = id.clone();
                            let checklist_id_button = id.clone();
                            let checklist_id_key = id.clone();
                            // Delete is permission-gated: the assignee agent's
                            // `delete_task` permission, or Task Agent's
                            // when the task has no agent assignee. Off
                            // means the button is not shown at all.
                            let can_delete = {
                                let assignee_name = assignee.clone();
                                store.with(|s| {
                                    let agent_id = s
                                        .agents()
                                        .iter()
                                        .find(|a| a.name == assignee_name)
                                        .map(|a| a.id)
                                        .unwrap_or("task-agent");
                                    s.agent_permission(&agent_id)
                                        .map(|p| p.delete_task)
                                        .unwrap_or(false)
                                })
                            };
                            let delete_id = id.clone();
                            view! {
                                <div style="display: flex; gap: 8px; align-items: center;">
                                    <span class="task-tag">{tag}</span>
                                    <span style="flex: 1;"/>
                                    {can_delete.then(|| view! {
                                        <PawsButton variant="outline" on_click=Callback::new(move |_| {
                                            delete_target.set(Some(delete_id.clone()));
                                            delete_show.set(true);
                                        })>"Delete task"</PawsButton>
                                    })}
                                    // Same body as `close_drawer`, inlined:
                                    // `close_drawer` takes the backdrop's
                                    // `MouseEvent`, it cannot also be a
                                    // `Callback<()>` for `PawsButton`.
                                    <span class="task-drawer-close">
                                    <PawsButton variant="outline" on_click=Callback::new(move |_| {
                                        close_drawer_plain();
                                    })>"Close"</PawsButton>
                                    </span>
                                </div>

                                // Phase 18: stays a native `<input>` on
                                // purpose. The title commits on blur as
                                // well as on Enter, and `PawsInput`
                                // deliberately has no `on_blur` hook
                                // (same for the due-date input below).
                                <label class="muted" for="task-title">"Task title"</label>
                                <input
                                    id="task-title"
                                    type="text"
                                    value=title
                                    style=TITLE_STYLE
                                    on:blur=move |ev| {
                                        let v = event_target_value(&ev);
                                        if v != title_text_blur {
                                            store.update(|s| {
                                                s.update_task(&title_id_blur, TaskUpdate { title: Some(v), ..Default::default() });
                                            });
                                        }
                                    }
                                    on:keydown=move |ev| {
                                        if ev.key() == "Enter" {
                                            let v = event_target_value(&ev);
                                            if v != title_text_key {
                                                store.update(|s| {
                                                    s.update_task(&title_id_key, TaskUpdate { title: Some(v), ..Default::default() });
                                                });
                                            }
                                        }
                                    }
                                />

                                <div style="display: flex; flex-direction: column; gap: 8px;">
                                    <div style="display: flex; flex-direction: column; gap: 4px;">
                                        <label class="muted" for="task-status">"Status"</label>
                                        <PawsSelect
                                            value=RwSignal::new(match status {
                                                TaskStatus::Todo => "Todo".to_string(),
                                                TaskStatus::InProgress => "InProgress".to_string(),
                                                TaskStatus::Review => "Review".to_string(),
                                                TaskStatus::Done => "Done".to_string(),
                                            })
                                            aria_label="Status".to_string()
                                            id="task-status".to_string()
                                            options=vec![
                                                ("Todo".to_string(), "Todo".to_string()),
                                                ("InProgress".to_string(), "In Progress".to_string()),
                                                ("Review".to_string(), "Review".to_string()),
                                                ("Done".to_string(), "Done".to_string()),
                                            ]
                                            on_change=Callback::new(move |v: String| {
                                                if let Some(new_status) = status_from_value(&v) {
                                                    store.update(|s| { s.move_task(&status_id, new_status); });
                                                }
                                            })
                                        />
                                    </div>
                                    <div style="display: flex; flex-direction: column; gap: 4px;">
                                        <label class="muted" for="task-priority">"Priority"</label>
                                        <PawsSelect
                                            value=RwSignal::new(match priority {
                                                Priority::Low => "Low".to_string(),
                                                Priority::Medium => "Medium".to_string(),
                                                Priority::High => "High".to_string(),
                                                Priority::Urgent => "Urgent".to_string(),
                                            })
                                            aria_label="Priority".to_string()
                                            id="task-priority".to_string()
                                            options=vec![
                                                ("Low".to_string(), "Low".to_string()),
                                                ("Medium".to_string(), "Medium".to_string()),
                                                ("High".to_string(), "High".to_string()),
                                                ("Urgent".to_string(), "Urgent".to_string()),
                                            ]
                                            on_change=Callback::new(move |v: String| {
                                                if let Some(new_priority) = priority_from_value(&v) {
                                                    store.update(|s| {
                                                        s.update_task(&priority_id, TaskUpdate { priority: Some(new_priority), ..Default::default() });
                                                    });
                                                }
                                            })
                                        />
                                    </div>
                                    <div style="display: flex; flex-direction: column; gap: 4px;">
                                        <label class="muted" for="task-assignee">"Assignee"</label>
                                        <PawsSelect
                                            value=RwSignal::new(assignee.clone())
                                            aria_label="Assignee".to_string()
                                            id="task-assignee".to_string()
                                            options=Signal::derive(move || {
                                                let mut opts = vec![("".to_string(), "No assignee".to_string())];
                                                opts.extend(assignees().into_iter().map(|n| (n.clone(), n)));
                                                opts
                                            })
                                            on_change=Callback::new(move |v: String| {
                                                store.update(|s| {
                                                    s.update_task(&assignee_id, TaskUpdate { assignee: Some(v), ..Default::default() });
                                                });
                                            })
                                        />
                                    </div>
                                    <div style="display: flex; flex-direction: column; gap: 4px;">
                                        <label class="muted" for="task-delegate-agent">"Delegasikan ke agent"</label>
                                        <div style="display: flex; gap: 8px;">
                                            <PawsSelect
                                                value=delegate_agent
                                                aria_label="Delegasikan ke agent".to_string()
                                                id="task-delegate-agent".to_string()
                                                options=Signal::derive(move || {
                                                    agent_names().into_iter().map(|n| (n.clone(), n)).collect::<Vec<_>>()
                                                })
                                            />
                                            <PawsButton on_click=Callback::new(move |_| {
                                                let agent = delegate_agent.get();
                                                store.update(|s| { s.delegate_task(&delegate_task_id_btn, &agent); });
                                                delegate_done.set(Some(delegate_task_id.clone()));
                                            })>"Delegasikan"</PawsButton>
                                        </div>
                                        <Show when=move || delegate_done.get().as_deref() == Some(delegate_task_id_show.as_str()) fallback=|| ()>
                                            <p class="muted">"Assigned to the agent, status working."</p>
                                        </Show>
                                        <Show when=move || assignee_working fallback=|| ()>
                                            <p><PawsBadge text="Agent working" tone="info"/></p>
                                        </Show>
                                    </div>
                                    <div style="display: flex; flex-direction: column; gap: 4px;">
                                        <label class="muted" for="task-due">"Due"</label>
                                        <input
                                            id="task-due"
                                            type="date"
                                            value=due
                                            style=CONTROL_STYLE
                                            on:blur=move |ev| {
                                                let v = event_target_value(&ev);
                                                if v != due_text_blur {
                                                    store.update(|s| {
                                                        s.update_task(&due_id_blur, TaskUpdate { due: Some(v), ..Default::default() });
                                                    });
                                                }
                                            }
                                            on:keydown=move |ev| {
                                                if ev.key() == "Enter" {
                                                    let v = event_target_value(&ev);
                                                    if v != due_text_key {
                                                        store.update(|s| {
                                                            s.update_task(&due_id_key, TaskUpdate { due: Some(v), ..Default::default() });
                                                        });
                                                    }
                                                }
                                            }
                                        />
                                    </div>
                                </div>

                                <div>
                                    {move || {
                                        if desc_editing.get() {
                                            let save_id = desc_id.clone();
                                            view! {
                                                <div style="display: flex; align-items: center; gap: 8px;">
                                                    <h3 class="panel-subtitle" style="margin: 0; flex: 1;">"Description"</h3>
                                                </div>
                                                <PawsTextarea value=desc_draft rows=8 aria_label="Task description".to_string()/>
                                                <div style="display: flex; gap: 8px; margin-top: 8px;">
                                                    <PawsButton on_click=Callback::new(move |_| {
                                                        let v = desc_draft.get();
                                                        store.update(|s| {
                                                            s.update_task(&save_id, TaskUpdate { description: Some(v), ..Default::default() });
                                                        });
                                                        desc_editing.set(false);
                                                    })>"Save"</PawsButton>
                                                    <PawsButton variant="outline" on_click=Callback::new(move |_| desc_editing.set(false))>"Cancel"</PawsButton>
                                                </div>
                                            }
                                            .into_any()
                                        } else {
                                            let edit_source = desc_source.clone();
                                            view! {
                                                <div style="display: flex; align-items: center; gap: 8px;">
                                                    <h3 class="panel-subtitle" style="margin: 0; flex: 1;">"Description"</h3>
                                                    <PawsButton variant="outline" on_click=Callback::new(move |_| { desc_draft.set(edit_source.clone()); desc_editing.set(true); })>"Edit"</PawsButton>
                                                </div>
                                                {if desc_empty {
                                                    view! { <p class="muted">"No description yet."</p> }.into_any()
                                                } else {
                                                    view! { <div inner_html=desc_html.clone()/> }.into_any()
                                                }}
                                            }
                                            .into_any()
                                        }
                                    }}
                                </div>

                                <div>
                                    <h3 class="panel-subtitle">"Checklist"</h3>
                                    <For
                                        each=move || checklist.clone()
                                        key=|item| item.id.clone()
                                        children=move |item| {
                                            let item_id = item.id.clone();
                                            let task_id = checklist_task_id.clone();
                                            let done = item.done;
                                            view! {
                                                <label class="list-row" style="cursor: pointer">
                                                    <input
                                                        type="checkbox"
                                                        checked=done
                                                        on:change=move |_| {
                                                            store.update(|s| { s.toggle_checklist(&task_id, &item_id); });
                                                        }
                                                    />
                                                    <span class="list-row-title" class:done=done>{item.text}</span>
                                                </label>
                                            }
                                        }
                                    />
                                    <div style="display: flex; gap: 8px; margin-top: 8px;">
                                        <PawsInput
                                            value=checklist_title
                                            aria_label="Add checklist item".to_string()
                                            placeholder="Add checklist item..."
                                            on_keydown=Callback::new(move |ev: leptos::ev::KeyboardEvent| {
                                                if ev.key() == "Enter" {
                                                    let text = checklist_title.get().trim().to_string();
                                                    if !text.is_empty() {
                                                        store.update(|s| { s.add_checklist_item(&checklist_id_key, &text); });
                                                        checklist_title.set(String::new());
                                                    }
                                                }
                                            })
                                        />
                                        <PawsButton variant="outline" on_click=Callback::new(move |_| {
                                            let text = checklist_title.get().trim().to_string();
                                            if !text.is_empty() {
                                                store.update(|s| { s.add_checklist_item(&checklist_id_button, &text); });
                                                checklist_title.set(String::new());
                                            }
                                        })>"Add"</PawsButton>
                                    </div>
                                </div>

                                <div>
                                    <h3 class="panel-subtitle">"Comments"</h3>
                                    <For
                                        each=move || comments.clone()
                                        key=|c| c.id.clone()
                                        children=move |comment| {
                                            let comment_created_at = comment.created_at;
                                            view! {
                                                <div class="list-row">
                                                    <span class="list-row-title"><strong>{comment.author}</strong> {format!(" {}", comment.text)}</span>
                                                    <span class="list-row-meta">{move || paws_core::format_relative_time(comment_created_at, now.get())}</span>
                                                </div>
                                            }
                                        }
                                    />
                                    <div style="display: flex; gap: 8px; margin-top: 8px;">
                                        <PawsInput
                                            value=comment_title
                                            aria_label="Write a comment".to_string()
                                            placeholder="Write a comment..."
                                            on_keydown=Callback::new(move |ev: leptos::ev::KeyboardEvent| {
                                                if ev.key() == "Enter" {
                                                    let text = comment_title.get().trim().to_string();
                                                    if !text.is_empty() {
                                                        store.update(|s| { s.add_comment(&comment_id_key, &author_name(), &text); });
                                                        comment_title.set(String::new());
                                                    }
                                                }
                                            })
                                        />
                                        <PawsButton variant="outline" on_click=Callback::new(move |_| {
                                            let text = comment_title.get().trim().to_string();
                                            if !text.is_empty() {
                                                store.update(|s| { s.add_comment(&comment_id_button, &author_name(), &text); });
                                                comment_title.set(String::new());
                                            }
                                        })>"Send"</PawsButton>
                                    </div>
                                </div>

                                <div>
                                    <h3 class="panel-subtitle">"Relasi"</h3>
                                    <div style="display: flex; flex-direction: column; gap: 8px;">
                                        <div style="display: flex; flex-direction: column; gap: 4px;">
                                            <label class="muted" for="task-related-doc">"Related documents"</label>
                                            <PawsSelect
                                                value=RwSignal::new(related_doc.clone().unwrap_or_default())
                                                aria_label="Related documents".to_string()
                                                id="task-related-doc".to_string()
                                                options=Signal::derive(move || {
                                                    let mut opts = vec![("".to_string(), "None".to_string())];
                                                    opts.extend(project_docs.clone().into_iter().map(|d| (d.id.clone(), d.title.clone())));
                                                    opts
                                                })
                                                on_change=Callback::new(move |v: String| {
                                                    let patch = if v.is_empty() { None } else { Some(v) };
                                                    store.update(|s| {
                                                        s.update_task(&doc_picker_id, TaskUpdate { related_doc: Some(patch), ..Default::default() });
                                                    });
                                                })
                                            />
                                        </div>
                                        <div style="display: flex; flex-direction: column; gap: 4px;">
                                            <label class="muted" for="task-related-room">"Room terkait"</label>
                                            <PawsSelect
                                                value=RwSignal::new(related_room.clone().unwrap_or_default())
                                                aria_label="Room terkait".to_string()
                                                id="task-related-room".to_string()
                                                options=Signal::derive(move || {
                                                    let mut opts = vec![("".to_string(), "None".to_string())];
                                                    opts.extend(project_rooms.clone().into_iter().map(|r| (r.id.clone(), r.name.clone())));
                                                    opts
                                                })
                                                on_change=Callback::new(move |v: String| {
                                                    let patch = if v.is_empty() { None } else { Some(v) };
                                                    store.update(|s| {
                                                        s.update_task(&room_picker_id, TaskUpdate { related_room: Some(patch), ..Default::default() });
                                                    });
                                                })
                                            />
                                        </div>
                                    </div>
                                    <Show when=move || !has_relation fallback=|| ()>
                                        <p class="muted">"No related document or room yet."</p>
                                    </Show>
                                    <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 8px;">
                                        {related_doc.map(|doc_id| {
                                            let title = store.with(|s| s.document(&doc_id).map(|d| d.title)).unwrap_or(doc_id);
                                            let href = format!("/project/{}/notes", doc_href_pid);
                                            view! { <A href=href><span class="task-tag">"Document: " {title}</span></A> }
                                        })}
                                        {related_room.map(|room_id| {
                                            let href = format!("/project/{}/room/{}", room_href_pid, room_id);
                                            let name = store.with(|s| s.room(&room_id).map(|r| r.name.to_string())).unwrap_or(room_id);
                                            view! { <A href=href><span class="task-tag">"Room: " {name}</span></A> }
                                        })}
                                    </div>
                                </div>
                            }
                        })
                    }}
                </aside>
            </Show>

            // Phase 18: `ConfirmModal` deliberately kept, not
            // `PawsDialog`. This modal closes on backdrop click
            // (components.rs), and singlestage 0.4.1 does not sync
            // an Esc/backdrop close back to `show`, so a second
            // delete attempt after such a dismiss would not reopen
            // the dialog. See the `PawsDialog` gap in the audit.
            <ConfirmModal
                show=delete_show
                title="Delete this task?"
                body="Task, checklist, and comments are deleted permanently."
                confirm_label="Delete"
                on_confirm=Callback::new(move |_| {
                    if let Some(id) = delete_target.get() {
                        selected.set(None);
                        delete_target.set(None);
                        if reduced_motion() {
                            store.update(|s| { s.delete_task(&id); });
                        } else {
                            collapsing.set(Some(id.clone()));
                            set_timeout(
                                move || {
                                    store.update(|s| { s.delete_task(&id); });
                                    collapsing.set(None);
                                },
                                Duration::from_millis(300),
                            );
                        }
                    }
                })
            />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{
        days_in_month, is_leap_year, month_name, parse_due, percent_encode_query_component,
        priority_from_value, priority_tone, status_from_value, status_tone, weekday,
    };
    use paws_core::{Priority, TaskStatus};

    #[test]
    fn percent_encode_query_component_escapes_special_characters() {
        assert_eq!(percent_encode_query_component("view"), "view");
        assert_eq!(percent_encode_query_component("a b"), "a%20b");
        assert_eq!(percent_encode_query_component("a&b=c"), "a%26b%3Dc");
        assert_eq!(percent_encode_query_component("a#b?d"), "a%23b%3Fd");
        assert_eq!(percent_encode_query_component("a+b"), "a%2Bb");
        assert_eq!(percent_encode_query_component("~ok-._"), "~ok-._");
        // Non-ASCII encodes per UTF-8 byte.
        assert_eq!(percent_encode_query_component("é"), "%C3%A9");
        assert_eq!(percent_encode_query_component(""), "");
    }

    #[test]
    fn parse_due_accepts_real_dates_only() {
        assert_eq!(parse_due("2026-12-11"), Some((2026, 12, 11)));
        assert_eq!(parse_due("2024-02-29"), Some((2024, 2, 29)));
        assert_eq!(parse_due("2026-02-29"), None);
        assert_eq!(parse_due("2026-13-01"), None);
        assert_eq!(parse_due("2026-00-10"), None);
        assert_eq!(parse_due("besok"), None);
        assert_eq!(parse_due("2026-12"), None);
    }

    #[test]
    fn calendar_helpers_match_known_dates() {
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2026));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);
        // 2026-12-11 is a Friday (5), 2026-01-01 a Thursday (4).
        assert_eq!(weekday(2026, 12, 11), 5);
        assert_eq!(weekday(2026, 1, 1), 4);
        assert_eq!(month_name(1), "Januari");
        assert_eq!(month_name(12), "Desember");
        assert_eq!(month_name(13), "");
    }

    #[test]
    fn status_and_priority_values_round_trip() {
        assert_eq!(status_from_value("Todo"), Some(TaskStatus::Todo));
        assert_eq!(
            status_from_value("InProgress"),
            Some(TaskStatus::InProgress)
        );
        assert_eq!(status_from_value("Review"), Some(TaskStatus::Review));
        assert_eq!(status_from_value("Done"), Some(TaskStatus::Done));
        assert_eq!(status_from_value("nope"), None);
        assert_eq!(priority_from_value("Low"), Some(Priority::Low));
        assert_eq!(priority_from_value("Urgent"), Some(Priority::Urgent));
        assert_eq!(priority_from_value("nope"), None);
        assert_eq!(status_tone(TaskStatus::Done), "success");
        assert_eq!(status_tone(TaskStatus::Todo), "");
        assert_eq!(priority_tone(Priority::Urgent), "danger");
        assert_eq!(priority_tone(Priority::Low), "");
    }
}
