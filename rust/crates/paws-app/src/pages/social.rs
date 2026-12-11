use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{MemoryStore, SocialPostStatus, WorkspaceStore};

use crate::components::{Badge, PageHeader};
use crate::sync;

/// One Sebarin account, as `/api/social/accounts` returns it
/// (`GET /v1/accounts` in Sebarin: id, platform, username,
/// display_name, status). The label is the display name when
/// Sebarin has one, else the username, else the platform.
#[derive(Clone, Debug, Default)]
struct SocialAccountView {
    id: String,
    platform: String,
    label: String,
}

fn parse_accounts(value: &serde_json::Value) -> Vec<SocialAccountView> {
    value
        .get("accounts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|a| {
                    let platform = a
                        .get("platform")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let label = a
                        .get("display_name")
                        .and_then(|v| v.as_str())
                        .or_else(|| a.get("username").and_then(|v| v.as_str()))
                        .map(str::to_string)
                        .unwrap_or_else(|| platform.clone());
                    SocialAccountView {
                        id: a
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        platform,
                        label,
                    }
                })
                .filter(|a| !a.id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `datetime-local` gives `2026-11-22T10:00` with no zone. Sebarin
/// wants RFC 3339, so the value is read as WIB (Asia/Jakarta,
/// Arya's timezone) and `:00+07:00` is appended.
fn to_rfc3339_wib(local: &str) -> Option<String> {
    let local = local.trim();
    if local.len() == 16 && local.as_bytes().get(10) == Some(&b'T') {
        Some(format!("{local}:00+07:00"))
    } else {
        None
    }
}

fn status_tone(status: &SocialPostStatus) -> &'static str {
    match status {
        SocialPostStatus::Draft => "warning",
        SocialPostStatus::Approved => "info",
        SocialPostStatus::Scheduled => "info",
        SocialPostStatus::Published => "success",
        SocialPostStatus::Partial => "warning",
        SocialPostStatus::Failed => "danger",
        SocialPostStatus::Canceled => "warning",
        SocialPostStatus::Rejected => "danger",
    }
}

/// Sosial (Fase 07): schedule and publish through Sebarin.
///
/// The flow is the whole point of this page: a draft is created
/// here (or from a Room message, "Jadikan draft sosial"), waits
/// for the Persetujuan decision, and only then does the server
/// watcher create it in Sebarin (`POST /v1/posts`). The watcher
/// reads the status back (`GET /v1/posts/{id}`) and the draft
/// card shows it. Nothing on this page publishes directly: the
/// browser never calls Sebarin, and a draft with no approval never
/// leaves Paws.
///
/// Live status is honest, not demo: while `SEBARIN_API_KEY` is
/// unset the server answers "Belum dikonfigurasi". When configured
/// but unreachable, the page shows the server's own error text
/// instead of a hardcoded claim (Phase 10).
#[component]
pub fn SocialPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let social_status = RwSignal::new(None::<serde_json::Value>);
    let accounts = RwSignal::new(Vec::<SocialAccountView>::new());
    let accounts_error = RwSignal::new(None::<String>);
    // Composer state.
    let content = RwSignal::new(String::new());
    let scheduled = RwSignal::new(String::new());
    let selected = RwSignal::new(Vec::<String>::new());
    let create_notice = RwSignal::new(None::<String>);
    let create_error = RwSignal::new(None::<String>);
    let cancel_error = RwSignal::new(None::<String>);

    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(value) = sync::fetch_social_status().await {
                social_status.set(Some(value));
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_social_accounts().await {
                Ok(value) => accounts.set(parse_accounts(&value)),
                Err(e) => accounts_error.set(Some(e)),
            }
        });
    });

    let create_draft = move |_| {
        let text = content.get();
        if text.trim().is_empty() {
            create_error.set(Some("Tulis dulu isi postingannya.".to_string()));
            return;
        }
        let ids = selected.get();
        let platforms: Vec<String> = accounts
            .get()
            .iter()
            .filter(|a| ids.contains(&a.id))
            .map(|a| a.platform.clone())
            .collect();
        let when = to_rfc3339_wib(&scheduled.get());
        let mut created = String::new();
        store.update(|s| {
            created = s.add_social_post(&text, ids, platforms, when, "Komposer");
        });
        create_notice.set(Some(format!(
            "Draft {created} dibuat, menunggu persetujuan di Persetujuan."
        )));
        create_error.set(None);
        content.set(String::new());
        scheduled.set(String::new());
        selected.set(vec![]);
    };

    // Cancel a post Sebarin already holds (`Scheduled`): the server
    // cancels it there, then the local draft flips to Canceled
    // immediately instead of waiting for the watcher's next poll.
    // A draft Sebarin has not seen yet is canceled locally instead.
    let cancel_scheduled = move |draft_id: String| {
        leptos::task::spawn_local(async move {
            match sync::post_social_cancel(&draft_id).await {
                Ok(()) => {
                    store.update(|s| {
                        s.record_sebarin_status(&draft_id, SocialPostStatus::Canceled, None);
                    });
                    cancel_error.set(None);
                    create_notice.set(Some(format!("{draft_id} dibatalkan di Sebarin.")));
                }
                Err(e) => cancel_error.set(Some(e)),
            }
        });
    };

    view! {
        <div class="page">
            <PageHeader title="Sosial" subtitle="Jadwalkan dan publikasikan lewat Sebarin, setelah persetujuan."/>
            <p class="muted">"Draft dibuat di sini atau dari Room, menunggu keputusan di Persetujuan, baru dikirim ke Sebarin oleh server. Status dibaca balik dari Sebarin dan tampil di kartu draft."</p>
            <Show when=move || {
                social_status.get().map(|st| {
                    let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                    let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                    configured && !reachable
                }).unwrap_or(false)
            }>
                <p style="color: var(--danger-text);">{move || social_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
            </Show>
            <Show when=move || accounts.get().is_empty() fallback=|| ()>
                <p class="muted">"Belum ada akun Sebarin yang terhubung. Akun ditambahkan di Sebarin (dashboard Sebarin), lalu muncul di sini sebagai pilihan target draft."</p>
            </Show>

            <section class="card">
                <h2 class="panel-title">"Sebarin"</h2>
                <div class="list-row">
                    <span class="list-row-title">"Status"</span>
                    <Show
                        when=move || social_status.get().is_some()
                        fallback=move || view! { <Badge text="Memeriksa..." tone="info"/> }
                    >
                        {move || {
                            let st = social_status.get().unwrap_or_default();
                            let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                            if configured && reachable {
                                view! { <Badge text="Terhubung" tone="success"/> }
                            } else if configured {
                                view! { <Badge text="Tidak terjangkau" tone="warning"/> }
                            } else {
                                view! { <Badge text="Belum dikonfigurasi" tone="warning"/> }
                            }
                        }}
                    </Show>
                </div>
                <Show when=move || {
                    social_status.get().and_then(|st| {
                        st.get("account_count").and_then(|v| v.as_u64())
                    }).is_some()
                }>
                    <p class="muted">{move || {
                        let n = social_status.get().and_then(|st| st.get("account_count").and_then(|v| v.as_u64())).unwrap_or(0);
                        format!("{n} akun terhubung di Sebarin")
                    }}</p>
                </Show>
                <Show when=move || {
                    social_status.get().and_then(|st| {
                        let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                        let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                        (configured && !reachable)
                            .then(|| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string))
                            .flatten()
                    }).is_some()
                }>
                    <p style="color: var(--danger-text);">{move || social_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                </Show>
                <Show when=move || {
                    social_status.get().map(|st| !st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false)).unwrap_or(false)
                }>
                    <p class="muted">"Belum dikonfigurasi: atur SEBARIN_API_KEY di env server, lalu restart. Draft tetap bisa dibuat dan disetujui, tapi tidak dikirim sampai kunci dipasang."</p>
                </Show>
                <Show when=move || accounts_error.get().is_some()>
                    <p style="color: var(--danger-text);">{move || accounts_error.get().unwrap_or_default()}</p>
                </Show>
            </section>

            <section class="card" style="margin-top: 16px;">
                <h2 class="panel-title">"Buat draft"</h2>
                <div style="display: flex; flex-direction: column; gap: 8px;">
                    <textarea
                        rows=4
                        placeholder="Tulis postingan..."
                        prop:value=move || content.get()
                        on:input=move |ev| content.set(event_target_value(&ev))
                    />
                    <label class="muted" style="font-size: 12px">
                        "Jadwal (WIB, kosong berarti segera setelah disetujui)"
                        <input
                            type="datetime-local"
                            prop:value=move || scheduled.get()
                            on:input=move |ev| scheduled.set(event_target_value(&ev))
                        />
                    </label>
                    <Show when=move || !accounts.get().is_empty() fallback=move || view! {
                        <p class="muted">"Belum ada akun Sebarin yang bisa dipilih. Draft tetap bisa dibuat; pilih akun di kartu draft setelah akun terhubung."</p>
                    }>
                        <div style="display: flex; gap: 12px; flex-wrap: wrap;">
                            <For
                                each=move || accounts.get()
                                key=|a| a.id.clone()
                                children=move |account| {
                                    let id = account.id.clone();
                                    let id_toggle = id.clone();
                                    view! {
                                        <label style="display: flex; gap: 4px; align-items: center; font-size: 13px;">
                                            <input
                                                type="checkbox"
                                                prop:checked=move || selected.get().contains(&id)
                                                on:change=move |_| {
                                                    selected.update(|sel| {
                                                        if sel.contains(&id_toggle) {
                                                            sel.retain(|x| x != &id_toggle);
                                                        } else {
                                                            sel.push(id_toggle.clone());
                                                        }
                                                    });
                                                }
                                            />
                                            {format!("{} ({})", account.label, account.platform)}
                                        </label>
                                    }
                                }
                            />
                        </div>
                    </Show>
                    <div style="display: flex; gap: 8px;">
                        <button class="btn btn-primary" on:click=create_draft>"Buat draft"</button>
                    </div>
                    <Show when=move || create_notice.get().is_some()>
                        <p style="color: var(--success);">{move || create_notice.get().unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || create_error.get().is_some()>
                        <p style="color: var(--danger-text);">{move || create_error.get().unwrap_or_default()}</p>
                    </Show>
                </div>
            </section>

            <Show when=move || cancel_error.get().is_some()>
                <p style="color: var(--danger-text); margin-top: 12px;">{move || cancel_error.get().unwrap_or_default()}</p>
            </Show>

            <div class="stagger" style="margin-top: 16px;">
                <For
                    each=move || {
                        let mut posts = store.with(|s| s.social_posts());
                        posts.reverse();
                        posts
                    }
                    key=|p| p.id.clone()
                    children=move |post| {
                        // Clone every field the view needs up front:
                        // each `move` closure below captures its own
                        // copy, the way room.rs clones msg ids per
                        // button, so no closure steals `post` from
                        // the next one.
                        let status = post.status.clone();
                        let is_draft = status == SocialPostStatus::Draft;
                        let is_scheduled = status == SocialPostStatus::Scheduled;
                        let can_cancel_local = status == SocialPostStatus::Draft
                            || status == SocialPostStatus::Approved;
                        let draft_id_acct = post.id.clone();
                        let draft_id_sched = post.id.clone();
                        let draft_id_cancel = post.id.clone();
                        let draft_id_server = post.id.clone();
                        let content_text = post.content.clone();
                        let created_text = post.created_at.clone();
                        let platforms_text = if post.platforms.is_empty() {
                            "akun belum dipilih".to_string()
                        } else {
                            post.platforms.join(", ")
                        };
                        let schedule_text = post
                            .scheduled_at
                            .clone()
                            .map(|w| format!(" · Jadwal: {w}"))
                            .unwrap_or_default();
                        let sebarin_text = post
                            .sebarin_post_id
                            .clone()
                            .map(|id| format!(" · Sebarin: {id}"))
                            .unwrap_or_default();
                        let error_present = post.error.is_some();
                        let error_text = post.error.clone().unwrap_or_default();
                        let approval_text = post.approval_id.clone();
                        let account_ids = post.account_ids.clone();
                        let tone = status_tone(&status);
                        let label = status.label();
                        let sched_initial: String = post
                            .scheduled_at
                            .clone()
                            .unwrap_or_default()
                            .chars()
                            .take(16)
                            .collect();
                        let sched_input = RwSignal::new(sched_initial);
                        view! {
                            <article class="card">
                                <div style="display: flex; gap: 8px; align-items: center;">
                                    <strong>{post.id.clone()}</strong>
                                    <Badge text=label.to_string() tone=tone/>
                                    <span class="list-row-meta">{created_text}</span>
                                </div>
                                <p class="message-text" style="margin-top: 8px;">{content_text}</p>
                                <p class="muted" style="font-size: 12px;">
                                    {format!("Target: {platforms_text}")}
                                    {schedule_text}
                                    {sebarin_text}
                                </p>
                                {error_present.then(|| view! {
                                    <p style="color: var(--danger-text); font-size: 13px;">{error_text}</p>
                                })}
                                {is_draft.then(|| view! {
                                    <div style="display: flex; gap: 12px; flex-wrap: wrap; margin-top: 8px;">
                                        <For
                                            each=move || accounts.get()
                                            key=|a| a.id.clone()
                                            children=move |account| {
                                                let id = account.id.clone();
                                                let id_toggle = id.clone();
                                                let draft_accounts = account_ids.clone();
                                                let draft_id_acct = draft_id_acct.clone();
                                                view! {
                                                    <label style="display: flex; gap: 4px; align-items: center; font-size: 13px;">
                                                        <input
                                                            type="checkbox"
                                                            prop:checked=draft_accounts.contains(&id)
                                                            on:change=move |_| {
                                                                let mut ids = store.with(|s| {
                                                                    s.social_post(&draft_id_acct).map(|p| p.account_ids).unwrap_or_default()
                                                                });
                                                                if ids.contains(&id_toggle) {
                                                                    ids.retain(|x| x != &id_toggle);
                                                                } else {
                                                                    ids.push(id_toggle.clone());
                                                                }
                                                                let platforms: Vec<String> = accounts
                                                                    .get()
                                                                    .iter()
                                                                    .filter(|a| ids.contains(&a.id))
                                                                    .map(|a| a.platform.clone())
                                                                    .collect();
                                                                store.update(|s| {
                                                                    s.set_social_accounts(&draft_id_acct, ids, platforms);
                                                                });
                                                            }
                                                        />
                                                        {format!("{} ({})", account.label, account.platform)}
                                                    </label>
                                                }
                                            }
                                        />
                                    </div>
                                    <div style="display: flex; gap: 8px; align-items: center; margin-top: 8px;">
                                        <input
                                            type="datetime-local"
                                            prop:value=move || sched_input.get()
                                            on:input=move |ev| sched_input.set(event_target_value(&ev))
                                        />
                                        <button
                                            class="btn"
                                            on:click=move |_| {
                                                let when = to_rfc3339_wib(&sched_input.get());
                                                store.update(|s| {
                                                    s.set_social_schedule(&draft_id_sched, when);
                                                });
                                            }
                                        >"Simpan jadwal"</button>
                                    </div>
                                })}
                                <div style="display: flex; gap: 8px; margin-top: 12px; flex-wrap: wrap;">
                                    {is_draft.then(|| view! {
                                        <A href="/approvals" attr:class="btn btn-primary">"Lihat di Persetujuan"</A>
                                    })}
                                    {can_cancel_local.then(|| view! {
                                        <button
                                            class="btn"
                                            on:click=move |_| {
                                                store.update(|s| {
                                                    s.cancel_social_draft(&draft_id_cancel);
                                                });
                                            }
                                        >"Batalkan draft"</button>
                                    })}
                                    {is_scheduled.then(|| view! {
                                        <button
                                            class="btn"
                                            on:click=move |_| cancel_scheduled(draft_id_server.clone())
                                        >"Batalkan di Sebarin"</button>
                                    })}
                                </div>
                                <p class="muted" style="font-size: 12px; margin-top: 8px;">
                                    {format!("Persetujuan: {approval_text}")}
                                </p>
                            </article>
                        }
                    }
                />
            </div>
        </div>
    }
}
