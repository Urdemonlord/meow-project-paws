use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use paws_core::phase23::{ai_provider_for, UserAiAccount};
use paws_core::{
    AgentConnection, AgentConnectionStatus, ApprovalMode, ApprovalStatus, MemoryStore, TaskStatus,
    TurnStatus, WorkspaceStore,
};
use wasm_bindgen::JsCast;

use crate::app::{NowMs, PaletteOpen, SessionUser, SseConnected};
use crate::data::MEMBERS;
use crate::icons::icon_svg;
use crate::markdown::render_message_markdown;
use crate::motion::OdometerNumber;
use crate::notifications::NotificationsBell;
use crate::sync;
// Phase 18: singlestage components, aliased so they never clash with
// the hand-rolled `Badge` / `Avatar` above. Screens must use the
// `Paws*` wrappers below, never these `Ss*` names directly.
use leptos::ev::{Event, KeyboardEvent, MouseEvent};
use singlestage::{
    Badge as SsBadge, Button as SsButton, Card as SsCard, CardContent as SsCardContent,
    CardDescription as SsCardDescription, CardHeader as SsCardHeader, CardTitle as SsCardTitle,
    Checkbox as SsCheckbox, Dialog as SsDialog, DialogContent as SsDialogContent,
    DialogDescription as SsDialogDescription, DialogFooter as SsDialogFooter,
    DialogHeader as SsDialogHeader, DialogTitle as SsDialogTitle, DialogTrigger, Input as SsInput,
    Reactive, Select as SsSelect, Skeleton as SsSkeleton, Switch as SsSwitch, Table as SsTable,
    TableBody as SsTableBody, TableCell as SsTableCell, TableHead as SsTableHead,
    TableHeader as SsTableHeader, TableRow as SsTableRow, Tabs as SsTabs,
    TabsContent as SsTabsContent, TabsList as SsTabsList, TabsTrigger as SsTabsTrigger,
    Textarea as SsTextarea,
};

/// Blob Grokbot per agent id (dipilih Arya 2 Des 2026, keluarga blob
/// dari paws-mascot-blobs-final-v1.webp). Mapping mengikuti warna seed
/// agent di seed.rs sedekat mungkin: Task teal, Research biru/cyan,
/// Code hijau, Knowledge oranye, PM pink, QA hitam (netral, tidak ada
/// blob pink gelap di keluarga). Member (Arya, mus, Meow) tetap Mochi,
/// lihat `member_pose` di bawah, tidak berubah.
pub fn agent_pose(id: &str) -> &'static str {
    match id {
        "task-agent" => "blob-teal",
        "research-agent" => "blob-cyan",
        "code-agent" => "blob-green",
        "knowledge-agent" => "blob-orange",
        "pm-agent" => "blob-pink",
        "qa-agent" => "blob-black",
        _ => "blob-teal",
    }
}

/// Pose Mochi FigCraft v14/v15 per member id (locked 21 Nov 2026):
/// Arya hero, mus waving, Meow ghost. Member avatars use these
/// poses wherever members appear, never initials and never a redraw.
pub fn member_pose(id: &str) -> &'static str {
    match id {
        "arya" => "hero",
        "mus" => "waving",
        "meow" => "ghost",
        _ => "hero",
    }
}

/// Session identity for the shell: (display name, handle, member
/// id). The username comes from `GET /api/me`; when it matches a
/// store member (by id or name, case-insensitive) the member name
/// and pose win, otherwise the username itself is shown. Nothing
/// is hardcoded to one person.
pub fn session_identity(store: &MemoryStore, username: &str) -> (String, String, String) {
    let lower = username.to_lowercase();
    if let Some(member) = store
        .members()
        .into_iter()
        .find(|m| m.id == lower || m.name.to_lowercase() == lower)
    {
        return (
            member.name.to_string(),
            format!("@{}", member.id),
            member.id.to_string(),
        );
    }
    if username.is_empty() {
        return ("Paws user".to_string(), String::new(), String::new());
    }
    (username.to_string(), format!("@{lower}"), String::new())
}

/// True when a task assignee string names the session user, by
/// member name or by username. An empty username (session not
/// loaded yet) or an empty assignee (unassigned task) never
/// matches: without the guard, "" equalled "" and every
/// unassigned task counted as the user's.
pub fn assignee_is_session(store: &MemoryStore, username: &str, assignee: &str) -> bool {
    if username.trim().is_empty() || assignee.trim().is_empty() {
        return false;
    }
    let (name, _, _) = session_identity(store, username);
    assignee == name || assignee.eq_ignore_ascii_case(username)
}

/// Focus the first element matching `selector`, if present.
pub fn focus_selector(selector: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(selector).ok().flatten())
    {
        if let Ok(html) = el.dyn_into::<web_sys::HtmlElement>() {
            let _ = html.focus();
        }
    }
}

/// Keep Tab inside `container` (decision v55-3): focus wraps from
/// the last focusable element to the first, and back with Shift.
/// Hidden elements (zero client size, e.g. the desktop-only More
/// section inside a closed drawer) never take focus.
pub fn trap_tab_within(container: &web_sys::Element, ev: &KeyboardEvent) {
    if ev.key() != "Tab" {
        return;
    }
    let selector = "a[href], button:not([disabled]), input:not([disabled]), \
        select:not([disabled]), textarea:not([disabled]), \
        [tabindex]:not([tabindex=\"-1\"])";
    let Ok(nodes) = container.query_selector_all(selector) else {
        return;
    };
    let mut focusable: Vec<web_sys::HtmlElement> = Vec::new();
    for i in 0..nodes.length() {
        if let Some(node) = nodes.item(i) {
            if let Ok(el) = node.dyn_into::<web_sys::HtmlElement>() {
                if el.client_width() > 0 || el.client_height() > 0 {
                    focusable.push(el);
                }
            }
        }
    }
    let active = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element());
    let index = active.and_then(|a| {
        focusable
            .iter()
            .position(|el| el.as_ref() as &web_sys::Element == &a)
    });
    // Only intercept at the wrap points and when focus is outside
    // the list; normal Tab order inside stays native. With no
    // focusable element at all, Tab and Shift+Tab are still
    // intercepted and focus stays on the container itself.
    match trap_wrap_target(index, focusable.len(), ev.shift_key()) {
        TrapAction::Native => {}
        TrapAction::Focus(next) => {
            ev.prevent_default();
            if let Some(el) = focusable.get(next) {
                let _ = el.focus();
            }
        }
        TrapAction::StayInContainer => {
            ev.prevent_default();
            if let Some(el) = container.dyn_ref::<web_sys::HtmlElement>() {
                if !el.has_attribute("tabindex") {
                    let _ = el.set_attribute("tabindex", "-1");
                }
                let _ = el.focus();
            }
        }
    }
}

/// What Tab must do inside a trap.
#[derive(Debug, PartialEq, Eq)]
enum TrapAction {
    /// Keep native Tab order.
    Native,
    /// Wrap focus to this index in the focusable list.
    Focus(usize),
    /// No focusable element exists: intercept Tab and keep
    /// focus on the container so it cannot escape the trap.
    StayInContainer,
}

/// Where Tab must wrap to inside a trap. Focus outside the
/// focusable list (e.g. on the container itself) enters at the
/// first element, or the last with Shift.
fn trap_wrap_target(index: Option<usize>, len: usize, shift: bool) -> TrapAction {
    if len == 0 {
        return TrapAction::StayInContainer;
    }
    match (index, shift) {
        (None, true) => TrapAction::Focus(len - 1),
        (None, false) => TrapAction::Focus(0),
        (Some(0), true) => TrapAction::Focus(len - 1),
        (Some(i), false) if i + 1 >= len => TrapAction::Focus(0),
        _ => TrapAction::Native,
    }
}

/// Member avatar: the locked Mochi pose for that member, in a round
/// warm slot. Same contract as `Avatar` (owned name, size), but the
/// picture is the verbatim pose crop from /assets/.
#[component]
pub fn MemberAvatar(
    #[prop(into)] id: String,
    #[prop(into)] name: String,
    #[prop(default = 26)] size: u32,
) -> impl IntoView {
    let pose = member_pose(&id);
    let style = format!(
        "width: {size}px; height: {size}px; object-fit: contain; border-radius: 50%; background: var(--surface-warm); flex-shrink: 0;"
    );
    // Decorative: every caller renders the name as adjacent
    // text, so a repeated alt only doubles the announcement.
    let _ = name;
    view! {
        <img src=format!("/assets/{pose}.png") alt="" width=size height=size style=style/>
    }
}

/// A Lucide icon, rendered as inline SVG with currentColor stroke.
#[component]
pub fn Icon(name: &'static str, #[prop(default = 16)] size: u32) -> impl IntoView {
    let svg = icon_svg(name);
    let style = format!("--icon-size: {size}px");
    view! {
        <span class="icon" style=style aria-hidden="true" inner_html=svg/>
    }
}

/// Avatar circle with the member identity color and white initials.
/// Name and color are owned `String`s so pages can pass store values
/// (Phase 02) as well as static literals.
#[component]
pub fn Avatar(
    #[prop(into)] name: String,
    #[prop(into)] color: String,
    #[prop(default = 26)] size: u32,
) -> impl IntoView {
    let initials: String = name
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let style = format!(
        "background: {color}; width: {size}px; height: {size}px; font-size: {}px",
        size / 2
    );
    view! {
        <span class="avatar" style=style>{initials}</span>
    }
}

/// Small status badge, radius 4. Text is an owned `String` so pages
/// can pass store values (Phase 02) as well as static literals.
#[component]
pub fn Badge(
    #[prop(into)] text: String,
    #[prop(default = "")] tone: &'static str,
) -> impl IntoView {
    let class = format!("badge badge-{tone}");
    view! { <span class=class>{text}</span> }
}

/// Small confirm modal shared by every Phase 10 delete (project,
/// task, document, routine, skill, memory, seed cleanup). `show`
/// owns visibility; `on_confirm` runs only when Arya presses the
/// confirm button.
#[component]
pub fn ConfirmModal(
    show: RwSignal<bool>,
    #[prop(into)] title: String,
    #[prop(into)] body: String,
    #[prop(into, default = "Delete".to_string())] confirm_label: String,
    on_confirm: Callback<()>,
) -> impl IntoView {
    // Focus management: remember the opener, focus Cancel (the
    // safe action) on open, trap Tab inside, Escape cancels, and
    // focus returns to the opener on close.
    let opener: RwSignal<Option<web_sys::HtmlElement>> = RwSignal::new(None);
    Effect::new(move |_| {
        if show.get() {
            if let Some(active) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.active_element())
            {
                opener.set(active.dyn_into::<web_sys::HtmlElement>().ok());
            }
            focus_selector(".confirm-modal-cancel");
        }
    });
    let close = move || {
        show.set(false);
        if let Some(el) = opener.get_untracked() {
            let _ = el.focus();
        }
    };
    let close_key = close.clone();
    let close_backdrop = close.clone();
    let close_cancel = close.clone();
    view! {
        <Show when=move || show.get() fallback=|| ()>
            <div class="modal-backdrop" on:click=move |_| close_backdrop()>
                <div
                    class="modal"
                    role="dialog"
                    aria-modal="true"
                    aria-label=title.clone()
                    on:click=move |ev| ev.stop_propagation()
                    on:keydown=move |ev: KeyboardEvent| {
                        if ev.key() == "Escape" {
                            ev.prevent_default();
                            close_key();
                        } else if ev.key() == "Tab" {
                            // Two buttons only: wrap Tab between them.
                            ev.prevent_default();
                            let cancel_focused = web_sys::window()
                                .and_then(|w| w.document())
                                .and_then(|d| d.active_element())
                                .map(|el| el.class_name().contains("confirm-modal-cancel"))
                                .unwrap_or(false);
                            if cancel_focused {
                                focus_selector(".confirm-modal-confirm");
                            } else {
                                focus_selector(".confirm-modal-cancel");
                            }
                        }
                    }
                >
                    <h2 class="panel-title">{title.clone()}</h2>
                    <p class="muted" style="margin-top: 8px;">{body.clone()}</p>
                    <div style="display: flex; gap: 8px; justify-content: flex-end; margin-top: 12px;">
                        <button class="btn confirm-modal-cancel" on:click=move |_| close_cancel()>"Cancel"</button>
                        <button class="btn btn-danger confirm-modal-confirm" on:click=move |_| {
                            close();
                            on_confirm.run(());
                        }>{confirm_label.clone()}</button>
                    </div>
                </div>
            </div>
        </Show>
    }
}

/// Page header: 22 Bold title plus subtitle.
#[component]
pub fn PageHeader(title: impl Into<String>, subtitle: impl Into<String>) -> impl IntoView {
    let title: String = title.into();
    let subtitle: String = subtitle.into();
    view! {
        <header class="page-header">
            <h2 class="page-title">{title}</h2>
            <p class="page-subtitle">{subtitle}</p>
        </header>
    }
}

fn is_active(pathname: &str, href: &str) -> bool {
    if href == "/" {
        return pathname == "/";
    }
    pathname == href || pathname.starts_with(&format!("{href}/"))
}

/// Project id named by a `/project/:id/...` path, if any.
pub fn project_id_from_path(pathname: &str) -> Option<String> {
    let rest = pathname.strip_prefix("/project/")?;
    let id = rest.split('/').next()?;
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

/// The active project for decision O-2 (FigCraft v49): the project in
/// the current URL wins, then the last project opened in this browser
/// (`paws-active-project`), validated against the real project list.
/// `None` means Board and List go to Projects first.
pub fn active_project_id(store: &MemoryStore, pathname: &str) -> Option<String> {
    if let Some(id) = project_id_from_path(pathname) {
        if store.project(&id).is_some() {
            return Some(id);
        }
    }
    let stored = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("paws-active-project").ok().flatten())?;
    if store.project(&stored).is_some() {
        Some(stored)
    } else {
        None
    }
}

/// Which of the 11 v52 nav items lights up for a path. Old routes
/// without a nav item stay alive and light their nearest item; the
/// full mapping is in the v52 implementation plan.
fn nav_active(pathname: &str, item: &str) -> bool {
    match item {
        "home" => {
            pathname == "/" || is_active(pathname, "/dashboard") || is_active(pathname, "/majelis")
        }
        "projects" => {
            is_active(pathname, "/projects")
                || (pathname.starts_with("/project/")
                    && !pathname.ends_with("/board")
                    && !pathname.ends_with("/notes"))
        }
        "board" => pathname.ends_with("/board") || pathname == "/board",
        "list" => pathname == "/list",
        "archived" => is_active(pathname, "/archived-projects"),
        "documents" => {
            is_active(pathname, "/documents")
                || pathname.ends_with("/notes")
                || is_active(pathname, "/skills")
        }
        "repository" => is_active(pathname, "/repository") || pathname.starts_with("/threads/"),
        "agents" => is_active(pathname, "/agents") || pathname.starts_with("/channel/"),
        "tasks" => {
            is_active(pathname, "/tasks")
                || is_active(pathname, "/approvals")
                || is_active(pathname, "/routines")
                || is_active(pathname, "/delegate")
        }
        "notifications" => {
            is_active(pathname, "/notifications")
                || is_active(pathname, "/mail")
                || is_active(pathname, "/social")
                || is_active(pathname, "/transfers")
        }
        "settings" => is_active(pathname, "/settings"),
        _ => false,
    }
}

/// Topbar title and subtitle per route, English (v52 shell).
fn page_title(pathname: &str) -> (&'static str, &'static str) {
    if pathname == "/dashboard" {
        ("Dashboard", "Your workspace at a glance")
    } else if is_active(pathname, "/projects") {
        ("Projects", "Choose a project to open")
    } else if is_active(pathname, "/archived-projects") {
        ("Archived projects", "Projects you put away")
    } else if pathname == "/list" {
        ("List", "Tasks as a list")
    } else if pathname.ends_with("/board") || pathname == "/board" {
        ("Board", "Tasks by status")
    } else if is_active(pathname, "/documents") || pathname.ends_with("/notes") {
        ("Documents", "Notes and documents")
    } else if is_active(pathname, "/repository") {
        ("Repository", "Code connected to Paws")
    } else if is_active(pathname, "/agents/connections") {
        ("Connections", "Connected agents")
    } else if is_active(pathname, "/agents") || pathname.starts_with("/channel/") {
        ("Agents", "Your agent team")
    } else if is_active(pathname, "/tasks") {
        ("Tasks", "What needs you")
    } else if is_active(pathname, "/notifications") {
        ("Notifications", "What changed")
    } else if is_active(pathname, "/settings") {
        ("Settings", "Workspace preferences")
    } else if is_active(pathname, "/approvals") {
        ("Approvals", "Decisions waiting for you")
    } else if is_active(pathname, "/routines") {
        ("Routines", "Recurring agent work")
    } else if is_active(pathname, "/delegate") {
        ("Delegate", "Hand work to an agent")
    } else if is_active(pathname, "/mail") {
        ("Mail", "Your inbox")
    } else if is_active(pathname, "/social") {
        ("Social", "Scheduled posts")
    } else if is_active(pathname, "/transfers") {
        ("Transfers", "Files in and out")
    } else if is_active(pathname, "/skills") {
        ("Skills", "Skills and memory")
    } else if pathname.starts_with("/threads/") {
        ("Thread Diff", "Changes in a thread")
    } else if pathname == "/" || pathname == "/majelis" {
        ("Workspace", "Rooms and agents")
    } else if pathname.starts_with("/project/") {
        ("Project", "Rooms, board, documents, and agents")
    } else {
        ("Paws", "Meow Labs workspace")
    }
}

/// Which nav surface carries `aria-current="page"` for an active
/// item. Exactly one element in the whole shell may carry it:
/// the bottom bar on narrow widths for the four items it shows
/// (Home, Projects, Board, Tasks), the sidebar or drawer in
/// every other case. The other surface keeps only its visual
/// active pill.
fn current_owner(narrow: bool, in_bottom_nav: bool) -> &'static str {
    if narrow && in_bottom_nav {
        "bottom"
    } else {
        "sidebar"
    }
}

/// Sidebar, FigCraft v52: dark `#1F2227`, 248px, logo C plus wordmark,
/// exactly 11 English nav items, blue active pill, user footer.
/// Becomes a drawer below 768px with 44px rows and a centred pill.
/// Badges show only real counts above zero: open tasks assigned to
/// Arya on Tasks (amber, dark text), unread notifications on
/// Notifications (red). Archived projects never has a badge.
#[component]
pub fn Sidebar(drawer: RwSignal<bool>, load_state: RwSignal<&'static str>) -> impl IntoView {
    let location = use_location();
    let pathname = move || location.pathname.get();
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let session_user = use_context::<SessionUser>()
        .map(|u| u.0)
        .unwrap_or_else(|| RwSignal::new(String::new()));
    let close = move |_| drawer.set(false);
    // Narrow breakpoint (768px, same as the CSS drawer and bottom
    // bar) decides which surface owns aria-current; see
    // `current_owner`. Nav links below are plain anchors, not the
    // router `A` component: leptos_router 0.8.17 `A` always sets
    // aria-current itself from the href path prefix (link.rs,
    // no opt-out prop), which marked Board, List, and every
    // duplicate surface current at once. Plain anchors still get
    // client-side routing from the router global click handler.
    let narrow = RwSignal::new(
        web_sys::window()
            .and_then(|w| w.inner_width().ok())
            .and_then(|w| w.as_f64())
            .map(|w| w <= 768.0)
            .unwrap_or(false),
    );
    let resize_listener = window_event_listener(leptos::ev::resize, move |_| {
        if let Some(width) = web_sys::window()
            .and_then(|w| w.inner_width().ok())
            .and_then(|w| w.as_f64())
        {
            narrow.set(width <= 768.0);
        }
    });
    on_cleanup(move || resize_listener.remove());

    // Remember the last project opened, for O-2 Board and List.
    Effect::new(move |_| {
        if let Some(id) = project_id_from_path(&pathname()) {
            if store.with(|s| s.project(&id).is_some()) {
                if let Some(storage) =
                    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
                {
                    let _ = storage.set_item("paws-active-project", &id);
                }
            }
        }
    });

    // Drawer keyboard contract: opening moves focus into the
    // drawer; Escape closes it and returns focus to the opener
    // (More on touch widths, the hamburger otherwise). A closed
    // drawer is visibility:hidden on touch widths, so its links
    // never take Tab while off screen.
    Effect::new(move |_| {
        if drawer.get() {
            focus_selector(".sidebar-nav a");
        }
    });
    let drawer_key = drawer;
    let escape_listener = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && drawer_key.get() {
            drawer_key.set(false);
            let more_visible = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("bottom-nav-more"))
                .map(|el| el.client_width() > 0)
                .unwrap_or(false);
            if more_visible {
                focus_selector("#bottom-nav-more");
            } else {
                focus_selector("#topbar-menu-button");
            }
        }
    });
    on_cleanup(move || escape_listener.remove());

    // `view=board` is explicit on purpose: from Timeline, Calendar,
    // or Table the query has no `view`, so a plain board URL would
    // change nothing and the board page could not tell the nav
    // click from no navigation at all. The board page applies the
    // value, then rewrites the query without it.
    let board_href = move || {
        let path = pathname();
        store.with(|s| match active_project_id(s, &path) {
            Some(id) => format!("/project/{id}/board?view=board"),
            None => "/projects".to_string(),
        })
    };
    let list_href = move || {
        let path = pathname();
        store.with(|s| match active_project_id(s, &path) {
            Some(id) => format!("/project/{id}/board?view=list"),
            None => "/projects".to_string(),
        })
    };
    let list_active = {
        let location = location.clone();
        move || {
            location.pathname.get().ends_with("/board")
                && location.search.get().contains("view=list")
        }
    };
    let board_active = {
        let list_active = list_active.clone();
        move || nav_active(&pathname(), "board") && !list_active()
    };
    // Tasks badge definition (B13): open tasks assigned to the
    // session user plus approvals still pending, the two things
    // on the Tasks page that wait for this person. The same
    // definition drives the sidebar, drawer, and bottom nav.
    // Until the first load is ready the store is seed data, so
    // badges and identity stay hidden instead of showing seed
    // counts and the seed user as if they were real.
    let ready = move || load_state.get() == "ready";
    let tasks_badge = move || {
        if !ready() {
            return 0;
        }
        let username = session_user.get();
        store.with(|s| {
            let mine = s
                .tasks()
                .into_iter()
                .filter(|t| {
                    t.status != TaskStatus::Done && assignee_is_session(s, &username, &t.assignee)
                })
                .count();
            let pending = s
                .approvals()
                .into_iter()
                .filter(|a| a.status == ApprovalStatus::Pending)
                .count();
            mine + pending
        })
    };
    let notifications_badge = move || {
        if ready() {
            store.with(|s| s.unread_count())
        } else {
            0
        }
    };
    let tasks_label = move || {
        let n = tasks_badge();
        if n == 0 {
            "Tasks".to_string()
        } else {
            format!("Tasks, {n} pending")
        }
    };
    let notifications_label = move || {
        let n = notifications_badge();
        if n == 0 {
            "Notifications".to_string()
        } else {
            format!("Notifications, {n} unread")
        }
    };
    // Approvals badge in More in Paws (decision v55-1): pending
    // approvals only, hidden until the first load is ready.
    let approvals_badge = move || {
        if ready() {
            store.with(|s| {
                s.approvals()
                    .into_iter()
                    .filter(|a| a.status == ApprovalStatus::Pending)
                    .count()
            })
        } else {
            0
        }
    };
    let approvals_label = move || {
        let n = approvals_badge();
        if n == 0 {
            "Approvals".to_string()
        } else {
            format!("Approvals, {n} pending")
        }
    };
    // Bottom nav "More" lights up only when the active route
    // lives in the drawer. Opening the drawer does not light it,
    // so exactly one pill is active at a time.
    let more_active = {
        let list_active = list_active.clone();
        move || {
            list_active()
                || [
                    "archived",
                    "documents",
                    "repository",
                    "agents",
                    "notifications",
                    "settings",
                ]
                .iter()
                .any(|item| nav_active(&pathname(), item))
        }
    };
    // Decision v55-7: on narrow widths More carries aria-current
    // for routes outside the bottom bar, and its label names the
    // active page. Sidebar links then carry none, so exactly one
    // visible aria-current exists per page.
    let more_label = {
        move || {
            if more_active() {
                format!("More, current page: {}", page_title(&pathname()).0)
            } else {
                "More".to_string()
            }
        }
    };
    let identity = move || store.with(|s| session_identity(s, &session_user.get()));
    let logout = move |_| {
        leptos::task::spawn_local(async move {
            let _ = crate::sync::post_logout().await;
            crate::sync::reload_page();
        });
    };

    view! {
        <div
            class="sidebar-backdrop"
            class:visible=move || drawer.get()
            on:click=close
        />
        <aside
            id="primary-drawer"
            class="sidebar"
            class:open=move || drawer.get()
            role=move || narrow.get().then_some("dialog")
            aria-modal=move || narrow.get().then_some("false")
            aria-label=move || if narrow.get() { "Workspace navigation" } else { "Workspace" }
            on:keydown=move |ev: KeyboardEvent| {
                if drawer.get() {
                    if let Some(target) = ev.current_target() {
                        if let Ok(el) = target.dyn_into::<web_sys::Element>() {
                            trap_tab_within(&el, &ev);
                        }
                    }
                }
            }
        >
            <div class="brand">
                <span class="brand-mark"><img src="/assets/paws-logo-c-dark-512.png" alt="" width=28 height=28/></span>
                <span class="brand-name">"Paws"</span>
            </div>
            <nav class="sidebar-nav" aria-label="Primary">
                <div class="nav-item" class:active=move || nav_active(&pathname(), "home")>
                    <a href="/dashboard" aria-current=move || (nav_active(&pathname(), "home") && current_owner(narrow.get(), true) == "sidebar").then_some("page") on:click=close><Icon name="home" size=16/><span>"Home"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "projects")>
                    <a href="/projects" aria-current=move || (nav_active(&pathname(), "projects") && current_owner(narrow.get(), true) == "sidebar").then_some("page") on:click=close><Icon name="folder" size=16/><span>"Projects"</span></a>
                </div>
                <div class="nav-item" class:active=board_active.clone()>
                    <a href=board_href aria-current=move || (board_active() && current_owner(narrow.get(), true) == "sidebar").then_some("page") on:click=close><Icon name="square-kanban" size=16/><span>"Board"</span></a>
                </div>
                <div class="nav-item" class:active=list_active.clone()>
                    <a href=list_href aria-current=move || (list_active() && !narrow.get()).then_some("page") on:click=close><Icon name="list" size=16/><span>"List"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "archived")>
                    <a href="/archived-projects" aria-current=move || (nav_active(&pathname(), "archived") && !narrow.get()).then_some("page") on:click=close><Icon name="archive" size=16/><span>"Archived projects"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "documents")>
                    <a href="/documents" aria-current=move || (nav_active(&pathname(), "documents") && !narrow.get()).then_some("page") on:click=close><Icon name="file-text" size=16/><span>"Documents"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "repository")>
                    <a href="/repository" aria-current=move || (nav_active(&pathname(), "repository") && !narrow.get()).then_some("page") on:click=close><Icon name="git-branch" size=16/><span>"Repository"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "agents")>
                    <a href="/agents" aria-current=move || (nav_active(&pathname(), "agents") && !narrow.get()).then_some("page") on:click=close><Icon name="users" size=16/><span>"Agents"</span></a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "tasks")>
                    <a href="/tasks" aria-label=tasks_label aria-current=move || (nav_active(&pathname(), "tasks") && current_owner(narrow.get(), true) == "sidebar").then_some("page") on:click=close>
                        <Icon name="check-square" size=16/><span>"Tasks"</span>
                        <Show when=move || tasks_badge() != 0 fallback=|| ()>
                            <span class="nav-badge nav-badge-tasks" aria-hidden="true"><OdometerNumber value=Signal::derive(tasks_badge)/></span>
                        </Show>
                    </a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "notifications")>
                    <a href="/notifications" aria-label=notifications_label aria-current=move || (nav_active(&pathname(), "notifications") && !narrow.get()).then_some("page") on:click=close>
                        <Icon name="bell" size=16/><span>"Notifications"</span>
                        <Show when=move || notifications_badge() != 0 fallback=|| ()>
                            <span class="nav-badge nav-badge-notifications" aria-hidden="true"><OdometerNumber value=Signal::derive(notifications_badge)/></span>
                        </Show>
                    </a>
                </div>
                <div class="nav-item" class:active=move || nav_active(&pathname(), "settings")>
                    <a href="/settings" aria-current=move || (nav_active(&pathname(), "settings") && !narrow.get()).then_some("page") on:click=close><Icon name="settings" size=16/><span>"Settings"</span></a>
                </div>
            </nav>
            // Decision v55-1: More in Paws shows on desktop too,
            // below the unchanged 11-item nav. Room, channel, and
            // ONLINE stay on the Slack page; Slack is the door.
            // These links never carry aria-current: the mapped
            // primary item (or More on mobile) owns it, exactly
            // one per page. Exact-route rows still light up.
            <div class="drawer-more">
                <p class="drawer-more-label">"More in Paws"</p>
                <a href="/approvals" class:active=move || is_active(&pathname(), "/approvals") aria-label=approvals_label on:click=close>
                    <Icon name="square-check-big" size=16/><span>"Approvals"</span>
                    <Show when=move || approvals_badge() != 0 fallback=|| ()>
                        <span class="nav-badge nav-badge-tasks" aria-hidden="true"><OdometerNumber value=Signal::derive(approvals_badge)/></span>
                    </Show>
                </a>
                <a href="/routines" class:active=move || is_active(&pathname(), "/routines") on:click=close><Icon name="clock" size=16/><span>"Routines"</span></a>
                <a href="/skills" class:active=move || is_active(&pathname(), "/skills") on:click=close><Icon name="book-open" size=16/><span>"Skills"</span></a>
                <a href="/delegate" class:active=move || is_active(&pathname(), "/delegate") on:click=close><Icon name="bot" size=16/><span>"Delegate"</span></a>
                <a href="/mail" class:active=move || is_active(&pathname(), "/mail") on:click=close><Icon name="mail" size=16/><span>"Mail"</span></a>
                <a href="/social" class:active=move || is_active(&pathname(), "/social") on:click=close><Icon name="share-2" size=16/><span>"Social"</span></a>
                <a href="/transfers" class:active=move || is_active(&pathname(), "/transfers") on:click=close><Icon name="send" size=16/><span>"Transfers"</span></a>
                <a href="/agents/connections" class:active=move || is_active(&pathname(), "/agents/connections") && !is_active(&pathname(), "/agents/connections/new") on:click=close><Icon name="plug" size=16/><span>"Connections"</span></a>
                <a href="/agents/connections/new" class:active=move || is_active(&pathname(), "/agents/connections/new") on:click=close><Icon name="bot" size=16/><span>"Connect agent"</span></a>
                <a href="/" class:active=move || pathname() == "/" on:click=close><Icon name="message-square" size=16/><span>"Slack"</span></a>
            </div>
            <button type="button" class="drawer-logout" on:click=logout>
                <Icon name="x" size=16/><span>"Log out"</span>
            </button>
            <div class="sidebar-user">
                <Show when=ready fallback=|| ()>
                {move || {
                    let (name, handle, member_id) = identity();
                    view! {
                        <MemberAvatar id=member_id name=name.clone() size=32/>
                        <span>
                            <span class="sidebar-user-name">{name}</span>
                            <span class="sidebar-user-handle">{handle}</span>
                        </span>
                    }
                }}
                </Show>
            </div>
        </aside>
        // Mobile bottom nav: Home, Projects, Board, Tasks, More.
        <nav class="mobile-bottom-nav" aria-label="Mobile">
            <a href="/dashboard" class="bottom-nav-item" class:active=move || nav_active(&pathname(), "home") aria-current=move || (nav_active(&pathname(), "home") && current_owner(narrow.get(), true) == "bottom").then_some("page")>
                <Icon name="home" size=20/><span>"Home"</span>
            </a>
            <a href="/projects" class="bottom-nav-item" class:active=move || nav_active(&pathname(), "projects") aria-current=move || (nav_active(&pathname(), "projects") && current_owner(narrow.get(), true) == "bottom").then_some("page")>
                <Icon name="folder" size=20/><span>"Projects"</span>
            </a>
            <a href=board_href class="bottom-nav-item" class:active=board_active.clone() aria-current=move || (board_active() && current_owner(narrow.get(), true) == "bottom").then_some("page")>
                <Icon name="square-kanban" size=20/><span>"Board"</span>
            </a>
            <a href="/tasks" class="bottom-nav-item" class:active=move || nav_active(&pathname(), "tasks") aria-label=tasks_label aria-current=move || (nav_active(&pathname(), "tasks") && current_owner(narrow.get(), true) == "bottom").then_some("page")>
                <span class="bottom-nav-icon">
                    <Icon name="check-square" size=20/>
                    <Show when=move || tasks_badge() != 0 fallback=|| ()>
                        <span class="nav-badge nav-badge-tasks bottom-nav-badge" aria-hidden="true"><OdometerNumber value=Signal::derive(tasks_badge)/></span>
                    </Show>
                </span>
                <span>"Tasks"</span>
            </a>
            <button
                type="button"
                id="bottom-nav-more"
                class="bottom-nav-item"
                class:active=more_active
                aria-label=more_label
                aria-current=move || more_active().then_some("page")
                aria-haspopup="dialog"
                aria-controls="primary-drawer"
                aria-expanded=move || drawer.get().to_string()
                on:click=move |_| drawer.set(true)
            >
                <Icon name="menu" size=20/><span>"More"</span>
            </button>
        </nav>
    }
}

/// Topbar, FigCraft v52: 56px, page title and subtitle left, search,
/// bell (accessible name Alerts, in NotificationsBell), avatar and
/// name right. Hamburger on mobile only.
#[component]
pub fn Topbar(drawer: RwSignal<bool>, load_state: RwSignal<&'static str>) -> impl IntoView {
    let palette_open = use_context::<PaletteOpen>().expect("palette context").0;
    let sse_connected = use_context::<SseConnected>().expect("sse context").0;
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let session_user = use_context::<SessionUser>()
        .map(|u| u.0)
        .unwrap_or_else(|| RwSignal::new(String::new()));
    let location = use_location();
    let title = move || page_title(&location.pathname.get());
    let identity = move || store.with(|s| session_identity(s, &session_user.get()));
    let ready = move || load_state.get() == "ready";
    view! {
        <header class="topbar">
            <button
                type="button"
                id="topbar-menu-button"
                class="icon-button hamburger"
                aria-label="Open menu"
                aria-haspopup="dialog"
                aria-controls="primary-drawer"
                aria-expanded=move || drawer.get().to_string()
                on:click=move |_| drawer.update(|v| *v = !*v)
            >
                <Icon name="menu" size=18/>
            </button>
            <div class="topbar-title">
                <h1>{move || title().0}</h1>
                <p>{move || title().1}</p>
            </div>
            // One control only: a button that opens the palette.
            // It reads as search, and assistive tech hears one
            // named button instead of a readonly text field.
            <button
                type="button"
                class="topbar-search"
                aria-label="Search Paws"
                aria-haspopup="dialog"
                on:click=move |_| palette_open.set(true)
            >
                <Icon name="search" size=14/>
                <span style="flex: 1; text-align: left;">"Search Paws..."</span>
                <kbd aria-hidden="true">"⌘K"</kbd>
            </button>
            <div class="topbar-right">
                <Show when=move || sse_connected.get()>
                    <span class="live-dot" role="status" aria-label="Connected in realtime" title="Connected in realtime (SSE)"><span class="live-dot-mark" aria-hidden="true"></span>"Live"</span>
                </Show>
                <Show when=ready fallback=|| ()>
                    <NotificationsBell/>
                </Show>
                <Show when=ready fallback=|| ()>
                {move || {
                    let (name, _, member_id) = identity();
                    let label = format!("Settings, signed in as {name}");
                    view! {
                        <A href="/settings" attr:class="topbar-user" attr:aria-label=label attr:title="Settings">
                            <MemberAvatar id=member_id name=name.clone() size=28/>
                            <span class="topbar-user-name">{name}</span>
                        </A>
                    }
                }}
                </Show>
                <button
                    type="button"
                    class="btn topbar-logout"
                    title="Log out of Paws"
                    on:click=move |_| {
                        leptos::task::spawn_local(async move {
                            let _ = crate::sync::post_logout().await;
                            crate::sync::reload_page();
                        });
                    }
                >
                    "Log out"
                </button>
            </div>
        </header>
    }
}

// =====================================================================
// Phase 18: shared wrappers over singlestage 0.4.1.
//
// Screens migrating to singlestage use ONLY these `Paws*` components,
// never singlestage directly: the wrappers pin the Paws tone mapping
// and paper over the upstream gaps listed per component, so a future
// singlestage upgrade touches this file, not fifteen pages.
// The hand-rolled components above stay until their screens migrate.
// Full props + usage: docs/PHASE18-MIGRATION-AUDIT.md.
// =====================================================================

/// Button. `variant`: "primary" (default, cyan, like `.btn-primary`),
/// "secondary", "outline", "ghost", "danger" (red), "link".
/// `size`: "" (default), "sm", "lg".
/// `disabled` is reactive: pass a plain `bool`, a signal
/// (`disabled=some_rw_signal`), or `Signal::derive(...)`.
/// `title` is the hover tooltip, `aria_label` the accessible name,
/// `class`/`style` pass through to the upstream `<button>`.
///
/// Upstream gap: singlestage 0.4.1 `Button` exposes no click-handler
/// prop, so the click is attached to a wrapping `<span>`; the native
/// click event bubbles from the inner `<button>`, including keyboard
/// activation. `disabled` is honoured by the span handler too, and
/// `button_type` is forced to `"button"` so it never submits a form.
/// (`SsButton` takes `MaybeProp<bool>` for `disabled`; `Signal`
/// converts into it directly. `MaybeSignal` is deprecated in
/// Leptos 0.8 in favour of `Signal`, so the wrapper uses `Signal`
/// throughout. A bare closure converts too
/// (`disabled=move || sig.get()`): the `#[prop(into)]` macro uses
/// `IntoReactiveValue`, which derives a signal from the closure.)
#[component]
pub fn PawsButton(
    children: Children,
    #[prop(default = "primary")] variant: &'static str,
    #[prop(default = "")] size: &'static str,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(into, default = None)] title: Option<String>,
    #[prop(into, default = None)] aria_label: Option<String>,
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
    #[prop(optional, into)] on_click: Option<Callback<()>>,
) -> impl IntoView {
    let variant = match variant {
        "secondary" => "secondary",
        "outline" => "outline",
        "ghost" => "ghost",
        "danger" => "destructive",
        "link" => "link",
        _ => "primary",
    };
    view! {
        <span on:click=move |_| {
            if !disabled.get() {
                if let Some(cb) = on_click {
                    cb.run(());
                }
            }
        }>
            <SsButton
                variant=variant
                size=size
                disabled=disabled
                button_type="button"
                title=title
                aria_label=aria_label
                class=class
                style=style
            >
                {children()}
            </SsButton>
        </span>
    }
}

/// Text input, two-way bound to `value`: typing updates the signal,
/// setting the signal updates the field. `input_type`: "text"
/// (default), "search", "email", "password", "number", "date", ...
/// `placeholder` is `Signal<String>`, so a call site can pass a
/// plain `&str`, a computed `String`, a signal, or a derived signal
/// (the channel composer placeholder tracks the async-resolved
/// agent name). `on_keydown` / `on_input` run on the inner `<input>` (attached to
/// the component root; Leptos 0.8 forwards `on:` handlers on
/// components to their root node), so Enter-to-submit inputs no
/// longer need an `Effect` workaround. There is deliberately no
/// `on_blur` hook: drawer title/due-date inputs commit on blur and
/// stay native (see board.rs).
#[component]
pub fn PawsInput(
    value: RwSignal<String>,
    #[prop(optional, into)] placeholder: Signal<String>,
    #[prop(default = "text")] input_type: &'static str,
    #[prop(default = false)] disabled: bool,
    #[prop(into, default = None)] aria_label: Option<String>,
    #[prop(into, default = None)] id: Option<String>,
    #[prop(optional, into)] on_keydown: Option<Callback<KeyboardEvent>>,
    #[prop(optional, into)] on_input: Option<Callback<Event>>,
) -> impl IntoView {
    let placeholder: Signal<String> = placeholder.into();
    let input_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let (Some(id), Some(el)) = (id.as_deref(), input_ref.get()) {
            let _ = el.set_attribute("id", id);
        }
    });
    view! {
        <SsInput
            node_ref=input_ref
            value={Reactive::from(value)}
            placeholder=placeholder
            input_type=input_type
            disabled=disabled
            aria_label=aria_label
            on:keydown=move |ev| {
                if let Some(cb) = on_keydown {
                    cb.run(ev);
                }
            }
            on:input=move |ev| {
                if let Some(cb) = on_input {
                    cb.run(ev);
                }
            }
        />
    }
}

/// Select, two-way bound to `value`. `options` is `(value, label)`
/// pairs: pass a plain `Vec` for a fixed list, or
/// `Signal::derive(...)` for one that tracks the store (assignees,
/// hosts, outbox files). The select renders full-width, like the old
/// `CONTROL_STYLE` controls; append to `style` to override.
/// `disabled` is reactive like `PawsButton`'s. `on_change` fires
/// with the new value whenever the user picks one (never on mount),
/// for selects whose value lives in the store rather than a signal
/// (drawer status/priority/assignee/relations).
///
/// Upstream gaps (singlestage 0.4.1 `Select` is a native `<select>`
/// with an internal `on:change` that sets the `Reactive` value):
/// it has no `aria_label` prop, so the wrapper sets the attribute
/// on the node via `node_ref` + `Effect` (the same shape upstream
/// uses for its own sync effects); and its own value-to-DOM effect
/// skips empty values, so resetting `value` to `""` (after creating
/// a transfer draft) would leave the previous option showing, which
/// the wrapper's own always-sync effect fixes. Setting the DOM value
/// programmatically fires no `change` event, so the two effects do
/// not loop.
#[component]
pub fn PawsSelect(
    value: RwSignal<String>,
    #[prop(into)] options: Signal<Vec<(String, String)>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(into, default = None)] aria_label: Option<String>,
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
    #[prop(into, default = None)] id: Option<String>,
    #[prop(optional, into)] on_change: Option<Callback<String>>,
) -> impl IntoView {
    let select_ref = NodeRef::<leptos::html::Select>::new();
    let aria_label_effect = aria_label.clone();
    Effect::new(move |_| {
        if let Some(el) = select_ref.get() {
            if let Some(label) = aria_label_effect.as_deref() {
                let _ = el.set_attribute("aria-label", label);
            }
            if let Some(id) = id.as_deref() {
                let _ = el.set_attribute("id", id);
            }
        }
    });
    Effect::new(move |_| {
        if let Some(el) = select_ref.get() {
            el.set_value(&value.get());
        }
    });
    if let Some(cb) = on_change {
        // Skip the first run: the effect fires once on mount with
        // the initial value, which is not a user pick.
        let first_run = RwSignal::new(true);
        Effect::new(move |_| {
            let v = value.get();
            if first_run.get_untracked() {
                first_run.set(false);
            } else {
                cb.run(v);
            }
        });
    }
    let style = format!("width: 100%; {style}");
    view! {
        <SsSelect
            value={Reactive::from(value)}
            disabled=disabled
            node_ref=select_ref
            class=class
            style=style
        >
            <For
                each=move || options.get()
                key=|(v, _)| v.clone()
                children=move |(v, label)| {
                    view! { <option value=v>{label}</option> }
                }
            />
        </SsSelect>
    }
}

/// Textarea, two-way bound to `value`. Full-width by default
/// (upstream `.singlestage-textarea` is already `w-full`).
/// `aria_label` is set on the node directly: upstream has no
/// `aria_label` prop.
#[component]
pub fn PawsTextarea(
    value: RwSignal<String>,
    #[prop(into, default = String::new())] placeholder: String,
    #[prop(default = 2)] rows: usize,
    #[prop(default = false)] disabled: bool,
    #[prop(into, default = None)] aria_label: Option<String>,
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
) -> impl IntoView {
    let ta_ref = NodeRef::<leptos::html::Textarea>::new();
    let aria_label_effect = aria_label.clone();
    Effect::new(move |_| {
        if let Some(label) = aria_label_effect.as_deref() {
            if let Some(el) = ta_ref.get() {
                let _ = el.set_attribute("aria-label", label);
            }
        }
    });
    view! {
        <SsTextarea
            value={Reactive::from(value)}
            placeholder=placeholder
            rows=rows
            disabled=disabled
            node_ref=ta_ref
            class=class
            style=style
        />
    }
}

/// Checkbox, two-way bound to `checked`. `aria_label` is set on the
/// node directly: upstream has no `aria_label` prop (its accessible
/// name normally comes from a `Field` label or children).
#[component]
pub fn PawsCheckbox(
    checked: RwSignal<bool>,
    #[prop(default = false)] disabled: bool,
    #[prop(into, default = None)] aria_label: Option<String>,
    #[prop(default = "")] class: &'static str,
) -> impl IntoView {
    let cb_ref = NodeRef::<leptos::html::Input>::new();
    let aria_label_effect = aria_label.clone();
    Effect::new(move |_| {
        if let Some(label) = aria_label_effect.as_deref() {
            if let Some(el) = cb_ref.get() {
                let _ = el.set_attribute("aria-label", label);
            }
        }
    });
    view! {
        <SsCheckbox
            checked={Reactive::from(checked)}
            disabled=disabled
            node_ref=cb_ref
            class=class
        />
    }
}

/// Card shell. Compose with `PawsCardHeader` / `PawsCardTitle` /
/// `PawsCardDescription` / `PawsCardContent`. (There is no
/// `PawsCardFooter`: deleted in the Phase 18 integration, see the
/// note where it used to be; re-add over `SsCardFooter` if needed.)
#[component]
pub fn PawsCard(children: Children, #[prop(default = "")] class: &'static str) -> impl IntoView {
    view! { <SsCard class=class>{children()}</SsCard> }
}

/// Card header (title + description row).
#[component]
pub fn PawsCardHeader(children: Children) -> impl IntoView {
    view! { <SsCardHeader>{children()}</SsCardHeader> }
}

/// Card title.
#[component]
pub fn PawsCardTitle(children: Children) -> impl IntoView {
    view! { <SsCardTitle>{children()}</SsCardTitle> }
}

/// Card description (subtitle under the title).
#[component]
pub fn PawsCardDescription(children: Children) -> impl IntoView {
    view! { <SsCardDescription>{children()}</SsCardDescription> }
}

/// Card body.
#[component]
pub fn PawsCardContent(children: Children) -> impl IntoView {
    view! { <SsCardContent>{children()}</SsCardContent> }
}

/// Card footer (actions row).
///
/// NOTE (Phase 18 integrasi, 25 Nov 2026): `PawsCardFooter` DIHAPUS.
/// No screen instantiates it (actions live in `PawsCardContent`),
/// so after `paws_wrappers_compile_proof` was deleted it was the
/// only wrapper left warning (`children` never read), and
/// `#[allow(dead_code)]` on the component does NOT silence the
/// props-struct warning (same finding as the audit §4). Re-add it
/// as a one-liner over `SsCardFooter` (same shape as the other Card
/// parts above) the moment a screen needs a card footer.

/// Status badge. `tone` mirrors the hand-rolled `Badge` tones:
/// "" (default, neutral), "success", "warning", "info", "danger".
/// singlestage has no success/warning/info variant; those three render
/// on variant "primary" plus a `paws-tone-*` class, and the bridge
/// rules in `style.css` repaint them with the exact v19 soft colours.
#[component]
pub fn PawsBadge(
    #[prop(into)] text: String,
    #[prop(default = "")] tone: &'static str,
) -> impl IntoView {
    let (variant, class) = match tone {
        "success" => ("primary", "paws-tone-success"),
        "warning" => ("primary", "paws-tone-warning"),
        "info" => ("primary", "paws-tone-info"),
        "danger" => ("destructive", ""),
        _ => ("secondary", ""),
    };
    view! { <SsBadge variant=variant class=class>{text}</SsBadge> }
}

/// Confirm dialog, the singlestage replacement for `ConfirmModal`
/// (same `show` / `title` / `body` / `confirm_label` contract).
/// The confirm button is red ("danger") instead of `ConfirmModal`'s
/// cyan primary: a delete confirm should read as destructive.
/// "Cancel" closes without running `on_confirm`.
///
/// Known upstream gap (singlestage 0.4.1): closing the native
/// `<dialog>` with Esc or a backdrop click does NOT reset `show`,
/// so a second `show.set(true)` without an intermediate `set(false)`
/// will not reopen it. Button closes (the path every `ConfirmModal`
/// call site uses) always reset `show`. Until upstream syncs the
/// native close event back to the signal, keep `ConfirmModal` for
/// flows where Esc/backdrop reopen matters.
#[component]
pub fn PawsDialog(
    show: RwSignal<bool>,
    #[prop(into)] title: String,
    #[prop(into)] body: String,
    #[prop(into, default = "Delete".to_string())] confirm_label: String,
    #[prop(default = "Cancel")] cancel_label: &'static str,
    on_confirm: Callback<()>,
) -> impl IntoView {
    // Typed explicitly: `Signal::from(show)` alone is ambiguous
    // between `Signal<bool>` and `Signal<Option<bool>>` for the
    // dialog's `MaybeProp<bool>` prop.
    let open: Signal<bool> = Signal::from(show);
    view! {
        <SsDialog open=open>
            <DialogTrigger slot><span aria-hidden="true"/></DialogTrigger>
            <SsDialogContent>
                <SsDialogHeader>
                    <SsDialogTitle>{title}</SsDialogTitle>
                    <SsDialogDescription>{body}</SsDialogDescription>
                </SsDialogHeader>
                <SsDialogFooter>
                    <PawsButton variant="outline" on_click=Callback::new(move |_| show.set(false))>
                        {cancel_label}
                    </PawsButton>
                    <PawsButton variant="danger" on_click=Callback::new(move |_| {
                        show.set(false);
                        on_confirm.run(());
                    })>
                        {confirm_label}
                    </PawsButton>
                </SsDialogFooter>
            </SsDialogContent>
        </SsDialog>
    }
}

/// On/off switch, two-way bound to `checked` (Settings toggles,
/// routine active flags). Renders the singlestage checkbox-as-switch;
/// the checked state follows the Paws `--primary` (cyan) token.
#[component]
pub fn PawsSwitch(
    checked: RwSignal<bool>,
    #[prop(default = false)] disabled: bool,
) -> impl IntoView {
    view! { <SsSwitch checked={Reactive::from(checked)} disabled=disabled/> }
}

/// Loading placeholder. singlestage Skeleton is `bg-accent` (cyan in
/// the Paws theme); this wrapper pins the warm `--surface-warm`
/// background instead. Size it with `style`, e.g.
/// `style="width: 120px; height: 16px;"` (Tailwind sizing utilities
/// do not exist in the singlestage bundle, so `class="w-32"` will not
/// work). Extra `style` is appended after the background.
#[component]
pub fn PawsSkeleton(
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
) -> impl IntoView {
    let style = format!("background: var(--surface-warm); {style}");
    view! { <SsSkeleton class=class style=style/> }
}

/// Tab set, controlled by `value` (the selected tab's id).
/// Compose with `PawsTabsList` / `PawsTabsTrigger` / `PawsTabsContent`.
/// This replaces the Board's hand-rolled view switcher (pills).
#[component]
pub fn PawsTabs(value: RwSignal<String>, children: Children) -> impl IntoView {
    view! { <SsTabs value={Reactive::from(value)}>{children()}</SsTabs> }
}

/// Tab strip. singlestage TabsList is `bg-muted`, and Paws `--muted`
/// is a text colour, so the strip would render mid-taupe; this
/// wrapper pins the warm `--surface-warm` strip with a Paws border.
#[component]
pub fn PawsTabsList(children: Children) -> impl IntoView {
    view! {
        <SsTabsList style="background: var(--surface-warm); border: 1px solid var(--border);">
            {children()}
        </SsTabsList>
    }
}

/// One tab in the strip. `value` must match a `PawsTabsContent` value.
#[component]
pub fn PawsTabsTrigger(#[prop(into)] value: String, children: Children) -> impl IntoView {
    view! { <SsTabsTrigger value=value>{children()}</SsTabsTrigger> }
}

/// Panel shown when its `value` is the selected tab.
#[component]
pub fn PawsTabsContent(#[prop(into)] value: String, children: Children) -> impl IntoView {
    view! { <SsTabsContent value=value>{children()}</SsTabsContent> }
}

/// Data table. Compose with `PawsTableHeader` (`<thead>`),
/// `PawsTableBody`, `PawsTableRow`, `PawsTableHead` (`<th>`) and
/// `PawsTableCell` (`<td>`). Header rows render on a `bg-muted/50`
/// wash; with the Paws `--muted` that is a pale warm wash, readable
/// with `--muted-foreground` text.
#[component]
pub fn PawsTable(children: Children, #[prop(default = "")] class: &'static str) -> impl IntoView {
    view! { <SsTable class=class>{children()}</SsTable> }
}

/// Table header group (`<thead>`).
#[component]
pub fn PawsTableHeader(children: Children) -> impl IntoView {
    view! { <SsTableHeader>{children()}</SsTableHeader> }
}

/// Table body group (`<tbody>`).
#[component]
pub fn PawsTableBody(children: Children) -> impl IntoView {
    view! { <SsTableBody>{children()}</SsTableBody> }
}

/// Table row (`<tr>`). `on_click` makes the whole row clickable
/// (Board list/table views open the task drawer); `class`/`style`
/// pass through to the upstream row, which renders a bare `<tr>`.
/// The click handler attaches to the component root (Leptos 0.8
/// forwards `on:` handlers on components to their root node).
#[component]
pub fn PawsTableRow(
    children: Children,
    #[prop(optional, into)] on_click: Option<Callback<MouseEvent>>,
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
) -> impl IntoView {
    view! {
        <SsTableRow
            class=class
            style=style
            on:click=move |ev| {
                if let Some(cb) = on_click {
                    cb.run(ev);
                }
            }
        >
            {children()}
        </SsTableRow>
    }
}

/// Table header cell (`<th>`).
#[component]
pub fn PawsTableHead(children: Children) -> impl IntoView {
    view! { <SsTableHead>{children()}</SsTableHead> }
}

/// Table data cell (`<td>`). `colspan` covers the empty-state rows;
/// `class`/`style` pass through.
#[component]
pub fn PawsTableCell(
    children: Children,
    #[prop(into, default = None)] colspan: Option<usize>,
    #[prop(default = "")] class: &'static str,
    #[prop(default = "")] style: &'static str,
) -> impl IntoView {
    view! {
        <SsTableCell colspan=colspan class=class style=style>
            {children()}
        </SsTableCell>
    }
}

// =====================================================================
// Phase 21: Slack shell + agent connections (DESIGN.md v20-v24).
//
// All shared shell pieces live here so desktop and mobile render
// the same components: the logo (verbatim PNG, never a redraw),
// the agent card, the approval-mode picker, the WorkingBar, and
// the diff view. Status text comes from the server as-is:
// `Unknown` renders "Belum terverifikasi", never "Tersambung".
// =====================================================================

/// Verbatim logo PNG for a builtin agent slug, or `None` for the
/// ACP generik card and custom agents (those get the neutral
/// Lucide `plug`, never a brand logo and never Mochi).
pub fn agent_logo_src(agent_id: &str) -> Option<&'static str> {
    match agent_id {
        "claude-code" => Some("/assets/logos/claude-v22.png"),
        "codex" => Some("/assets/logos/codex-v22.png"),
        "cursor" => Some("/assets/logos/cursor-v22.png"),
        "opencode" => Some("/assets/logos/opencode-v22.png"),
        "grok-build" => Some("/assets/logos/grok-build-v22.png"),
        "antigravity" => Some("/assets/logos/antigravity-v22.png"),
        "kiro" => Some("/assets/logos/kiro-v22.png"),
        "pi" => Some("/assets/logos/pi-v22.png"),
        "muse-code" => Some("/assets/logos/muse-v22.png"),
        "fx" => Some("/assets/logos/fx-v22.png"),
        _ => None,
    }
}

/// Logo chip for one agent connection: the verbatim PNG on a
/// white chip for builtins, the neutral `plug` on a grey chip
/// for ACP generik / custom.
#[component]
pub fn AgentLogo(
    #[prop(into)] agent_id: String,
    #[prop(into)] name: String,
    #[prop(default = 32)] size: u32,
) -> impl IntoView {
    let src = agent_logo_src(&agent_id);
    let style = format!(
        "width: {size}px; height: {size}px; border-radius: 8px; background: #FFFFFF; \
         display: inline-flex; align-items: center; justify-content: center; flex-shrink: 0; overflow: hidden;"
    );
    view! {
        <span class="agent-logo-chip" style=style>
            {match src {
                Some(src) => view! {
                    <img src=src alt=format!("Logo {name}") width=size height=size
                        style="width: 100%; height: 100%; object-fit: contain;"/>
                }
                .into_any(),
                None => view! { <Icon name="plug" size=18/> }.into_any(),
            }}
        </span>
    }
}

/// Status pill class for a connection status (Discord tokens,
/// scoped CSS in style.css under `[data-shell="slack"]`).
fn status_pill_class(status: AgentConnectionStatus) -> &'static str {
    match status {
        AgentConnectionStatus::Connected => "slack-pill slack-pill-connected",
        AgentConnectionStatus::Working => "slack-pill slack-pill-working",
        AgentConnectionStatus::Idle => "slack-pill slack-pill-idle",
        AgentConnectionStatus::NotLoggedIn => "slack-pill slack-pill-notlogged",
        AgentConnectionStatus::Unknown => "slack-pill slack-pill-unknown",
    }
}

/// One Sambungan Agent card (DESIGN.md v22-v24, Phase 23):
/// logo, pill status, login row, model row (only verified
/// models, the rest "Model: bawaan"), action Lihat thread /
/// Sambung, and for a custom agent a two-step Hapus. "Sambung"
/// runs the server test and shows its result as-is; it never
/// claims Connected on its own. The card is
/// `data-connection="<id>"` so the Playwright check can count
/// the 11 builtin cards + the add card.
///
/// Phase 23: `account` is the CALLING user's AI account for
/// this card's provider (`None` when the provider has no
/// per-user mapping, or the user connected nothing yet). The
/// card shows "Akun kamu" from it, and "Sambung" stays
/// available while the user has no account for a mapped
/// provider, even when the adapter already tested Connected.
#[component]
pub fn AgentCard(conn: AgentConnection, account: Option<UserAiAccount>) -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let id = conn.id.clone();
    let agent_slug = conn.agent_id.slug();
    let name = conn.name.clone();
    let status = conn.status;
    let provider = ai_provider_for(&conn.agent_id);
    let has_account = account.is_some();
    let login_row = match status {
        AgentConnectionStatus::Connected
        | AgentConnectionStatus::Working
        | AgentConnectionStatus::Idle => conn
            .login_hint
            .clone()
            .unwrap_or_else(|| "Connected · VPS login".to_string()),
        AgentConnectionStatus::NotLoggedIn => {
            if provider.is_some() {
                "Not connected · connect your AI account".to_string()
            } else {
                "Not logged in · needs a VPS login".to_string()
            }
        }
        AgentConnectionStatus::Unknown => conn
            .login_hint
            .clone()
            .unwrap_or_else(|| "Not verified".to_string()),
    };
    let account_row = provider.map(|p| match &account {
        Some(acc) => {
            let model = acc
                .model
                .as_deref()
                .map(|m| format!(" · {m}"))
                .unwrap_or_default();
            format!("Your account: {}{model} · …{}", acc.label, acc.last4)
        }
        None => format!("Your account: not connected ({})", p.label()),
    });
    let model_row = match &conn.default_model {
        Some(model) => format!("Model: {model}"),
        None => "Model: default".to_string(),
    };
    let is_custom = conn.kind == paws_core::AgentConnectionKind::Custom;
    let test_result: RwSignal<Option<(bool, String)>> = RwSignal::new(None);
    let testing = RwSignal::new(false);
    let delete_armed = RwSignal::new(false);
    let delete_error: RwSignal<Option<String>> = RwSignal::new(None);
    let agent_slug_href = agent_slug.clone();
    let thread_href = move || {
        let slug = agent_slug_href.clone();
        store
            .with(|s| s.agent_threads())
            .into_iter()
            .find(|t| t.agent_id.slug() == slug)
            .map(|t| format!("/threads/{}/diff", t.id))
    };
    let id_test = id.clone();
    let on_test = move |_| {
        if testing.get() {
            return;
        }
        testing.set(true);
        test_result.set(None);
        let id = id_test.clone();
        leptos::task::spawn_local(async move {
            match sync::post_agent_connection_test(&id).await {
                Ok(value) => {
                    let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                    let detail = value
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    test_result.set(Some((ok, detail)));
                }
                Err(error) => test_result.set(Some((false, error))),
            }
            testing.set(false);
        });
    };
    let id_del = id.clone();
    let on_delete = move |_| {
        if !delete_armed.get() {
            delete_armed.set(true);
            return;
        }
        delete_armed.set(false);
        let id = id_del.clone();
        leptos::task::spawn_local(async move {
            if let Err(error) = sync::post_agent_connection_delete(&id).await {
                delete_error.set(Some(error));
            }
        });
    };
    let name_head = name.clone();
    view! {
        <article class="slack-agent-card" data-connection=id.clone()>
            <div style="display: flex; gap: 10px; align-items: center;">
                <AgentLogo agent_id=agent_slug.clone() name=name_head size=32/>
                <div style="flex: 1; min-width: 0;">
                    <div style="display: flex; gap: 8px; align-items: center;">
                        <strong>{name.clone()}</strong>
                        <span class=status_pill_class(status)>{status.label()}</span>
                    </div>
                    <p class="slack-card-sub">{login_row}</p>
                    {move || account_row.clone().map(|row| view! {
                        <p class="slack-card-sub">{row}</p>
                    })}
                    <p class="slack-card-sub slack-card-model">{model_row}</p>
                </div>
            </div>
            {move || test_result.get().map(|(ok, detail)| view! {
                <p class=if ok { "slack-test-ok" } else { "slack-test-fail" }>
                    {if ok { "Connected · " } else { "Failed: " }}{detail}
                </p>
            })}
            {move || delete_error.get().map(|error| view! {
                <p class="slack-test-fail">{error}</p>
            })}
            <div style="display: flex; gap: 8px; margin-top: 10px; flex-wrap: wrap;">
                {move || match thread_href() {
                    Some(href) => view! { <A href=href attr:class="btn btn-primary slack-card-btn">"View thread"</A> }.into_any(),
                    None => view! { <span class="btn slack-card-btn" aria-disabled="true">"No thread yet"</span> }.into_any(),
                }}
                {match (status, provider.is_some() && !has_account) {
                    // Connected AND (unmapped, or the user has an
                    // account): nothing left to connect.
                    (AgentConnectionStatus::Connected, false)
                    | (AgentConnectionStatus::Working, false)
                    | (AgentConnectionStatus::Idle, false) => view! {
                        <button class="btn slack-card-btn" disabled=true>"Connected"</button>
                    }.into_any(),
                    // Not connected, or connected but the user
                    // still has no account for this provider:
                    // "Sambung" runs the test with their account.
                    _ => view! {
                        <button class="btn slack-card-btn" disabled=move || testing.get() on:click=on_test>
                            {move || if testing.get() { "Testing..." } else { "Connect" }}
                        </button>
                    }.into_any(),
                }}
                {is_custom.then(|| view! {
                    <button class="btn slack-card-btn" on:click=on_delete>
                        {move || if delete_armed.get() { "Delete for sure?" } else { "Delete" }}
                    </button>
                })}
            </div>
        </article>
    }
}

/// Approval-mode picker for one thread (DESIGN.md v23-v24):
/// radio Tanya dulu (default) / Bypass, with the olive warning
/// strip while Bypass is on. The picker lives on the Thread Diff
/// page; the shell and mobile drawer only mirror the mode.
/// The PATCH goes through the server, and a server refusal is
/// shown instead of flipping the radio. On success the picker
/// calls `on_saved` so the owner refetches the thread: `mode`
/// is a signal the owner derives from its own thread fetch,
/// and without the refetch the radio and the warning strip
/// would stay stale (found by the p21 verify run, 30 Nov 2026).
#[component]
pub fn ModePicker(
    #[prop(into)] thread_id: String,
    #[prop(into)] mode: Signal<ApprovalMode>,
    #[prop(into)] on_saved: Callback<()>,
) -> impl IntoView {
    let busy = RwSignal::new(false);
    let error: RwSignal<Option<String>> = RwSignal::new(None);
    let thread_id_name = thread_id.clone();
    // Callback is Copy, so both radios can share the setter;
    // a plain closure would move `thread_id` into the first.
    let set_mode = Callback::new(move |want: ApprovalMode| {
        if busy.get() || mode.get() == want {
            return;
        }
        busy.set(true);
        error.set(None);
        let id = thread_id.clone();
        let label = want.label().to_string();
        leptos::task::spawn_local(async move {
            let mode_str = if label == "Bypass" {
                "Bypass"
            } else {
                "AskFirst"
            };
            match sync::patch_thread_mode(&id, mode_str).await {
                Ok(_) => on_saved.run(()),
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    });
    let set_ask = move |_| set_mode.run(ApprovalMode::AskFirst);
    let set_bypass = move |_| set_mode.run(ApprovalMode::Bypass);
    view! {
        <div class="slack-mode-picker">
            <p class="slack-section-label">"APPROVAL MODE"</p>
            <label class="slack-radio">
                <input type="radio" name=format!("mode-{thread_id_name}") checked=move || mode.get() == ApprovalMode::AskFirst
                    disabled=move || busy.get() on:change=set_ask/>
                <span><strong>"Ask first"</strong><span class="slack-radio-sub">"Every action needs approval"</span></span>
            </label>
            <label class="slack-radio">
                <input type="radio" name=format!("mode-{thread_id_name}") checked=move || mode.get() == ApprovalMode::Bypass
                    disabled=move || busy.get() on:change=set_bypass/>
                <span><strong>"Bypass"</strong><span class="slack-radio-sub">"The agent runs without asking each time"</span></span>
            </label>
            <Show when=move || mode.get() == ApprovalMode::Bypass fallback=|| ()>
                <p class="slack-bypass-warning">"Bypass: the agent commits, pushes, and opens PRs without asking."</p>
            </Show>
            {move || error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
        </div>
    }
}

/// Olive WorkingBar (DESIGN.md v20): one working indicator, not
/// two. Shown only when the caller has something real to say.
#[component]
pub fn WorkingBar(#[prop(into)] text: String) -> impl IntoView {
    view! { <div class="slack-workingbar">{text}</div> }
}

/// One parsed file block of a unified diff: header + lines.
/// `kind`: `+` added, `-` removed, ` ` context, `@` hunk header.
fn parse_diff(text: &str) -> Vec<(String, Vec<(char, String)>)> {
    let mut files: Vec<(String, Vec<(char, String)>)> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let name = rest
                .split_whitespace()
                .last()
                .unwrap_or(rest)
                .strip_prefix("b/")
                .unwrap_or(rest)
                .to_string();
            files.push((name, Vec::new()));
            continue;
        }
        if line.starts_with("+++ ") {
            if let Some((_, lines)) = files.last_mut() {
                let _ = lines;
            }
            continue;
        }
        if line.starts_with("--- ") {
            continue;
        }
        let Some((_, lines)) = files.last_mut() else {
            continue;
        };
        let (kind, content) = match line.chars().next() {
            Some('+') => ('+', line[1..].to_string()),
            Some('-') => ('-', line[1..].to_string()),
            Some(' ') => (' ', line[1..].to_string()),
            Some('@') => ('@', line.to_string()),
            _ => (' ', line.to_string()),
        };
        lines.push((kind, content));
    }
    files
}

/// Diff view: one block per file, added / removed / context
/// lines in the v21 diff colours. `diff` is the raw unified
/// text from the server (never invented); `files` is the
/// cumulative `git status` list for the "Semua yang belum
/// commit" tab. Either may be empty, and the empty state says
/// so honestly.
#[component]
pub fn DiffView(
    #[prop(into, default = String::new())] diff: String,
    #[prop(into, default = Vec::new())] files: Vec<String>,
) -> impl IntoView {
    let blocks = RwSignal::new(parse_diff(&diff));
    let files = RwSignal::new(files);
    let has_diff = !blocks.get_untracked().is_empty();
    let has_files = !files.get_untracked().is_empty();
    view! {
        <div class="slack-diff">
            <Show when=move || has_diff fallback=|| ()>
                <For
                    each=move || blocks.get()
                    key=|(name, _)| name.clone()
                    children=move |(name, lines)| {
                        let lines = RwSignal::new(lines);
                        view! {
                            <div class="slack-diff-file">
                                <p class="slack-diff-filehead">{name}</p>
                                <For
                                    each=move || lines.get()
                                    key=|(_, content)| content.clone()
                                    children=move |(kind, content)| {
                                        let class = match kind {
                                            '+' => "slack-diff-add",
                                            '-' => "slack-diff-del",
                                            '@' => "slack-diff-hunk",
                                            _ => "slack-diff-ctx",
                                        };
                                        let sign = match kind {
                                            '+' => "+",
                                            '-' => "-",
                                            '@' => "",
                                            _ => " ",
                                        };
                                        view! { <p class=class><span class="slack-diff-sign">{sign}</span>{content}</p> }
                                    }
                                />
                            </div>
                        }
                    }
                />
            </Show>
            <Show when=move || has_files fallback=|| ()>
                <div class="slack-diff-file">
                    <p class="slack-diff-filehead">"Changed files (git status in the worktree)"</p>
                    <For
                        each=move || files.get()
                        key=|f| f.clone()
                        children=move |f| {
                            view! { <p class="slack-diff-ctx">{f}</p> }
                        }
                    />
                </div>
            </Show>
            <Show when=move || !has_diff && !has_files fallback=|| ()>
                <p class="muted">"No changes yet."</p>
            </Show>
        </div>
    }
}

/// Slack shell, 3 kolom (DESIGN.md v20-v24): kiri channel +
/// thread bersarang + Sambungan Agent + kartu pemilik; tengah
/// header channel + strip thread + pesan + kartu agent + bar
/// Handoff + kartu diff ringkas + WorkingBar + chip + composer;
/// kanan anggota + agent tersambung + belum login + cerminan mode.
/// Satu shell untuk `/` (Slack, layar default) dan `/majelis`
/// (varian Majelis: panel Ringkasan Tugas di tengah, tanpa strip
/// thread). Mobile: kolom kiri jadi drawer, kolom kanan jadi
/// sheet dari bawah, keduanya dibuka dari bar tombol di atas.
///
/// Semua yang ditampilkan berasal dari store snapshot (proyek,
/// room, pesan, thread, koneksi) atau dari endpoint Phase 21
/// (buat thread, handoff, Setujui/Tolak). Tidak ada pesan,
/// thread, atau status karangan: ruang kosong menampilkan
/// keadaan kosong yang jujur.
#[component]
pub fn SlackShell(#[prop(default = false)] majelis: bool) -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let session_user = use_context::<SessionUser>()
        .map(|u| u.0)
        .unwrap_or_else(|| RwSignal::new(String::new()));
    // Same session identity as the main shell, never hardcoded.
    let identity = move || store.with(|s| session_identity(s, &session_user.get()));
    // Phase 32: ticking clock for relative message ages (see
    // `NowMs` in `app.rs`).
    let now = use_context::<NowMs>()
        .map(|n| n.0)
        .unwrap_or_else(|| RwSignal::new(js_sys::Date::now() as i64));
    let navigate = use_navigate();
    let room_id: RwSignal<Option<String>> = RwSignal::new(None);
    let thread_id: RwSignal<Option<String>> = RwSignal::new(None);
    let picker_agent = RwSignal::new("claude-code".to_string());
    let draft = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    let drawer_open = RwSignal::new(false);
    let sheet_open = RwSignal::new(false);
    let thread_error: RwSignal<Option<String>> = RwSignal::new(None);
    let handoff_error: RwSignal<Option<String>> = RwSignal::new(None);
    let decide_error: RwSignal<Option<String>> = RwSignal::new(None);

    // Default room: the first room of the first project, once
    // the async state load has filled the store. Reactive, not
    // once-on-mount (same pattern as ChannelPage).
    Effect::new(move |_| {
        if room_id.get().is_some() {
            return;
        }
        if let Some(first) = store.with(|s| {
            s.projects()
                .into_iter()
                .next()
                .and_then(|p| s.rooms_for_project(&p.id).into_iter().next())
        }) {
            room_id.set(Some(first.id));
        }
    });
    // Default thread: the first thread of the selected room.
    Effect::new(move |_| {
        let Some(rid) = room_id.get() else { return };
        if thread_id.get().is_some() {
            return;
        }
        if let Some(first) = store.with(|s| s.threads_for_room(&rid).into_iter().next()) {
            thread_id.set(Some(first.id.clone()));
            picker_agent.set(first.agent_id.slug());
        }
    });

    let project = move || store.with(|s| s.projects().into_iter().next());
    let rooms = move || {
        let Some(p) = project() else {
            return Vec::new();
        };
        let q = filter.get().to_lowercase();
        store
            .with(|s| s.rooms_for_project(&p.id))
            .into_iter()
            .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q))
            .collect::<Vec<_>>()
    };
    let room = move || {
        let rid = room_id.get()?;
        store.with(|s| s.rooms().into_iter().find(|r| r.id == rid))
    };
    let threads = move || {
        let Some(rid) = room_id.get() else {
            return Vec::new();
        };
        store.with(|s| s.threads_for_room(&rid))
    };
    let thread = move || {
        let tid = thread_id.get()?;
        store.with(|s| s.agent_thread(&tid))
    };
    let turns = move || {
        let Some(t) = thread() else { return Vec::new() };
        store.with(|s| s.thread_turns(&t.id))
    };
    let latest_turn = move || turns().into_iter().last();
    let connections = move || store.with(|s| s.agent_connections());
    let connected = move || {
        connections()
            .into_iter()
            .filter(|c| {
                matches!(
                    c.status,
                    AgentConnectionStatus::Connected
                        | AgentConnectionStatus::Working
                        | AgentConnectionStatus::Idle
                )
            })
            .collect::<Vec<_>>()
    };
    let not_logged_in = move || {
        connections()
            .into_iter()
            .filter(|c| {
                matches!(
                    c.status,
                    AgentConnectionStatus::NotLoggedIn | AgentConnectionStatus::Unknown
                )
            })
            .collect::<Vec<_>>()
    };
    let messages = move || {
        let Some(rid) = room_id.get() else {
            return Vec::new();
        };
        store.with(|s| s.messages_for_room(&rid))
    };
    let working = move || {
        let Some(rid) = room_id.get() else {
            return None;
        };
        store
            .with(|s| s.progress_for_room(&rid))
            .into_iter()
            .find(|c| c.state == paws_core::ProgressState::Running)
            .map(|c| format!("Status: {} is working on: {}", c.agent, c.title))
    };
    let summary = move || {
        let Some(p) = project() else {
            return (0, 0, None);
        };
        let tasks = store.with(|s| s.tasks_for_project(&p.id));
        let doing = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::InProgress)
            .count();
        let done = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .count();
        let first = tasks
            .into_iter()
            .find(|t| t.status == TaskStatus::InProgress)
            .map(|t| t.title);
        (doing, done, first)
    };

    let create_thread = Callback::new(move |_| {
        let (Some(p), Some(rid)) = (project(), room_id.get()) else {
            thread_error.set(Some("Create a project and a room first.".to_string()));
            return;
        };
        thread_error.set(None);
        let agent = picker_agent.get();
        leptos::task::spawn_local(async move {
            match sync::post_thread(&rid, &p.id, &agent, "New thread").await {
                Ok(value) => {
                    if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
                        thread_id.set(Some(id.to_string()));
                    }
                    if let Some(err) = value.get("worktree_error").and_then(|v| v.as_str()) {
                        thread_error.set(Some(err.to_string()));
                    }
                }
                Err(err) => thread_error.set(Some(err)),
            }
        });
    });
    let do_handoff = Callback::new(move |_| {
        let Some(t) = thread() else { return };
        let want = picker_agent.get();
        if want == t.agent_id.slug() {
            return;
        }
        handoff_error.set(None);
        let id = t.id.clone();
        leptos::task::spawn_local(async move {
            if let Err(err) = sync::post_thread_handoff(&id, &want).await {
                handoff_error.set(Some(err));
            }
        });
    });
    let decide = Callback::new(move |approved: bool| {
        let Some(turn) = latest_turn() else { return };
        let tid = turn.thread_id.clone();
        let n = turn.n;
        decide_error.set(None);
        leptos::task::spawn_local(async move {
            if let Err(err) = sync::post_turn_decision(&tid, n, approved).await {
                decide_error.set(Some(err));
            }
        });
    });
    let decide_approve = move |_| decide.run(true);
    let decide_reject = move |_| decide.run(false);
    // Callback is Copy: the composer submit and the chip
    // handlers share it without moving it.
    let send = Callback::new(move |_| {
        let text = draft.get().trim().to_string();
        let Some(rid) = room_id.get() else { return };
        if text.is_empty() {
            return;
        }
        let (sender, _, _) = identity();
        store.update(|s| {
            s.add_message(&rid, &sender, &text, None);
        });
        draft.set(String::new());
    });
    let send_submit = send;
    let chip_mention = move |_| {
        draft.update(|d| {
            if !d.is_empty() {
                d.push(' ');
            }
            d.push('@');
        });
    };
    let chip_progress = {
        let store = store;
        move |_| {
            let agent = store
                .with(|s| s.agent_connections())
                .into_iter()
                .find(|c| c.agent_id.slug() == picker_agent.get())
                .map(|c| c.name)
                .unwrap_or_else(|| "Agent".to_string());
            draft.set(format!("@{agent} How is progress?"));
        }
    };
    // Callback (Copy): the closure moves `navigate`, so a plain
    // closure would make the room closure FnOnce.
    let chip_task = {
        let navigate = navigate.clone();
        Callback::new(move |_| {
            if let Some(p) = project() {
                navigate(&format!("/project/{}/board", p.id), Default::default());
            }
        })
    };

    view! {
        <div class="slack-shell" data-shell="slack">
            <div class="slack-mobile-bar">
                <button class="btn slack-mobile-btn" on:click=move |_| drawer_open.set(true)>
                    <Icon name="menu" size=16/><span>"Channel"</span>
                </button>
                <button class="btn slack-mobile-btn" on:click=move |_| sheet_open.set(true)>
                    <Icon name="users" size=16/><span>"Members"</span>
                </button>
            </div>
            <div class="slack-backdrop" class:visible=move || drawer_open.get() || sheet_open.get()
                on:click=move |_| { drawer_open.set(false); sheet_open.set(false); }/>
            <aside class="slack-col slack-left" class:open=move || drawer_open.get()>
                <div class="slack-brand">
                    <img src="/assets/paws-logo-c-512.png" alt="" width=28 height=28/>
                    <strong>"Paws"</strong>
                    <button class="slack-close" aria-label="Close menu" on:click=move |_| drawer_open.set(false)>
                        <Icon name="x" size=16/>
                    </button>
                </div>
                <div class="slack-search">
                    <Icon name="search" size=14/>
                    <input type="search" placeholder="Search channels..." aria-label="Search channels" prop:value=move || filter.get()
                        on:input=move |ev| filter.set(event_target_value(&ev))/>
                </div>
                {move || match project() {
                    Some(_p) => view! {
                        <div>
                            <p class="slack-section-label">"CHANNELS · " {rooms().len()}</p>
                            <For each=rooms key=|r| r.id.clone()
                                children=move |r| {
                                    let rid = r.id.clone();
                                    let name = r.name.clone();
                                    let active = room_id.get().as_deref() == Some(rid.as_str());
                                    view! {
                                        <button class="slack-channel" class:active=active
                                            on:click=move |_| { room_id.set(Some(rid.clone())); thread_id.set(None); drawer_open.set(false); }>
                                            "# " {name}
                                        </button>
                                    }
                                }
                            />
                            <Show when=move || rooms().is_empty() fallback=|| ()>
                                <p class="slack-note">"No channels match that search."</p>
                            </Show>
                            <p class="slack-section-label">"THREADS · " {threads().len()}</p>
                            <For each=threads key=|t| t.id.clone()
                                children=move |t| {
                                    let tid = t.id.clone();
                                    let title = t.title.clone();
                                    let branch = t.branch.clone();
                                    let active = thread_id.get().as_deref() == Some(tid.as_str());
                                    view! {
                                        <button class="slack-thread" class:active=active
                                            on:click=move |_| { thread_id.set(Some(tid.clone())); drawer_open.set(false); }>
                                            <span>{title}</span>
                                            <span class="slack-branch">{branch}</span>
                                        </button>
                                    }
                                }
                            />
                            <Show when=move || threads().is_empty() fallback=|| ()>
                                <p class="slack-note">"No threads in this channel yet."</p>
                            </Show>
                            <button class="slack-add" on:click=move |_| create_thread.run(())>"+ New thread"</button>
                            {move || thread_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                            // Agent connections live in the right
                            // column with their status labels. The
                            // left column only links to connecting
                            // one, so the same list never shows
                            // twice on one screen.
                            <A href="/agents/connections/new" attr:class="slack-add">"Connect agent"</A>
                            <div class="slack-owner">
                                {move || {
                                    let (name, _, member_id) = identity();
                                    let presence = MEMBERS
                                        .iter()
                                        .find(|m| m.id == member_id)
                                        .map(|m| m.presence.label())
                                        .unwrap_or("Offline");
                                    view! {
                                        <MemberAvatar id=member_id name=name.clone() size=28/>
                                        <span><strong>{name}</strong><span class="slack-owner-sub">{format!("Owner · {presence}")}</span></span>
                                    }
                                }}
                                <A href="/settings" attr:class="slack-owner-gear" attr:aria-label="Settings"><Icon name="settings" size=16/></A>
                            </div>
                        </div>
                    }.into_any(),
                    None => view! {
                        <div>
                            <p class="slack-note">"No project yet. Create the first one from the Dashboard."</p>
                            <A href="/dashboard" attr:class="btn btn-primary">"Open Dashboard"</A>
                        </div>
                    }.into_any(),
                }}
            </aside>

            <section class="slack-col slack-center">
                {move || match room() {
                    Some(r) => {
                        let name = r.name.clone();
                        let thread_count = threads().len();
                        let worktrees = threads().iter().filter(|t| t.worktree_path.is_some()).count();
                        view! {
                            <div class="slack-center-inner">
                                <header class="slack-header">
                                    <h2>"# " {name}</h2>
                                    <span class="slack-header-meta">
                                        {format!("{} members · {thread_count} active threads · {worktrees} worktrees", MEMBERS.len())}
                                    </span>
                                    
                                </header>
                                {if majelis {
                                    let (doing, done, first) = summary();
                                    view! {
                                        <div class="slack-summary">
                                            <div style="display: flex; gap: 8px; align-items: center;">
                                                <strong>"Task summary"</strong>
                                                <span class="slack-header-meta">{format!("{doing} in progress · {done} done")}</span>
                                            </div>
                                            {first.map(|title| view! {
                                                <div class="slack-task-row">
                                                    <span>{title}</span>
                                                    <span class="slack-pill slack-pill-amber">"In progress"</span>
                                                </div>
                                            })}
                                        </div>
                                    }.into_any()
                                } else {
                                    view! {
                                        <div>
                                            {move || thread().map(|t| {
                                                let title = t.title.clone();
                                                let branch = t.branch.clone();
                                                let turn_count = t.turn_count;
                                                let max_turns = t.max_turns;
                                                let running_turn = t.running_turn;
                                                let diff_href = format!("/threads/{}/diff", t.id);
                                                view! {
                                                    <div class="slack-thread-strip">
                                                        <div style="flex: 1; min-width: 0;">
                                                            <strong>{title}</strong>
                                                            <span class="slack-branch">{branch}</span>
                                                        </div>
                                                        <select class="slack-select" aria-label="Thread agent"
                                                            prop:value=move || picker_agent.get()
                                                            on:change=move |ev| picker_agent.set(event_target_value(&ev))>
                                                            <For each=move || connections() key=|c| c.id.clone()
                                                                children=move |c| {
                                                                    let v = c.agent_id.slug();
                                                                    let label = format!("{} · Model: {}", c.name, c.default_model.clone().unwrap_or_else(|| "default".to_string()));
                                                                    view! { <option value=v>{label}</option> }
                                                                }
                                                            />
                                                        </select>
                                                        <span class="slack-header-meta">{format!("Turn {turn_count} of {max_turns}")}</span>
                                                        {running_turn.map(|n| view! { <span class="slack-pill slack-pill-agent">{format!("Turn {n} running")}</span> })}
                                                        <button class="btn" on:click=move |_| do_handoff.run(())>"Switch agent"</button>
                                                        <A href=diff_href attr:class="btn">"View diff"</A>
                                                    </div>
                                                }
                                            })}
                                            {move || handoff_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                                        </div>
                                    }.into_any()
                                }}
                                <div class="slack-messages">
                                    <For each=messages key=|m| m.id.clone()
                                        children=move |msg| {
                                            let sender = msg.sender.clone();
                                            let color = msg.sender_color.clone();
                                            let is_agent = msg.is_agent;
                                            let msg_created_at = msg.created_at;
                                            let logo = connections().into_iter().find(|c| c.name == sender).map(|c| c.agent_id.slug());
                                            view! {
                                                <article class="slack-message">
                                                    <div class="slack-message-head">
                                                        {match sender.as_str() {
                                                            "Arya" => view! { <MemberAvatar id="arya" name="Arya" size=32/> }.into_any(),
                                                            "mus" => view! { <MemberAvatar id="mus" name="mus" size=32/> }.into_any(),
                                                            "Meow" => view! { <MemberAvatar id="meow" name="Meow" size=32/> }.into_any(),
                                                            _ => match logo {
                                                                Some(slug) => view! { <AgentLogo agent_id=slug name=sender.clone() size=32/> }.into_any(),
                                                                None => view! { <Avatar name=sender.clone() color=color.clone() size=32/> }.into_any(),
                                                            },
                                                        }}
                                                        <strong style=format!("color: {color}")>{sender}</strong>
                                                        {is_agent.then(|| view! { <span class="slack-pill slack-pill-agent">"AGENT"</span> })}
                                                        <span class="slack-header-meta">{move || paws_core::format_relative_time(msg_created_at, now.get())}</span>
                                                    </div>
                                                    <div class="slack-message-text" inner_html=render_message_markdown(&msg.text)></div>
                                                </article>
                                            }
                                        }
                                    />
                                    <Show when=move || messages().is_empty() fallback=|| ()>
                                        <p class="slack-note">"No messages in this channel yet. Say hello to the agent below."</p>
                                    </Show>
                                    {move || thread().and_then(|t| {
                                        let agent = connections().into_iter().find(|c| c.agent_id == t.agent_id)?;
                                        let status = agent.status;
                                        let model = agent.default_model.clone().unwrap_or_else(|| "default".to_string());
                                        let name = agent.name.clone();
                                        Some(view! {
                                            <div class="slack-agent-strip">
                                                <AgentLogo agent_id=t.agent_id.slug() name=name.clone() size=32/>
                                                <div style="flex: 1; min-width: 0;">
                                                    <strong>{name}</strong>
                                                    <span class=status_pill_class(status)>{status.label()}</span>
                                                    <p class="slack-card-sub">{format!("Model: {model} · branch {}", t.branch)}</p>
                                                </div>
                                            </div>
                                        })
                                    })}
                                    {move || latest_turn().and_then(|turn| {
                                        let handoffs = thread().map(|t| t.handoffs.clone()).unwrap_or_default();
                                        let handoff = handoffs.into_iter().last();
                                        let turn_n = turn.n;
                                        let files = turn.files_changed;
                                        let added = turn.added;
                                        let removed = turn.removed;
                                        let pending = turn.status == TurnStatus::PendingReview;
                                        let diff_href = format!("/threads/{}/diff", turn.thread_id);
                                        Some(view! {
                                            <div>
                                                {handoff.map(|h| view! {
                                                    <div class="slack-handoff">
                                                        {format!("Turn {} · {} → {}", h.at_turn, h.from_agent.display_name(), h.to_agent.display_name())}
                                                    </div>
                                                })}
                                                <div class="slack-diff-mini">
                                                    <div style="flex: 1; min-width: 0;">
                                                        <strong>{format!("Diff turn {turn_n}")}</strong>
                                                        <span class="slack-header-meta">{format!("{files} files · +{added} -{removed} · {}", turn.status.label())}</span>
                                                    </div>
                                                    <button class="btn btn-primary" disabled=!pending on:click=decide_approve>"Approve"</button>
                                                    <button class="btn" disabled=!pending on:click=decide_reject>"Reject"</button>
                                                    <A href=diff_href attr:class="btn">"View diff"</A>
                                                </div>
                                                {move || decide_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                                            </div>
                                        })
                                    })}
                                    {move || working().map(|text| view! { <WorkingBar text=text/> })}
                                    {move || {
                                        let pending = latest_turn().map(|t| t.status == TurnStatus::PendingReview).unwrap_or(false);
                                        pending.then(|| view! {
                                            <p class="slack-note">"The last turn is waiting for approval on the diff card above."</p>
                                        })
                                    }}
                                </div>
                                <div class="slack-chips">
                                    <button class="slack-chip" on:click=chip_mention><Icon name="at-sign" size=14/><span>"@ Agent"</span></button>
                                    <button class="slack-chip" on:click=chip_progress><Icon name="activity" size=14/><span>"Ask progress"</span></button>
                                    <button class="slack-chip" on:click=move |_| chip_task.run(())><Icon name="check-square" size=14/><span>"Create task"</span></button>
                                </div>
                                <form class="slack-composer" on:submit=move |ev| { ev.prevent_default(); send_submit.run(()); }>
                                    <input class="slack-composer-input" type="text" placeholder="Type a message..." aria-label="Message"
                                        prop:value=move || draft.get()
                                        on:input=move |ev| draft.set(event_target_value(&ev))/>
                                    <button class="slack-send" type="submit" aria-label="Send"><Icon name="send" size=16/></button>
                                </form>
                                <p class="slack-hint">"Enter to send · @ to mention members and agents"</p>
                            </div>
                        }.into_any()
                    }
                    None => view! {
                        <div>
                            <p class="slack-note">"Pick a channel, or create a project first."</p>
                            <A href="/dashboard" attr:class="btn btn-primary">"Open Dashboard"</A>
                        </div>
                    }.into_any()
                }}
            </section>

            <aside class="slack-col slack-right" class:open=move || sheet_open.get()>
                <div class="slack-brand">
                    <strong>"Members"</strong>
                    <button class="slack-close" aria-label="Close members" on:click=move |_| sheet_open.set(false)>
                        <Icon name="x" size=16/>
                    </button>
                </div>
                <p class="slack-section-label">"MEMBERS · " {MEMBERS.len()}</p>
                <For each=move || MEMBERS.to_vec() key=|m| m.id
                    children=move |member| {
                        view! {
                            <div class="slack-member-row">
                                <MemberAvatar id=member.id name=member.name size=26/>
                                <span>{member.name}</span>
                                <span class="slack-header-meta">{member.presence.label()}</span>
                            </div>
                        }
                    }
                />
                <p class="slack-section-label">"CONNECTED AGENTS · " {connected().len()}</p>
                <For each=connected key=|c| c.id.clone()
                    children=move |c| {
                        view! {
                            <div class="slack-member-row">
                                <AgentLogo agent_id=c.agent_id.slug() name=c.name.clone() size=26/>
                                <span>{c.name}</span>
                                <span class="slack-header-meta">{c.default_model.clone().unwrap_or_else(|| "default".to_string())}</span>
                            </div>
                        }
                    }
                />
                <Show when=move || connected().is_empty() fallback=|| ()>
                    <p class="slack-note">"No connected agents yet."</p>
                </Show>
                <p class="slack-section-label">"NOT LOGGED IN · " {not_logged_in().len()}</p>
                <For each=not_logged_in key=|c| c.id.clone()
                    children=move |c| {
                        view! {
                            <div class="slack-member-row">
                                <AgentLogo agent_id=c.agent_id.slug() name=c.name.clone() size=26/>
                                <span>{c.name}</span>
                                <span class="slack-header-meta">"Not logged in"</span>
                            </div>
                        }
                    }
                />
                {move || thread().map(|t| {
                    let mode = t.approval_mode;
                    let diff_href = format!("/threads/{}/diff", t.id);
                    view! {
                        <div>
                            <p class="slack-section-label">"APPROVAL MODE"</p>
                            <p><span class="slack-pill slack-pill-default">{format!("Active mode: {}", mode.label())}</span></p>
                            <p class="slack-note">"Set the mode in Thread Diff."</p>
                            <A href=diff_href attr:class="btn">"Open Thread Diff"</A>
                        </div>
                    }
                })}
                <A href="/settings" attr:class="btn">"Edit group members"</A>
                <A href="/agents/connections/new" attr:class="btn btn-primary">"+ Connect agent"</A>
            </aside>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{
        agent_pose, assignee_is_session, current_owner, is_active, member_pose, nav_active,
        page_title, project_id_from_path, session_identity, trap_wrap_target, TrapAction,
    };
    use paws_core::MemoryStore;

    #[test]
    fn project_id_from_path_reads_project_routes_only() {
        assert_eq!(
            project_id_from_path("/project/paws-rewrite/board").as_deref(),
            Some("paws-rewrite")
        );
        assert_eq!(
            project_id_from_path("/project/paws-rewrite").as_deref(),
            Some("paws-rewrite")
        );
        assert_eq!(project_id_from_path("/projects"), None);
        assert_eq!(project_id_from_path("/project/"), None);
        assert_eq!(project_id_from_path("/dashboard"), None);
        assert_eq!(project_id_from_path("/"), None);
    }

    #[test]
    fn nav_active_maps_routes_to_the_eleven_items() {
        assert!(nav_active("/dashboard", "home"));
        assert!(nav_active("/", "home"));
        assert!(nav_active("/majelis", "home"));
        assert!(nav_active("/projects", "projects"));
        assert!(nav_active("/project/abc", "projects"));
        assert!(nav_active("/project/abc/room/room-1", "projects"));
        assert!(!nav_active("/project/abc/board", "projects"));
        assert!(nav_active("/project/abc/board", "board"));
        assert!(nav_active("/board", "board"));
        assert!(nav_active("/list", "list"));
        assert!(nav_active("/archived-projects", "archived"));
        assert!(nav_active("/documents", "documents"));
        assert!(nav_active("/project/abc/notes", "documents"));
        assert!(nav_active("/repository", "repository"));
        assert!(nav_active("/agents", "agents"));
        assert!(nav_active("/channel/mus", "agents"));
        assert!(nav_active("/tasks", "tasks"));
        assert!(nav_active("/approvals", "tasks"));
        assert!(nav_active("/notifications", "notifications"));
        assert!(nav_active("/settings", "settings"));
        assert!(!nav_active("/dashboard", "tasks"));
        assert!(!nav_active("/dashboard", "unknown-item"));
    }

    #[test]
    fn assignee_is_session_never_matches_empty_username_or_assignee() {
        let store = MemoryStore::new();
        assert!(!assignee_is_session(&store, "", ""));
        assert!(!assignee_is_session(&store, "", "Arya"));
        assert!(!assignee_is_session(&store, "arya", ""));
        assert!(!assignee_is_session(&store, "  ", ""));
        assert!(assignee_is_session(&store, "arya", "Arya"));
        assert!(assignee_is_session(&store, "arya", "ARYA"));
        assert!(!assignee_is_session(&store, "arya", "mus"));
    }

    #[test]
    fn session_identity_uses_member_then_username_then_placeholder() {
        let store = MemoryStore::new();
        assert_eq!(
            session_identity(&store, "arya"),
            ("Arya".to_string(), "@arya".to_string(), "arya".to_string())
        );
        assert_eq!(
            session_identity(&store, "someone"),
            ("someone".to_string(), "@someone".to_string(), String::new())
        );
        assert_eq!(
            session_identity(&store, ""),
            ("Paws user".to_string(), String::new(), String::new())
        );
    }

    #[test]
    fn is_active_matches_exact_and_child_paths_only() {
        assert!(is_active("/", "/"));
        assert!(!is_active("/dashboard", "/"));
        assert!(is_active("/tasks", "/tasks"));
        assert!(is_active("/tasks/123", "/tasks"));
        assert!(!is_active("/tasks-archive", "/tasks"));
    }

    #[test]
    fn poses_fall_back_for_unknown_ids() {
        assert_eq!(agent_pose("code-agent"), "blob-green");
        assert_eq!(agent_pose("unknown"), "blob-teal");
        assert_eq!(member_pose("mus"), "waving");
        assert_eq!(member_pose("unknown"), "hero");
    }

    #[test]
    fn current_owner_gives_aria_current_to_exactly_one_surface() {
        assert_eq!(current_owner(false, true), "sidebar");
        assert_eq!(current_owner(false, false), "sidebar");
        assert_eq!(current_owner(true, true), "bottom");
        assert_eq!(current_owner(true, false), "sidebar");
    }

    #[test]
    fn page_title_names_each_shell_route() {
        assert_eq!(page_title("/dashboard").0, "Dashboard");
        assert_eq!(page_title("/projects").0, "Projects");
        assert_eq!(page_title("/archived-projects").0, "Archived projects");
        assert_eq!(page_title("/project/abc/board").0, "Board");
        assert_eq!(page_title("/list").0, "List");
        assert_eq!(page_title("/documents").0, "Documents");
        assert_eq!(page_title("/repository").0, "Repository");
        assert_eq!(page_title("/agents").0, "Agents");
        assert_eq!(page_title("/agents/connections").0, "Connections");
        assert_eq!(page_title("/agents/connections/new").0, "Connections");
        assert_eq!(page_title("/tasks").0, "Tasks");
        assert_eq!(page_title("/notifications").0, "Notifications");
        assert_eq!(page_title("/settings").0, "Settings");
        assert_eq!(page_title("/project/abc").0, "Project");
        assert_eq!(page_title("/unknown").0, "Paws");
    }

    #[test]
    fn trap_wrap_target_enters_from_the_pressed_side() {
        // Focus outside the list (on the container): Tab enters at
        // the first element, Shift+Tab at the last.
        assert_eq!(trap_wrap_target(None, 4, false), TrapAction::Focus(0));
        assert_eq!(trap_wrap_target(None, 4, true), TrapAction::Focus(3));
        // Wrap points at both ends.
        assert_eq!(trap_wrap_target(Some(0), 4, true), TrapAction::Focus(3));
        assert_eq!(trap_wrap_target(Some(3), 4, false), TrapAction::Focus(0));
        // Inside the list native order stays.
        assert_eq!(trap_wrap_target(Some(1), 4, false), TrapAction::Native);
        assert_eq!(trap_wrap_target(Some(1), 4, true), TrapAction::Native);
    }

    #[test]
    fn trap_wrap_target_empty_stays_in_container() {
        // No focusable element: Tab and Shift+Tab are both
        // intercepted, focus stays on the container.
        assert_eq!(
            trap_wrap_target(None, 0, false),
            TrapAction::StayInContainer
        );
        assert_eq!(
            trap_wrap_target(None, 0, true),
            TrapAction::StayInContainer
        );
    }
}
