use std::time::Duration;

use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{MemoryStore, ProgressState, WorkspaceStore};

use crate::app::NowMs;
use crate::components::{
    agent_pose, Avatar, Badge, MemberAvatar, PageHeader, PawsButton, PawsCard, PawsInput,
    PawsSkeleton,
};

/// Channel 1:1 per agent (FigCraft v19, Phase 15.1): one persistent
/// room per agent, backed by the ordinary Room store — no new server
/// system. The room is `channel-<agent-id>` in the agent's project
/// (created on first open via `ensure_channel_room`), so messages,
/// the Phase 14 chat watcher, and progress cards all work exactly
/// like a Room. Everything in this room is for this agent, so the
/// transcript shows all of its messages; no agent reply text is
/// ever fabricated here.
#[component]
pub fn ChannelPage() -> impl IntoView {
    let params = use_params_map();
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // Phase 32: ticking clock for relative message ages (see
    // `NowMs` in `app.rs`).
    let now = use_context::<NowMs>()
        .map(|n| n.0)
        .unwrap_or_else(|| RwSignal::new(js_sys::Date::now() as i64));
    let agent_id = move || {
        params
            .read()
            .get("agent")
            .unwrap_or_else(|| "task-agent".to_string())
    };
    let room_id = RwSignal::new(String::new());
    let draft = RwSignal::new(String::new());
    let working = RwSignal::new(false);

    // Resolve (and create, first time) the channel room. This
    // must be reactive, not once-on-mount: a full navigation
    // mounts this page before the async state load finishes, so a
    // one-shot effect would see an empty store and never retry.
    // The guard below makes it idempotent: once `room_id` is set
    // it returns immediately, and `ensure_channel_room` returns
    // the same room on later runs.
    Effect::new(move |_| {
        if !room_id.get().is_empty() {
            return;
        }
        let aid = agent_id();
        let (project_id, agent_name) = store.with(|s| {
            (
                s.projects().into_iter().next().map(|p| p.id),
                s.agent(&aid).map(|a| a.name.to_string()),
            )
        });
        if let (Some(pid), Some(name)) = (project_id, agent_name) {
            let mut id = String::new();
            store.update(|s| {
                id = s.ensure_channel_room(&pid, &aid, &name);
            });
            room_id.set(id);
        }
    });

    let agent = move || store.with(|s| s.agent(&agent_id()));
    let messages = move || {
        let rid = room_id.get();
        if rid.is_empty() {
            return Vec::new();
        }
        store.with(|s| s.messages_for_room(&rid))
    };
    let cards = move || {
        let rid = room_id.get();
        let name = agent().map(|a| a.name.to_string()).unwrap_or_default();
        if rid.is_empty() {
            return Vec::new();
        }
        store
            .with(|s| s.progress_for_room(&rid))
            .into_iter()
            .filter(|c| c.agent == name)
            .collect::<Vec<_>>()
    };

    // Phase 18: `send` lives in a `Callback` shared by the composer
    // form submit (Enter) and the PawsButton click. PawsButton forces
    // `button_type="button"`, so it never submits the form itself.
    let send = Callback::new(move |_| {
        let text = draft.get().trim().to_string();
        if text.is_empty() || room_id.get().is_empty() {
            return;
        }
        let room = room_id.get_untracked();
        store.update(|s| {
            s.add_message(&room, "Arya", &text, None);
        });
        draft.set(String::new());
        // UI-only working indicator (same 3s pattern as RoomPage):
        // the Phase 14 watcher may answer as mus; nothing is
        // fabricated here.
        working.set(true);
        let working_again = working;
        set_timeout(move || working_again.set(false), Duration::from_secs(3));
    });
    let send_submit = send.clone();

    view! {
        <div class="page">
            {move || {
                let Some(agent) = agent() else {
                    return view! {
                        <div>
                            <PageHeader title="Channel tidak ditemukan" subtitle="Agent itu tidak ada di workspace ini."/>
                            <p class="muted">"Kembali ke " <A href="/agents">"Agent Directory"</A> "."</p>
                        </div>
                    }
                    .into_any();
                };
                let name = agent.name.to_string();
                let specialty = agent.specialty.to_string();
                let status_tone = if agent.status == paws_core::AgentStatus::Active { "success" } else { "" };
                let delegate_href = format!("/delegate?agent={}", agent.id);
                let profile_href = format!("/agents/{}", agent.id);
                let aid = agent.id.to_string();
                // Phase 18: PawsCard children are a `move` closure, so
                // the header's uses of `name`/`aid` go through clones;
                // the originals are still needed by the message list
                // below.
                let name_head = name.clone();
                let aid_head = aid.clone();
                view! {
                    <div>
                        <PageHeader title=format!("Channel — {}", name) subtitle="Channel 1:1 · percakapan persisten dengan satu agent."/>
                        <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 12px;">
                            <For
                                each=move || store.with(|s| s.agents())
                                key=|a| a.id
                                children=move |other| {
                                    let id = other.id.to_string();
                                    let href = format!("/channel/{id}");
                                    view! {
                                        <A href=href attr:class="pill" class:pill-primary=move || agent_id() == id>
                                            <img src=format!("/assets/{}.png", agent_pose(other.id)) alt=format!("Blob {}", other.name) width=20 height=20 style="width: 20px; height: 20px; object-fit: contain; vertical-align: -5px; margin-right: 4px;"/>
                                            {other.name}
                                        </A>
                                    }
                                }
                            />
                        </div>

                        <PawsCard>
                            <div style="display: flex; gap: 12px; align-items: center; flex-wrap: wrap;">
                                <img src=format!("/assets/{}.png", agent_pose(&aid_head)) alt=format!("Blob {}", name_head) width=48 height=48 style="width: 48px; height: 48px; object-fit: contain; flex-shrink: 0;"/>
                                <div style="flex: 1; min-width: 200px;">
                                    <div style="display: flex; gap: 8px; align-items: center;">
                                        <h2 class="panel-title">{name_head.clone()}</h2>
                                        <Badge text=agent.status.label() tone=status_tone/>
                                    </div>
                                    <p class="muted" style="margin: 4px 0 0;">{specialty}</p>
                                </div>
                                <A href=delegate_href attr:class="btn btn-primary">"Beri tugas"</A>
                                <A href=profile_href attr:class="btn">"Lihat profil"</A>
                            </div>
                        </PawsCard>

                        <p class="muted">"Channel 1:1: semua pesan di sini untuk agent ini. Satu Bot, satu channel: nama, avatar, ingatan, dan tools yang sama saat kamu kembali besok."</p>

                        <Show when=move || room_id.get().is_empty() fallback=|| ()>
                            <p class="muted">"Belum ada proyek di workspace ini, jadi channel belum bisa dibuat. Buat proyek dulu dari Dashboard."</p>
                        </Show>

                        <For
                            each=messages
                            key=|m| m.id.clone()
                            children={
                                let name_msg = name.clone();
                                let aid_msg = aid.clone();
                                move |msg| {
                                let name_style = format!("color: {}", msg.sender_color);
                                let is_agent_msg = msg.is_agent;
                                let sender = msg.sender.clone();
                                let msg_created_at = msg.created_at;
                                view! {
                                    <article class="message" class:message-agent=is_agent_msg>
                                        <div class="message-head">
                                            {if sender == name_msg {
                                                view! {
                                                    <img src=format!("/assets/{}.png", agent_pose(&aid_msg)) alt=format!("Blob {}", name_msg) width=26 height=26 style="width: 26px; height: 26px; object-fit: contain; flex-shrink: 0;"/>
                                                }
                                                .into_any()
                                            } else if sender == "Arya" {
                                                view! { <MemberAvatar id="arya" name="Arya" size=26/> }.into_any()
                                            } else if sender == "mus" {
                                                view! { <MemberAvatar id="mus" name="mus" size=26/> }.into_any()
                                            } else {
                                                view! { <Avatar name=sender.clone() color=msg.sender_color.clone() size=26/> }.into_any()
                                            }}
                                            <strong style=name_style>{sender}</strong>
                                            {is_agent_msg.then(|| view! { <Badge text="AGENT" tone="info"/> })}
                                            <span class="list-row-meta">{move || paws_core::format_relative_time(msg_created_at, now.get())}</span>
                                        </div>
                                        <p class="message-text">{msg.text.clone()}</p>
                                    </article>
                                }
                                }
                            }
                        />
                        <Show when=move || messages().is_empty() && !room_id.get().is_empty() fallback=|| ()>
                            <p class="muted">"Belum ada pesan di channel ini. Sapa agent-nya di bawah, atau ketik \"buatkan task ...\" dan bot buatkan tasknya di Board."</p>
                        </Show>

                        {{
                            let name_work = name.clone();
                            move || {
                                let n = name_work.clone();
                                working.get().then(|| view! {
                                <article class="message message-agent">
                                    <div class="message-head">
                                        <strong style="color: #0B7285">{n.clone()}</strong>
                                        <Badge text="AGENT" tone="info"/>
                                        <Badge text="Sedang bekerja" tone="warning"/>
                                    </div>
                                    <p class="message-text">{format!("{n} sedang bekerja...")}</p>
                                </article>
                            })}
                        }}

                        <PawsCard class="panel-title-spaced">
                            <h2 class="panel-title">"Kartu progres agent ini"</h2>
                            <p class="muted">"Satu run per agent, konteks penuh tersimpan saat dijeda."</p>
                            <For
                                each=cards
                                key=|c| c.id.clone()
                                children=move |card| {
                                    let id_adv = card.id.clone();
                                    let id_int = card.id.clone();
                                    let id_res = card.id.clone();
                                    let running = card.state == ProgressState::Running;
                                    let paused = card.state == ProgressState::Interrupted || card.state == ProgressState::Paused;
                                    let steps = card.steps.clone();
                                    view! {
                                        <div style="margin-top: 8px;">
                                        <PawsCard>
                                            <div style="display: flex; gap: 8px; align-items: center;">
                                                <strong>{card.title.clone()}</strong>
                                                <Badge text=card.state.label().to_string() tone=if running { "info" } else if paused { "warning" } else { "success" }/>
                                            </div>
                                            {steps.into_iter().map(|step| {
                                                let mark = match step.state {
                                                    paws_core::ProgressStepState::Done => "✓",
                                                    paws_core::ProgressStepState::InProgress => "▶",
                                                    paws_core::ProgressStepState::Pending => "○",
                                                };
                                                view! { <p class="muted" style="margin: 2px 0;">{format!("{} {} · {}", mark, step.label, step.state.label())}</p> }
                                            }).collect::<Vec<_>>()}
                                            <div style="display: flex; gap: 8px;">
                                                <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_adv.clone(); store.update(|s| { s.advance_progress(&id); }); })>"Maju"</PawsButton>
                                                {running.then(|| view! { <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_int.clone(); store.update(|s| { s.interrupt_progress(&id); }); })>"Jeda"</PawsButton> })}
                                                {paused.then(|| view! { <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_res.clone(); store.update(|s| { s.resume_progress(&id); }); })>"Lanjutkan"</PawsButton> })}
                                            </div>
                                        </PawsCard>
                                        </div>
                                    }
                                }
                            />
                            // Phase 18: while the channel room is still
                            // resolving, show skeleton rows instead of
                            // the empty-state text below.
                            <Show when=move || room_id.get().is_empty() fallback=|| ()>
                                <PawsSkeleton style="width: 70%; height: 16px; margin-bottom: 8px;"/>
                                <PawsSkeleton style="width: 45%; height: 12px; margin-bottom: 8px;"/>
                                <PawsSkeleton style="width: 60%; height: 12px;"/>
                            </Show>
                            <Show when=move || !room_id.get().is_empty() && cards().is_empty() fallback=|| ()>
                                <p class="muted">"Belum ada kartu progres di channel ini."</p>
                            </Show>
                        </PawsCard>

                        <form
                            class="composer"
                            on:submit=move |ev| {
                                ev.prevent_default();
                                send_submit.run(());
                            }
                        >
                            <div style="display: flex; gap: 8px">
                                <PawsInput value=draft placeholder=format!("Ketik pesan untuk {name}...")/>
                                <PawsButton variant="primary" on_click=send>"Kirim"</PawsButton>
                            </div>
                            <span class="composer-hint">"Enter kirim, Shift+Enter baris baru · ketik \"buatkan task ...\" dan bot buatkan tasknya"</span>
                        </form>
                    </div>
                }
                .into_any()
            }}
        </div>
    }
}
