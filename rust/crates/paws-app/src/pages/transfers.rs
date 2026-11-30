use leptos::prelude::*;
use leptos_router::components::A;
use paws_core::{MemoryStore, TransferDirection, TransferStatus, WorkspaceStore};

use crate::components::{
    PageHeader, PawsBadge, PawsButton, PawsCard, PawsCardContent, PawsCardDescription,
    PawsCardHeader, PawsCardTitle, PawsDialog, PawsInput, PawsSelect, PawsTable, PawsTableBody,
    PawsTableCell, PawsTableHead, PawsTableHeader, PawsTableRow,
};
use crate::sync;

/// One trusted Zapsend host, as `/api/zapsend/hosts` returns it
/// (name, ip, port, fingerprint, pin_set). `pin_set` only says a
/// PIN is stored for the host; the PIN itself never leaves the
/// server. The list also holds address-keyed TOFU entries
/// (`127.0.0.1:53400`) the CLI creates on first sight.
#[derive(Clone, Debug, Default)]
struct ZapsendHostView {
    name: String,
    ip: String,
    port: u16,
    pin_set: bool,
}

fn parse_hosts(value: &serde_json::Value) -> Vec<ZapsendHostView> {
    value
        .get("hosts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|h| ZapsendHostView {
                    name: h
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    ip: h
                        .get("ip")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    port: h.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    pin_set: h.get("pin_set").and_then(|v| v.as_bool()).unwrap_or(false),
                })
                .filter(|h| !h.name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// One file in the outbox/inbox directory, as
/// `/api/zapsend/outbox` and `/api/zapsend/inbox` return it.
#[derive(Clone, Debug, Default)]
struct DirFileView {
    name: String,
    size_bytes: u64,
}

fn parse_dir_files(value: &serde_json::Value) -> Vec<DirFileView> {
    value
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|f| DirFileView {
                    name: f
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    size_bytes: f.get("size_bytes").and_then(|v| v.as_u64()).unwrap_or(0),
                })
                .filter(|f| !f.name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// One device from a discovery scan, as `/api/zapsend/discover`
/// returns it.
#[derive(Clone, Debug, Default)]
struct ZapsendDeviceView {
    alias: String,
    ip: String,
    port: u16,
    fingerprint: String,
}

fn parse_devices(value: &serde_json::Value) -> Vec<ZapsendDeviceView> {
    value
        .get("devices")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|d| ZapsendDeviceView {
                    alias: d
                        .get("alias")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    ip: d
                        .get("ip")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    port: d.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    fingerprint: d
                        .get("fingerprint")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
                .filter(|d| !d.alias.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn format_bytes(n: u64) -> String {
    if n >= 1_048_576 {
        format!("{:.1} MB", n as f64 / 1_048_576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} byte")
    }
}

fn status_tone(status: &TransferStatus) -> &'static str {
    match status {
        TransferStatus::Draft => "warning",
        TransferStatus::Approved => "info",
        TransferStatus::Sent => "success",
        TransferStatus::Failed => "danger",
        TransferStatus::Canceled => "warning",
        TransferStatus::Rejected => "danger",
        TransferStatus::Received => "success",
    }
}

/// Transfer (Fase 08): send files through Zapsend, after approval.
///
/// The flow is the whole point of this page: a draft is created
/// here (a file from the outbox directory + a trusted host),
/// waits for the Persetujuan decision, and only then does the
/// server watcher send it through the `zapsend` CLI
/// (`--json send`). Files that arrive are recorded by the
/// watcher scanning the inbox directory; no approval is needed
/// to receive. Nothing on this page runs the CLI directly: the
/// browser never shells out, and a draft with no approval never
/// leaves Paws.
///
/// Live status is honest, not demo: while the `zapsend` binary
/// is missing the server answers "Belum dikonfigurasi", and a
/// live send is still untested even after configuration, because
/// no receive daemon is running yet and no peer is trusted from
/// the machine that runs Paws (see the server `zapsend.rs` docs).
///
/// Phase 18: migrated to the shared singlestage wrappers
/// (`PawsCard` / `PawsBadge` / `PawsButton` / `PawsInput` /
/// `PawsTable` / `PawsDialog` / `PawsSelect`). The transfer list stays one
/// `PawsCard` per transfer instead of a `PawsTable`: each row
/// carries a manifest block, an error line, and actions, which
/// a table would cramp. The inbox (name + size only) is a
/// `PawsTable`. Cancelling a draft now asks once via
/// `PawsDialog` (previously immediate); the store call is the
/// same `cancel_transfer_draft`. There is no progress bar (a
/// `Transfer` carries no progress field anyway).
#[component]
pub fn TransfersPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let zapsend_status = RwSignal::new(None::<serde_json::Value>);
    let hosts = RwSignal::new(Vec::<ZapsendHostView>::new());
    let hosts_error = RwSignal::new(None::<String>);
    let outbox = RwSignal::new(Vec::<DirFileView>::new());
    let outbox_error = RwSignal::new(None::<String>);
    let devices = RwSignal::new(Vec::<ZapsendDeviceView>::new());
    let discover_error = RwSignal::new(None::<String>);
    let discovering = RwSignal::new(false);
    let inbox = RwSignal::new(Vec::<DirFileView>::new());
    // Composer state.
    let selected_file = RwSignal::new(String::new());
    let selected_host = RwSignal::new(String::new());
    let create_notice = RwSignal::new(None::<String>);
    let create_error = RwSignal::new(None::<String>);
    // Phase 11 (pull): the host to pull from + an optional
    // `--file` filter (empty means pull everything shared).
    let pull_host = RwSignal::new(String::new());
    let pull_filter = RwSignal::new(String::new());
    let pull_notice = RwSignal::new(None::<String>);
    let pull_error = RwSignal::new(None::<String>);

    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(value) = sync::fetch_zapsend_status().await {
                zapsend_status.set(Some(value));
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_zapsend_hosts().await {
                Ok(value) => hosts.set(parse_hosts(&value)),
                Err(e) => hosts_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_zapsend_outbox().await {
                Ok(value) => outbox.set(parse_dir_files(&value)),
                Err(e) => outbox_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            if let Ok(value) = sync::fetch_zapsend_inbox().await {
                inbox.set(parse_dir_files(&value));
            }
        });
    });

    let create_draft = move |_| {
        let file = selected_file.get();
        let host = selected_host.get();
        if file.is_empty() {
            create_error.set(Some("Pilih dulu file dari outbox.".to_string()));
            return;
        }
        if host.is_empty() {
            create_error.set(Some("Pilih dulu perangkat tujuan.".to_string()));
            return;
        }
        let size = outbox
            .get()
            .iter()
            .find(|f| f.name == file)
            .map(|f| f.size_bytes);
        let mut created = String::new();
        store.update(|s| {
            created = s.add_transfer(&file, size, &host, "Komposer");
        });
        if created.is_empty() {
            create_error.set(Some(
                "Draft gagal dibuat: nama file atau tujuan tidak valid.".to_string(),
            ));
            return;
        }
        create_notice.set(Some(format!(
            "Draft {created} dibuat, menunggu persetujuan di Persetujuan."
        )));
        create_error.set(None);
        selected_file.set(String::new());
        selected_host.set(String::new());
    };

    let discover = move |_| {
        discovering.set(true);
        discover_error.set(None);
        leptos::task::spawn_local(async move {
            match sync::post_zapsend_discover(5).await {
                Ok(value) => devices.set(parse_devices(&value)),
                Err(e) => discover_error.set(Some(e)),
            }
            discovering.set(false);
        });
    };

    // Phase 11: a pull draft (Receive transfer + linked
    // Persetujuan item). The watcher only runs the pull after
    // approval, exactly like a send draft.
    let create_pull_draft = move |_| {
        let host = pull_host.get();
        if host.is_empty() {
            pull_error.set(Some("Pilih dulu perangkat sumber.".to_string()));
            return;
        }
        let filter = pull_filter.get();
        let mut created = String::new();
        store.update(|s| {
            created = s.add_pull_transfer(&host, &filter);
        });
        if created.is_empty() {
            pull_error.set(Some("Draft pull gagal dibuat.".to_string()));
            return;
        }
        pull_notice.set(Some(format!(
            "Draft pull {created} dibuat, menunggu persetujuan di Persetujuan."
        )));
        pull_error.set(None);
        pull_host.set(String::new());
        pull_filter.set(String::new());
    };

    view! {
        <div class="page">
            <PageHeader title="Transfer" subtitle="Kirim dan terima file lewat Zapsend, setelah persetujuan."/>
            <p class="muted">"Draft kirim dibuat di sini (file dari outbox + perangkat terpercaya), menunggu keputusan di Persetujuan, baru dikirim ke perangkat itu oleh server lewat CLI Zapsend. Draft pull dibuat di bawah (perangkat terpercaya + filter opsional), juga menunggu persetujuan, baru server menarik file dari folder share perangkat itu ke inbox. File yang masuk dicatat otomatis dari direktori inbox."</p>
            {move || {
                let st = zapsend_status.get();
                match st {
                    None => view! { <p class="muted">"Memeriksa status Zapsend..."</p> }.into_any(),
                    Some(st) => {
                        let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                        let receiver = st.get("receiver").and_then(|v| v.as_bool()).unwrap_or(false);
                        let err = st.get("last_error").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        if configured && receiver {
                            view! { <p class="muted">"Zapsend terhubung, receiver jalan."</p> }.into_any()
                        } else if configured {
                            view! { <p class="auth-error">{format!("Zapsend terkonfigurasi tapi receiver belum jalan. {}", err)}</p> }.into_any()
                        } else {
                            view! { <p class="muted">"Zapsend belum dikonfigurasi di server. Draft tetap bisa dibuat dan disetujui, tapi tidak dikirim sampai dikonfigurasi."</p> }.into_any()
                        }
                    }
                }
            }}

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Zapsend"</PawsCardTitle>
                </PawsCardHeader>
                <PawsCardContent>
                    <div class="list-row">
                        <span class="list-row-title">"Status"</span>
                        <Show
                            when=move || zapsend_status.get().is_some()
                            fallback=move || view! { <PawsBadge text="Memeriksa..." tone="info"/> }
                        >
                            {move || {
                                let st = zapsend_status.get().unwrap_or_default();
                                let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                                let receiver = st.get("receiver").and_then(|v| v.as_bool()).unwrap_or(false);
                                if configured && receiver {
                                    view! { <PawsBadge text="Terhubung" tone="success"/> }
                                } else if configured {
                                    view! { <PawsBadge text="Receiver belum jalan" tone="warning"/> }
                                } else {
                                    view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                }
                            }}
                        </Show>
                    </div>
                    <Show when=move || {
                        zapsend_status.get().and_then(|st| st.get("version").and_then(|v| v.as_str()).map(str::to_string)).is_some()
                    }>
                        <p class="muted">{move || {
                            let v = zapsend_status.get().and_then(|st| st.get("version").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default();
                            format!("zapsend {v}")
                        }}</p>
                    </Show>
                    <Show when=move || {
                        zapsend_status.get().and_then(|st| st.get("host_count").and_then(|v| v.as_u64())).is_some()
                    }>
                        <p class="muted">{move || {
                            let n = zapsend_status.get().and_then(|st| st.get("host_count").and_then(|v| v.as_u64())).unwrap_or(0);
                            format!("{n} perangkat terpercaya di hosts Zapsend")
                        }}</p>
                    </Show>
                    <Show when=move || {
                        zapsend_status.get().map(|st| !st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false)).unwrap_or(false)
                    }>
                        <p class="muted">"Belum dikonfigurasi: binary zapsend tidak ditemukan di mesin server (atur ZAPSEND_BIN di env server, lalu restart). Draft tetap bisa dibuat dan disetujui, tapi tidak dikirim sampai binary dipasang."</p>
                    </Show>
                    <Show when=move || {
                        zapsend_status.get().and_then(|st| {
                            let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let receiver = st.get("receiver").and_then(|v| v.as_bool()).unwrap_or(false);
                            (configured && !receiver)
                                .then(|| "Receiver belum jalan di mesin server: jalankan `zapsend receive` (lihat docs/agent-fleet.md Zapsend) supaya file bisa masuk ke inbox.".to_string())
                        }).is_some()
                    }>
                        <p class="muted">"Receiver belum jalan di mesin server: jalankan `zapsend receive` (lihat docs/agent-fleet.md Zapsend) supaya file bisa masuk ke inbox."</p>
                    </Show>
                    <Show when=move || {
                        zapsend_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).is_some()
                    }>
                        <p class="auth-error">{move || zapsend_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || hosts_error.get().is_some()>
                        <p class="auth-error">{move || hosts_error.get().unwrap_or_default()}</p>
                    </Show>
                </PawsCardContent>
            </PawsCard>

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Buat draft kirim"</PawsCardTitle>
                </PawsCardHeader>
                <PawsCardContent>
                    <div class="composer">
                        <Show when=move || !outbox.get().is_empty() fallback=move || view! {
                            <p class="muted">"Outbox kosong: belum ada file yang bisa dikirim. Letakkan file di direktori outbox server (ZAPSEND_OUTBOX_DIR), lalu muat ulang halaman ini."</p>
                        }>
                            <label class="muted">
                                "File dari outbox"
                                <PawsSelect
                                    value=selected_file
                                    aria_label="File dari outbox".to_string()
                                    options=Signal::derive(move || {
                                        let mut opts = vec![("".to_string(), "-- pilih file --".to_string())];
                                        opts.extend(outbox.get().into_iter().map(|f| {
                                            let label = format!("{} ({})", f.name, format_bytes(f.size_bytes));
                                            (f.name.clone(), label)
                                        }));
                                        opts
                                    })
                                />
                            </label>
                        </Show>
                        <Show when=move || !hosts.get().is_empty() fallback=move || view! {
                            <p class="muted">"Belum ada perangkat terpercaya. Daftarkan dulu di mesin server dengan `zapsend trust <nama> --ip <alamat>`."</p>
                        }>
                            <label class="muted">
                                "Perangkat tujuan"
                                <PawsSelect
                                    value=selected_host
                                    aria_label="Perangkat tujuan".to_string()
                                    options=Signal::derive(move || {
                                        let mut opts = vec![("".to_string(), "-- pilih perangkat --".to_string())];
                                        opts.extend(hosts.get().into_iter().map(|h| {
                                            let pin = if h.pin_set { " · PIN tersimpan" } else { "" };
                                            let label = format!("{} ({}:{}){pin}", h.name, h.ip, h.port);
                                            (h.name.clone(), label)
                                        }));
                                        opts
                                    })
                                />
                            </label>
                        </Show>
                        <Show when=move || outbox_error.get().is_some()>
                            <p class="auth-error">{move || outbox_error.get().unwrap_or_default()}</p>
                        </Show>
                        <div class="quick-actions">
                            <PawsButton variant="primary" on_click=Callback::new(create_draft)>"Buat draft kirim"</PawsButton>
                            <PawsButton disabled=move || discovering.get() on_click=Callback::new(discover)>"Cari perangkat"</PawsButton>
                        </div>
                        <Show when=move || create_notice.get().is_some()>
                            <p class="text-success">{move || create_notice.get().unwrap_or_default()}</p>
                        </Show>
                        <Show when=move || create_error.get().is_some()>
                            <p class="auth-error">{move || create_error.get().unwrap_or_default()}</p>
                        </Show>
                        <Show when=move || discover_error.get().is_some()>
                            <p class="auth-error">{move || discover_error.get().unwrap_or_default()}</p>
                        </Show>
                        <Show when=move || !devices.get().is_empty()>
                            <div>
                                <p class="muted">"Perangkat yang menjawab discovery (bukan daftar terpercaya; discovery tidak menembus subnet, jadi daftar ini sering kosong):"</p>
                                <For
                                    each=move || devices.get()
                                    key=|d| format!("{}-{}", d.alias, d.ip)
                                    children=move |device| {
                                        view! {
                                            <p class="muted">{format!("{} · {}:{} (fingerprint {})", device.alias, device.ip, device.port, device.fingerprint.chars().take(8).collect::<String>())}</p>
                                        }
                                    }
                                />
                            </div>
                        </Show>
                    </div>
                </PawsCardContent>
            </PawsCard>

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Buat draft pull"</PawsCardTitle>
                    <PawsCardDescription>"Tarik file dari folder share perangkat terpercaya ke inbox Paws. Draft menunggu keputusan di Persetujuan, baru server menjalankan `zapsend pull`. File yang tiba dicatat sebagai transfer Diterima dengan manifest SHA-256, satu per file."</PawsCardDescription>
                </PawsCardHeader>
                <PawsCardContent>
                    <div class="composer">
                        <Show when=move || !hosts.get().is_empty() fallback=move || view! {
                            <p class="muted">"Belum ada perangkat terpercaya. Daftarkan dulu di mesin server dengan `zapsend trust <nama> --ip <alamat>`."</p>
                        }>
                            <label class="muted">
                                "Perangkat sumber"
                                <PawsSelect
                                    value=pull_host
                                    aria_label="Perangkat sumber".to_string()
                                    options=Signal::derive(move || {
                                        let mut opts = vec![("".to_string(), "-- pilih perangkat --".to_string())];
                                        opts.extend(hosts.get().into_iter().map(|h| {
                                            let pin = if h.pin_set { " · PIN tersimpan" } else { "" };
                                            let label = format!("{} ({}:{}){pin}", h.name, h.ip, h.port);
                                            (h.name.clone(), label)
                                        }));
                                        opts
                                    })
                                />
                            </label>
                        </Show>
                        <label class="muted">
                            "Filter file (opsional, kosong berarti semua)"
                            <PawsInput value=pull_filter placeholder="mis. laporan (hanya file yang namanya mengandung ini)"/>
                        </label>
                        <div class="quick-actions">
                            <PawsButton variant="primary" on_click=Callback::new(create_pull_draft)>"Buat draft pull"</PawsButton>
                        </div>
                        <Show when=move || pull_notice.get().is_some()>
                            <p class="text-success">{move || pull_notice.get().unwrap_or_default()}</p>
                        </Show>
                        <Show when=move || pull_error.get().is_some()>
                            <p class="auth-error">{move || pull_error.get().unwrap_or_default()}</p>
                        </Show>
                    </div>
                </PawsCardContent>
            </PawsCard>

            <PawsCard>
                <PawsCardHeader>
                    <PawsCardTitle>"Inbox saat ini"</PawsCardTitle>
                </PawsCardHeader>
                <PawsCardContent>
                    <Show when=move || !inbox.get().is_empty() fallback=move || view! {
                        <p class="muted">"Inbox kosong: belum ada file yang masuk. File yang masuk dicatat otomatis di bawah sebagai transfer Diterima."</p>
                    }>
                        <PawsTable>
                            <PawsTableHeader>
                                <PawsTableRow>
                                    <PawsTableHead>"File"</PawsTableHead>
                                    <PawsTableHead>"Ukuran"</PawsTableHead>
                                </PawsTableRow>
                            </PawsTableHeader>
                            <PawsTableBody>
                                <For
                                    each=move || inbox.get()
                                    key=|f| f.name.clone()
                                    children=move |file| {
                                        view! {
                                            <PawsTableRow>
                                                <PawsTableCell>{file.name.clone()}</PawsTableCell>
                                                <PawsTableCell>{format_bytes(file.size_bytes)}</PawsTableCell>
                                            </PawsTableRow>
                                        }
                                    }
                                />
                            </PawsTableBody>
                        </PawsTable>
                    </Show>
                </PawsCardContent>
            </PawsCard>

            <div class="stagger">
                <For
                    each=move || {
                        let mut transfers = store.with(|s| s.transfers());
                        transfers.reverse();
                        transfers
                    }
                    key=|t| t.id.clone()
                    children=move |transfer| {
                        let status = transfer.status;
                        let is_draft = status == TransferStatus::Draft;
                        let can_cancel_local = status == TransferStatus::Draft
                            || status == TransferStatus::Approved;
                        let transfer_id_cancel = transfer.id.clone();
                        // Phase 11: a pull draft has no file name
                        // yet (it names a host + a filter), so it
                        // renders as "Pull dari <host>".
                        let is_pull = transfer.direction == TransferDirection::Receive
                            && transfer.target_host.is_some();
                        let file_text = if is_pull {
                            let host = transfer.target_host.clone().unwrap_or_default();
                            match &transfer.pull_filter {
                                Some(f) => format!("Pull dari {host} (filter: {f})"),
                                None => format!("Pull dari {host} (semua file)"),
                            }
                        } else {
                            transfer.file_name.clone()
                        };
                        let created_text = transfer.created_at.clone();
                        let direction_text = transfer.direction.label().to_string();
                        let target_text = transfer
                            .target_host
                            .clone()
                            .map(|h| format!(" → {h}"))
                            .unwrap_or_default();
                        let size_text = transfer
                            .size_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "ukuran tidak diketahui".to_string());
                        let error_present = transfer.error.is_some();
                        let error_text = transfer.error.clone().unwrap_or_default();
                        let approval_text = transfer.approval_id.clone();
                        let tone = status_tone(&status);
                        let label = status.label();
                        // Cancel asks once via PawsDialog (button
                        // closes only; Esc/backdrop do not reset
                        // `show`, per the upstream gap in the
                        // migration audit, so reopening always
                        // goes through the button).
                        let cancel_show = RwSignal::new(false);
                        let cancel_title = format!("Batalkan draft {}?", transfer.id);
                        let cancel_body = format!(
                            "Transfer {file_text} akan dibatalkan. Persetujuan yang masih menunggu untuk draft ini ikut dibatalkan."
                        );
                        view! {
                            <PawsCard>
                                <PawsCardContent>
                                    <div class="list-row">
                                        <strong>{transfer.id.clone()}</strong>
                                        <PawsBadge text=label.to_string() tone=tone/>
                                        <span class="list-row-meta">{created_text}</span>
                                    </div>
                                    <p>{file_text}</p>
                                    <p class="panel-foot">
                                        {format!("{direction_text}{target_text} · {size_text}")}
                                    </p>
                                    {transfer.manifest.clone().map(|m| view! {
                                        <PawsCard>
                                            <PawsCardHeader>
                                                <PawsCardTitle>"Manifest transfer"</PawsCardTitle>
                                            </PawsCardHeader>
                                            <PawsCardContent>
                                                <p class="panel-foot">{format!("Pemilik: {}", m.owner)}</p>
                                                <p class="panel-foot">{format!("Penerima: {}", m.recipients.join(", "))}</p>
                                                <p class="panel-foot">{format!("Ukuran: {} byte", m.size_bytes)}</p>
                                                <p class="panel-foot">{format!("SHA-256: {}", m.sha256)}</p>
                                                <p class="panel-foot">"Checksum terverifikasi saat diterima: cocok = Diterima, tidak cocok = Failed dan tercatat."</p>
                                            </PawsCardContent>
                                        </PawsCard>
                                    })}
                                    {transfer.manifest.is_none().then(|| view! {
                                        <p class="panel-foot">{if is_pull {
                                            "Manifest SHA-256 dicatat setelah pull selesai (satu file), atau per file yang tiba di bawah.".to_string()
                                        } else {
                                            "Belum ada manifest SHA-256 untuk transfer ini (transfer lama / belum diterima).".to_string()
                                        }}</p>
                                    })}
                                    {error_present.then(|| view! {
                                        <p class="auth-error">{error_text}</p>
                                    })}
                                    <div class="quick-actions">
                                        {is_draft.then(|| view! {
                                            <A href="/approvals" attr:class="btn btn-primary">"Lihat di Persetujuan"</A>
                                        })}
                                        {can_cancel_local.then(|| view! {
                                            <PawsButton variant="outline" on_click=Callback::new(move |_| cancel_show.set(true))>"Batalkan draft"</PawsButton>
                                        })}
                                    </div>
                                    <PawsDialog
                                        show=cancel_show
                                        title=cancel_title
                                        body=cancel_body
                                        confirm_label="Batalkan draft"
                                        on_confirm=Callback::new(move |_| {
                                            store.update(|s| {
                                                s.cancel_transfer_draft(&transfer_id_cancel);
                                            });
                                        })
                                    />
                                    <p class="panel-foot">
                                        {if approval_text.is_empty() {
                                            "Diterima dari inbox, tanpa persetujuan.".to_string()
                                        } else {
                                            format!("Persetujuan: {approval_text}")
                                        }}
                                    </p>
                                </PawsCardContent>
                            </PawsCard>
                        }
                    }
                />
            </div>
        </div>
    }
}
