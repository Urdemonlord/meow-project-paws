use leptos::prelude::*;
use paws_core::{
    routine_jitter_minutes, routine_jittered_interval_minutes, MemoryStore, WorkspaceStore,
};

use crate::components::{Avatar, ConfirmModal, PageHeader};

/// Filter chips for the routine list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoutineFilter {
    All,
    Active,
    Inactive,
}

/// Routines (FigCraft v8): agent skills running on a schedule, with
/// schedule, last run, next run, and an on-off switch per routine.
/// Toggling really updates the store. Routines never send, delete,
/// or pay without approval; a routine that is off does not run.
#[component]
pub fn RoutinesPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let query = RwSignal::new(String::new());
    let filter = RwSignal::new(RoutineFilter::All);
    let delete_show = RwSignal::new(false);
    let delete_target: RwSignal<Option<String>> = RwSignal::new(None);
    let new_name = RwSignal::new(String::new());
    let new_agent = RwSignal::new("Task Agent".to_string());
    let new_minutes = RwSignal::new("60".to_string());
    let form_error: RwSignal<Option<String>> = RwSignal::new(None);

    let visible = move || {
        let q = query.get().trim().to_lowercase();
        let f = filter.get();
        store.with(|s| {
            s.routines()
                .into_iter()
                .filter(|r| match f {
                    RoutineFilter::All => true,
                    RoutineFilter::Active => r.enabled,
                    RoutineFilter::Inactive => !r.enabled,
                })
                .filter(|r| {
                    q.is_empty()
                        || r.name.to_lowercase().contains(&q)
                        || r.agent.to_lowercase().contains(&q)
                })
                .collect::<Vec<_>>()
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Routines" subtitle="Otomasi terjadwal · skill agent yang jalan sendiri"/>
            <p class="muted">"Saklar tersimpan di server (SQLite). Routine tidak pernah mengirim pesan keluar, menghapus, atau membayar tanpa persetujuan, semua tindakan berisiko berhenti di Persetujuan."</p>

            <section class="card">
                <h2 class="panel-title">"Guardrail routine"</h2>
                <p class="muted">"Jadwal paling cepat 15 menit (di bawah itu ditolak). Maksimal 20 routine aktif; routine ke-21 dibuat nonaktif. 10 kegagalan berturut-turut mematikan routine otomatis dan menulis entri jurnal. Routine tidak pernah menyela turn yang sedang berjalan; bila agent-nya tidak tersedia, routine dilewati dan dijurnal."</p>
                <p class="muted">"Watcher server memeriksa jadwal tiap 60 detik dan menjalankan routine yang sudah jatuh tempo lewat jalur delegasi normal: task dibuat di proyek pertama, diantrekan ke agent routine-nya, dan lewat policy gateway dulu (initiator Routine). Routine yang dimatikan otomatis tetap tampil di bawah dengan alasannya."</p>
                <p class="muted">"Jitter jadwal (A17): tiap routine jalan sedikit lebih cepat atau lambat dari jadwalnya (plus/minus 10%, minimal 1 menit, tetap dari id routine yang sama) supaya routine tidak jalan berbarengan. Alasan kegagalan terakhir dan diagnosisnya tampil di tiap routine di bawah."</p>
                <p class="muted">{move || {
                    let enabled = store.with(|s| s.routines().iter().filter(|r| r.enabled).count());
                    format!("Routine aktif: {} / 20", enabled)
                }}</p>
                <h3 class="panel-subtitle">"TAMBAH ROUTINE"</h3>
                <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                    <input type="text" placeholder="Nama routine" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev))/>
                    <select prop:value=move || new_agent.get() on:change=move |ev| new_agent.set(event_target_value(&ev))>
                        <For each=move || store.with(|s| s.agents()) key=|a| a.id.to_string() children=move |a| {
                            view! { <option value=a.name.to_string()>{a.name}</option> }
                        }/>
                    </select>
                    <input type="number" min="1" placeholder="Menit" prop:value=move || new_minutes.get() on:input=move |ev| new_minutes.set(event_target_value(&ev)) style="width: 90px;"/>
                    <button class="btn btn-primary" on:click=move |_| {
                        let name = new_name.get().trim().to_string();
                        let agent = new_agent.get();
                        let minutes: u32 = new_minutes.get().trim().parse().unwrap_or(0);
                        if name.is_empty() { form_error.set(Some("Nama routine wajib diisi.".to_string())); return; }
                        let mut result: Result<String, String> = Err("belum dijalankan".to_string());
                        store.update(|s| { result = s.add_routine(&name, &agent, minutes); });
                        match result {
                            Ok(_) => { form_error.set(None); new_name.set(String::new()); }
                            Err(e) => form_error.set(Some(e)),
                        }
                    }>"Tambah routine"</button>
                </div>
                {move || form_error.get().map(|e| view! { <p style="color: var(--danger-text);">{e}</p> })}
            </section>

            <div style="display: flex; gap: 8px; flex-wrap: wrap; align-items: center;">
                <input
                    type="search"
                    placeholder="Cari routine..."
                    prop:value=move || query.get()
                    on:input=move |ev| query.set(event_target_value(&ev))
                    style="flex: 1; min-width: 200px; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-control); background: var(--surface); color: var(--ink); font-size: 13px;"
                />
                <button class="pill" class:pill-primary=move || filter.get() == RoutineFilter::All on:click=move |_| filter.set(RoutineFilter::All)>"Semua"</button>
                <button class="pill" class:pill-primary=move || filter.get() == RoutineFilter::Active on:click=move |_| filter.set(RoutineFilter::Active)>"Aktif"</button>
                <button class="pill" class:pill-primary=move || filter.get() == RoutineFilter::Inactive on:click=move |_| filter.set(RoutineFilter::Inactive)>"Nonaktif"</button>
            </div>

            <p class="muted">
                {move || {
                    let routines = store.with(|s| s.routines());
                    let active = routines.iter().filter(|r| r.enabled).count();
                    format!("{} routine · {} aktif", routines.len(), active)
                }}
            </p>

            <section class="card">
                <h2 class="panel-title">"Routine aktif"</h2>
                <div class="stagger">
                    <For
                        each=visible
                        key=|r| r.id.clone()
                        children=move |routine| {
                            let toggle_id = routine.id.clone();
                            let routine_name = routine.name.clone();
                            // Reactive read inside the item view: a keyed
                            // For reuses the row for an unchanged key, so
                            // a value captured once here would go stale
                            // when the toggle changes it. StoredValue is
                            // Copy, so this closure stays Fn.
                            let routine_id_value = StoredValue::new(routine.id.clone());
                            let is_enabled = move || {
                                let id = routine_id_value.get_value();
                                store.with(|s| {
                                    s.routines()
                                        .into_iter()
                                        .find(|r| r.id == id)
                                        .map(|r| r.enabled)
                                        .unwrap_or(false)
                                })
                            };
                            let rid_count = routine.id.clone();
                            let agent_color = match routine.agent.as_str() {
                                "Knowledge Agent" => "#B45309",
                                "Task Agent" => "#0B7285",
                                "Research Agent" => "#1D4ED8",
                                "Project Manager Agent" => "#C84870",
                                _ => "#9A3050",
                            };
                            view! {
                                <div class="list-row" style="align-items: flex-start; flex-wrap: wrap;">
                                    <div style="flex: 1; min-width: 0;">
                                        <strong>{routine.name}</strong>
                                        <br/>
                                        <span class="muted">{routine.description}</span>
                                    </div>
                                    <span style="display: flex; align-items: center; gap: 6px;">
                                        <Avatar name=routine.initials color=agent_color.to_string() size=28/>
                                        <span>{routine.agent}</span>
                                    </span>
                                    <span class="list-row-meta">{format!("Jadwal: {} ({} menit)", routine.schedule, routine.schedule_minutes)}</span>
                                    <span class="list-row-meta">{format!("Jadwal efektif: setiap ~{} menit (jitter {:+} menit)", routine_jittered_interval_minutes(&routine.id, routine.schedule_minutes), routine_jitter_minutes(&routine.id, routine.schedule_minutes))}</span>
                                    <span class="list-row-meta">{format!("Terakhir: {}", routine.last_run)}</span>
                                    <span class="list-row-meta">{format!("Berikut: {}", routine.next_run)}</span>
                                    <span class="list-row-meta">{move || {
                                        let id = rid_count.clone();
                                        let n = store.with(|st| st.routines().into_iter().find(|r| r.id == id).map(|r| r.failure_count).unwrap_or(0));
                                        format!("Kegagalan berturut-turut: {} / 10", n)
                                    }}</span>
                                    <Show when=move || {
                                        let id = routine_id_value.get_value();
                                        store.with(|st| st.routines().into_iter().find(|r| r.id == id).map(|r| !r.enabled && r.failure_count >= 10).unwrap_or(false))
                                    }>
                                        <div style="flex-basis: 100%; min-width: 0;">
                                            <p style="margin: 0; color: var(--danger-text);">{"Dimatikan otomatis setelah 10 kegagalan beruntun. Aktifkan lagi secara manual bila masalahnya sudah diperbaiki; penghitung kegagalan direset ke 0 saat diaktifkan lagi."}</p>
                                        </div>
                                    </Show>
                                    <Show when=move || {
                                        let id = routine_id_value.get_value();
                                        store.with(|st| st.routines().into_iter().find(|r| r.id == id).map(|r| r.last_failure.is_some()).unwrap_or(false))
                                    }>
                                        <div style="flex-basis: 100%; min-width: 0;">
                                            <p class="muted" style="margin: 0;">{move || {
                                                let id = routine_id_value.get_value();
                                                format!("Kegagalan terakhir: {}", store.with(|st| st.routines().into_iter().find(|r| r.id == id).and_then(|r| r.last_failure.clone()).unwrap_or_default()))
                                            }}</p>
                                            <p class="muted" style="margin: 4px 0 0; overflow-wrap: anywhere;">{move || {
                                                let id = routine_id_value.get_value();
                                                store.with(|st| st.routines().into_iter().find(|r| r.id == id).and_then(|r| r.diagnosis.clone()).unwrap_or_default())
                                            }}</p>
                                        </div>
                                    </Show>
                                    <span style="display: flex; gap: 6px; align-items: center;">
                                        <button class="btn" on:click=move |_| {
                                            let id = routine_id_value.get_value();
                                            delete_target.set(Some(id));
                                            delete_show.set(true);
                                        }>"Hapus"</button>
                                    </span>
                                    <label style="display: flex; align-items: center; gap: 6px; cursor: pointer;">
                                        <input
                                            type="checkbox"
                                            checked=move || is_enabled()
                                            aria-label=format!("Aktifkan routine {}", routine_name)
                                            on:change=move |ev| {
                                                let checked = event_target_checked(&ev);
                                                store.update(|s| { s.set_routine_enabled(&toggle_id, checked); });
                                            }
                                        />
                                        <span>{move || if is_enabled() { "Aktif" } else { "Nonaktif" }}</span>
                                    </label>
                                </div>
                            }
                        }
                    />
                </div>
                <Show when=move || visible().is_empty() fallback=|| ()>
                    <p class="muted">
                        {move || {
                            let q = query.get();
                            if q.trim().is_empty() {
                                "Tidak ada routine pada filter ini.".to_string()
                            } else {
                                format!("Tidak ada routine untuk '{}'.", q.trim())
                            }
                        }}
                    </p>
                    <button class="btn" on:click=move |_| { query.set(String::new()); filter.set(RoutineFilter::All); }>"Hapus filter"</button>
                </Show>
            </section>

            <p class="muted">"Webhook trigger belum dipakai: routine di Paws hanya jalan dari jadwal, bukan dari event luar. Routine yang dimatikan tidak berjalan."</p>

            <ConfirmModal
                show=delete_show
                title="Hapus routine ini?"
                body="Routine dihapus permanen dan tidak jalan lagi sesuai jadwal."
                confirm_label="Hapus"
                on_confirm=Callback::new(move |_| {
                    if let Some(id) = delete_target.get() {
                        store.update(|s| { s.delete_routine(&id); });
                        delete_target.set(None);
                    }
                })
            />
        </div>
    }
}
