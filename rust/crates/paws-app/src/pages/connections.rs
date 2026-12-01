use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use paws_core::MemoryStore;

use crate::components::{AgentCard, Icon, PageHeader};
use crate::sync;

/// Sambungan Agent (`/agents/connections`, DESIGN.md v22-v24):
/// grid 3x4: 11 kartu agent builtin + kartu "+ Sambung agent"
/// di sel 12; kartu custom yang tersambung jadi kartu ke-13
/// (dirender sesudah kartu tambah), kartu tambah tetap ada.
/// Semua status dan model dibaca dari store snapshot (server
/// probe), bukan dikarang.
#[component]
pub fn ConnectionsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let builtin = move || {
        store
            .with(|s| s.agent_connections())
            .into_iter()
            .filter(|c| c.kind == paws_core::AgentConnectionKind::Builtin)
            .collect::<Vec<_>>()
    };
    let custom = move || {
        store
            .with(|s| s.agent_connections())
            .into_iter()
            .filter(|c| c.kind == paws_core::AgentConnectionKind::Custom)
            .collect::<Vec<_>>()
    };
    view! {
        <div class="page" data-shell="slack">
            <PageHeader
                title="Sambungan Agent"
                subtitle="Server kecil di VPS menjalankan CLI resmi agent yang sudah login."
            />
            <div class="slack-agent-grid">
                <For
                    each=builtin
                    key=|c| c.id.clone()
                    children=move |conn| view! { <AgentCard conn=conn/> }
                />
                <A href="/agents/connections/new" attr:class="slack-add-card">
                    <span class="slack-add-card-icon"><Icon name="plus" size=20/></span>
                    <strong>"+ Sambung agent"</strong>
                    <span class="slack-card-sub">"Agent ACP sendiri atau custom · tanpa brand"</span>
                </A>
                <For
                    each=custom
                    key=|c| c.id.clone()
                    children=move |conn| view! { <AgentCard conn=conn/> }
                />
            </div>
        </div>
    }
}

/// Derive a URL slug from a display name: lowercase, spaces to
/// hyphens, anything else dropped. Only a suggestion: the server
/// (`validate_custom_agent`) is the validator.
fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// Form sambung agent custom (`/agents/connections/new`,
/// DESIGN.md v24): nama agent, perintah CLI atau endpoint ACP,
/// model bawaan, tombol "Uji sambungan", Simpan/Batal. Validasi
/// dari core dipakai ulang: pesan error server ditampilkan apa
/// adanya, tanpa validasi tandingan di klien.
///
/// "Uji sambungan" butuh id koneksi, jadi uji pertama menyimpan
/// dulu (POST create) lalu menguji id itu; hasilnya (berhasil /
/// gagal dari server) ditampilkan apa adanya. Simpan sesudah uji
/// hanya kembali ke daftar, tanpa membuat duplikat.
#[component]
pub fn NewConnectionPage() -> impl IntoView {
    let navigate = use_navigate();
    let navigate_save = navigate.clone();
    let navigate_cancel = navigate.clone();
    let name = RwSignal::new(String::new());
    let slug = RwSignal::new(String::new());
    let slug_touched = RwSignal::new(false);
    let cli_command = RwSignal::new(String::new());
    let acp_endpoint = RwSignal::new(String::new());
    let default_model = RwSignal::new(String::new());
    let saved_id: RwSignal<Option<String>> = RwSignal::new(None);
    let busy = RwSignal::new(false);
    let test_result: RwSignal<Option<(bool, String)>> = RwSignal::new(None);
    let error: RwSignal<Option<String>> = RwSignal::new(None);

    let on_name_input = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        name.set(value.clone());
        if !slug_touched.get() {
            slug.set(slugify(&value));
        }
    };
    let on_slug_input = move |ev: leptos::ev::Event| {
        slug_touched.set(true);
        slug.set(event_target_value(&ev));
    };

    // The id of the connection once the server has saved it
    // (once). A server refusal (400 validation) surfaces as
    // the error string, never a second row.
    let ensure_saved = move || saved_id.get();
    let on_save = move |_| {
        if busy.get() {
            return;
        }
        if ensure_saved().is_some() {
            navigate_save("/agents/connections", Default::default());
            return;
        }
        busy.set(true);
        error.set(None);
        let navigate = navigate_save.clone();
        let (name, slug, cli, endpoint, model) = (
            name.get(),
            slug.get(),
            cli_command.get(),
            acp_endpoint.get(),
            default_model.get(),
        );
        leptos::task::spawn_local(async move {
            match sync::post_agent_connection(&name, &slug, &cli, &endpoint, &model).await {
                Ok(value) => {
                    if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
                        saved_id.set(Some(id.to_string()));
                    }
                    navigate("/agents/connections", Default::default());
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };
    let on_test = move |_| {
        if busy.get() {
            return;
        }
        test_result.set(None);
        error.set(None);
        if let Some(id) = ensure_saved() {
            busy.set(true);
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
                    Err(err) => test_result.set(Some((false, err))),
                }
                busy.set(false);
            });
            return;
        }
        // Not saved yet: save first, then test the new id.
        busy.set(true);
        let (name, slug, cli, endpoint, model) = (
            name.get(),
            slug.get(),
            cli_command.get(),
            acp_endpoint.get(),
            default_model.get(),
        );
        leptos::task::spawn_local(async move {
            match sync::post_agent_connection(&name, &slug, &cli, &endpoint, &model).await {
                Ok(value) => {
                    let Some(id) = value.get("id").and_then(|v| v.as_str()).map(str::to_string)
                    else {
                        error.set(Some("Server tidak mengembalikan id agent.".to_string()));
                        busy.set(false);
                        return;
                    };
                    saved_id.set(Some(id.clone()));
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
                        Err(err) => test_result.set(Some((false, err))),
                    }
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };
    let on_cancel = {
        let navigate = navigate_cancel.clone();
        move |_| navigate("/agents/connections", Default::default())
    };

    view! {
        <div class="page" data-shell="slack">
            <PageHeader
                title="Sambung agent custom"
                subtitle="Agent ACP sendiri atau custom · tanpa brand."
            />
            <div class="slack-form-grid">
                <div class="slack-form">
                    <label class="auth-label" for="conn-name">"Nama agent"</label>
                    <input class="auth-input" id="conn-name" type="text" placeholder="Nama agent, mis. Rakit"
                        prop:value=move || name.get() on:input=on_name_input/>
                    <label class="auth-label" for="conn-slug">"Slug"</label>
                    <input class="auth-input" id="conn-slug" type="text" placeholder="rakit"
                        prop:value=move || slug.get() on:input=on_slug_input/>
                    <label class="auth-label" for="conn-cli">"Perintah CLI atau endpoint ACP"</label>
                    <input class="auth-input" id="conn-cli" type="text" placeholder="rakit-agent --acp atau /usr/local/bin/rakit"
                        prop:value=move || cli_command.get() on:input=move |ev| cli_command.set(event_target_value(&ev))/>
                    <p class="muted">"Isi salah satu: satu token perintah CLI tanpa spasi dan tanpa karakter shell, atau URL endpoint ACP http(s)."</p>
                    <input class="auth-input" id="conn-endpoint" type="text" placeholder="https://acp.contoh.com:8080/"
                        prop:value=move || acp_endpoint.get() on:input=move |ev| acp_endpoint.set(event_target_value(&ev))/>
                    <label class="auth-label" for="conn-model">"Model bawaan"</label>
                    <input class="auth-input" id="conn-model" type="text" placeholder="Bawaan · ganti per thread"
                        prop:value=move || default_model.get() on:input=move |ev| default_model.set(event_target_value(&ev))/>
                    <div style="display: flex; gap: 8px; margin-top: 16px; flex-wrap: wrap;">
                        <button class="btn" on:click=on_test>
                            <Icon name="flask-conical" size=14/>
                            {move || if busy.get() { "Menguji..." } else { "Uji sambungan" }}
                        </button>
                        <button class="btn btn-primary" on:click=on_save>"Simpan"</button>
                        <button class="btn" on:click=on_cancel>"Batal"</button>
                    </div>
                    {move || test_result.get().map(|(ok, detail)| view! {
                        <p class=if ok { "slack-test-ok" } else { "slack-test-fail" }>
                            {if ok { "Tersambung · " } else { "Gagal: " }}{detail}
                        </p>
                    })}
                    {move || error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
                    {move || saved_id.get().map(|_| view! {
                        <p class="muted">"Agent sudah tersimpan. Uji di atas menguji koneksi yang tersimpan ini."</p>
                    })}
                </div>
                <div class="slack-form-side">
                    <p><strong>"YANG DICEK SAAT UJI SAMBUNGAN"</strong></p>
                    <ul>
                        <li>"Perintah CLI ditemukan dan menjawab --version."</li>
                        <li>"Handshake ACP initialize dijawab (protocolVersion 1)."</li>
                        <li>"Session baru bisa dibuka (session/new)."</li>
                    </ul>
                    <p class="muted">"Uji tidak pernah menjalankan prompt sungguhan (session/prompt)."</p>
                </div>
            </div>
        </div>
    }
}
