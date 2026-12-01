use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{AgentStatus, MemoryStore, QueueStatus, WorkspaceStore};

use crate::components::{agent_pose, Badge, PageHeader};

/// Agent Directory, Phase 10: the 6 system specialist agents,
/// each card linking to its own profile page. Capabilities and
/// tools come from the stored agent definition (editable on the
/// profile page); queue and ownership are live. Poses are the
/// locked FigCraft v15 crops from /assets/ (Code Agent is the
/// wizard). There is no "Tambah" template: the team is the 6
/// system agents, and new agents are not created from the UI.
#[component]
pub fn AgentsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let active = move || {
        store.with(|s| {
            s.agents()
                .iter()
                .filter(|a| a.status == AgentStatus::Active)
                .count()
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Agent Directory" subtitle="P.A.W.S., Project and Agent Workspace System, 6 agent spesialis."/>
            <p class="muted">"Tim agent sistem, 6 spesialis. Klik kartu untuk membuka halaman profil per agent: kemampuan, tools, dan instruksi bisa diubah di sana dan tersimpan."</p>

            <p class="muted">{move || format!("6 agent, {} aktif", active())}</p>

            <div class="agent-grid stagger">
                <For
                    each=move || store.with(|s| s.agents())
                    key=|a| a.id
                    children=move |agent| {
                        let edge = format!("border-left: 4px solid {}", agent.color);
                        let status_tone = if agent.status == AgentStatus::Active { "success" } else { "" };
                        let href = format!("/agents/{}", agent.id);
                        let channel_href = format!("/channel/{}", agent.id);
                        view! {
                            <article class="card agent-card" style=edge>
                                <A href=href attr:class="agent-card-link">
                                    <div class="agent-head">
                                        <img src=format!("/assets/{}.png", agent_pose(agent.id)) alt=format!("Pose Mochi {}", agent.name) width=40 height=40 style="width: 40px; height: 40px; object-fit: contain; flex-shrink: 0;"/>
                                        <div>
                                            <h2 class="panel-title">{agent.name}</h2>
                                            <Badge text=agent.status.label() tone=status_tone/>
                                        </div>
                                    </div>
                                    <p class="muted">{agent.specialty}</p>
                                    <h3 class="panel-subtitle">"TANGGUNG JAWAB"</h3>
                                    <ul class="agent-list">
                                        <For
                                            each=move || {
                                                let def = store.with(|s| s.agent_definition(agent.id));
                                                def.capabilities
                                            }
                                            key=|r| r.clone()
                                            children=move |item| view! { <li>{item}</li> }
                                        />
                                    </ul>
                                    <h3 class="panel-subtitle">"TOOLS"</h3>
                                    <p>
                                        <For
                                            each=move || {
                                                let def = store.with(|s| s.agent_definition(agent.id));
                                                def.tools
                                            }
                                            key=|t| t.clone()
                                            children=move |tool| view! { <span class="chip">{tool}</span> }
                                        />
                                    </p>
                                    <h3 class="panel-subtitle">"TUGAS SAAT INI"</h3>
                                    <p>{agent.current_task}</p>
                                    {agent.progress.map(|p| view! {
                                        <span class="progress progress-wide">
                                            <span class="progress-bar" style=format!("width: {p}%")/>
                                        </span>
                                    })}
                                </A>
                                    {move || {
                                        let name = agent.name.to_string();
                                        let queue = store.with(|s| s.queue_for_agent(&name));
                                        let running = queue.iter().filter(|q| q.status == QueueStatus::Running).count();
                                        let waiting = queue.iter().filter(|q| q.status == QueueStatus::Queued).count();
                                        let paused = queue.iter().filter(|q| q.status == QueueStatus::Paused).count();
                                        let owned = store.with(|s| s.task_owners().into_iter().filter(|o| o.owner == name && o.state == paws_core::OwnerState::Active).count());
                                        let first_action = queue.iter().find(|q| matches!(q.status, QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused)).cloned();
                                        let inbox = store.with(|s| s.inbox_count(agent.id));
                                        let qid_pause = first_action.clone().map(|q| q.id.clone());
                                        let qid_resume = first_action.clone().map(|q| q.id.clone());
                                        let qid_cancel = first_action.clone().map(|q| q.id.clone());
                                        let first_title = first_action.clone().map(|q| q.title.clone()).unwrap_or_default();
                                        view! {
                                            <div>
                                                {if owned > 0 {
                                                    view! { <p class="muted">{format!("{} tugas", owned)}</p> }.into_any()
                                                } else {
                                                    view! { <p class="muted">"Belum memiliki tugas."</p> }.into_any()
                                                }}
                                                <h3 class="panel-subtitle">"ANTREAN FIFO"</h3>
                                                <p class="muted" style="font-size: 12px;">{format!("{} berjalan · {} menunggu · {} dijeda · inbox {} belum dibaca", running, waiting, paused, inbox)}</p>
                                                {first_action.map(|item| {
                                                    let show_pause = matches!(item.status, QueueStatus::Queued | QueueStatus::Running);
                                                    let show_resume = item.status == QueueStatus::Paused;
                                                    view! {
                                                        <div style="display: flex; gap: 6px; flex-wrap: wrap; align-items: center;">
                                                            <span class="muted" style="font-size: 12px;">{format!("{} · {}", item.title, item.status.label())}</span>
                                                            {show_pause.then(|| view! {
                                                                <button class="btn" on:click=move |ev| { ev.stop_propagation(); let id = qid_pause.clone().unwrap_or_default(); store.update(|s| { s.pause_queue_item(&id); }); }>"Jeda"</button>
                                                            })}
                                                            {show_resume.then(|| view! {
                                                                <button class="btn" on:click=move |ev| { ev.stop_propagation(); let id = qid_resume.clone().unwrap_or_default(); store.update(|s| { s.resume_queue_item(&id); }); }>"Lanjutkan"</button>
                                                            })}
                                                            <button class="btn" on:click=move |ev| { ev.stop_propagation(); let id = qid_cancel.clone().unwrap_or_default(); store.update(|s| { s.cancel_queue_item(&id); }); }>"Batalkan"</button>
                                                        </div>
                                                    }
                                                })}
                                                <span style="display: none;">{first_title}</span>
                                                <div style="margin-top: 8px;">
                                                    <A href=channel_href.clone() attr:class="btn">"Channel 1:1"</A>
                                                </div>
                                            </div>
                                        }
                                    }}
                                </article>
                        }
                    }
                />
            </div>

            <p class="muted">"Setiap agent punya halaman profil sendiri, klik kartu untuk melihat kemampuan, tools, instruksi, dan permission. Panggil agent di Room dengan @NamaAgent, atau delegasikan langsung dari halaman " <A href="/delegate">"Tanya agent"</A> ". Persetujuan menunggu ada di " <A href="/approvals">"Persetujuan"</A> "."</p>
            <p class="muted">"Semua agent terjangkau di Room, Meow juga lewat Telegram (label saja, bukan integrasi)."</p>
        </div>
    }
}
