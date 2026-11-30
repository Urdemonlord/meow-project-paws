use leptos::prelude::*;
use leptos_router::components::A;

use crate::components::PageHeader;

#[component]
pub fn NotFound() -> impl IntoView {
    view! {
        <div class="page">
            <PageHeader title="Halaman tidak ditemukan" subtitle="Rute ini tidak ada di Paws."/>
            <p><A href="/">"Kembali ke Dashboard"</A></p>
        </div>
    }
}
