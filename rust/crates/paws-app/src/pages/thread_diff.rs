use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{AgentThread, ApprovalMode, ThreadTurn, TurnStatus};
use serde::Deserialize;

use crate::app::TurnProgress;
use crate::components::{AgentLogo, DiffView, ModePicker, PageHeader};
use crate::sync;

#[derive(Deserialize)]
struct ThreadResponse {
    thread: AgentThread,
    turns: Vec<ThreadTurn>,
}

/// Thread Diff (`/threads/:id/diff`, DESIGN.md v21-v24): tab
/// "Turn ini" (default) + "Semua yang belum commit" (git status
/// worktree); blok diff per file; pemilih turn; Setujui/Tolak
/// (satu antrean Persetujuan yang sama, `ap-thread-<id>-<n>`);
/// langkah sesudah Setujui non-aktif sampai Setujui, sesudah
/// itu satu tombol primer "Setujui & siapkan PR" (memanggil
/// ship; 409/503 server ditampilkan apa adanya, jangan PR
/// palsu); pemilih mode persetujuan + strip peringatan Bypass.
/// Tanpa repo: "belum ada repo yang ditautkan", bukan diff
/// karangan. Di mode Bypass tidak ada langkah non-aktif.
#[component]
pub fn ThreadDiffPage() -> impl IntoView {
    let params = use_params_map();
    let thread_id = move || params.read().get("id").unwrap_or_default();
    let refresh = RwSignal::new(0u32);
    let thread: RwSignal<Option<AgentThread>> = RwSignal::new(None);
    let turns: RwSignal<Vec<ThreadTurn>> = RwSignal::new(Vec::new());
    let load_error: RwSignal<Option<String>> = RwSignal::new(None);
    let selected_turn: RwSignal<Option<u32>> = RwSignal::new(None);
    let tab = RwSignal::new("turn".to_string());
    let repo_linked: RwSignal<Option<bool>> = RwSignal::new(None);
    let diff_text = RwSignal::new(String::new());
    let diff_files: RwSignal<Vec<String>> = RwSignal::new(Vec::new());
    let diff_note: RwSignal<Option<String>> = RwSignal::new(None);
    let decide_error: RwSignal<Option<String>> = RwSignal::new(None);
    let ship_result: RwSignal<Option<Result<String, String>>> = RwSignal::new(None);
    let shipping = RwSignal::new(false);
    // Phase 22: run a new turn. The prompt, the running flag
    // (server-owned, `thread.running_turn`), and the error.
    // Live progress text comes from the SSE `TurnProgress`
    // context (see app.rs), not from polling.
    let prompt = RwSignal::new(String::new());
    let running = RwSignal::new(false);
    let turn_error: RwSignal<Option<String>> = RwSignal::new(None);
    let turn_progress = use_context::<TurnProgress>().map(|t| t.0);

    // Load thread + turns + diff whenever the refresh trigger,
    // the selected turn, or the tab changes. The diff fetch goes
    // through the server endpoint (never invented client-side).
    Effect::new(move |_| {
        let _ = refresh.get();
        let id = thread_id();
        if id.is_empty() {
            return;
        }
        let turn = selected_turn.get();
        let tab_value = tab.get();
        leptos::task::spawn_local(async move {
            match sync::fetch_thread(&id).await {
                Ok(value) => match serde_json::from_value::<ThreadResponse>(value) {
                    Ok(resp) => {
                        thread.set(Some(resp.thread));
                        turns.set(resp.turns);
                        load_error.set(None);
                    }
                    Err(err) => load_error.set(Some(err.to_string())),
                },
                Err(err) => load_error.set(Some(err)),
            }
            match sync::fetch_thread_diff(&id, turn, &tab_value).await {
                Ok(value) => {
                    repo_linked.set(value.get("repo_linked").and_then(|v| v.as_bool()));
                    diff_text.set(
                        value
                            .get("diff")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    );
                    diff_files.set(
                        value
                            .get("files")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|v| v.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    );
                    diff_note.set(
                        value
                            .get("note")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                    );
                }
                Err(err) => load_error.set(Some(err)),
            }
        });
    });

    let selected = move || {
        let all = turns.get();
        match selected_turn.get() {
            Some(n) => all.into_iter().find(|t| t.n == n),
            None => all.into_iter().last(),
        }
    };
    let can_ship = move || {
        let all = turns.get();
        match thread.get().map(|t| t.approval_mode) {
            Some(ApprovalMode::Bypass) => true,
            _ => !all.is_empty() && all.iter().all(|t| t.status == TurnStatus::Approved),
        }
    };
    let mode = Signal::derive(move || thread.get().map(|t| t.approval_mode).unwrap_or_default());

    let decide = move |approved: bool| {
        let Some(turn) = selected() else { return };
        let id = thread_id();
        let n = turn.n;
        decide_error.set(None);
        leptos::task::spawn_local(async move {
            match sync::post_turn_decision(&id, n, approved).await {
                Ok(_) => refresh.update(|v| *v += 1),
                Err(err) => decide_error.set(Some(err)),
            }
        });
    };
    let decide_approve = move |_| decide(true);
    let decide_reject = move |_| decide(false);
    let ship = move |_| {
        if shipping.get() {
            return;
        }
        shipping.set(true);
        ship_result.set(None);
        let id = thread_id();
        leptos::task::spawn_local(async move {
            match sync::post_thread_ship(&id).await {
                Ok(value) => {
                    let url = value
                        .get("pr_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    ship_result.set(Some(Ok(url)));
                    refresh.update(|v| *v += 1);
                }
                Err(err) => ship_result.set(Some(Err(err))),
            }
            shipping.set(false);
        });
    };

    // Phase 22: run a new turn. The POST blocks until the
    // agent finishes; meanwhile the button stays disabled
    // (local `running` + the server `running_turn` flag) and
    // live progress arrives through the SSE `TurnProgress`
    // context. A second start while one runs is refused by
    // the server with 409 and shown as-is.
    let run_turn = move |_| {
        if running.get() {
            return;
        }
        let text = prompt.get();
        if text.trim().is_empty() {
            turn_error.set(Some("Tulis prompt dulu.".to_string()));
            return;
        }
        running.set(true);
        turn_error.set(None);
        let id = thread_id();
        leptos::task::spawn_local(async move {
            match sync::post_thread_turn(&id, &text).await {
                Ok(_) => {
                    prompt.set(String::new());
                    refresh.update(|v| *v += 1);
                }
                Err(err) => turn_error.set(Some(err)),
            }
            running.set(false);
        });
    };
    let is_running = move || {
        running.get()
            || thread
                .get()
                .map(|t| t.running_turn.is_some())
                .unwrap_or(false)
    };
    let at_max_turns = move || {
        thread
            .get()
            .map(|t| t.turn_count >= t.max_turns)
            .unwrap_or(false)
    };

    view! {
        <div class="page slack-diff-page" data-shell="slack">
            {move || match thread.get() {
                Some(t) => {
                    let title = t.title.clone();
                    let branch = t.branch.clone();
                    let worktree = t.worktree_path.clone();
                    let agent_slug = t.agent_id.slug();
                    let agent_name = t.agent_id.display_name();
                    let turn_count = t.turn_count;
                    let max_turns = t.max_turns;
                    let approval_id = selected().map(|turn| format!("ap-thread-{}-{}", t.id, turn.n)).unwrap_or_default();
                    view! {
                        <div class="slack-diff-grid">
                            <aside class="slack-diff-left">
                                <PageHeader title=format!("Review diff · {}", title) subtitle="Apa yang berubah di turn ini saja, bukan semua yang belum commit."/>
                                <p><span class="slack-branch">{branch}</span></p>
                                <p class="muted">{format!("Turn {turn_count} dari {max_turns}")}</p>
                                {worktree.map(|path| view! { <p class="muted">{format!("Worktree: {path}")}</p> })}
                                <p class="slack-section-label">"TURN"</p>
                                <For each=move || turns.get() key=|turn| turn.n
                                    children=move |turn| {
                                        let n = turn.n;
                                        let summary = turn.summary.clone();
                                        let active = selected().map(|s| s.n == n).unwrap_or(false);
                                        view! {
                                            <button class="slack-thread" class:active=active
                                                on:click=move |_| selected_turn.set(Some(n))>
                                                <span>{format!("Turn {n} · {summary}")}</span>
                                                <span class="slack-branch">{turn.status.label()}</span>
                                            </button>
                                        }
                                    }
                                />
                                <Show when=move || turns.get().is_empty() fallback=|| ()>
                                    <p class="muted">"Belum ada turn di thread ini."</p>
                                </Show>
                                <div class="slack-owner">
                                    <img src="/assets/hero.png" alt="Avatar Mochi Arya" width=28 height=28 style="width: 28px; height: 28px; object-fit: contain;"/>
                                    <span><strong>"Arya"</strong><span class="slack-owner-sub">"Pemilik · peninjau"</span></span>
                                </div>
                            </aside>
                            <section class="slack-diff-center">
                                <div class="slack-tabs" role="tablist">
                                    <button class="slack-tab" class:active=move || tab.get() == "turn"
                                        on:click=move |_| tab.set("turn".to_string())>"Turn ini"</button>
                                    <button class="slack-tab" class:active=move || tab.get() == "all"
                                        on:click=move |_| tab.set("all".to_string())>"Semua yang belum commit"</button>
                                </div>
                                {move || match repo_linked.get() {
                                    Some(false) => view! {
                                        <p class="slack-note">"Thread ini belum ada repo yang ditautkan, jadi tidak ada diff untuk ditinjau. Thread tetap bisa chat."</p>
                                    }.into_any(),
                                    _ => view! {
                                        <div>
                                            <DiffView diff=diff_text.get() files=diff_files.get()/>
                                            {move || diff_note.get().map(|note| view! { <p class="muted">{note}</p> })}
                                        </div>
                                    }.into_any(),
                                }}
                                {move || selected().map(|turn| view! {
                                    <p class="muted">
                                        {format!("Turn {} · {} file · +{} -{} · {}", turn.n, turn.files_changed, turn.added, turn.removed, turn.status.label())}
                                    </p>
                                })}
                                {move || selected().and_then(|turn| {
                                    if turn.prompt.is_empty() {
                                        None
                                    } else {
                                        Some(view! { <p class="muted">{format!("Prompt: {}", turn.prompt)}</p> })
                                    }
                                })}
                                <div class="slack-turn-run">
                                    <p class="slack-section-label">"TURN BARU"</p>
                                    {move || match repo_linked.get() {
                                        Some(false) => view! {
                                            <p class="slack-note">"Thread ini belum ada repo yang ditautkan, jadi agent tidak bisa jalan di sini."</p>
                                        }.into_any(),
                                        _ => view! {
                                            <div>
                                                <textarea class="slack-turn-prompt" rows=3
                                                    placeholder="Perintah untuk agent, mis. perbaiki landing..."
                                                    prop:value=move || prompt.get()
                                                    on:input=move |ev| prompt.set(event_target_value(&ev))/>
                                                <div style="display: flex; gap: 8px; margin-top: 8px; flex-wrap: wrap;">
                                                    <button class="btn btn-primary"
                                                        disabled=move || is_running() || at_max_turns()
                                                        on:click=run_turn>
                                                        {move || if is_running() { "Agent sedang bekerja..." } else { "Jalankan turn" }}
                                                    </button>
                                                </div>
                                                {move || {
                                                    let (tid, text) = turn_progress.map(|s| s.get()).unwrap_or_default();
                                                    let here = thread.get().map(|t| t.id).unwrap_or_default();
                                                    let show = !tid.is_empty() && tid == here && !text.is_empty();
                                                    show.then(|| view! { <p class="slack-turn-progress">{text}</p> })
                                                }}
                                                {move || thread.get().and_then(|t| t.running_turn).map(|n| view! {
                                                    <p class="slack-note">{format!("Turn {n} sedang berjalan. Progres mengalir lewat SSE; halaman ini tidak perlu di-refresh.")}</p>
                                                })}
                                                {move || at_max_turns().then(|| view! {
                                                    <p class="slack-note">"Thread ini sudah mencapai jumlah turn maksimum."</p>
                                                })}
                                                {move || turn_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                                            </div>
                                        }.into_any(),
                                    }}
                                </div>
                            </section>
                            <aside class="slack-diff-right">
                                <p class="slack-section-label">"PENINJAU"</p>
                                <div class="slack-member-row">
                                    <AgentLogo agent_id=agent_slug name=agent_name size=26/>
                                    <span>"Arya"</span>
                                </div>
                                {move || selected().map(|turn| {
                                    let pending = turn.status == TurnStatus::PendingReview;
                                    view! {
                                        <div style="display: flex; gap: 8px; margin-top: 8px; flex-wrap: wrap;">
                                            <button class="btn btn-primary" disabled=move || !pending on:click=decide_approve>"Setujui"</button>
                                            <button class="btn" disabled=move || !pending on:click=decide_reject>"Tolak"</button>
                                        </div>
                                    }
                                })}
                                {move || decide_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                                <p class="slack-section-label">"SESUDAH SETUJU (NON-AKTIF)"</p>
                                {move || {
                                    let mode_now = mode.get();
                                    if mode_now == ApprovalMode::Bypass {
                                        view! {
                                            <div>
                                                <p class="slack-bypass-warning">"Bypass: agent commit, push, dan buka PR tanpa bertanya."</p>
                                                <button class="btn btn-primary" on:click=ship>
                                                    {move || if shipping.get() { "Menyiapkan PR..." } else { "Bypass aktif · tanpa tanya" }}
                                                </button>
                                                <p class="muted">"Opt-in per thread · bisa dimatikan."</p>
                                            </div>
                                        }.into_any()
                                    } else if can_ship() {
                                        view! {
                                            <div>
                                                <button class="btn btn-primary" on:click=ship>
                                                    {move || if shipping.get() { "Menyiapkan PR..." } else { "Setujui & siapkan PR" }}
                                                </button>
                                                <p class="muted">"Default · tiap aksi butuh Setujui."</p>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <div class="slack-steps-disabled">
                                                <p>"1. Commit ke branch thread"</p>
                                                <p>"2. Push ke origin"</p>
                                                <p>"3. Buka PR ke main"</p>
                                            </div>
                                        }.into_any()
                                    }
                                }}
                                {move || ship_result.get().map(|result| match result {
                                    Ok(url) => view! {
                                        <p class="slack-test-ok">"PR dibuat: " <A href=url.clone()>{url}</A></p>
                                    }.into_any(),
                                    Err(err) => view! { <p class="slack-test-fail">{err}</p> }.into_any(),
                                })}
                                <ModePicker thread_id=thread_id() mode=mode
                                    on_saved=Callback::new(move |_| refresh.update(|v| *v += 1))/>
                                <p class="slack-section-label">"ANTREAN"</p>
                                <p class="muted">{format!("Keputusan ini dicatat sebagai {approval_id} di Persetujuan.")}</p>
                                <A href="/approvals" attr:class="btn">"Lihat Persetujuan"</A>
                            </aside>
                        </div>
                    }.into_any()
                }
                None => view! {
                    <div>
                        <PageHeader title="Thread tidak ditemukan" subtitle="Thread itu tidak ada di workspace ini."/>
                        {move || load_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                        <p class="muted">"Kembali ke " <A href="/">"Slack"</A> "."</p>
                    </div>
                }.into_any()
            }}
        </div>
    }
}
