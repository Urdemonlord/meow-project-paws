use leptos::prelude::*;

use crate::components::SlackShell;

/// Slack shell as the default screen (`/`, DESIGN.md v22:
/// pill "Layar default").
#[component]
pub fn SlackShellPage() -> impl IntoView {
    view! { <SlackShell/> }
}

/// Majelis room (`/majelis`, DESIGN.md v20): the same shell,
/// Majelis variant (Ringkasan Tugas panel, no thread strip).
#[component]
pub fn MajelisPage() -> impl IntoView {
    view! { <SlackShell majelis=true/> }
}
