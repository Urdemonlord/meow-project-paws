use leptos::prelude::*;
use paws_core::{MemoryStore, SkillStatus, WorkspaceStore};

use crate::components::{Badge, ConfirmModal, Icon, PageHeader};

/// Skills & Memory (FigCraft v8): skills agents wrote from
/// experience, with Tested/New status, and Markdown memories with
/// Reviewed/Not-reviewed status. Unreviewed memory is marked as not
/// used for decisions. Marking a memory reviewed really updates the
/// store.
#[component]
pub fn SkillsPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    // The revise select defaults to the first skill that exists.
    // A hardcoded "s1" is stale: the seed skills s1-s4 were
    // retired in Phase 10, so on a fresh DB the first skill
    // created gets "s5" and revise always answered "Skill tidak
    // ditemukan." until the user changed the select by hand.
    let revise_skill_id = RwSignal::new(store.with(|s| {
        s.agent_skills()
            .first()
            .map(|sk| sk.id.clone())
            .unwrap_or_default()
    }));
    let revise_version = RwSignal::new("1".to_string());
    let revise_name = RwSignal::new(String::new());
    let revise_notice: RwSignal<Option<String>> = RwSignal::new(None);
    let draft_name = RwSignal::new(String::new());
    let draft_agent = RwSignal::new("Task Agent".to_string());
    let new_skill_name = RwSignal::new(String::new());
    let new_skill_agent = RwSignal::new("Task Agent".to_string());
    let new_memory = RwSignal::new(String::new());
    let delete_show = RwSignal::new(false);
    // ("skill", id) or ("memory", id): what the modal will delete.
    let delete_target: RwSignal<Option<(String, String)>> = RwSignal::new(None);
    let mcp_query = RwSignal::new(String::new());
    let cmd_result: RwSignal<Option<String>> = RwSignal::new(None);
    let cmd_dry = RwSignal::new(true);

    view! {
        <div class="page">
            <PageHeader title="Skills & Memory" subtitle="Yang dipelajari agent dari pengalaman · memori yang bisa ditinjau"/>
            <p class="muted">"Skill yang teruji dipakai ulang otomatis; yang baru ditandai. Memori yang belum ditinjau tidak dipakai agent untuk keputusan. Tiap skill berversi, revisi menolak versi basi, draf skill-creator hanya tersimpan saat tombol Simpan ditekan, MCP dimuat on-demand, dan perintah punya 3 lapis + dry-run."</p>

            <div class="grid-2">
                <section class="card">
                    <h2 class="panel-title">"Skills agent"</h2>
                    <For
                        each=move || store.with(|s| s.agent_skills())
                        key=|s| s.id.clone()
                        children=move |skill| {
                            let tone = if skill.status == SkillStatus::Tested { "success" } else { "" };
                            let skill_id_status = skill.id.clone();
                            let skill_id_delete = skill.id.clone();
                            let next_status = if skill.status == SkillStatus::Tested {
                                SkillStatus::New
                            } else {
                                SkillStatus::Tested
                            };
                            let next_label = if skill.status == SkillStatus::Tested {
                                "Tandai Baru"
                            } else {
                                "Tandai Teruji"
                            };
                            view! {
                                <div class="list-row" style="align-items: flex-start;">
                                    <Icon name="book-open" size=16/>
                                    <div style="flex: 1; min-width: 0;">
                                        <strong>{skill.name}</strong>
                                        {" "}
                                        {move || {
                                            let id = skill.id.clone();
                                            let v = store.with(|st| st.agent_skills().into_iter().find(|x| x.id == id).map(|x| x.version).unwrap_or(0));
                                            view! { <Badge text=format!("v{}", v) tone="info"/> }
                                        }}
                                        <br/>
                                        <span class="muted">{skill.agent}</span>
                                        <br/>
                                        <span class="muted">{skill.learned_from}</span>
                                    </div>
                                    <span style="text-align: right;">
                                        <strong>{format!("Dipakai {}×", skill.used_count)}</strong>
                                        <br/>
                                        <Badge text=skill.status.label() tone=tone/>
                                        <br/>
                                        <button class="btn" style="margin-top: 4px;" on:click=move |_| {
                                            let id = skill_id_status.clone();
                                            store.update(|st| { st.set_skill_status(&id, next_status); });
                                        }>{next_label}</button>
                                        <br/>
                                        <button class="btn" style="margin-top: 4px;" on:click=move |_| {
                                            delete_target.set(Some(("skill".to_string(), skill_id_delete.clone())));
                                            delete_show.set(true);
                                        }>"Hapus"</button>
                                    </span>
                                </div>
                            }
                        }
                    />
                    <h3 class="panel-subtitle">"BUAT SKILL"</h3>
                    <p class="muted">"Founder bisa menambah skill langsung (status awal Baru) dan menandai Teruji/Baru di tiap kartu."</p>
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <input type="text" placeholder="Nama skill baru" prop:value=move || new_skill_name.get() on:input=move |ev| new_skill_name.set(event_target_value(&ev))/>
                        <select prop:value=move || new_skill_agent.get() on:change=move |ev| new_skill_agent.set(event_target_value(&ev))>
                            <For each=move || store.with(|s| s.agents()) key=|a| a.id.to_string() children=move |a| {
                                view! { <option value=a.name.to_string()>{a.name}</option> }
                            }/>
                        </select>
                        <button class="btn btn-primary" on:click=move |_| {
                            let name = new_skill_name.get().trim().to_string();
                            if name.is_empty() { return; }
                            let agent = new_skill_agent.get();
                            store.update(|st| { st.add_skill(&name, &agent); });
                            new_skill_name.set(String::new());
                        }>"Buat skill"</button>
                    </div>
                    <Show when=move || store.with(|s| s.agent_skills()).is_empty() fallback=|| ()>
                        <p class="muted">"Belum ada skill. Buat yang pertama dari form di atas."</p>
                    </Show>
                </section>

                <section class="card">
                    <h2 class="panel-title">"Memori"</h2>
                    <For
                        each=move || store.with(|s| s.memories())
                        key=|m| m.id.clone()
                        children=move |memory| {
                            // StoredValue is Copy, so the click handler
                            // below stays Fn and the row closure with it.
                            let review_id = StoredValue::new(memory.id.clone());
                            // Reactive read inside the item view: a keyed
                            // For reuses the row for an unchanged key, so
                            // a value captured once here would go stale
                            // when the review lands.
                            let is_reviewed = move || {
                                let id = review_id.get_value();
                                store.with(|s| {
                                    s.memories()
                                        .into_iter()
                                        .find(|m| m.id == id)
                                        .map(|m| m.reviewed)
                                        .unwrap_or(false)
                                })
                            };
                            view! {
                                <div class="list-row" style="align-items: flex-start;">
                                    <Icon name="book-open" size=16/>
                                    <div style="flex: 1; min-width: 0;">
                                        <strong>{memory.text}</strong>
                                        <br/>
                                        <span class="muted">{memory.source}</span>
                                        <Show when=move || !is_reviewed() fallback=|| ()>
                                            <br/>
                                            <span class="muted">"Memori ini tidak dipakai agent untuk keputusan sampai ditinjau."</span>
                                        </Show>
                                    </div>
                                    <span style="text-align: right;">
                                        {move || if is_reviewed() {
                                            view! { <Badge text="Ditinjau" tone="success"/> }.into_any()
                                        } else {
                                            view! { <Badge text="Belum ditinjau" tone=""/> }.into_any()
                                        }}
                                        <Show when=move || !is_reviewed() fallback=|| ()>
                                            <br/>
                                            <button class="btn" style="margin-top: 4px;" on:click=move |_| {
                                                let id = review_id.get_value();
                                                store.update(|s| { s.mark_memory_reviewed(&id); });
                                            }>"Tandai ditinjau"</button>
                                        </Show>
                                        <br/>
                                        <button class="btn" style="margin-top: 4px;" on:click=move |_| {
                                            let id = review_id.get_value();
                                            delete_target.set(Some(("memory".to_string(), id)));
                                            delete_show.set(true);
                                        }>"Hapus"</button>
                                    </span>
                                </div>
                            }
                        }
                    />
                    <h3 class="panel-subtitle">"TAMBAH MEMORI"</h3>
                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                        <input type="text" placeholder="Tulis memori baru..." prop:value=move || new_memory.get() on:input=move |ev| new_memory.set(event_target_value(&ev)) style="flex: 1; min-width: 160px;"/>
                        <button class="btn btn-primary" on:click=move |_| {
                            let text = new_memory.get().trim().to_string();
                            if text.is_empty() { return; }
                            store.update(|st| { st.add_memory(&text); });
                            new_memory.set(String::new());
                        }>"Tambah memori"</button>
                    </div>
                    <Show when=move || store.with(|s| s.memories()).is_empty() fallback=|| ()>
                        <p class="muted">"Belum ada memori."</p>
                    </Show>
                </section>
            </div>

            <section class="card">
                <h2 class="panel-title">"Revisi skill (version-guarded)"</h2>
                <p class="muted">"Revisi wajib menyebut versi yang dibaca; versi basi ditolak. Revisi lama tersimpan; update library tidak mengubah salinan terpasang sampai Arya memasang revisi baru."</p>
                <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                    <select prop:value=move || revise_skill_id.get() on:change=move |ev| revise_skill_id.set(event_target_value(&ev))>
                        <For each=move || store.with(|s| s.agent_skills()) key=|sk| sk.id.clone() children=move |sk| {
                            view! { <option value=sk.id.clone()>{format!("{} (v{})", sk.name, sk.version)}</option> }
                        }/>
                    </select>
                    <input type="number" min="1" placeholder="Versi yang dibaca" prop:value=move || revise_version.get() on:input=move |ev| revise_version.set(event_target_value(&ev)) style="width: 120px;"/>
                    <input type="text" placeholder="Nama revisi" prop:value=move || revise_name.get() on:input=move |ev| revise_name.set(event_target_value(&ev))/>
                    <button class="btn btn-primary" on:click=move |_| {
                        // The select shows the first skill when the
                        // signal matches no option (e.g. a skill was
                        // created after this page mounted), so the
                        // click resolves to a visible skill instead
                        // of revising a stale id.
                        let id = {
                            let cur = revise_skill_id.get();
                            if store.with(|s| {
                                s.agent_skills().iter().any(|sk| sk.id == cur)
                            }) {
                                cur
                            } else {
                                store.with(|s| {
                                    s.agent_skills()
                                        .first()
                                        .map(|sk| sk.id.clone())
                                        .unwrap_or_default()
                                })
                            }
                        };
                        let name = revise_name.get().trim().to_string();
                        let version: u32 = revise_version.get().trim().parse().unwrap_or(0);
                        if name.is_empty() { revise_notice.set(Some("Nama revisi wajib diisi.".to_string())); return; }
                        let mut result = Ok(());
                        store.update(|st| { result = st.revise_skill(&id, version, &name); });
                        match result {
                            Ok(()) => { revise_notice.set(Some(format!("Revisi tersimpan sebagai v{}.", version + 1))); revise_name.set(String::new()); }
                            Err(e) => revise_notice.set(Some(e)),
                        }
                    }>"Revisi skill"</button>
                </div>
                {move || revise_notice.get().map(|n| view! { <p class="muted">{n}</p> })}
                <h3 class="panel-subtitle">"RIWAYAT REVISI"</h3>
                <For
                    each=move || store.with(|s| s.skill_revisions(&revise_skill_id.get()))
                    key=|r| format!("{}-v{}", r.id, r.version)
                    children=move |rev| {
                        let id = rev.id.clone();
                        let version = rev.version;
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">{format!("{} · v{}", rev.name, rev.version)}</span>
                                <button class="btn" on:click=move |_| { let id = id.clone(); store.update(|st| { st.install_skill_revision(&id, version); }); }>"Pasang revisi ini"</button>
                            </div>
                        }
                    }
                />
            </section>

            <section class="card">
                <h2 class="panel-title">"Skill creator (draf)"</h2>
                <p class="muted">"Draf skill buatan agent TIDAK tersimpan otomatis: hanya tersimpan saat Arya menekan tombol Simpan."</p>
                <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                    <input type="text" placeholder="Nama skill baru" prop:value=move || draft_name.get() on:input=move |ev| draft_name.set(event_target_value(&ev))/>
                    <select prop:value=move || draft_agent.get() on:change=move |ev| draft_agent.set(event_target_value(&ev))>
                        <For each=move || store.with(|s| s.agents()) key=|a| a.id.to_string() children=move |a| {
                            view! { <option value=a.name.to_string()>{a.name}</option> }
                        }/>
                    </select>
                    <button class="btn" on:click=move |_| {
                        let name = draft_name.get().trim().to_string();
                        if name.is_empty() { return; }
                        let agent = draft_agent.get();
                        store.update(|st| { st.create_skill_draft(&name, &agent); });
                        draft_name.set(String::new());
                    }>"Buat draf"</button>
                </div>
                <For
                    each=move || store.with(|s| s.skill_drafts())
                    key=|d| d.id.clone()
                    children=move |draft| {
                        let id = draft.id.clone();
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">{format!("{} · {} · {}", draft.name, draft.agent, if draft.saved { "tersimpan" } else { "draf (belum tersimpan)" })}</span>
                                <button class="btn" disabled=draft.saved on:click=move |_| { let id = id.clone(); store.update(|st| { st.save_skill_draft(&id); }); }>"Simpan"</button>
                            </div>
                        }
                    }
                />
            </section>

            <section class="card">
                <h2 class="panel-title">"MCP (deferred loading)"</h2>
                <p class="muted">"Registry hanya berisi nama; skema dimuat on-demand dengan load_tools(nama/kata kunci). Tidak ada server MCP sungguhan di sini, hanya registry + state load per agent. Centang 'Perlu persetujuan' (A4) pada satu tool: pemakaian tool itu oleh agent atau routine ditolak policy gateway, hanya orang yang boleh memakainya langsung. Tool tulis sudah dicentang dari awal."</p>
                <For
                    each=move || store.with(|s| s.mcp_tools())
                    key=|t| t.name.clone()
                    children=move |tool| {
                        let name_for_check = tool.name.clone();
                        let name_for_toggle = tool.name.clone();
                        let name_for_label = tool.name.clone();
                        view! {
                            <div class="list-row">
                                <span class="list-row-title">{format!("{} · server {}", tool.name, tool.server)}</span>
                                <span class="list-row-meta">{if tool.loaded { "dimuat" } else { "belum dimuat" }}</span>
                                <label style="display: flex; align-items: center; gap: 6px; cursor: pointer;">
                                    <input
                                        type="checkbox"
                                        checked=move || store.with(|s| s.tool_requires_approval(&name_for_check))
                                        aria-label=format!("Tool {} perlu persetujuan", name_for_label)
                                        on:change=move |ev| {
                                            let checked = event_target_checked(&ev);
                                            store.update(|s| { s.set_tool_approval(&name_for_toggle, checked); });
                                        }
                                    />
                                    <span>"Perlu persetujuan"</span>
                                </label>
                            </div>
                        }
                    }
                />
                <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 8px;">
                    <input type="text" placeholder="nama / kata kunci, mis. github" prop:value=move || mcp_query.get() on:input=move |ev| mcp_query.set(event_target_value(&ev))/>
                    <button class="btn" on:click=move |_| {
                        let q = mcp_query.get();
                        store.update(|st| { st.load_mcp_tools_for_agent("Task Agent", &q); });
                    }>"Muat tools untuk Task Agent"</button>
                </div>
                <p class="muted">{move || format!("Dimuat untuk Task Agent: {}", store.with(|s| s.loaded_mcp_tools("Task Agent")).join(", "))}</p>
            </section>

            <section class="card">
                <h2 class="panel-title">"Perintah 3 lapis"</h2>
                <p class="muted">"Shortcut / API / Raw. Dry-run hanya menampilkan pratinjau, tidak pernah mengeksekusi efek samping. Hasil memakai envelope JSON ok/data/meta (larksuite/cli)."</p>
                <h3 class="panel-subtitle">"PAKET SKILL.md PER DOMAIN"</h3>
                <For
                    each=move || {
                        let mut packs: Vec<String> = store.with(|s| s.commands()).into_iter().map(|c| c.skill_pack).collect();
                        packs.sort();
                        packs.dedup();
                        packs
                    }
                    key=|p| p.clone()
                    children=move |pack| {
                        view! { <p class="muted">{pack}</p> }
                    }
                />
                <label style="display: flex; gap: 6px; align-items: center;">
                    <input type="checkbox" checked=move || cmd_dry.get() on:change=move |ev| cmd_dry.set(event_target_checked(&ev))/>
                    <span>"Dry-run (pratinjau saja)"</span>
                </label>
                <For
                    each=move || store.with(|s| s.commands())
                    key=|c| c.id.clone()
                    children=move |cmd| {
                        let id = cmd.id.clone();
                        let dry = cmd_dry;
                        view! {
                            <div class="list-row" style="align-items: flex-start;">
                                <div style="flex: 1; min-width: 0;">
                                    <strong>{cmd.name.clone()}</strong>
                                    <br/>
                                    <span class="muted">{format!("{} · {} · domain {} · {}", cmd.layer.label(), cmd.command, cmd.domain, cmd.skill_pack)}</span>
                                </div>
                                <button class="btn" on:click=move |_| {
                                    let id = id.clone();
                                    let dry_run = dry.get();
                                    let mut out = String::new();
                                    store.update(|st| {
                                        let r = st.run_command(&id, dry_run, "{}");
                                        out = format!("{{\"ok\": {}, \"data\": \"{}\", \"meta\": \"{}\"}}", r.ok, r.data, r.meta);
                                    });
                                    cmd_result.set(Some(out));
                                }>"Jalankan"</button>
                            </div>
                        }
                    }
                />
                {move || cmd_result.get().map(|r| view! { <p><code>{r}</code></p> })}
            </section>

            <p class="muted">"Skill dan memori adalah milik workspace, ikut pindah kalau agent diganti model."</p>

            <ConfirmModal
                show=delete_show
                title="Hapus ini?"
                body="Item dihapus permanen dan tidak bisa dikembalikan."
                confirm_label="Hapus"
                on_confirm=Callback::new(move |_| {
                    if let Some((kind, id)) = delete_target.get() {
                        store.update(|s| {
                            if kind == "skill" {
                                s.delete_skill(&id);
                            } else {
                                s.delete_memory(&id);
                            }
                        });
                        delete_target.set(None);
                    }
                })
            />
        </div>
    }
}
