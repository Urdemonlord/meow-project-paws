use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use paws_core::{MemoryStore, WorkspaceStore};
use wasm_bindgen::JsCast;

use crate::components::{Badge, ConfirmModal, PageHeader};
use crate::markdown::{extract_headings, render_markdown_with_links};

/// Headings with their index, for the table of contents list.
fn indexed_headings(headings: &[(u8, String)]) -> Vec<(usize, u8, String)> {
    headings
        .iter()
        .enumerate()
        .map(|(i, (level, text))| (i, *level, text.clone()))
        .collect()
}

/// Notes: document list from the store with search, a reader with
/// rendered Markdown, wiki links, backlinks, table of contents, and
/// editing, plus creating new documents. All state lives in the shared
/// store and is lost on reload until a database lands.
#[component]
pub fn NotesPage() -> impl IntoView {
    let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
    let params = use_params_map();
    let project_id = move || {
        params
            .read()
            .get("id")
            .unwrap_or("paws-rewrite".to_string())
    };
    let project = move || {
        let pid = project_id();
        store.with(|s| s.project(&pid).or_else(|| s.projects().into_iter().next()))
    };
    let has_project = move || project().is_some();

    let query = RwSignal::new(String::new());
    let selected = RwSignal::new(None::<String>);
    let editing = RwSignal::new(false);
    let edit_body = RwSignal::new(String::new());
    let show_new = RwSignal::new(false);
    let new_title = RwSignal::new(String::new());
    // Document meta editing (title / status / tag) + delete.
    let meta_editing = RwSignal::new(false);
    let meta_title = RwSignal::new(String::new());
    let meta_status = RwSignal::new("Draf".to_string());
    let meta_tag = RwSignal::new(String::new());
    let delete_show = RwSignal::new(false);
    let delete_target: RwSignal<Option<String>> = RwSignal::new(None);

    let docs = move || {
        let pid = project_id();
        let q = query.get();
        store.with(|s| {
            s.search_documents(&q)
                .into_iter()
                .filter(|d| d.project_id == pid)
                .collect::<Vec<_>>()
        })
    };
    let open_doc = move || {
        selected
            .get()
            .and_then(|id| store.with(|s| s.document(&id)))
    };

    let create_doc = move |_| {
        let title = new_title.get();
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let pid = project().map(|p| p.id).unwrap_or_else(|| {
            let mut id = String::new();
            store.update(|s| id = s.add_project("Paws Rewrite"));
            id
        });
        let mut new_id = String::new();
        store.update(|s| {
            new_id = s.add_document(&pid, &title);
        });
        new_title.set(String::new());
        show_new.set(false);
        editing.set(false);
        selected.set(Some(new_id));
    };

    view! {
        <div class="page">
            <PageHeader title="Documents" subtitle="Markdown local-first, wiki link, dan backlink."/>
            <p class="muted">"Dokumen tersimpan di server (SQLite) dan tetap ada setelah reload."</p>

            <Show when=move || !has_project() fallback=|| ()>
                <section class="card">
                    <h2 class="panel-title">"Belum ada proyek"</h2>
                    <p class="muted">"Buat dokumen pertama: proyek Paws Rewrite dibuat otomatis, lalu dokumennya dibuat di dalamnya."</p>
                    <button class="btn btn-primary" on:click=move |_| show_new.set(true)>"Dokumen baru"</button>
                </section>
            </Show>

            <div style="display: flex; gap: 8px;">
                <input
                    type="search"
                    placeholder="Cari dokumen..."
                    prop:value=move || query.get()
                    on:input=move |ev| query.set(event_target_value(&ev))
                    style="flex: 1; min-width: 0; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                />
                <button class="btn btn-primary" on:click=move |_| show_new.set(true)>"Dokumen baru"</button>
            </div>

            <Show when=move || show_new.get()>
                <div class="card" style="display: flex; gap: 8px; align-items: center;">
                    <input
                        type="text"
                        placeholder="Judul dokumen baru..."
                        prop:value=move || new_title.get()
                        on:input=move |ev| new_title.set(event_target_value(&ev))
                        style="flex: 1; min-width: 0; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                    />
                    <button
                        class="btn btn-primary"
                        disabled=move || new_title.get().trim().is_empty()
                        on:click=create_doc
                    >
                        "Buat dokumen"
                    </button>
                    <button class="btn" on:click=move |_| { new_title.set(String::new()); show_new.set(false); }>"Batal"</button>
                </div>
            </Show>

            <Show when=move || selected.get().is_none()>
                <section class="card">
                    <table class="table">
                        <thead>
                            <tr><th>"Dokumen"</th><th>"Pemilik"</th><th>"Diubah"</th><th>"Status"</th><th>"Tag"</th></tr>
                        </thead>
                        <tbody>
                            <For
                                each=docs
                                key=|d| d.id.clone()
                                children=move |doc| {
                                    let id = doc.id.clone();
                                    let title = doc.title.clone();
                                    let tone = if doc.status == "Selesai" {
                                        "success"
                                    } else if doc.status == "Draf" {
                                        "warning"
                                    } else {
                                        ""
                                    };
                                    view! {
                                        <tr>
                                            <td>
                                                <button
                                                    style="background: none; border: none; padding: 0; color: var(--accent-text); font-weight: 600; cursor: pointer; text-align: left;"
                                                    on:click=move |_| { editing.set(false); selected.set(Some(id.clone())); }
                                                >
                                                    {title}
                                                </button>
                                            </td>
                                            <td>{doc.owner}</td>
                                            <td>{doc.updated}</td>
                                            <td><Badge text=doc.status tone=tone/></td>
                                            <td>{doc.tag}</td>
                                        </tr>
                                    }
                                }
                            />
                        </tbody>
                    </table>
                    <Show when=move || docs().is_empty()>
                        <p class="muted">{move || if query.get().trim().is_empty() { "Belum ada dokumen di proyek ini." } else { "Tidak ada dokumen yang cocok dengan pencarian." }}</p>
                    </Show>
                </section>
            </Show>

            <Show when=move || selected.get().is_some()>
                {move || {
                    match open_doc() {
                        Some(doc) => {
                            let doc_title = doc.title.clone();
                            let doc_owner = doc.owner.clone();
                            let doc_updated = doc.updated.clone();
                            let doc_tag = doc.tag.clone();
                            let doc_status = doc.status.clone();
                            let status_tone = if doc_status == "Selesai" {
                                "success"
                            } else if doc_status == "Draf" {
                                "warning"
                            } else {
                                ""
                            };
                            let all_docs = store.with(|s| s.documents());
                            let (html, headings) = render_markdown_with_links(&doc.body, &all_docs);
                            let backlinks = store.with(|s| s.document_backlinks(&doc.id));
                            let backlink_count = backlinks.len();
                            let has_backlinks = backlink_count > 0;
                            let has_linked_tasks = !store
                                .with(|s| s.tasks_linked_to_document(&doc.id))
                                .is_empty();
                            let has_headings = !headings.is_empty();
                            let body_empty = doc.body.trim().is_empty();
                            let breadcrumb = format!("{} / Documents / {}", project().map(|p| p.name).unwrap_or_default(), doc_title);
                            view! {
                                <div>
                                    <button class="btn" on:click=move |_| { editing.set(false); selected.set(None); }>"Kembali ke daftar"</button>
                                    <div class="room-layout" style="margin-top: 16px;">
                                        <section class="card doc-preview">
                                            <p class="doc-breadcrumb">{breadcrumb}</p>
                                            <h2 class="doc-title">{doc_title}</h2>
                                            <p class="doc-props">
                                                {"Status: "}<Badge text=doc_status tone=status_tone/>{" | Pemilik: "}{doc_owner}{" | Tag: "}{doc_tag}{" | Diubah: "}{doc_updated}
                                            </p>
                                            <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 8px;">
                                                <button
                                                    class="btn"
                                                    on:click=move |_| {
                                                        if let Some(d) = open_doc() {
                                                            meta_title.set(d.title.clone());
                                                            meta_status.set(d.status.clone());
                                                            meta_tag.set(d.tag.clone());
                                                            meta_editing.set(true);
                                                        }
                                                    }
                                                >"Ubah judul / status / tag"</button>
                                                <button
                                                    class="btn"
                                                    on:click=move |_| {
                                                        if let Some(d) = open_doc() {
                                                            delete_target.set(Some(d.id));
                                                            delete_show.set(true);
                                                        }
                                                    }
                                                >"Hapus dokumen"</button>
                                            </div>
                                            <Show when=move || meta_editing.get() fallback=|| ()>
                                                <div class="card" style="display: flex; flex-direction: column; gap: 8px; margin-bottom: 8px;">
                                                    <input
                                                        type="text"
                                                        placeholder="Judul dokumen"
                                                        prop:value=move || meta_title.get()
                                                        on:input=move |ev| meta_title.set(event_target_value(&ev))
                                                        style="padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                    />
                                                    <div style="display: flex; gap: 8px; flex-wrap: wrap;">
                                                        <select
                                                            prop:value=move || meta_status.get()
                                                            on:change=move |ev| meta_status.set(event_target_value(&ev))
                                                            style="padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                        >
                                                            <option value="Draf">"Draf"</option>
                                                            <option value="Ditinjau">"Ditinjau"</option>
                                                            <option value="Selesai">"Selesai"</option>
                                                        </select>
                                                        <input
                                                            type="text"
                                                            placeholder="Tag"
                                                            prop:value=move || meta_tag.get()
                                                            on:input=move |ev| meta_tag.set(event_target_value(&ev))
                                                            style="flex: 1; min-width: 120px; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink);"
                                                        />
                                                    </div>
                                                    <div style="display: flex; gap: 8px;">
                                                        <button
                                                            class="btn btn-primary"
                                                            on:click=move |_| {
                                                                let title = meta_title.get().trim().to_string();
                                                                let status = meta_status.get();
                                                                let tag = meta_tag.get().trim().to_string();
                                                                if let Some(d) = open_doc() {
                                                                    let id = d.id.clone();
                                                                    store.update(|st| {
                                                                        st.update_document_meta(
                                                                            &id,
                                                                            if title.is_empty() { None } else { Some(title) },
                                                                            Some(status),
                                                                            Some(tag),
                                                                        );
                                                                    });
                                                                }
                                                                meta_editing.set(false);
                                                            }
                                                        >"Simpan detail"</button>
                                                        <button class="btn" on:click=move |_| meta_editing.set(false)>"Batal"</button>
                                                    </div>
                                                </div>
                                            </Show>
                                            <Show
                                                when=move || editing.get()
                                                fallback=move || {
                                                    let html = html.clone();
                                                    view! {
                                                        <div>
                                                            <button
                                                                class="btn"
                                                                style="margin-bottom: 8px;"
                                                                on:click=move |_| {
                                                                    if let Some(d) = open_doc() {
                                                                        edit_body.set(d.body.clone());
                                                                        editing.set(true);
                                                                    }
                                                                }
                                                            >
                                                                "Edit"
                                                            </button>
                                                            <Show when=move || !body_empty>
                                                                <div
                                                                    inner_html=html.clone()
                                                                    on:click=move |ev| {
                                                                        // Wiki links are raw HTML inside the
                                                                        // rendered body, so clicks are caught
                                                                        // here by delegation: an anchor with
                                                                        // data-doc opens the target document,
                                                                        // anything else is ignored.
                                                                        let doc_id = ev
                                                                            .target()
                                                                            .and_then(|t| t.dyn_ref::<leptos::web_sys::Element>().cloned())
                                                                            .and_then(|el| el.closest("a[data-doc]").ok().flatten())
                                                                            .and_then(|a| a.get_attribute("data-doc"));
                                                                        if let Some(id) = doc_id {
                                                                            ev.prevent_default();
                                                                            editing.set(false);
                                                                            selected.set(Some(id));
                                                                        }
                                                                    }
                                                                />
                                                            </Show>
                                                            <Show when=move || body_empty>
                                                                <p class="muted">"Dokumen masih kosong. Klik Edit untuk menulis."</p>
                                                            </Show>
                                                        </div>
                                                    }
                                                }
                                            >
                                                <textarea
                                                    prop:value=move || edit_body.get()
                                                    on:input=move |ev| {
                                                        let v = event_target::<leptos::web_sys::HtmlTextAreaElement>(&ev).value();
                                                        edit_body.set(v);
                                                    }
                                                    style="width: 100%; min-height: 320px; padding: 8px 12px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--ink); font-family: var(--font-code); font-size: 13px; line-height: 1.5;"
                                                    aria-label="Isi dokumen (Markdown)"
                                                />
                                                <div style="display: flex; gap: 8px; margin-top: 8px;">
                                                    <button
                                                        class="btn btn-primary"
                                                        on:click=move |_| {
                                                            let body = edit_body.get();
                                                            if let Some(d) = open_doc() {
                                                                store.update(|s| { s.update_document(&d.id, &body); });
                                                            }
                                                            editing.set(false);
                                                        }
                                                    >
                                                        "Simpan"
                                                    </button>
                                                    <button class="btn" on:click=move |_| editing.set(false)>"Batal"</button>
                                                </div>
                                            </Show>
                                        </section>
                                        <aside class="card">
                                            <Show when=move || has_headings>
                                                <h2 class="panel-title">"Daftar isi"</h2>
                                                <For
                                                    each=move || {
                                                        open_doc()
                                                            .map(|d| indexed_headings(&extract_headings(&d.body)))
                                                            .unwrap_or_default()
                                                    }
                                                    key=|(i, _, _)| *i
                                                    children=move |(i, level, text)| {
                                                        let href = format!("#toc-{i}");
                                                        let style = format!("display: block; margin-left: {}px; padding: 2px 0;", (level - 1) * 12);
                                                        view! { <a href=href style=style>{text}</a> }
                                                    }
                                                />
                                            </Show>
                                            <h2 class="panel-title panel-title-spaced">{format!("Backlink ({backlink_count})")}</h2>
                                            <Show
                                                when=move || has_backlinks
                                                fallback=move || { view! { <p class="muted">"Tidak ada dokumen yang menaut ke dokumen ini."</p> } }
                                            >
                                                <For
                                                    each=move || {
                                                        open_doc()
                                                            .map(|d| store.with(|s| s.document_backlinks(&d.id)))
                                                            .unwrap_or_default()
                                                    }
                                                    key=|d| d.id.clone()
                                                    children=move |doc| {
                                                        let id = doc.id.clone();
                                                        let title = doc.title.clone();
                                                        view! {
                                                            <div class="list-row">
                                                                <button
                                                                    style="background: none; border: none; padding: 0; color: var(--accent-text); font-weight: 600; cursor: pointer; text-align: left;"
                                                                    on:click=move |_| { editing.set(false); selected.set(Some(id.clone())); }
                                                                >
                                                                    {title}
                                                                </button>
                                                            </div>
                                                        }
                                                    }
                                                />
                                            </Show>
                                            <h2 class="panel-title panel-title-spaced">"Tugas terkait"</h2>
                                            <Show
                                                when=move || has_linked_tasks
                                                fallback=move || { view! { <p class="muted">"Belum ada task yang menautkan dokumen ini."</p> } }
                                            >
                                                <For
                                                    each=move || {
                                                        open_doc()
                                                            .map(|d| store.with(|s| s.tasks_linked_to_document(&d.id)))
                                                            .unwrap_or_default()
                                                    }
                                                    key=|t| t.id.clone()
                                                    children=move |task| {
                                                        let href = format!("/project/{}/board", task.project_id);
                                                        let title = task.title.clone();
                                                        view! {
                                                            <div class="list-row">
                                                                <A href=href>{title}</A>
                                                            </div>
                                                        }
                                                    }
                                                />
                                            </Show>
                                        </aside>
                                    </div>
                                </div>
                            }.into_any()
                        }
                        None => view! {
                            <div>
                                <button class="btn" on:click=move |_| { editing.set(false); selected.set(None); }>"Kembali ke daftar"</button>
                                <p class="muted" style="margin-top: 16px;">"Dokumen tidak ditemukan."</p>
                            </div>
                        }.into_any(),
                    }
                }}
            </Show>

            <ConfirmModal
                show=delete_show
                title="Hapus dokumen ini?"
                body="Dokumen dihapus permanen, dan task yang menautkannya kehilangan tautan itu."
                confirm_label="Hapus"
                on_confirm=Callback::new(move |_| {
                    if let Some(id) = delete_target.get() {
                        store.update(|s| { s.delete_document(&id); });
                        selected.set(None);
                        editing.set(false);
                        meta_editing.set(false);
                        delete_target.set(None);
                    }
                })
            />
        </div>
    }
}
