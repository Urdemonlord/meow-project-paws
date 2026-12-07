use leptos::prelude::*;
use paws_core::{MemoryStore, PermissionKey, SeedCleanup, WorkspaceStore};

use crate::app::{apply_theme, saved_theme};
use crate::components::{
    Avatar, ConfirmModal, PageHeader, PawsBadge, PawsButton, PawsCard, PawsCardContent,
    PawsCardHeader, PawsCardTitle, PawsInput, PawsSelect, PawsSwitch,
};
use crate::data::*;
use crate::sync;

/// Settings, Phase 10: members, permission toggles persisted as
/// Workspace Settings, working theme switch, live integrations
/// (IRIS, Sebarin, Zapsend, Telegram), and the seed-cleanup zone.
/// The fake Supabase/GitHub/Proton rows, the Plugin marketplace
/// row, and the "Undang anggota" button are gone.
#[component]
pub fn SettingsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let iris_status = RwSignal::new(None::<serde_json::Value>);
    let sebarin_status = RwSignal::new(None::<serde_json::Value>);
    let zapsend_status = RwSignal::new(None::<serde_json::Value>);
    let telegram_status = RwSignal::new(None::<serde_json::Value>);
    // Phase 18 (D4/D5): a failed status fetch is not hidden. Each
    // integration has its own error signal, like Runner/A2A
    // already had; the card shows the error instead of hanging on
    // "Memeriksa..." forever.
    let iris_error = RwSignal::new(None::<String>);
    let sebarin_error = RwSignal::new(None::<String>);
    let zapsend_error = RwSignal::new(None::<String>);
    let telegram_error = RwSignal::new(None::<String>);
    let runner_status = RwSignal::new(None::<serde_json::Value>);
    let runner_error = RwSignal::new(None::<String>);
    // Phase 16: A2A server status + registered remote agents.
    // A failed fetch is not hidden: the error text is shown in
    // the card, never a fake status. The remote token value is
    // never shown, only whether one is stored.
    let a2a_status = RwSignal::new(None::<serde_json::Value>);
    let a2a_error = RwSignal::new(None::<String>);
    let a2a_remotes = RwSignal::new(Vec::<serde_json::Value>::new());
    let a2a_remotes_error = RwSignal::new(None::<String>);
    let a2a_form_error = RwSignal::new(None::<String>);
    let a2a_card_url = RwSignal::new(String::new());
    let a2a_token = RwSignal::new(String::new());
    let a2a_delete_show = RwSignal::new(false);
    let a2a_delete_target = RwSignal::new(None::<(String, String)>);
    // Phase 31: invited external agents (runner-relay). The
    // token is shown once, at creation, and never stored in the
    // app: `ext_token` holds it only while this page is open (a
    // fresh mount starts empty).
    let ext_agents = RwSignal::new(Vec::<serde_json::Value>::new());
    let ext_agents_error = RwSignal::new(None::<String>);
    let ext_form_error = RwSignal::new(None::<String>);
    let ext_name = RwSignal::new(String::new());
    let ext_room = RwSignal::new(String::new());
    let ext_tenants = RwSignal::new("task-agent".to_string());
    let ext_require_approval = RwSignal::new(true);
    let ext_token = RwSignal::new(String::new());
    let ext_revoke_show = RwSignal::new(false);
    let ext_revoke_target = RwSignal::new(None::<(String, String)>);
    let theme = RwSignal::new(saved_theme());
    let cleanup_show = RwSignal::new(false);
    let cleanup_result: RwSignal<Option<SeedCleanup>> = RwSignal::new(None);

    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            match sync::fetch_mail_status().await {
                Ok(value) => {
                    iris_status.set(Some(value));
                    iris_error.set(None);
                }
                Err(e) => iris_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_social_status().await {
                Ok(value) => {
                    sebarin_status.set(Some(value));
                    sebarin_error.set(None);
                }
                Err(e) => sebarin_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_zapsend_status().await {
                Ok(value) => {
                    zapsend_status.set(Some(value));
                    zapsend_error.set(None);
                }
                Err(e) => zapsend_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_telegram_status().await {
                Ok(value) => {
                    telegram_status.set(Some(value));
                    telegram_error.set(None);
                }
                Err(e) => telegram_error.set(Some(e)),
            }
        });
        // Phase 13: runner status (mus + Hermes). A failed fetch
        // is not hidden: the error text is shown in the card
        // (e.g. 503 "Runner belum dikonfigurasi" when
        // PAWS_RUNNER_TOKEN is unset), never a fake status.
        leptos::task::spawn_local(async move {
            match sync::fetch_runner_status().await {
                Ok(value) => {
                    runner_status.set(Some(value));
                    runner_error.set(None);
                }
                Err(e) => runner_error.set(Some(e)),
            }
        });
        // Phase 16: A2A status + remote list on mount.
        leptos::task::spawn_local(async move {
            match sync::fetch_a2a_status().await {
                Ok(value) => {
                    a2a_status.set(Some(value));
                    a2a_error.set(None);
                }
                Err(e) => a2a_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_a2a_remotes().await {
                Ok(value) => {
                    let remotes = value
                        .get("remotes")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    a2a_remotes.set(remotes);
                    a2a_remotes_error.set(None);
                }
                Err(e) => a2a_remotes_error.set(Some(e)),
            }
        });
        // Phase 31: invited external agents on mount.
        leptos::task::spawn_local(async move {
            match sync::fetch_external_agents().await {
                Ok(value) => {
                    let agents = value
                        .get("agents")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    ext_agents.set(agents);
                    ext_agents_error.set(None);
                }
                Err(e) => ext_agents_error.set(Some(e)),
            }
        });
    });

    // Phase 13: refetch the runner status (the "Perbarui" button
    // and after a Hermes Start/Stop).
    let refresh_runner = move || {
        leptos::task::spawn_local(async move {
            match sync::fetch_runner_status().await {
                Ok(value) => {
                    runner_status.set(Some(value));
                    runner_error.set(None);
                }
                Err(e) => runner_error.set(Some(e)),
            }
        });
    };

    // Phase 16: refetch the A2A status and remote list (the
    // "Perbarui" button and after a toggle / add / delete).
    let refresh_a2a = move || {
        leptos::task::spawn_local(async move {
            match sync::fetch_a2a_status().await {
                Ok(value) => {
                    a2a_status.set(Some(value));
                    a2a_error.set(None);
                }
                Err(e) => a2a_error.set(Some(e)),
            }
        });
        leptos::task::spawn_local(async move {
            match sync::fetch_a2a_remotes().await {
                Ok(value) => {
                    let remotes = value
                        .get("remotes")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    a2a_remotes.set(remotes);
                    a2a_remotes_error.set(None);
                }
                Err(e) => a2a_remotes_error.set(Some(e)),
            }
        });
    };

    // Phase 31: refetch the invited external agents (the
    // "Perbarui" button and after an invite / revoke).
    let refresh_ext = move || {
        leptos::task::spawn_local(async move {
            match sync::fetch_external_agents().await {
                Ok(value) => {
                    let agents = value
                        .get("agents")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    ext_agents.set(agents);
                    ext_agents_error.set(None);
                }
                Err(e) => ext_agents_error.set(Some(e)),
            }
        });
    };

    // One toggle: persist the Workspace Settings row, and for the
    // two agent toggles also apply the value to every agent's
    // permission record, so the setting is enforced, not just
    // stored.
    let toggle = move |key: &'static str, on: bool| {
        store.update(|s| {
            let mut settings = s.workspace_settings();
            match key {
                "guest_read_public" => settings.guest_read_public = on,
                "new_member_needs_approval" => settings.new_member_needs_approval = on,
                // Phase 20: the routine watcher toggle. Persisted
                // in the same Workspace Settings row as the other
                // toggles (SQLite `workspace_settings`), so it
                // survives a restart, unlike the Hermes/A2A
                // in-memory switches below. The server reads it
                // from the snapshot each tick.
                "routine_watcher_enabled" => settings.routine_watcher_enabled = on,
                "agent_move_todo" => {
                    settings.agent_move_todo = on;
                    let ids: Vec<&str> = s.agents().iter().map(|a| a.id).collect();
                    for id in ids {
                        s.set_agent_permission(id, PermissionKey::MoveTodo, on);
                    }
                }
                "agent_send_without_approval" => {
                    settings.agent_send_without_approval = on;
                    let ids: Vec<&str> = s.agents().iter().map(|a| a.id).collect();
                    for id in ids {
                        s.set_agent_permission(id, PermissionKey::SendWithoutApproval, on);
                    }
                }
                _ => {}
            }
            s.set_workspace_settings(settings);
        });
    };
    let set_theme = move |name: &'static str| {
        theme.set(name.to_string());
        apply_theme(name);
    };
    let setting = move |key: &'static str| {
        store.with(|s| {
            let st = s.workspace_settings();
            match key {
                "guest_read_public" => st.guest_read_public,
                "new_member_needs_approval" => st.new_member_needs_approval,
                "agent_move_todo" => st.agent_move_todo,
                "agent_send_without_approval" => st.agent_send_without_approval,
                "routine_watcher_enabled" => st.routine_watcher_enabled,
                _ => false,
            }
        })
    };

    // Phase 18: the permission toggles are PawsSwitch, which needs
    // an RwSignal<bool>. Each switch mirrors the store value; the
    // effect below persists a flip (and only a flip: on the first
    // run the switch already equals the store, so nothing writes).
    let sw_agent_move_todo = RwSignal::new(setting("agent_move_todo"));
    let sw_agent_send = RwSignal::new(setting("agent_send_without_approval"));
    let sw_guest_read = RwSignal::new(setting("guest_read_public"));
    let sw_new_member = RwSignal::new(setting("new_member_needs_approval"));
    // Phase 20: the routine watcher switch follows the same
    // pattern (persisted, unlike the Hermes/A2A switches).
    let sw_routine_watcher = RwSignal::new(setting("routine_watcher_enabled"));
    // Phase 20: sync the switches FROM the store whenever the
    // store changes. The boot sets LoggedIn before the first
    // fetch lands, so the signals above initialize from the
    // seed defaults (watcher ON); without this, the persist
    // effect below would write the stale default back to the
    // server on the first re-fetch (proven by p20 verify: an
    // OFF watcher came back ON after a restart, and the same
    // race applies to the other four toggles whenever their
    // persisted value differs from the seed default). This
    // effect is created BEFORE the persist effect, so on a
    // store change it runs first and the persist effect then
    // sees no difference; a user flip only touches the signal,
    // so it never triggers this effect, and the persist effect
    // below is the only writer.
    Effect::new(move |_| {
        sw_agent_move_todo.set(setting("agent_move_todo"));
        sw_agent_send.set(setting("agent_send_without_approval"));
        sw_guest_read.set(setting("guest_read_public"));
        sw_new_member.set(setting("new_member_needs_approval"));
        sw_routine_watcher.set(setting("routine_watcher_enabled"));
    });
    Effect::new(move |_| {
        for (key, on) in [
            ("agent_move_todo", sw_agent_move_todo.get()),
            ("agent_send_without_approval", sw_agent_send.get()),
            ("guest_read_public", sw_guest_read.get()),
            ("new_member_needs_approval", sw_new_member.get()),
            ("routine_watcher_enabled", sw_routine_watcher.get()),
        ] {
            if setting(key) != on {
                toggle(key, on);
            }
        }
    });

    // Phase 18: the Hermes executor and A2A server Start/Stop
    // buttons are PawsSwitches now. The switch is two-way bound to
    // a local signal, so two effects guard it: one syncs the switch
    // FROM the server status, one posts a toggle only when the
    // switch disagrees with the server AND the first status has
    // loaded (`*_ready`). Without the ready guard the watcher
    // could fire on mount (switch false, server enabled true) and
    // turn a running executor off. A failed post rolls the switch
    // back to the server value.
    let hermes_switch = RwSignal::new(false);
    let hermes_ready = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(st) = runner_status.get() {
            let hermes = st.get("hermes").cloned().unwrap_or_default();
            let enabled = hermes
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            hermes_switch.set(enabled);
            hermes_ready.set(true);
        }
    });
    Effect::new(move |_| {
        if !hermes_ready.get() {
            return;
        }
        let want = hermes_switch.get();
        let Some(st) = runner_status.get() else {
            return;
        };
        let hermes = st.get("hermes").cloned().unwrap_or_default();
        let configured = hermes
            .get("configured")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let enabled = hermes
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if configured && want != enabled {
            leptos::task::spawn_local(async move {
                if sync::post_runner_hermes_toggle(want).await.is_ok() {
                    refresh_runner();
                } else {
                    hermes_switch.set(enabled);
                }
            });
        }
    });
    let a2a_switch = RwSignal::new(false);
    let a2a_ready = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(st) = a2a_status.get() {
            let enabled = st.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            a2a_switch.set(enabled);
            a2a_ready.set(true);
        }
    });
    Effect::new(move |_| {
        if !a2a_ready.get() {
            return;
        }
        let want = a2a_switch.get();
        let Some(st) = a2a_status.get() else {
            return;
        };
        let token_configured = st
            .get("a2a_token_configured")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let enabled = st.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
        if token_configured && want != enabled {
            leptos::task::spawn_local(async move {
                if sync::post_a2a_toggle(want).await.is_ok() {
                    refresh_a2a();
                } else {
                    a2a_switch.set(enabled);
                }
            });
        }
    });

    view! {
        <div class="page">
            <PageHeader title="Settings" subtitle="Anggota, izin, tampilan, dan integrasi workspace."/>

            <div class="grid-2">
                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Anggota dan peran"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <For
                            each=move || MEMBERS.to_vec()
                            key=|m| m.id
                            children=move |member| {
                                view! {
                                    <div class="list-row">
                                        <Avatar name=member.name color=member.color size=26/>
                                        <span class="list-row-title">{member.name}</span>
                                        <PawsBadge text=member.role tone="info"/>
                                    </div>
                                }
                            }
                        />
                        <p class="muted">"Anggota baru belum bisa diundang dari sini: belum ada alur undangan."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Izin"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <p class="muted">"Permission hanya bisa diubah Founder. Perubahan tersimpan di server dan berlaku untuk semua agent."</p>
                        <label class="toggle-row"><PawsSwitch checked=sw_agent_move_todo/><span>"Agent boleh memindahkan todo sendiri"</span></label>
                        <label class="toggle-row"><PawsSwitch checked=sw_agent_send/><span>"Agent boleh mengirim pesan tanpa persetujuan"</span></label>
                        <label class="toggle-row"><PawsSwitch checked=sw_guest_read/><span>"Tamu bisa membaca dokumen publik"</span></label>
                        <label class="toggle-row"><PawsSwitch checked=sw_new_member/><span>"Anggota baru butuh persetujuan founder"</span></label>
                        <label class="toggle-row"><PawsSwitch checked=sw_routine_watcher/><span>"Routine watcher jalan (matikan untuk menjeda semua routine)"</span></label>
                        <p class="muted">"Routine watcher: saat mati, tidak ada routine yang dieksekusi sampai dinyalakan lagi; halaman Routines tetap bisa dibuka. Pengaturan ini tersimpan di server dan tetap berlaku setelah restart."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Tampilan"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                        <p><strong>"Tema: "</strong></p>
                        <div class="quick-actions">
                            <button class="pill" class:pill-primary=move || theme.get() == "light" on:click=move |_| set_theme("light")>"Terang"</button>
                            <button class="pill" class:pill-primary=move || theme.get() == "dark" on:click=move |_| set_theme("dark")>"Gelap"</button>
                            <button class="pill" class:pill-primary=move || theme.get() == "system" on:click=move |_| set_theme("system")>"Sistem"</button>
                        </div>
                        <p class="muted">"Tema tersimpan di browser ini dan diterapkan saat aplikasi dibuka."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Integrasi"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                    <div class="list-row">
                        <span class="list-row-title">"IRIS (email)"</span>
                        <Show
                            when=move || iris_status.get().is_some() || iris_error.get().is_some()
                            fallback=move || view! { <PawsBadge text="Memeriksa..." tone="info"/> }
                        >
                            {move || {
                                if iris_error.get().is_some() {
                                    view! { <PawsBadge text="Gagal memeriksa" tone="danger"/> }
                                } else {
                                    let st = iris_status.get().unwrap_or_default();
                                    let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                                    if configured && reachable {
                                        view! { <PawsBadge text="Terhubung" tone="success"/> }
                                    } else if configured {
                                        view! { <PawsBadge text="Tidak terjangkau" tone="warning"/> }
                                    } else {
                                        view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                    }
                                }
                            }}
                        </Show>
                    </div>
                    <Show when=move || iris_error.get().is_some()>
                        <p class="muted">{move || iris_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || {
                        iris_status.get().and_then(|st| {
                            let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                            (configured && !reachable)
                                .then(|| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string))
                                .flatten()
                        }).is_some()
                    }>
                        <p class="muted">{move || iris_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                    </Show>
                    <div class="list-row">
                        <span class="list-row-title">"Sebarin"</span>
                        <Show
                            when=move || sebarin_status.get().is_some() || sebarin_error.get().is_some()
                            fallback=move || view! { <PawsBadge text="Memeriksa..." tone="info"/> }
                        >
                            {move || {
                                if sebarin_error.get().is_some() {
                                    view! { <PawsBadge text="Gagal memeriksa" tone="danger"/> }
                                } else {
                                    let st = sebarin_status.get().unwrap_or_default();
                                    let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                                    if configured && reachable {
                                        view! { <PawsBadge text="Terhubung" tone="success"/> }
                                    } else if configured {
                                        view! { <PawsBadge text="Tidak terjangkau" tone="warning"/> }
                                    } else {
                                        view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                    }
                                }
                            }}
                        </Show>
                    </div>
                    <Show when=move || sebarin_error.get().is_some()>
                        <p class="muted">{move || sebarin_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || {
                        sebarin_status.get().and_then(|st| {
                            let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                            (configured && !reachable)
                                .then(|| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string))
                                .flatten()
                        }).is_some()
                    }>
                        <p class="muted">{move || sebarin_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                    </Show>
                    <div class="list-row">
                        <span class="list-row-title">"Zapsend"</span>
                        <Show
                            when=move || zapsend_status.get().is_some() || zapsend_error.get().is_some()
                            fallback=move || view! { <PawsBadge text="Memeriksa..." tone="info"/> }
                        >
                            {move || {
                                if zapsend_error.get().is_some() {
                                    view! { <PawsBadge text="Gagal memeriksa" tone="danger"/> }
                                } else {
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
                                }
                            }}
                        </Show>
                    </div>
                    <Show when=move || zapsend_error.get().is_some()>
                        <p class="muted">{move || zapsend_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || {
                        zapsend_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).is_some()
                    }>
                        <p class="muted">{move || zapsend_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                    </Show>
                    <div class="list-row">
                        <span class="list-row-title">"Telegram (@aleistermbot)"</span>
                        <Show
                            when=move || telegram_status.get().is_some() || telegram_error.get().is_some()
                            fallback=move || view! { <PawsBadge text="Memeriksa..." tone="info"/> }
                        >
                            {move || {
                                if telegram_error.get().is_some() {
                                    // D4: the endpoint is stripped from
                                    // the live build (404 there), so a
                                    // failed fetch means the adapter is
                                    // not available in this build. The
                                    // raw error is shown below the row.
                                    view! { <PawsBadge text="Tidak tersedia di build ini" tone="warning"/> }
                                } else {
                                    let st = telegram_status.get().unwrap_or_default();
                                    let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                                    if configured && reachable {
                                        view! { <PawsBadge text="Terhubung" tone="success"/> }
                                    } else if configured {
                                        view! { <PawsBadge text="Tidak terjangkau" tone="warning"/> }
                                    } else {
                                        view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                    }
                                }
                            }}
                        </Show>
                    </div>
                    <Show when=move || telegram_error.get().is_some()>
                        <p class="muted">{move || telegram_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || {
                        telegram_status.get().and_then(|st| {
                            let configured = st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let reachable = st.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
                            (configured && !reachable)
                                .then(|| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string))
                                .flatten()
                        }).is_some()
                    }>
                        <p class="muted">{move || telegram_status.get().and_then(|st| st.get("last_error").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_default()}</p>
                    </Show>
                    <Show when=move || {
                        telegram_status.get().is_some_and(|st| st.get("configured").and_then(|v| v.as_bool()).unwrap_or(false))
                    }>
                        <p class="muted">{move || {
                            let st = telegram_status.get().unwrap_or_default();
                            let linked = st.get("linked_chats").and_then(|v| v.as_u64()).unwrap_or(0);
                            let denied = st.get("denied_chats").and_then(|v| v.as_u64()).unwrap_or(0);
                            let last = st.get("last_update_id").and_then(|v| v.as_i64()).unwrap_or(0);
                            format!("Chat terhubung: {linked}, chat belum diizinkan: {denied}, update terakhir: {last}.")
                        }}</p>
                    </Show>
                    <p class="muted">"Bot yang sama dengan Hermes (@aleistermbot), bukan bot kedua. Satu chat Telegram jadi satu room diskusi di Paws; pesan masuk menunggu Arya atau agent, tidak ada balasan otomatis."</p>
                    <p class="muted">"Peringatan handover: Telegram long-polling hanya boleh satu consumer. Selama Hermes masih polling, Paws tidak boleh polling token yang sama. Matikan dulu polling Telegram Hermes, baru adapter Paws di-deploy (langkah lengkap di PHASE12-AUDIT.md). Tombol di halaman ini tidak mematikan Hermes."</p>
                    <p class="muted">"Status IRIS, Sebarin, Zapsend, dan Telegram di atas dibaca live dari server."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Agent Runner"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                    <div class="list-row">
                        <span class="list-row-title">"Runner"</span>
                        <button class="pill" on:click=move |_| refresh_runner()>"Perbarui"</button>
                    </div>
                    <Show
                        when=move || runner_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || runner_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show
                        when=move || runner_status.get().is_none() && runner_error.get().is_none()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">"Memeriksa status runner..."</p>
                    </Show>
                    {move || {
                        // The rows render even before the status
                        // loads (or when the fetch fails): an empty
                        // status means "Belum pernah terlihat" and
                        // "Belum dikonfigurasi", never a blank card.
                        let st = runner_status.get().unwrap_or_default();
                            let runner_of = |label: &str| {
                                st.get("runners")
                                    .and_then(|v| v.as_array())
                                    .and_then(|arr| {
                                        arr.iter()
                                            .find(|r| {
                                                r.get("runner").and_then(|v| v.as_str()) == Some(label)
                                            })
                                            .cloned()
                                    })
                                    .unwrap_or_default()
                            };
                            let display_text = |d: &str| match d {
                                "active" => "Aktif",
                                "idle" => "Idle",
                                "offline" => "Tidak terlihat",
                                _ => "Belum pernah terlihat",
                            };
                            let seen_text = |secs: Option<u64>| match secs {
                                None => "belum pernah".to_string(),
                                Some(s) if s < 60 => format!("{s} detik lalu"),
                                Some(s) => format!("{} menit lalu", s / 60),
                            };
                            let mus = runner_of("mus");
                            let hermes_runner = runner_of("hermes");
                            let hermes = st.get("hermes").cloned().unwrap_or_default();
                            let hermes_enabled = hermes.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                            let hermes_configured = hermes.get("configured").and_then(|v| v.as_bool()).unwrap_or(false);
                            let flight = hermes.get("flight_queue_id").and_then(|v| v.as_str()).map(str::to_string);
                            let row = |name: &str, r: serde_json::Value| {
                                let display = r.get("display").and_then(|v| v.as_str()).unwrap_or("never").to_string();
                                let tone = match display.as_str() {
                                    "active" => "success",
                                    "idle" => "info",
                                    _ => "warning",
                                };
                                let last_task = r.get("last_task").and_then(|v| v.as_str()).map(str::to_string);
                                let last_error = r.get("last_error").and_then(|v| v.as_str()).map(str::to_string);
                                let secs = r.get("secs_ago").and_then(|v| v.as_u64());
                                view! {
                                    <div class="list-row">
                                        <span class="list-row-title">{name.to_string()}</span>
                                        <PawsBadge text=display_text(&display) tone=tone/>
                                    </div>
                                    <p class="muted">{format!("Terakhir terlihat: {}.", seen_text(secs))}</p>
                                    {last_task.map(|t| view! { <p class="muted">{format!("Task terakhir: {t}")}</p> })}
                                    {last_error.map(|e| view! { <p class="muted">{format!("Error terakhir: {e}")}</p> })}
                                }
                            };
                            view! {
                                {row("mus", mus)}
                                {row("Hermes (Meow)", hermes_runner)}
                                <div class="list-row">
                                    <span class="list-row-title">"Eksekutor Hermes"</span>
                                    {if !hermes_configured {
                                        view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                    } else if hermes_enabled {
                                        view! { <PawsBadge text="Jalan" tone="success"/> }
                                    } else {
                                        view! { <PawsBadge text="Mati" tone="warning"/> }
                                    }}
                                    <PawsSwitch checked=hermes_switch disabled=!hermes_configured/>
                                </div>
                                {flight.map(|q| view! { <p class="muted">{format!("Sedang mengerjakan antrean {q}")}</p> })}
                                <p class="muted">"mus mengecek antrean lewat API runner (token PAWS_RUNNER_TOKEN) dan melaporkan hasil lewat endpoint yang sama. Pengecekan berkala sudah jalan: cron paws-mus-runner-queue-check tiap 30 menit sejak 24 Nov 2026, jadi mus bekerja berkala tanpa menunggu Arya memintanya."</p>
                                <p class="muted">"Eksekutor Hermes hanya memanggil API chat Hermes (model hermes-agent) dan melaporkan hasil sebagai teks. Ia tidak mengirim email, file, atau menjalankan shell: kalau hasilnya butuh aksi sensitif, ia membuat item Persetujuan dan berhenti. Switch di atas benar-benar menghidupkan dan mematikan watcher eksekutor di server, bukan label."</p>
                            }
                        }}
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Agent A2A"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                    <div class="list-row">
                        <span class="list-row-title">"Server A2A"</span>
                        <button class="pill" on:click=move |_| refresh_a2a()>"Perbarui"</button>
                    </div>
                    <Show
                        when=move || a2a_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || a2a_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show
                        when=move || a2a_status.get().is_none() && a2a_error.get().is_none()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">"Memeriksa status A2A..."</p>
                    </Show>
                    {move || {
                        // The status lines render even before the
                        // status loads (or when the fetch fails):
                        // an empty status means "Mati" and "Belum
                        // dikonfigurasi", never a blank card.
                        let st = a2a_status.get().unwrap_or_default();
                        let enabled = st.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                        let token_configured = st.get("a2a_token_configured").and_then(|v| v.as_bool()).unwrap_or(false);
                        let remote_count = st.get("remote_count").and_then(|v| v.as_u64()).unwrap_or(0);
                        let last_error = st.get("last_error").and_then(|v| v.as_str()).map(str::to_string);
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">"Server A2A"</span>
                                {if enabled {
                                    view! { <PawsBadge text="Jalan" tone="success"/> }
                                } else {
                                    view! { <PawsBadge text="Mati" tone="warning"/> }
                                }}
                                <PawsSwitch checked=a2a_switch disabled=!token_configured/>
                            </div>
                            <div class="list-row">
                                <span class="list-row-title">"Token"</span>
                                {if token_configured {
                                    view! { <PawsBadge text="Terkonfigurasi" tone="success"/> }
                                } else {
                                    view! { <PawsBadge text="Belum dikonfigurasi" tone="warning"/> }
                                }}
                            </div>
                            <p class="muted">{format!("Agent luar terdaftar: {remote_count}")}</p>
                            {last_error.map(|e| view! { <p class="muted">{format!("Error terakhir: {e}")}</p> })}
                            <p class="muted">"Pesan dari luar butuh aturan Allow di Policy (tool a2a_delegate), kalau tidak ditolak."</p>
                        }
                    }}
                    <h2 class="panel-title panel-title-spaced">"Agent luar terdaftar"</h2>
                    <Show
                        when=move || a2a_remotes_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || a2a_remotes_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show
                        when=move || !a2a_remotes.get().is_empty()
                        fallback=move || view! {
                            <p class="muted">"Belum ada agent luar, tambah di bawah."</p>
                        }
                    >
                        <For
                            each=move || a2a_remotes.get()
                            key=|r| r.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                            children=move |remote| {
                                let id = remote.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = remote.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let endpoint = remote.get("endpoint_url").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let binding = remote.get("protocol_binding").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let tenant = remote.get("tenant").and_then(|v| v.as_str()).map(str::to_string);
                                let skills = remote
                                    .get("skills")
                                    .and_then(|v| v.as_array())
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|s| s.get("name").and_then(|v| v.as_str()).map(str::to_string))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default();
                                let has_token = remote.get("has_token").and_then(|v| v.as_bool()).unwrap_or(false);
                                let id_for_delete = id.clone();
                                let name_for_delete = name.clone();
                                view! {
                                    <div class="list-row" style="align-items: flex-start;">
                                        <div style="flex: 1; min-width: 0;">
                                            <span class="list-row-title">{name.clone()}</span>
                                            <br/>
                                            <span class="muted">{endpoint}</span>
                                            <br/>
                                            <span class="muted">{format!("{binding}{}", tenant.map(|t| format!(" · tenant {t}")).unwrap_or_default())}</span>
                                            {(!skills.is_empty()).then(|| view! {
                                                <><br/><span class="muted">{format!("Skill: {skills}")}</span></>
                                            })}
                                            <br/>
                                            <span class="muted">{format!("Token: {}", if has_token { "ya" } else { "tidak" })}</span>
                                        </div>
                                        <PawsButton variant="secondary" on_click=Callback::new(move |_| {
                                            a2a_delete_target.set(Some((id_for_delete.clone(), name_for_delete.clone())));
                                            a2a_delete_show.set(true);
                                        })>"Hapus"</PawsButton>
                                    </div>
                                }
                            }
                        />
                    </Show>
                    <h2 class="panel-title panel-title-spaced">"Tambah agent luar"</h2>
                    <div style="display: flex; flex-direction: column; gap: 8px;">
                        <PawsInput value=a2a_card_url placeholder="URL Agent Card"/>
                        <PawsInput value=a2a_token placeholder="Token Bearer (opsional)"/>
                        <div>
                            <PawsButton on_click=Callback::new(move |_| {
                                let card_url = a2a_card_url.get().trim().to_string();
                                let token = a2a_token.get().trim().to_string();
                                if card_url.is_empty() {
                                    a2a_form_error.set(Some("URL Agent Card wajib diisi.".to_string()));
                                    return;
                                }
                                leptos::task::spawn_local(async move {
                                    match sync::post_a2a_remote(&card_url, &token).await {
                                        Ok(_) => {
                                            a2a_form_error.set(None);
                                            a2a_card_url.set(String::new());
                                            a2a_token.set(String::new());
                                            refresh_a2a();
                                        }
                                        Err(e) => a2a_form_error.set(Some(e)),
                                    }
                                });
                            })>"Tambah agent"</PawsButton>
                        </div>
                    </div>
                    <Show
                        when=move || a2a_form_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || a2a_form_error.get().unwrap_or_default()}</p>
                    </Show>
                    <p class="muted">"URL Agent Card diambil dari agent luar (/.well-known/agent-card.json); token disimpan di server dan tidak pernah ditampilkan lagi."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Agent luar (join)"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                    <div class="list-row">
                        <span class="list-row-title">"Agent luar diundang"</span>
                        <button class="pill" on:click=move |_| refresh_ext()>"Perbarui"</button>
                    </div>
                    <Show
                        when=move || ext_agents_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || ext_agents_error.get().unwrap_or_default()}</p>
                    </Show>
                    <Show
                        when=move || !ext_agents.get().is_empty()
                        fallback=move || view! {
                            <p class="muted">"Belum ada agent luar, undang di bawah."</p>
                        }
                    >
                        <For
                            each=move || ext_agents.get()
                            key=|a| a.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                            children=move |agent| {
                                let id = agent.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = agent.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let status = agent.get("status").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let tone = match status.as_str() {
                                    "Aktif" => "success",
                                    "Dicabut" => "danger",
                                    _ => "warning",
                                };
                                let rooms = agent
                                    .get("rooms")
                                    .and_then(|v| v.as_array())
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|r| r.as_str().map(str::to_string))
                                            .map(|rid| {
                                                store
                                                    .with(|s| {
                                                        s.rooms()
                                                            .into_iter()
                                                            .find(|r| r.id == rid)
                                                            .map(|r| r.name)
                                                    })
                                                    .unwrap_or(rid)
                                            })
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default();
                                let tenants = agent
                                    .get("tenants")
                                    .and_then(|v| v.as_array())
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|t| t.as_str().map(str::to_string))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default();
                                let require_approval = agent.get("require_approval").and_then(|v| v.as_bool()).unwrap_or(true);
                                let id_for_revoke = id.clone();
                                let name_for_revoke = name.clone();
                                view! {
                                    <div class="list-row" style="align-items: flex-start;">
                                        <div style="flex: 1; min-width: 0;">
                                            <span class="list-row-title">{name.clone()}</span>
                                            <PawsBadge text=status.clone() tone=tone/>
                                            <br/>
                                            <span class="muted">{format!("Room: {}", if rooms.is_empty() { "-".to_string() } else { rooms })}</span>
                                            <br/>
                                            <span class="muted">{format!("Tenant: {tenants}")}</span>
                                            <br/>
                                            <span class="muted">{if require_approval { "Hasil lewat Persetujuan dulu".to_string() } else { "Hasil langsung Done".to_string() }}</span>
                                        </div>
                                        <PawsButton variant="secondary" on_click=Callback::new(move |_| {
                                            ext_revoke_target.set(Some((id_for_revoke.clone(), name_for_revoke.clone())));
                                            ext_revoke_show.set(true);
                                        })>"Cabut"</PawsButton>
                                    </div>
                                }
                            }
                        />
                    </Show>
                    <Show
                        when=move || !ext_token.get().is_empty()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">"Token agent baru, salin sekarang, tidak akan ditampilkan lagi:"</p>
                        <input
                            type="text"
                            readonly
                            prop:value=move || ext_token.get()
                            style="width: 100%; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px; font-family: monospace;"
                        />
                    </Show>
                    <h2 class="panel-title panel-title-spaced">"Undang agent luar"</h2>
                    <div style="display: flex; flex-direction: column; gap: 8px;">
                        <PawsInput value=ext_name placeholder="Nama agent (mis. Muse Budi)"/>
                        <PawsSelect
                            value=ext_room
                            options=Signal::derive(move || {
                                let mut opts = vec![(String::new(), "Room pertama (default)".to_string())];
                                opts.extend(
                                    store
                                        .with(|s| s.rooms())
                                        .into_iter()
                                        .map(|r| (r.id, r.name)),
                                );
                                opts
                            })
                        />
                        <PawsInput value=ext_tenants placeholder="Tenant, pisah koma (default: task-agent)"/>
                        <div class="list-row">
                            <span class="list-row-title">"Hasil lewat Persetujuan dulu"</span>
                            <PawsSwitch checked=ext_require_approval/>
                        </div>
                        <div>
                            <PawsButton on_click=Callback::new(move |_| {
                                let name = ext_name.get().trim().to_string();
                                if name.is_empty() {
                                    ext_form_error.set(Some("Nama agent wajib diisi.".to_string()));
                                    return;
                                }
                                let room = ext_room.get();
                                let rooms = if room.is_empty() { None } else { Some(vec![room]) };
                                let tenants: Vec<String> = ext_tenants
                                    .get()
                                    .split(',')
                                    .map(|t| t.trim().to_string())
                                    .filter(|t| !t.is_empty())
                                    .collect();
                                let tenants = if tenants.is_empty() { None } else { Some(tenants) };
                                let require_approval = ext_require_approval.get();
                                leptos::task::spawn_local(async move {
                                    match sync::create_external_agent(&name, rooms, tenants, require_approval).await {
                                        Ok(value) => {
                                            ext_form_error.set(None);
                                            ext_name.set(String::new());
                                            ext_room.set(String::new());
                                            ext_tenants.set("task-agent".to_string());
                                            ext_require_approval.set(true);
                                            if let Some(token) = value.get("token").and_then(|v| v.as_str()) {
                                                ext_token.set(token.to_string());
                                            }
                                            refresh_ext();
                                        }
                                        Err(e) => ext_form_error.set(Some(e)),
                                    }
                                });
                            })>"Undang agent"</PawsButton>
                        </div>
                    </div>
                    <Show
                        when=move || ext_form_error.get().is_some()
                        fallback=move || view! { <></> }
                    >
                        <p class="muted">{move || ext_form_error.get().unwrap_or_default()}</p>
                    </Show>
                    <p class="muted">"Token dibuat acak per agent dan hanya ditampilkan sekali di atas; server hanya menyimpan hash-nya. Cabut mematikan token seketika. Agent hanya melihat tugas yang didelegasikan ke dirinya di room scope-nya, dan hasilnya masuk Persetujuan dulu selama switch di atas menyala."</p>
                    </PawsCardContent>
                </PawsCard>

                <PawsCard>
                    <PawsCardHeader>
                        <PawsCardTitle>"Bersihkan data contoh"</PawsCardTitle>
                    </PawsCardHeader>
                    <PawsCardContent>
                    <p class="muted">"Menghapus baris yang ber-id contoh persis dari database lama (proyek paws-rewrite, waras-fase-4, zapsend, dan isi contoh lainnya). Data yang dibuat Arya tidak tersentuh: hanya id contoh yang dihapus."</p>
                    <PawsButton variant="secondary" on_click=Callback::new(move |_| cleanup_show.set(true))>"Bersihkan data contoh"</PawsButton>
                    {move || cleanup_result.get().map(|c| {
                        let total = c.projects + c.rooms + c.tasks + c.messages + c.documents + c.notifications + c.approvals + c.routines + c.skills + c.memories;
                        view! {
                            <p class="muted" style="margin-top: 8px;">{format!("Dihapus {total} baris contoh: {} proyek, {} room, {} task, {} pesan, {} dokumen, {} notifikasi, {} persetujuan, {} routine, {} skill, {} memori.", c.projects, c.rooms, c.tasks, c.messages, c.documents, c.notifications, c.approvals, c.routines, c.skills, c.memories)}</p>
                        }
                    })}
                    </PawsCardContent>
                </PawsCard>
            </div>

            <ConfirmModal
                show=cleanup_show
                title="Bersihkan data contoh?"
                body="Hanya baris ber-id contoh persis yang dihapus (proyek, room, task, dokumen, pesan, notifikasi, persetujuan, routine, skill, memori contoh). Data yang dibuat Arya tidak tersentuh. Tindakan ini tidak bisa dibatalkan."
                confirm_label="Bersihkan"
                on_confirm=Callback::new(move |_| {
                    let mut cleaned = SeedCleanup::default();
                    store.update(|s| cleaned = s.clear_seed_data());
                    cleanup_result.set(Some(cleaned));
                })
            />
            {move || {
                // The modal is rebuilt when the pending delete
                // target changes, so its title names the agent
                // being deleted. Tasks already delegated to it
                // are not deleted; the agent just stops being
                // selectable in Delegasikan.
                let (id, name) = a2a_delete_target.get().unwrap_or_default();
                let id_for_confirm = id.clone();
                view! {
                    <ConfirmModal
                        show=a2a_delete_show
                        title=format!("Hapus agent luar {name}?")
                        body=format!("Agent {name} dihapus dari daftar agent luar. Tugas yang sudah didelegasikan ke agent ini tidak dihapus. Tindakan ini tidak bisa dibatalkan.")
                        confirm_label="Hapus"
                        on_confirm=Callback::new(move |_| {
                            let id = id_for_confirm.clone();
                            leptos::task::spawn_local(async move {
                                if sync::delete_a2a_remote(&id).await.is_ok() {
                                    refresh_a2a();
                                }
                            });
                        })
                    />
                }
            }}
            {move || {
                // Phase 31: revoke an invited external agent.
                // The token stops working at once; tasks already
                // delegated to it are not deleted.
                let (id, name) = ext_revoke_target.get().unwrap_or_default();
                let id_for_confirm = id.clone();
                view! {
                    <ConfirmModal
                        show=ext_revoke_show
                        title=format!("Cabut agent luar {name}?")
                        body=format!("Token {name} langsung tidak berlaku: agent tidak bisa lagi membaca antrean, claim, atau melapor. Tugas yang sudah didelegasikan ke agent ini tidak dihapus. Tindakan ini tidak bisa dibatalkan.")
                        confirm_label="Cabut"
                        on_confirm=Callback::new(move |_| {
                            let id = id_for_confirm.clone();
                            leptos::task::spawn_local(async move {
                                if sync::revoke_external_agent(&id).await.is_ok() {
                                    refresh_ext();
                                }
                            });
                        })
                    />
                }
            }}
        </div>
    }
}
