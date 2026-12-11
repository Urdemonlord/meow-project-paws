use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{EmailDetail, EmailMessage, MemoryStore, WorkspaceStore};

use crate::components::{Badge, ConfirmModal, PageHeader};
use crate::sync;

const FOLDERS: [(&str, &str); 4] = [
    ("inbox", "Inbox"),
    ("sent", "Terkirim"),
    ("drafts", "Draf"),
    ("trash", "Sampah"),
];

/// One string field out of the IRIS status object. The Mail page
/// reads the status signal per node (each `move ||` closure
/// captures only the `Copy` signal), so no computed `String` is
/// ever moved into a reactive closure: that shape fails to
/// compile (`FnOnce`) and is why this helper exists.
fn status_str(status: &serde_json::Value, key: &str) -> String {
    status
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn status_bool(status: &serde_json::Value, key: &str) -> bool {
    status.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Mail (IRIS integration, Fase 06): inbox, read, compose, and
/// email-to-task, all through the Paws server (`/api/mail/*`),
/// which proxies the verified IRIS webmail API.
///
/// Honest states, in order:
/// - IRIS not configured on the server → a panel naming the env
///   vars the server needs. Turnstile is gone (removed 22 Nov
///   2026): live IRIS login needs no Turnstile, so the panel no
///   longer claims a Turnstile blocker. No demo mailbox, no fake
///   messages.
/// - Configured but unreachable → the server's own error text.
/// - Configured and reachable → the real IRIS list for the
///   configured mailbox.
///
/// Bodies are fetched live per message and never stored; only the
/// metadata the list returns is upserted into the store (so
/// email-to-task can find the message afterwards). HTML bodies
/// are never rendered: only `text_body` is shown.
#[component]
pub fn MailPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let status = RwSignal::new(None::<serde_json::Value>);
    let folder = RwSignal::new("inbox");
    let messages = RwSignal::new(Vec::<EmailMessage>::new());
    let list_error = RwSignal::new(None::<String>);
    let selected = RwSignal::new(None::<EmailMessage>);
    let detail = RwSignal::new(None::<EmailDetail>);
    let detail_error = RwSignal::new(None::<String>);
    let compose_open = RwSignal::new(false);
    let to = RwSignal::new(String::new());
    let subject = RwSignal::new(String::new());
    let body = RwSignal::new(String::new());
    let send_result = RwSignal::new(None::<String>);
    let send_error = RwSignal::new(None::<String>);
    let sending = RwSignal::new(false);
    let confirm_send = RwSignal::new(false);
    let converted = RwSignal::new(None::<(String, String)>);

    let load_list = move |folder_name: &'static str| {
        folder.set(folder_name);
        selected.set(None);
        detail.set(None);
        detail_error.set(None);
        list_error.set(None);
        leptos::task::spawn_local(async move {
            match sync::fetch_mail_list(folder_name).await {
                Ok(value) => {
                    let mailbox_id = status
                        .get_untracked()
                        .map(|s| status_str(&s, "mailbox_id"))
                        .unwrap_or_default();
                    let mut list: Vec<EmailMessage> =
                        serde_json::from_value(value.get("messages").cloned().unwrap_or_default())
                            .unwrap_or_default();
                    for m in list.iter_mut() {
                        m.mailbox_id = mailbox_id.clone();
                    }
                    messages.set(list);
                }
                Err(e) => list_error.set(Some(e)),
            }
        });
    };

    // Boot: IRIS status first; the list only loads when the server
    // says IRIS is configured.
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(value) = sync::fetch_mail_status().await {
                let configured = status_bool(&value, "configured");
                status.set(Some(value));
                if configured {
                    load_list("inbox");
                }
            } else {
                list_error.set(Some(
                    "Tidak bisa membaca status IRIS dari server.".to_string(),
                ));
            }
        });
    });

    let open_message = move |msg: EmailMessage| {
        selected.set(Some(msg.clone()));
        detail.set(None);
        detail_error.set(None);
        converted.set(None);
        let id = msg.id.clone();
        let summary = msg.clone();
        store.update(|s| {
            s.upsert_email(summary);
            s.mark_email_read(&id);
        });
        leptos::task::spawn_local(async move {
            let _ = sync::post_mail_seen(&id, true).await;
            match sync::fetch_mail_message(&id).await {
                Ok(value) => {
                    let parsed: Option<EmailDetail> =
                        serde_json::from_value(value.get("message").cloned().unwrap_or_default())
                            .ok();
                    match parsed {
                        Some(d) => detail.set(Some(d)),
                        None => detail_error.set(Some(
                            "IRIS menjawab isi pesan yang tidak bisa dibaca.".to_string(),
                        )),
                    }
                }
                Err(e) => detail_error.set(Some(e)),
            }
        });
    };

    let convert_to_task = move || {
        let Some(msg) = selected.get() else { return };
        let title = msg.subject.clone();
        let id = msg.id.clone();
        let mut task_id = None;
        store.update(|s| {
            let pid = s
                .projects()
                .into_iter()
                .next()
                .map(|p| p.id)
                .unwrap_or_else(|| s.add_project("Paws Rewrite"));
            task_id = s.email_to_task(&id, &pid);
        });
        if let Some(task_id) = task_id {
            converted.set(Some((task_id, title)));
        }
    };

    let send_mail = move || {
        let dest = to.get().trim().to_string();
        if dest.is_empty() || sending.get() {
            return;
        }
        let subj = subject.get();
        let text = body.get();
        sending.set(true);
        send_result.set(None);
        send_error.set(None);
        let dest_record = dest.clone();
        let subj_record = subj.clone();
        leptos::task::spawn_local(async move {
            match sync::post_mail_send(&dest, &subj, &text).await {
                Ok(value) => {
                    let pending_id = value
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    // Manual send by Arya: recorded in the Approval
                    // history as decided (ap-mail-*), never pending.
                    store.update(|st| {
                        st.record_manual_mail_send(&dest_record, &subj_record);
                    });
                    send_result.set(Some(format!(
                        "Terkirim ke antrean IRIS (pending {pending_id}). Pesan jalan dari sweeper IRIS sesudah jeda batal 10 detik, dan masuk ke Sent. Tercatat di riwayat Persetujuan."
                    )));
                    to.set(String::new());
                    subject.set(String::new());
                    body.set(String::new());
                }
                Err(e) => send_error.set(Some(e)),
            }
            sending.set(false);
        });
    };

    view! {
        <div class="page">
            <PageHeader title="Mail" subtitle="Inbox IRIS di Paws · baca, kirim, dan jadikan task."/>
            <p class="muted">"Mail membaca dan mengirim lewat API webmail IRIS yang sudah diverifikasi dari sumber IRIS, lewat server Paws. Kirim dari agent atau routine selalu berhenti di Persetujuan dulu; kirim manual Arya di sini dicatat di riwayat Persetujuan."</p>

            <Show
                when=move || status.get().is_some()
                fallback=move || view! { <p class="muted">"Memeriksa status IRIS..."</p> }
            >
                <Show
                    when=move || status.get().map(|s| status_bool(&s, "configured")).unwrap_or(false)
                    fallback=move || view! {
                        <section class="card">
                            <h2 class="panel-title">"IRIS belum dikonfigurasi"</h2>
                            <p>"Server Paws belum punya kredensial IRIS, jadi inbox di sini kosong. Bukan demo, bukan data contoh."</p>
                            <p>"Yang dibutuhkan di env server (lalu restart): "</p>
                            <ul>
                                <li><code>"IRIS_MAILBOX_ID"</code>" — id mailbox IRIS"</li>
                                <li><code>"IRIS_EMAIL"</code>" — alamat login mailbox"</li>
                                <li><code>"IRIS_MAILBOX_PASSWORD"</code>" — kata sandi mailbox (tidak pernah ditulis di kode atau repo)"</li>
                            </ul>
                            <p class="muted">"Login server ke IRIS live tidak butuh Turnstile: Turnstile dicabut 22 Nov 2026, jadi begitu kredensial di atas diisi dan server di-restart, panggilan live bisa jalan. Lihat INTEGRATIONS.md."</p>
                            <button class="btn btn-primary" on:click=move |_| compose_open.update(|v| *v = !*v)>"Tulis email"</button>
                        </section>
                    }
                >
                    <section class="card">
                        <div class="list-row">
                            <span class="list-row-title">
                                "IRIS · "
                                {move || status.get().map(|s| status_str(&s, "email")).unwrap_or_default()}
                            </span>
                            <Show
                                when=move || status.get().map(|s| status_bool(&s, "reachable")).unwrap_or(false)
                                fallback=move || view! { <Badge text="Tidak terjangkau" tone="warning"/> }
                            >
                                <Badge text="Terhubung" tone="success"/>
                            </Show>
                        </div>
                        <Show when=move || !status.get().map(|s| status_str(&s, "last_error")).unwrap_or_default().is_empty()>
                            <p class="muted">{move || status.get().map(|s| status_str(&s, "last_error")).unwrap_or_default()}</p>
                        </Show>
                    </section>

                    <div class="quick-actions" style="margin: 12px 0;">
                        <For
                            each=move || FOLDERS.to_vec()
                            key=|(id, _)| *id
                            children=move |(id, label)| {
                                let active = move || folder.get() == id;
                                view! {
                                    <button
                                        class="pill"
                                        class:pill-primary=active
                                        on:click=move |_| load_list(id)
                                    >{label}</button>
                                }
                            }
                        />
                        <button class="btn btn-primary" on:click=move |_| compose_open.update(|v| *v = !*v)>
                            "Tulis email"
                        </button>
                    </div>

                    <Show when=move || list_error.get().is_some()>
                        <p class="muted">{move || list_error.get().unwrap_or_default()}</p>
                    </Show>

                    <div class="grid-2">
                        <section class="card">
                            <h2 class="panel-title">"Inbox"</h2>
                            <Show
                                when=move || !messages.get().is_empty()
                                fallback=move || view! { <p class="muted">"Tidak ada pesan di folder ini."</p> }
                            >
                                <For
                                    each=move || messages.get()
                                    key=|m| m.id.clone()
                                    children=move |msg| {
                                        let unread = !msg.is_read;
                                        let row = msg.clone();
                                        let row_id = row.id.clone();
                                        view! {
                                            <div
                                                class="list-row"
                                                style=move || if selected.get().map(|s| s.id == row_id).unwrap_or(false) { "cursor: pointer; background: var(--surface-warm);" } else { "cursor: pointer;" }
                                                on:click=move |_| open_message(row.clone())
                                            >
                                                <div class="list-row-title">
                                                    <div style=move || if unread { "font-weight: 600;" } else { "font-weight: 400;" }>
                                                        {msg.subject.clone()}
                                                    </div>
                                                    <div class="muted">{msg.from.clone()}" · "{msg.preview.clone()}</div>
                                                    <div class="muted">{msg.received_at.clone()}</div>
                                                </div>
                                                <Show when=move || unread>
                                                    <Badge text="Belum dibaca" tone="info"/>
                                                </Show>
                                            </div>
                                        }
                                    }
                                />
                            </Show>
                        </section>

                        <section class="card">
                            <h2 class="panel-title">"Pesan"</h2>
                            <Show
                                when=move || selected.get().is_some()
                                fallback=move || view! { <p class="muted">"Pilih satu pesan dari daftar."</p> }
                            >
                                <div>
                                    <h3>{move || selected.get().map(|m| m.subject).unwrap_or_default()}</h3>
                                    <p class="muted">
                                        "Dari: "
                                        {move || selected.get().map(|m| m.from).unwrap_or_default()}
                                        " · "
                                        {move || selected.get().map(|m| m.received_at).unwrap_or_default()}
                                    </p>
                                    <Show when=move || detail_error.get().is_some()>
                                        <p class="muted">{move || detail_error.get().unwrap_or_default()}</p>
                                    </Show>
                                    <Show
                                        when=move || detail.get().is_some()
                                        fallback=move || view! { <p class="muted">"Memuat isi pesan..."</p> }
                                    >
                                        <div>
                                            <pre style="white-space: pre-wrap; font-family: var(--font-ui); font-size: 13px;">{move || detail.get().and_then(|d| d.text_body).unwrap_or_default()}</pre>
                                            <Show when=move || detail.get().and_then(|d| d.html_body).map(|h| !h.trim().is_empty()).unwrap_or(false)>
                                                <p class="muted">"Pesan ini juga punya versi HTML; Paws hanya menampilkan teks polos."</p>
                                            </Show>
                                            <Show when=move || detail.get().map(|d| !d.attachments.is_empty()).unwrap_or(false)>
                                                <p class="muted">
                                                    {move || detail.get().map(|d| d.attachments.len()).unwrap_or(0)}
                                                    " lampiran (unduh dari IRIS, Paws tidak menyimpan lampiran)."
                                                </p>
                                            </Show>
                                        </div>
                                    </Show>
                                    <div style="display: flex; gap: 8px; margin-top: 12px; flex-wrap: wrap;">
                                        <button class="btn btn-primary" on:click=move |_| convert_to_task()>"Jadikan task"</button>
                                        {move || {
                                            let href = store.with(|st| st.projects().into_iter().next().map(|p| format!("/project/{}/board", p.id)).unwrap_or_else(|| "/".to_string()));
                                            view! { <A href=href attr:class="btn">"Lihat Board"</A> }
                                        }}
                                    </div>
                                    <Show when=move || converted.get().is_some()>
                                        <p style="color: var(--success); margin-top: 8px;">
                                            {move || {
                                                let (task_id, title) = converted.get().unwrap_or_default();
                                                format!("Task dibuat di Board: {title} (id {task_id})")
                                            }}
                                        </p>
                                    </Show>
                                </div>
                            </Show>
                        </section>
                    </div>

                </Show>
            </Show>

            <Show when=move || compose_open.get()>
                <section class="card" style="margin-top: 16px;">
                    <h2 class="panel-title">"Tulis email"</h2>
                    <p class="muted">{move || match status.get() { Some(s) if !status_bool(&s, "configured") => "IRIS belum dikonfigurasi di server, jadi kirim akan ditolak server sampai kredensial diisi. Tidak ada yang terkirim dan tidak ada yang tercatat.".to_string(), _ => "Kirim lewat IRIS dari mailbox yang terkonfigurasi. Pesan masuk antrean dengan jeda batal 10 detik, lalu masuk ke Sent IRIS.".to_string() }}</p>
                    <div style="display: flex; flex-direction: column; gap: 8px;">
                        <input
                            type="text"
                            placeholder="Kepada (alamat email)"
                            prop:value=move || to.get()
                            on:input=move |ev| to.set(event_target_value(&ev))
                        />
                        <input
                            type="text"
                            placeholder="Subjek"
                            prop:value=move || subject.get()
                            on:input=move |ev| subject.set(event_target_value(&ev))
                        />
                        <textarea
                            rows=6
                            placeholder="Isi email (teks polos)"
                            prop:value=move || body.get()
                            on:input=move |ev| body.set(event_target_value(&ev))
                        />
                        <div style="display: flex; gap: 8px;">
                            <button
                                class="btn btn-primary"
                                disabled=move || sending.get()
                                on:click=move |_| {
                                    if !to.get().trim().is_empty() {
                                        confirm_send.set(true);
                                    }
                                }
                            >"Kirim"</button>
                            <button class="btn" on:click=move |_| compose_open.set(false)>"Tutup"</button>
                        </div>
                        <Show when=move || send_result.get().is_some()>
                            <p style="color: var(--success);">{move || send_result.get().unwrap_or_default()}</p>
                        </Show>
                        <Show when=move || send_error.get().is_some()>
                            <p style="color: var(--danger-text);">{move || send_error.get().unwrap_or_default()}</p>
                        </Show>
                    </div>
                </section>
            </Show>

            {move || {
                let body = format!("Kepada: {} | Subjek: {}", to.get(), subject.get());
                view! {
                    <ConfirmModal
                        show=confirm_send
                        title="Kirim email ini?"
                        body=body
                        confirm_label="Ya, kirim"
                        on_confirm=Callback::new(move |_| send_mail())
                    />
                }
            }}
        </div>
    }
}
