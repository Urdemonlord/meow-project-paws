use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;
use paws_core::{MemoryStore, Snapshot, SNAPSHOT_VERSION};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{EventSource, MessageEvent};

use crate::auth::{AuthState, LoginPage, SetupPage};
use crate::components::{Sidebar, Topbar};
use crate::pages::*;
use crate::palette::CommandPalette;
use crate::sync;
use crate::theme::{paws_mode_initial, sync_theme_mode, ThemeModeSync, PAWS_THEME};
use singlestage::ThemeProvider;

/// Context newtypes. Leptos contexts are keyed by type, so two
/// `RwSignal<bool>` contexts would collide: `CommandPalette` would
/// read `sse_connected` as its open flag (and open itself the
/// moment SSE connects). Each boolean signal gets its own type.
#[derive(Clone, Copy)]
pub struct PaletteOpen(pub RwSignal<bool>);

#[derive(Clone, Copy)]
pub struct SseConnected(pub RwSignal<bool>);

/// Phase 22: the latest streamed progress of a running agent
/// turn, as `(thread_id, text)`. The SSE handler writes it;
/// the Thread Diff page reads it and shows the agent's live
/// text while a turn runs. Empty thread id means no turn is
/// streaming in this tab. The store is never patched from
/// here: the text is display-only, the turn itself arrives
/// through the state re-fetch on `diff.ready`.
#[derive(Clone, Copy)]
pub struct TurnProgress(pub RwSignal<(String, String)>);

/// Phase 32: wall-clock "now" (epoch ms) shared by every page
/// that renders a message or comment age. One 30-second interval
/// at the app shell re-renders the relative labels ("baru saja"
/// ages to "1 mnt lalu") without waiting for an SSE event or a
/// reload. Pages read it with `use_context::<NowMs>()` and fall
/// back to a one-off `Date::now()` read when the context is
/// absent, so the label still renders, it just does not age.
#[derive(Clone, Copy)]
pub struct NowMs(pub RwSignal<i64>);

/// The logged-in username from `GET /api/me`. Empty until the
/// boot check answers. Shell identity (sidebar, topbar,
/// Dashboard greeting, My Focus, Tasks badge) reads this, never
/// a hardcoded name.
#[derive(Clone, Copy)]
pub struct SessionUser(pub RwSignal<String>);

///
/// The workspace store lives here as `RwSignal<MemoryStore>` context,
/// so every page reads and mutates the same store (see
/// `STORE_CONTRACT.md`). Phase 05: the store is no longer
/// in-memory-only. On boot the app loads the workspace snapshot
/// from the server (`GET /api/state`); every store change pushes
/// the whole snapshot back (`POST /api/state`); an SSE subscription
/// (`/api/events`) re-fetches on any event, so the notifications
/// bell and the activity views update without a reload. Until the
/// first load finishes, nothing is pushed: pushing the seed would
/// overwrite the server's saved workspace.
///
/// Auth gates the whole shell: while no founder password exists
/// the setup page shows; while logged out the login page shows.
/// Both are full pages, no shell. `/login` and `/setup` also exist
/// as routes inside the shell for direct navigation.

/// Set a debug property on `window` (used by the Playwright
/// sandbox checks to observe SSE delivery; harmless in production).
fn set_window_prop(name: &str, value: &str) {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(&window, &JsValue::from_str(name), &JsValue::from_str(value));
    }
}

/// Re-fetch `/api/state` and replace the store, but only when the
/// server snapshot actually differs from the last synced one.
/// Returns `true` when the store was replaced.
///
/// Phase 14.1: when the server snapshot carries a newer
/// `snapshot_version` than this build knows, the tab is stale:
/// it sets `stale_version` (the wajib-reload banner) instead of
/// silently running on an old shape. The banner also fires on a
/// 409 push (see the push effect below).
async fn refetch_state(
    store: RwSignal<MemoryStore>,
    last_synced: RwSignal<String>,
    stale_version: RwSignal<bool>,
) -> bool {
    let Ok(json) = sync::fetch_state_json().await else {
        return false;
    };
    if json == last_synced.get_untracked() {
        return false;
    }
    let Ok(snap) = serde_json::from_str::<Snapshot>(&json) else {
        return false;
    };
    if snap.snapshot_version > SNAPSHOT_VERSION {
        stale_version.set(true);
        set_window_prop("__paws_stale_snapshot", "1");
    }
    last_synced.set(json);
    store.update(|s| *s = MemoryStore::from_snapshot(snap));
    true
}

/// Subscribe to `/api/events`. On any event, re-fetch the state:
/// the event names the kind (task, message, approval, notification,
/// delegation), the re-fetch carries the data. `on_open` flips the
/// Live indicator in the topbar. Phase 22: turn progress events
/// also write the latest chunk into `turn_progress` so the Diff
/// page can show live agent text without waiting for the turn
/// to finish.
fn start_sse(
    store: RwSignal<MemoryStore>,
    last_synced: RwSignal<String>,
    sse_connected: RwSignal<bool>,
    stale_version: RwSignal<bool>,
    turn_progress: RwSignal<(String, String)>,
) {
    let Ok(source) = EventSource::new("/api/events") else {
        return;
    };
    let on_message = Closure::wrap(Box::new(move |ev: MessageEvent| {
        if let Some(data) = ev.data().as_string() {
            set_window_prop("__paws_sse_last", &data);
            // Phase 22: turn progress is display-only text on
            // the event itself (the store has no per-chunk
            // field); parse kind/id/title out of the event
            // JSON and keep the latest chunk per thread.
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&data) {
                let kind = value.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let id = value.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let title = value.get("title").and_then(|v| v.as_str()).unwrap_or("");
                match kind {
                    "turn.progress" => {
                        turn_progress.set((id.to_string(), title.to_string()));
                        set_window_prop("__paws_turn_progress", &data);
                    }
                    "turn.started" => {
                        turn_progress.set((id.to_string(), "Agent mulai bekerja...".to_string()));
                    }
                    "turn.failed" => {
                        turn_progress.set((
                            id.to_string(),
                            "Agent gagal atau kehabisan waktu.".to_string(),
                        ));
                    }
                    "diff.ready" => {
                        // The turn landed: stop showing its
                        // streamed text in this tab.
                        if turn_progress.get_untracked().0 == id {
                            turn_progress.set((String::new(), String::new()));
                        }
                    }
                    _ => {}
                }
            }
            leptos::task::spawn_local(async move {
                refetch_state(store, last_synced, stale_version).await;
            });
        }
    }) as Box<dyn FnMut(MessageEvent)>);
    // The server sends NAMED events (`event: task.created`, ...).
    // `onmessage` only fires for unnamed events, so the named kinds
    // must be registered explicitly, otherwise the client never
    // hears a mutation even though the stream is open (found
    // 21 Nov 2026: server log showed "broadcast to 1 receivers"
    // while `__paws_sse_last` stayed empty).
    const KINDS: [&str; 32] = [
        "task.created",
        "task.moved",
        "task.updated",
        "message.sent",
        "approval.decided",
        "notification.created",
        "delegation.created",
        "mail.received",
        "social.scheduled",
        "social.status",
        "zapsend.sent",
        "zapsend.received",
        "progress.updated",
        "queue.updated",
        "handoff.updated",
        "policy.audit",
        // Phase 20: the Policy form posts to the server, which
        // broadcasts `policy.updated`; without this entry the
        // named event never fires `onmessage` and the rule list
        // stays stale until a reload (found by p20 verify).
        "policy.updated",
        "telegram.received",
        "state.changed",
        "runner.claimed",
        "runner.progress",
        "runner.reported",
        "chat.intent",
        // Phase 16: A2A server (inbound) and client (outbound)
        // task changes. Registered generically from this list,
        // like every kind above: each only triggers a state
        // re-fetch, the payload is never applied directly.
        "a2a.task",
        "a2a.remote",
        // Phase 21: agent connections, threads, diffs, modes.
        "agent.connected",
        "thread.updated",
        "diff.ready",
        "approval.mode",
        // Phase 22: a turn's live progress (started, streamed
        // chunks, failed). `diff.ready` above already fires
        // when the turn is recorded.
        "turn.started",
        "turn.progress",
        "turn.failed",
    ];
    for kind in KINDS {
        let _ = source.add_event_listener_with_callback(kind, on_message.as_ref().unchecked_ref());
    }
    source.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();

    let on_open = Closure::wrap(Box::new(move |_| {
        sse_connected.set(true);
        set_window_prop("__paws_sse_connected", "1");
    }) as Box<dyn FnMut(web_sys::Event)>);
    source.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    on_open.forget();

    let on_error = Closure::wrap(Box::new(move |_| {
        sse_connected.set(false);
        set_window_prop("__paws_sse_connected", "0");
    }) as Box<dyn FnMut(web_sys::Event)>);
    source.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    on_error.forget();
}

/// Theme saved in `localStorage` under `paws-theme`:
/// `light`, `dark`, or `system` (default). `system` follows the
/// OS `prefers-color-scheme` media query.
pub fn saved_theme() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("paws-theme").ok().flatten())
        .unwrap_or_else(|| "system".to_string())
}

/// Apply a theme: persist it, then set `data-theme` on the
/// document element (the dark tokens live under
/// `[data-theme="dark"]` in style.css). Also pushes the change into
/// the singlestage `ThemeProvider` (see `theme.rs`); the two stay in
/// sync because there is still only this one setting.
pub fn apply_theme(theme: &str) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item("paws-theme", theme);
    }
    sync_theme_mode(theme);
    let dark = match theme {
        "dark" => true,
        "light" => false,
        _ => web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .map(|m| m.matches())
            .unwrap_or(false),
    };
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = el.set_attribute("data-theme", if dark { "dark" } else { "light" });
    }
}

#[component]
pub fn App() -> impl IntoView {
    // Phase 18: leptos_meta context, required by singlestage's
    // ThemeProvider (`<Style id="singlestage">` registers the bundled
    // Tailwind CSS into <head> through it).
    leptos_meta::provide_meta_context();
    let drawer_open = RwSignal::new(false);
    let store = RwSignal::new(MemoryStore::new());
    provide_context(store);
    let palette_open = RwSignal::new(false);
    provide_context(PaletteOpen(palette_open));
    let auth = RwSignal::new(AuthState::Loading);
    provide_context(auth);
    let sse_connected = RwSignal::new(false);
    provide_context(SseConnected(sse_connected));
    // Phase 22: latest streamed turn progress (thread, text).
    let turn_progress: RwSignal<(String, String)> = RwSignal::new((String::new(), String::new()));
    provide_context(TurnProgress(turn_progress));
    // Phase 32: ticking clock for relative message ages. One
    // interval for the whole tab; every message-time span reads
    // this signal, so all of them age together every 30 seconds.
    let now_ms = RwSignal::new(js_sys::Date::now() as i64);
    provide_context(NowMs(now_ms));
    set_interval(
        move || now_ms.set(js_sys::Date::now() as i64),
        std::time::Duration::from_secs(30),
    );
    // The last snapshot JSON the client and server agree on. The
    // push effect and the SSE re-fetch both compare against it, so
    // neither echoes the other's write back to the server.
    let last_synced = RwSignal::new(String::new());
    provide_context(last_synced);
    // Set after the first server load. The push effect stays off
    // until then: the seed must never overwrite saved state.
    let synced = RwSignal::new(false);
    let session_user = RwSignal::new(String::new());
    provide_context(SessionUser(session_user));
    // First-sync state: "loading", "ready", or "error". The
    // store starts as seed data, so routes render only when
    // this is "ready"; "error" offers a retry instead of
    // showing seed data as if it were real.
    let load_state = RwSignal::new("loading");
    // Phase 14.1: true when this tab's build is older than the
    // server (409 on push, or a newer snapshot version on
    // re-fetch). Shows the wajib-reload banner and stops pushes.
    let stale_version = RwSignal::new(false);

    // Boot: apply the saved theme, then who is logged in,
    // then load the workspace, then SSE.
    apply_theme(&saved_theme());
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            match sync::fetch_me().await {
                Ok(Some(username)) => {
                    session_user.set(username);
                    auth.set(AuthState::LoggedIn);
                    if refetch_state(store, last_synced, stale_version).await {
                        synced.set(true);
                        load_state.set("ready");
                    } else if let Ok(json) = sync::fetch_state_json().await {
                        // The server state equals the seed (fresh
                        // database): nothing to replace, but the
                        // snapshot is in sync from here on.
                        if let Ok(snap) = serde_json::from_str::<Snapshot>(&json) {
                            if snap.snapshot_version > SNAPSHOT_VERSION {
                                stale_version.set(true);
                                set_window_prop("__paws_stale_snapshot", "1");
                            }
                        }
                        synced.set(true);
                        load_state.set("ready");
                        last_synced.set(
                            serde_json::to_string(&store.with(|s| s.snapshot()))
                                .unwrap_or_default(),
                        );
                    } else {
                        // First load failed. Keep the seed store
                        // hidden behind the error state; never
                        // present it as the real workspace.
                        load_state.set("error");
                    }
                    start_sse(
                        store,
                        last_synced,
                        sse_connected,
                        stale_version,
                        turn_progress,
                    );
                }
                Ok(None) => {
                    let needs_setup = sync::fetch_needs_setup().await.unwrap_or(false);
                    auth.set(if needs_setup {
                        AuthState::NeedsSetup
                    } else {
                        AuthState::NeedsLogin
                    });
                }
                Err(_) => {
                    // The server is unreachable: show the login
                    // page rather than a blank shell. The login
                    // attempt will surface the real error.
                    auth.set(AuthState::NeedsLogin);
                }
            }
        });
    });

    // Push: every store change sends the whole snapshot to the
    // server. Skipped until the first load (`synced`) and whenever
    // the snapshot already matches the last synced one (a re-fetch
    // or an earlier push), so the effect cannot echo itself.
    // Phase 14.1: a 409 means the server refused the push
    // because this tab's build is older than the server. Show the
    // wajib-reload banner and stop pushing: retrying the same
    // stale snapshot would only repeat the refusal, and the old
    // build must not keep writing while the server has moved on.
    Effect::new(move |_| {
        if auth.get() != AuthState::LoggedIn || !synced.get() {
            return;
        }
        let json = store.with(|s| serde_json::to_string(&s.snapshot()).unwrap_or_default());
        if json.is_empty() || json == last_synced.get() {
            return;
        }
        last_synced.set(json.clone());
        leptos::task::spawn_local(async move {
            if let Err(error) = sync::push_state_json(&json).await {
                if error == "stale_snapshot" {
                    stale_version.set(true);
                    synced.set(false);
                    set_window_prop("__paws_stale_snapshot", "1");
                }
            }
        });
    });

    view! {
        <Show
            when=move || auth.get() == AuthState::LoggedIn
            fallback=move || view! {
                <Show
                    when=move || auth.get() == AuthState::NeedsSetup
                    fallback=move || view! {
                        <Show
                            when=move || auth.get() == AuthState::Loading
                            fallback=move || view! { <LoginPage/> }
                        >
                            <div class="auth-page"><p class="muted">"Memuat Paws..."</p></div>
                        </Show>
                    }
                >
                    <SetupPage/>
                </Show>
            }
        >
            // Phase 18: every authed screen renders inside the Paws
            // singlestage theme. Mode follows the saved Paws theme
            // (Terang/Gelap/Sistem); `ThemeModeSync` keeps it in sync
            // when Settings changes it. Auth pages stay outside the
            // provider (they use no singlestage component yet).
            <ThemeProvider mode=paws_mode_initial() theme=PAWS_THEME>
                <ThemeModeSync/>
            <Router>
                <CommandPalette/>
                <div class="shell">
                    <Sidebar drawer=drawer_open load_state=load_state/>
                    <div class="shell-main">
                        <Topbar drawer=drawer_open load_state=load_state/>
                        <Show when=move || stale_version.get()>
                            <div class="stale-banner" role="alert">
                                <span>
                                    <strong>"Versi Paws di tab ini sudah lama. "</strong>
                                    "Muat ulang halaman untuk memakai versi terbaru, supaya balasan agent tidak duplikat."
                                </span>
                                <button on:click=move |_| sync::reload_page()>
                                    "Muat ulang sekarang"
                                </button>
                            </div>
                        </Show>
                        <main class="content">
                            <Show
                                when=move || load_state.get() == "ready"
                                fallback=move || view! {
                                    <Show
                                        when=move || load_state.get() == "error"
                                        fallback=move || view! {
                                            <div class="panel sync-state" role="status">
                                                <h2>"Loading your workspace"</h2>
                                                <p>"Fetching the latest projects, tasks, and agents from the server."</p>
                                            </div>
                                        }
                                    >
                                        <div class="panel sync-state" role="alert">
                                            <h2>"Could not load your workspace"</h2>
                                            <p>"The server did not answer. Your saved data is untouched. Check the connection and try again."</p>
                                            <button class="btn btn-primary" on:click=move |_| sync::reload_page()>"Try again"</button>
                                        </div>
                                    </Show>
                                }
                            >
                            <Routes fallback=|| view! { <NotFound/> }>
                                // Phase 21: the Slack shell is the
                                // default screen (DESIGN.md v22, pill
                                // "Layar default"); the Dashboard
                                // moved to /dashboard, Majelis is a
                                // variant of the same shell.
                                <Route path=path!("/") view=SlackShellPage/>
                                <Route path=path!("/dashboard") view=Dashboard/>
                                // FigCraft v52 phase 1: canonical nav
                                // destinations. Old routes below stay
                                // alive; see the v52 plan mapping.
                                <Route path=path!("/projects") view=ProjectsPage/>
                                <Route path=path!("/archived-projects") view=ArchivedProjectsPage/>
                                <Route path=path!("/documents") view=DocumentsPage/>
                                <Route path=path!("/repository") view=RepositoryPage/>
                                <Route path=path!("/notifications") view=NotificationsPage/>
                                <Route path=path!("/board") view=|| view! { <BoardRedirectPage list=false/> }/>
                                <Route path=path!("/list") view=|| view! { <BoardRedirectPage list=true/> }/>
                                <Route path=path!("/majelis") view=MajelisPage/>
                                <Route path=path!("/agents/connections") view=ConnectionsPage/>
                                <Route path=path!("/agents/connections/new") view=NewConnectionPage/>
                                <Route path=path!("/threads/:id/diff") view=ThreadDiffPage/>
                                <Route path=path!("/login") view=LoginPage/>
                                <Route path=path!("/setup") view=SetupPage/>
                                <Route path=path!("/project/:id") view=ProjectPage/>
                                <Route path=path!("/project/:id/room/:room") view=RoomPage/>
                                <Route path=path!("/project/:id/board") view=BoardPage/>
                                <Route path=path!("/project/:id/notes") view=NotesPage/>
                                <Route path=path!("/agents") view=AgentsPage/>
                                <Route path=path!("/agents/:id") view=AgentProfilePage/>
                                <Route path=path!("/tasks") view=TasksPage/>
                                <Route path=path!("/channel/:agent") view=ChannelPage/>
                                <Route path=path!("/approvals") view=ApprovalsPage/>
                                <Route path=path!("/routines") view=RoutinesPage/>
                                <Route path=path!("/skills") view=SkillsPage/>
                                <Route path=path!("/delegate") view=DelegatePage/>
                                <Route path=path!("/mail") view=MailPage/>
                                <Route path=path!("/social") view=SocialPage/>
                                <Route path=path!("/transfers") view=TransfersPage/>
                                <Route path=path!("/settings") view=SettingsPage/>
                            </Routes>
                            </Show>
                        </main>
                        <footer class="shell-footer">
                            "Paws, build better together. Meow Labs."
                        </footer>
                    </div>
                </div>
            </Router>
            </ThemeProvider>
        </Show>
    }
}
