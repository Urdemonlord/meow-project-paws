use leptos::prelude::*;
use leptos_router::components::A;

use crate::components::PageHeader;

#[component]
pub fn NotFound() -> impl IntoView {
    view! {
        <div class="page">
            <PageHeader title="Page not found" subtitle="This route does not exist in Paws."/>
            <p><A href="/">"Back to Home"</A></p>
        </div>
    }
}
