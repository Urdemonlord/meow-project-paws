use std::time::Duration;

use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{Agent, HandoffOutcome, MemoryStore, Presence, ProgressState, WorkspaceStore};

use crate::app::NowMs;
use crate::components::{Avatar, Badge, ConfirmModal, PageHeader, PawsButton, PawsCard, PawsInput};

/// Names that can be mentioned in this room: the three members first,
/// then the six specialist agents. Each entry is (name, identity color).
fn mentionables(store: &MemoryStore) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = store
        .members()
        .into_iter()
        .map(|m| (m.name.to_string(), m.color.to_string()))
        .collect();
    out.extend(
        store
            .agents()
            .into_iter()
            .map(|a| (a.name.to_string(), a.color.to_string())),
    );
    out
}

/// The text typed after the last `@` in the composer, if the user is
/// still typing a mention. Returns `None` once the mention is complete
/// (a full known name, one or two words, followed by space or the end
/// of the text) or there is no `@`. Phase 10 fix: the old version
/// only compared the first word, so `@Task Agent` (picked from the
/// list, trailing space) kept the dropdown open.
fn mention_query(text: &str, names: &[(String, String)]) -> Option<String> {
    let at = text.rfind('@')?;
    let after = &text[at + 1..];
    if after.is_empty() {
        return Some(String::new());
    }
    if after.starts_with(|c: char| c.is_whitespace()) {
        return None;
    }
    let lower = after.to_lowercase();
    for (name, _) in names {
        let needle = name.to_lowercase();
        if lower.starts_with(&needle) {
            let rest = &lower[needle.len()..];
            if rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace()) {
                return None;
            }
        }
    }
    Some(after.split_whitespace().next().unwrap_or("").to_string())
}

/// First agent mentioned by full name (`@Task Agent`, and so on), if any.
fn mentioned_agent(text: &str, agents: &[Agent]) -> Option<String> {
    let lower = text.to_lowercase();
    agents
        .iter()
        .find(|a| lower.contains(&format!("@{}", a.name.to_lowercase())))
        .map(|a| a.name.to_string())
}

/// Split message text into plain and @mention segments. A mention
/// segment carries the identity color of the mentioned member or agent.
/// Longest names match first, so `@Task Agent` wins over a shorter name.
fn split_mentions(text: &str, names: &[(String, String)]) -> Vec<(usize, String, Option<String>)> {
    let mut sorted: Vec<&(String, String)> = names.iter().collect();
    sorted.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let mut out: Vec<(usize, String, Option<String>)> = Vec::new();
    let mut index = 0usize;
    let mut pos = 0usize;
    let mut plain_start = 0usize;
    while pos < text.len() {
        if text.as_bytes()[pos] == b'@' {
            let mut matched: Option<&(String, String)> = None;
            for entry in &sorted {
                let needle = format!("@{}", entry.0.to_lowercase());
                let end = pos + needle.len();
                if end <= text.len()
                    && text.is_char_boundary(end)
                    && text[pos..end].to_lowercase() == needle
                {
                    matched = Some(entry);
                    break;
                }
            }
            if let Some((name, color)) = matched {
                if plain_start < pos {
                    out.push((index, text[plain_start..pos].to_string(), None));
                    index += 1;
                }
                let end = pos + name.len() + 1;
                out.push((index, text[pos..end].to_string(), Some(color.clone())));
                index += 1;
                pos = end;
                plain_start = pos;
                continue;
            }
        }
        pos += text[pos..]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
    }
    if plain_start < text.len() {
        out.push((index, text[plain_start..].to_string(), None));
    }
    out
}

/// Message text with @mentions highlighted in the mentioned
/// member or agent identity color.
#[component]
fn MentionText(text: String, names: Vec<(String, String)>) -> impl IntoView {
    let segments = split_mentions(&text, &names);
    view! {
        <For
            each=move || segments.clone()
            key=|seg| seg.0
            children=move |(_idx, txt, color)| {
                let style = color
                    .map(|c| format!("color: {c}; font-weight: 600"))
                    .unwrap_or_default();
                view! { <span style=style>{txt}</span> }
            }
        />
    }
}

/// Room page: Chat, Context, and Activity, all from the shared store.
/// Messages are sent as Arya. Agent messages render as cards with an
/// AGENT tag, never like human messages. The working indicator is UI
/// only: no fake agent reply text is generated.
#[component]
pub fn RoomPage() -> impl IntoView {
    let params = use_params_map();
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // Phase 32: ticking clock for relative message ages (see
    // `NowMs` in `app.rs`). Falls back to a one-off read when
    // the context is absent: the label still renders, it just
    // does not age.
    let now = use_context::<NowMs>()
        .map(|n| n.0)
        .unwrap_or_else(|| RwSignal::new(js_sys::Date::now() as i64));

    let project_id = move || {
        params
            .read()
            .get("id")
            .unwrap_or("paws-rewrite".to_string())
    };
    let room_id = move || {
        params
            .read()
            .get("room")
            .unwrap_or("paws-rewrite".to_string())
    };
    let project_name = move || {
        store
            .with(|s| s.project(&project_id()))
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| project_id())
    };
    let project_status = move || {
        store
            .with(|s| s.project(&project_id()))
            .map(|p| p.status.to_string())
            .unwrap_or_default()
    };
    let room_name = move || {
        store
            .with(|s| s.room(&room_id()))
            .map(|r| r.name.to_string())
            .unwrap_or_else(|| room_id())
    };
    let board_href = move || format!("/project/{}/board", project_id());

    let draft = RwSignal::new(String::new());
    let mention_suppressed = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    let editing_msg: RwSignal<Option<String>> = RwSignal::new(None);
    let edit_text = RwSignal::new(String::new());
    let delete_show = RwSignal::new(false);
    let delete_target: RwSignal<Option<String>> = RwSignal::new(None);
    let handoff_notice: RwSignal<Option<String>> = RwSignal::new(None);
    let reply_to = RwSignal::new(None::<(String, String)>);
    let working = RwSignal::new(None::<String>);
    let task_notice = RwSignal::new(None::<String>);

    let names = move || store.with(|s| mentionables(&s));
    let mention = move || {
        if mention_suppressed.get() {
            return None;
        }
        mention_query(&draft.get(), &names())
    };
    let suggestions = move || {
        let Some(query) = mention() else {
            return Vec::new();
        };
        let needle = query.to_lowercase();
        names()
            .into_iter()
            .filter(|(name, _)| name.to_lowercase().contains(&needle))
            .collect::<Vec<(String, String)>>()
    };

    // Phase 18: `send` lives in a `Callback` shared by the composer
    // form submit (Enter) and the PawsButton click. PawsButton forces
    // `button_type="button"`, so it never submits the form itself.
    let send = Callback::new(move |_| {
        let text = draft.get().trim().to_string();
        if text.is_empty() {
            return;
        }
        let room = room_id();
        let agent = store.with(|s| mentioned_agent(&text, &s.agents()));
        let reply = reply_to.get().map(|(id, _)| id);
        store.update(|s| {
            s.add_message(&room, "Arya", &text, reply.as_deref());
        });
        if let Some(ref mentioned) = agent {
            let text_here = text.clone();
            let room_here = room.clone();
            let mut outcome = HandoffOutcome::Delivered;
            store.update(|s| {
                outcome = s.request_handoff(&room_here, "Arya", mentioned, &text_here);
            });
            handoff_notice.set(Some(match outcome {
                HandoffOutcome::Delivered => format!("Handoff ke {} diteruskan.", mentioned),
                HandoffOutcome::Held => format!(
                    "Handoff ke {} ditahan: agent sedang sibuk (satu run per agent).",
                    mentioned
                ),
                HandoffOutcome::BlockedHopLimit => {
                    "Handoff diblokir: batas 20 hop tercapai, kirim pesan manusia untuk mereset."
                        .to_string()
                }
            }));
        }
        draft.set(String::new());
        reply_to.set(None);
        if let Some(agent) = agent {
            working.set(Some(agent));
            let working_again = working;
            set_timeout(move || working_again.set(None), Duration::from_secs(3));
        }
    });
    let send_submit = send.clone();

    // Phase 18 (integrasi): `PawsInput` now has `on_keydown` /
    // `on_input` hooks, but the composer keeps the `Effect` below:
    // Escape is handled on the form (keydown bubbles) and any draft
    // change re-enables the @ dropdown, mirroring the old on:input
    // handler that cleared the Escape suppression on every
    // keystroke. Rewiring the composer onto the hooks is out of
    // scope for this pass; behaviour is unchanged.
    Effect::new(move |_| {
        let _ = draft.get();
        mention_suppressed.set(false);
    });

    view! {
        <div class="page">
            <PageHeader title=format!("#{}", room_name()) subtitle=format!("Room di proyek {}.", project_name())/>
            <p class="muted">"Pesan tersimpan di server (SQLite) dan tetap ada setelah reload."</p>

            {move || task_notice.get().map(|notice| {
                let href = board_href();
                view! {
                    <p class="phase-note" style="background: var(--success-soft)">
                        <strong>{notice}</strong>
                        " "
                        <A href=href>"Lihat di Board"</A>
                    </p>
                }
            })}

            <div class="room-layout">
                <section class="room-chat">
                    <div style="display: flex; gap: 8px; margin-bottom: 12px;">
                        <PawsInput value=search input_type="search" placeholder="Cari pesan di room ini..." aria_label="Cari pesan di room ini".to_string()/>
                    </div>
                    <For
                        each=move || {
                            let q = search.get().trim().to_lowercase();
                            store
                                .with(|s| s.messages_for_room(&room_id()))
                                .into_iter()
                                .filter(|m| {
                                    q.is_empty()
                                        || m.text.to_lowercase().contains(&q)
                                        || m.sender.to_lowercase().contains(&q)
                                })
                                .collect::<Vec<_>>()
                        }
                        key=|m| m.id.clone()
                        children=move |msg| {
                            let names_here = store.with(|s| mentionables(&s));
                            let parent_sender = msg
                                .reply_to
                                .clone()
                                .and_then(|pid| store.with(|s| s.message(&pid)))
                                .map(|m| m.sender);
                            let reply_style = if msg.reply_to.is_some() {
                                "margin-left: 34px"
                            } else {
                                ""
                            };
                            let reply_margin = if msg.is_agent { "0" } else { "34px" };
                            let name_style = format!("color: {}", msg.sender_color);
                            let msg_id_pin = msg.id.clone();
                            let msg_id_save = msg.id.clone();
                            let msg_id_edit = msg.id.clone();
                            let msg_text_edit = msg.text.clone();
                            let msg_id_delete = msg.id.clone();
                            let is_own = msg.sender == "Arya";
                            let msg_id_task = msg.id.clone();
                            let msg_id_social = msg.id.clone();
                            let msg_id_reply = msg.id.clone();
                            let msg_sender_reply = msg.sender.clone();
                            let msg_created_at = msg.created_at;
                            let is_pinned = msg.pinned;
                            let is_saved = msg.saved;
                            let pin_label = if is_pinned { "Lepas pin" } else { "Pin" };
                            let save_label = if is_saved { "Tersimpan" } else { "Simpan" };
                            let pid = project_id();
                            view! {
                                <article class="message" class:message-agent=msg.is_agent style=reply_style>
                                    <div class="message-head">
                                        <Avatar name=msg.sender.clone() color=msg.sender_color.clone() size=26/>
                                        <strong style=name_style>{msg.sender.clone()}</strong>
                                        {msg.is_agent.then(|| view! { <Badge text="AGENT" tone="info"/> })}
                                        {is_pinned.then(|| view! { <Badge text="Disematkan" tone="warning"/> })}
                                        {is_saved.then(|| view! { <Badge text="Tersimpan" tone="success"/> })}
                                        <span class="list-row-meta">{move || paws_core::format_relative_time(msg_created_at, now.get())}</span>
                                    </div>
                                    {parent_sender.map(|sender| view! {
                                        <p class="muted" style=format!("margin: 0 0 4px {reply_margin}; font-size: 12px")>
                                            {"Membalas "}{sender}
                                        </p>
                                    })}
                                    {move || {
                                        // Both the text and the edit form
                                        // are always rendered; the one not
                                        // in use is hidden. A conditional
                                        // view here would move `msg` into a
                                        // closure that must run more than
                                        // once (FnOnce), which does not
                                        // compile.
                                        let msg_id = msg.id.clone();
                                        let msg_id_save = msg_id.clone();
                                        let msg_id_text = msg_id.clone();
                                        let is_editing = move || {
                                            editing_msg.get().as_deref() == Some(msg_id.as_str())
                                        };
                                        let is_editing_text = move || {
                                            editing_msg.get().as_deref() == Some(msg_id_text.as_str())
                                        };
                                        view! {
                                            <div>
                                                <div style=move || if is_editing() { "" } else { "display: none" }>
                                                    <div style="display: flex; flex-direction: column; gap: 8px; margin: 8px 0 8px 34px;">
                                                        <textarea
                                                            rows=3
                                                            prop:value=move || edit_text.get()
                                                            on:input=move |ev| edit_text.set(event_target_value(&ev))
                                                            style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                            aria-label="Ubah pesan"
                                                        />
                                                        <div style="display: flex; gap: 8px;">
                                                            <PawsButton variant="primary" size="sm" on_click=Callback::new(move |_| {
                                                                let text = edit_text.get().trim().to_string();
                                                                let id = msg_id_save.clone();
                                                                if !text.is_empty() {
                                                                    store.update(|s| { s.update_message(&id, &text); });
                                                                }
                                                                editing_msg.set(None);
                                                            })>"Simpan"</PawsButton>
                                                            <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| editing_msg.set(None))>"Batal"</PawsButton>
                                                        </div>
                                                    </div>
                                                </div>
                                                <p class="message-text" style=move || if is_editing_text() { "display: none" } else { "" }>
                                                    <MentionText text=msg.text.clone() names=names_here.clone()/>
                                                </p>
                                            </div>
                                        }
                                    }}
                                    <div style="display: flex; gap: 4px; flex-wrap: wrap; margin-top: 8px; margin-left: 34px">
                                        <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| reply_to.set(Some((msg_id_reply.clone(), msg_sender_reply.clone()))))>"Balas"</PawsButton>
                                        {is_own.then(|| view! {
                                            <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| {
                                                edit_text.set(msg_text_edit.clone());
                                                editing_msg.set(Some(msg_id_edit.clone()));
                                            })>"Ubah"</PawsButton>
                                        })}
                                        {is_own.then(|| view! {
                                            <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| {
                                                delete_target.set(Some(msg_id_delete.clone()));
                                                delete_show.set(true);
                                            })>"Hapus"</PawsButton>
                                        })}
                                        <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| {
                                            let next = !is_pinned;
                                            store.update(|s| { s.pin_message(&msg_id_pin, next); });
                                        })>{pin_label}</PawsButton>
                                        <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| {
                                            let next = !is_saved;
                                            store.update(|s| { s.save_message(&msg_id_save, next); });
                                        })>{save_label}</PawsButton>
                                        <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| {
                                            let mut created: Option<String> = None;
                                            store.update(|s| {
                                                created = s.message_to_task(&msg_id_task, &pid);
                                            });
                                            if let Some(task_id) = created {
                                                let title = store
                                                    .with(|s| s.task(&task_id))
                                                    .map(|t| t.title)
                                                    .unwrap_or_default();
                                                task_notice.set(Some(format!("Task dibuat di Board: {title}")));
                                            }
                                        })>"Jadikan task"</PawsButton>
                                        <PawsButton variant="outline" size="sm" title="Buat draft sosial dari pesan ini. Draft menunggu persetujuan di Persetujuan sebelum dikirim ke Sebarin.".to_string() on_click=Callback::new(move |_| {
                                            let mut created: Option<String> = None;
                                            store.update(|s| {
                                                created = s.message_to_social_draft(&msg_id_social);
                                            });
                                            if let Some(draft_id) = created {
                                                task_notice.set(Some(format!("Draft sosial {draft_id} dibuat, menunggu persetujuan di Persetujuan.")));
                                            }
                                        })>"Jadikan draft sosial"</PawsButton>
                                    </div>
                                </article>
                            }
                        }
                    />

                    {move || working.get().map(|agent| view! {
                        <article class="message message-agent">
                            <div class="message-head">
                                <strong style="color: #0B7285">{agent.clone()}</strong>
                                <Badge text="AGENT" tone="info"/>
                                <Badge text="Sedang bekerja" tone="warning"/>
                            </div>
                            <p class="message-text">{format!("{agent} sedang bekerja...")}</p>
                        </article>
                    })}

                    <PawsCard class="panel-title-spaced">
                        <h2 class="panel-title">"Handoff antar agent"</h2>
                        {move || {
                            let h = store.with(|s| s.handoff_for_room(&room_id()));
                            let hops = h.as_ref().map(|x| x.hops).unwrap_or(0);
                            let held = h.as_ref().and_then(|x| x.held_to.clone());
                            let held_text = h.as_ref().and_then(|x| x.held_text.clone()).unwrap_or_default();
                            view! {
                                <div>
                                    <p class="muted">{format!("Hop saat ini: {} / 20 (direset oleh pesan manusia).", hops)}</p>
                                    {held.map(|to| view! {
                                        <p style="color: var(--warning);"> {format!("Handoff ke {} ditahan: agent sibuk. Pesan: {}", to, held_text)} </p>
                                    })}
                                    {handoff_notice.get().map(|note| view! { <p class="muted">{note}</p> })}
                                </div>
                            }
                        }}
                    </PawsCard>

                    <PawsCard class="panel-title-spaced">
                        <h2 class="panel-title">"Kartu progres"</h2>
                        <p class="muted">"Satu run per agent, konteks penuh tersimpan saat dijeda. Kartu di sini adalah catatan run (bukan panggilan model live); kartu baru dibuat otomatis saat sebuah run dimulai."</p>
                        {move || {
                            store.with(|s| s.progress_for_room(&room_id()))
                                .into_iter()
                                .map(|card| {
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
                                                <span class="list-row-meta">{card.agent.clone()}</span>
                                            </div>
                                            {steps.into_iter().map(|step| {
                                                let mark = match step.state {
                                                    paws_core::ProgressStepState::Done => "✓",
                                                    paws_core::ProgressStepState::InProgress => "▶",
                                                    paws_core::ProgressStepState::Pending => "○",
                                                };
                                                view! { <p class="muted" style="margin: 2px 0;">{format!("{} {} · {}", mark, step.label, step.state.label())}</p> }
                                            }).collect::<Vec<_>>()}
                                            <p class="muted" style="font-size: 12px;">{format!("Konteks: {}", card.context)}</p>
                                            <div style="display: flex; gap: 8px;">
                                                <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_adv.clone(); store.update(|s| { s.advance_progress(&id); }); })>"Maju"</PawsButton>
                                                {running.then(|| view! { <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_int.clone(); store.update(|s| { s.interrupt_progress(&id); }); })>"Jeda"</PawsButton> })}
                                                {paused.then(|| view! { <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| { let id = id_res.clone(); store.update(|s| { s.resume_progress(&id); }); })>"Lanjutkan"</PawsButton> })}
                                            </div>
                                        </PawsCard>
                                        </div>
                                    }
                                })
                                .collect::<Vec<_>>()
                        }}
                    </PawsCard>

                    <form
                        class="composer"
                        on:submit=move |ev| {
                            ev.prevent_default();
                            send_submit.run(());
                        }
                        on:keydown=move |ev| {
                            if ev.key() == "Escape" {
                                mention_suppressed.set(true);
                            }
                        }
                    >
                        {move || reply_to.get().map(|(_, sender)| view! {
                            <p class="muted" style="margin: 0; font-size: 12px">
                                {"Membalas "}{sender}
                                " "
                                <PawsButton variant="outline" size="sm" on_click=Callback::new(move |_| reply_to.set(None))>"Batal"</PawsButton>
                            </p>
                        })}
                        <Show when=move || !suggestions().is_empty() fallback=|| ()>
                            <div style="background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 4px; display: flex; flex-direction: column; gap: 2px">
                                <For
                                    each=move || suggestions()
                                    key=|(name, _)| name.clone()
                                    children=move |(name, color)| {
                                        let pick_name = name.clone();
                                        let label = format!("@{name}");
                                        view! {
                                            <button
                                                type="button"
                                                class="btn"
                                                style="text-align: left; border: none"
                                                on:click=move |_| {
                                                    let current = draft.get();
                                                    if let Some(at) = current.rfind('@') {
                                                        let mut next = current[..at].to_string();
                                                        next.push_str(&format!("@{pick_name} "));
                                                        draft.set(next);
                                                    }
                                                }
                                            >
                                                <span style=format!("color: {color}; font-weight: 600")>{label}</span>
                                            </button>
                                        }
                                    }
                                />
                            </div>
                        </Show>
                        <div style="display: flex; gap: 8px">
                            <PawsInput value=draft placeholder="Tulis pesan..."/>
                            <PawsButton variant="primary" on_click=send>"Kirim"</PawsButton>
                        </div>
                        <span class="composer-hint">"Enter kirim, Shift+Enter baris baru, @ untuk panggil anggota dan agent"</span>
                    </form>
                </section>

                <aside class="room-context card">
                    <h2 class="panel-title">{format!("#{}", room_name())}</h2>
                    <p><strong>"Proyek: "</strong>{project_name()}</p>
                    <p><Badge text=project_status() tone="success"/></p>
                    <h3 class="panel-subtitle">"Dokumen terkait"</h3>
                    <For
                        each=move || store.with(|s| {
                            s.documents()
                                .into_iter()
                                .filter(|d| d.project_id == project_id())
                                .map(|d| d.title)
                                .collect::<Vec<String>>()
                        })
                        key=|title| title.clone()
                        children=move |title| {
                            view! { <p class="muted">{title}</p> }
                        }
                    />
                    <h3 class="panel-subtitle">"Anggota"</h3>
                    <For
                        each=move || store.with(|s| s.members())
                        key=|m| m.id
                        children=move |member| {
                            let dot = match member.presence {
                                Presence::Online => "presence-dot online",
                                Presence::Working => "presence-dot working",
                                Presence::Away => "presence-dot away",
                                Presence::Offline => "presence-dot offline",
                            };
                            view! {
                                <div class="list-row">
                                    <Avatar name=member.name color=member.color size=26/>
                                    <span class="list-row-title">{member.name}</span>
                                    <span class="list-row-meta">{move || {
                                        let inbox = store.with(|s| s.inbox_count(member.id));
                                        format!("{} · inbox {}", member.presence.label(), inbox)
                                    }}</span>
                                    <span class=dot/>
                                </div>
                            }
                        }
                    />
                    <h3 class="panel-subtitle">"Inbox agent"</h3>
                    <For
                        each=move || store.with(|s| s.agents())
                        key=|a| a.id.to_string()
                        children=move |agent| {
                            let inbox = store.with(|s| s.inbox_count(agent.id));
                            let channel_href = format!("/channel/{}", agent.id);
                            view! {
                                <div class="list-row">
                                    <A href=channel_href attr:class="list-row-title">{agent.name}</A>
                                    <span class="list-row-meta">{format!("inbox {}", inbox)}</span>
                                </div>
                            }
                        }
                    />
                    <h3 class="panel-subtitle">"Activity"</h3>
                    <p class="panel-foot">"Ditampilkan dari data di store bersama, bukan presence live."</p>
                    <For
                        each=move || {
                            let mut items: Vec<(String, String, String)> = Vec::new();
                            let mut msgs = store.with(|s| s.messages_for_room(&room_id()));
                            msgs.reverse();
                            msgs.truncate(5);
                            for m in msgs {
                                items.push((
                                    format!("{} mengirim pesan", m.sender),
                                    paws_core::format_relative_time(m.created_at, now.get()),
                                    m.id.clone(),
                                ));
                            }
                            let tasks = store.with(|s| s.tasks_for_project(&project_id()));
                            let count = |status: paws_core::TaskStatus| {
                                tasks.iter().filter(|t| t.status == status).count()
                            };
                            items.push((
                                format!(
                                    "Board: {} Todo, {} In Progress, {} Review, {} Done",
                                    count(paws_core::TaskStatus::Todo),
                                    count(paws_core::TaskStatus::InProgress),
                                    count(paws_core::TaskStatus::Review),
                                    count(paws_core::TaskStatus::Done),
                                ),
                                "dari store bersama".to_string(),
                                "board-summary".to_string(),
                            ));
                            items
                        }
                        key=|(_, _, id)| id.clone()
                        children=move |(what, when, _)| {
                            view! {
                                <div class="list-row">
                                    <span class="list-row-title">{what}</span>
                                    <span class="list-row-meta">{when}</span>
                                </div>
                            }
                        }
                    />
                    <p class="panel-foot">
                        <A href=board_href()>"Lihat Board proyek ini"</A>
                    </p>
                </aside>
            </div>

            // Phase 18: ConfirmModal dipertahankan di sini, bukan
            // PawsDialog. ConfirmModal menutup lewat klik backdrop,
            // sedangkan PawsDialog 0.4.1 tidak me-reset `show` saat
            // dialog native ditutup Esc/backdrop, sehingga hapus
            // kedua sesudah tutup begitu tidak akan membuka lagi.
            <ConfirmModal
                show=delete_show
                title="Hapus pesan ini?"
                body="Pesan dihapus permanen dari room dan tidak bisa dikembalikan."
                confirm_label="Hapus"
                on_confirm=Callback::new(move |_| {
                    if let Some(id) = delete_target.get() {
                        store.update(|s| { s.delete_message(&id); });
                        editing_msg.set(None);
                        delete_target.set(None);
                    }
                })
            />
        </div>
    }
}
