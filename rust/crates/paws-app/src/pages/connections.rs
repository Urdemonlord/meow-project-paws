use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use paws_core::phase23::{ai_provider_for, AiProvider, UserAiAccount};
use paws_core::MemoryStore;

use crate::components::{AgentCard, Icon, PageHeader};
use crate::sync;

/// Sambungan Agent (`/agents/connections`, DESIGN.md v22-v24,
/// Phase 23): grid 3x4: 11 kartu agent builtin + kartu
/// "+ Sambung agent" di sel 12; kartu custom yang tersambung
/// jadi kartu ke-13 (dirender sesudah kartu tambah), kartu
/// tambah tetap ada. Semua status dan model dibaca dari store
/// snapshot (server probe), bukan dikarang.
///
/// Phase 23: di atas grid ada seksi "Akun AI kamu": akun AI
/// yang disambungkan pengguna ini sendiri (BYO, ala 9Router),
/// dibaca dari `GET /api/ai-accounts`, BUKAN dari snapshot
/// (kredensial tidak pernah masuk snapshot). Tiap kartu
/// menerima akun milik pengguna untuk provider-nya.
#[component]
pub fn ConnectionsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let accounts: RwSignal<Vec<UserAiAccount>> = RwSignal::new(vec![]);
    let accounts_error: RwSignal<Option<String>> = RwSignal::new(None);
    let reload = move || {
        leptos::task::spawn_local(async move {
            match sync::fetch_ai_accounts().await {
                Ok(value) => {
                    if let Some(list) = value.get("accounts") {
                        if let Ok(parsed) =
                            serde_json::from_value::<Vec<UserAiAccount>>(list.clone())
                        {
                            accounts.set(parsed);
                        }
                    }
                }
                Err(err) => accounts_error.set(Some(err)),
            }
        });
    };
    reload();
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
                subtitle="Akun AI kamu yang menjalankan agent. Paws tidak menyediakan AI; tiap pengguna membawa akunnya sendiri."
            />
            <AiAccountsSection accounts=accounts error=accounts_error reload=reload/>
            <div class="slack-agent-grid">
                <For
                    each=builtin
                    key=|c| c.id.clone()
                    children=move |conn| {
                        // Reactive, and it reads the CONNECTION
                        // from the store on every run, not just
                        // once: `For` is keyed, so its children
                        // function runs once per id and never
                        // again for that id. Reading the
                        // connection here (inside the `move ||`
                        // effect) makes the card follow store
                        // updates (probe -> Connected) instead
                        // of freezing at its first-render state.
                        // The `conn` from `For` is only the
                        // fallback when the row was deleted.
                        let id = conn.id.clone();
                        view! {
                            {move || {
                                let fresh = store
                                    .with(|s| s.agent_connection(&id))
                                    .unwrap_or_else(|| conn.clone());
                                let account = ai_provider_for(&fresh.agent_id).and_then(|p| {
                                    accounts.with(|list| list.iter().find(|a| a.provider == p).cloned())
                                });
                                view! { <AgentCard conn=fresh account=account/> }
                            }}
                        }
                    }
                />
                <A href="/agents/connections/new" attr:class="slack-add-card">
                    <span class="slack-add-card-icon"><Icon name="plus" size=20/></span>
                    <strong>"+ Sambung agent"</strong>
                    <span class="slack-card-sub">"Agent ACP sendiri atau custom · tanpa brand"</span>
                </A>
                <For
                    each=custom
                    key=|c| c.id.clone()
                    children=move |conn| {
                        // Reactive, same as the builtin cards above:
                        // the connection is read from the store on
                        // every run, so probe updates reach the card.
                        let id = conn.id.clone();
                        view! {
                            {move || {
                                let fresh = store
                                    .with(|s| s.agent_connection(&id))
                                    .unwrap_or_else(|| conn.clone());
                                let account = ai_provider_for(&fresh.agent_id).and_then(|p| {
                                    accounts.with(|list| list.iter().find(|a| a.provider == p).cloned())
                                });
                                view! { <AgentCard conn=fresh account=account/> }
                            }}
                        }
                    }
                />
            </div>
        </div>
    }
}

/// Phase 23: hint per provider untuk form tambah akun. Hanya
/// yang terverifikasi dari docs yang ditulis di sini; OpenCode
/// tidak memakai base URL maupun model dari env.
fn provider_hints(provider: AiProvider) -> (&'static str, &'static str) {
    match provider {
        AiProvider::ClaudeCode => (
            "Kosong = api.anthropic.com. Gateway sendiri mis. http://127.0.0.1:20129 (tanpa /v1).",
            "Mis. kr/claude-sonnet-4.5 (gateway 9Router) atau claude-sonnet-4-5.",
        ),
        AiProvider::Codex => (
            "Kosong = api.openai.com. Gateway sendiri mis. http://127.0.0.1:20129/v1 (pakai /v1).",
            "Mis. gpt-5.",
        ),
        AiProvider::Opencode => (
            "OpenCode tidak memakai base URL di sini; endpoint custom butuh opencode.json di server.",
            "Model menentukan env var kunci: openai/... memakai OPENAI_API_KEY, google/... memakai GOOGLE_GENERATIVE_AI_API_KEY, tanpa prefix atau prefix lain memakai ANTHROPIC_API_KEY.",
        ),
    }
}

/// Phase 23: seksi "Akun AI kamu": daftar akun milik pengguna
/// ini (satu per provider) + form tambah. Kunci API tidak
/// pernah ditampilkan lagi setelah disimpan; yang tampil hanya
/// 4 karakter terakhirnya.
#[component]
fn AiAccountsSection(
    accounts: RwSignal<Vec<UserAiAccount>>,
    error: RwSignal<Option<String>>,
    reload: impl Fn() + Copy + Send + 'static,
) -> impl IntoView {
    let provider = RwSignal::new(AiProvider::ClaudeCode);
    let label = RwSignal::new(String::new());
    let base_url = RwSignal::new(String::new());
    let model = RwSignal::new(String::new());
    let api_key = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let form_error: RwSignal<Option<String>> = RwSignal::new(None);

    let on_provider_change = move |ev: leptos::ev::Event| {
        if let Some(p) = AiProvider::parse(&event_target_value(&ev)) {
            provider.set(p);
        }
    };
    let on_save = move |_| {
        if busy.get() {
            return;
        }
        busy.set(true);
        form_error.set(None);
        let (p, l, b, m, k) = (
            provider.get(),
            label.get(),
            base_url.get(),
            model.get(),
            api_key.get(),
        );
        leptos::task::spawn_local(async move {
            match sync::post_ai_account(p.slug(), &l, &b, &m, &k).await {
                Ok(_) => {
                    api_key.set(String::new());
                    reload();
                }
                Err(err) => form_error.set(Some(err)),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="slack-form" style="margin-bottom: 16px;">
            <p><strong>"Akun AI kamu"</strong></p>
            <p class="muted">"Satu akun per provider. Kunci API disimpan terenkripsi di server dan tidak pernah ditampilkan lagi; login langganan (Claude Pro/Max, ChatGPT) tetap login di VPS sampai ada alur OAuth."</p>
            {move || error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
            <For
                each=move || accounts.get()
                key=|a| a.id.clone()
                children=move |account| view! { <AiAccountRow account=account reload=reload/> }
            />
            <div style="display: flex; gap: 8px; margin-top: 12px; flex-wrap: wrap;">
                <label class="auth-label" for="ai-provider">"Provider"</label>
                <select class="auth-input" id="ai-provider" prop:value=move || provider.get().slug() on:change=on_provider_change>
                    <option value="claude-code">"Claude Code"</option>
                    <option value="codex">"Codex"</option>
                    <option value="opencode">"OpenCode"</option>
                </select>
                <label class="auth-label" for="ai-label">"Nama akun"</label>
                <input class="auth-input" id="ai-label" type="text" placeholder="Mis. Akun pribadi"
                    prop:value=move || label.get() on:input=move |ev| label.set(event_target_value(&ev))/>
                <label class="auth-label" for="ai-base-url">"Base URL (opsional)"</label>
                <input class="auth-input" id="ai-base-url" type="text" placeholder="Kosong = endpoint bawaan provider"
                    prop:value=move || base_url.get() on:input=move |ev| base_url.set(event_target_value(&ev))/>
                <p class="muted">{move || provider_hints(provider.get()).0}</p>
                <label class="auth-label" for="ai-model">"Model (opsional)"</label>
                <input class="auth-input" id="ai-model" type="text" placeholder="Mis. kr/claude-sonnet-4.5"
                    prop:value=move || model.get() on:input=move |ev| model.set(event_target_value(&ev))/>
                <p class="muted">{move || provider_hints(provider.get()).1}</p>
                <label class="auth-label" for="ai-key">"API key"</label>
                <input class="auth-input" id="ai-key" type="password" placeholder="Dikirim sekali, tidak pernah ditampilkan lagi" autocomplete="off"
                    prop:value=move || api_key.get() on:input=move |ev| api_key.set(event_target_value(&ev))/>
                <button class="btn btn-primary" disabled=move || busy.get() on:click=on_save>
                    {move || if busy.get() { "Menyimpan..." } else { "Sambungkan akun" }}
                </button>
            </div>
            {move || form_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
        </div>
    }
}

/// Phase 23: satu baris akun: label, provider, model, 4
/// karakter terakhir kunci, status, tombol Uji + Hapus
/// (dua langkah). Uji memakai handshake ACP dengan env akun
/// ini; hasilnya tampil apa adanya.
#[component]
fn AiAccountRow(
    account: UserAiAccount,
    reload: impl Fn() + Copy + Send + 'static,
) -> impl IntoView {
    let id = account.id.clone();
    let testing = RwSignal::new(false);
    let test_result: RwSignal<Option<(bool, String)>> = RwSignal::new(None);
    let delete_armed = RwSignal::new(false);
    let delete_error: RwSignal<Option<String>> = RwSignal::new(None);
    let status_label = match account.status {
        paws_core::phase23::AiAccountStatus::Connected => "Tersambung",
        paws_core::phase23::AiAccountStatus::Failed => "Gagal",
        paws_core::phase23::AiAccountStatus::Unknown => "Belum diuji",
    };
    let summary = {
        let model = account
            .model
            .as_deref()
            .map(|m| format!(" · {m}"))
            .unwrap_or_default();
        format!(
            "{} ({}){model} · …{} · {status_label}",
            account.label,
            account.provider.label(),
            account.last4
        )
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
            match sync::post_ai_account_test(&id).await {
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
            testing.set(false);
            reload();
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
            match sync::post_ai_account_delete(&id).await {
                Ok(()) => reload(),
                Err(err) => delete_error.set(Some(err)),
            }
        });
    };
    view! {
        <div style="display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-top: 8px;">
            <span>{summary}</span>
            <button class="btn slack-card-btn" disabled=move || testing.get() on:click=on_test>
                {move || if testing.get() { "Menguji..." } else { "Uji" }}
            </button>
            <button class="btn slack-card-btn" on:click=on_delete>
                {move || if delete_armed.get() { "Yakin hapus?" } else { "Hapus" }}
            </button>
        </div>
        {move || test_result.get().map(|(ok, detail)| view! {
            <p class=if ok { "slack-test-ok" } else { "slack-test-fail" }>
                {if ok { "Tersambung · " } else { "Gagal: " }}{detail}
            </p>
        })}
        {move || delete_error.get().map(|err| view! { <p class="slack-test-fail">{err}</p> })}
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
