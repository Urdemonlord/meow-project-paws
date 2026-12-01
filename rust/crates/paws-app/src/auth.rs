//! Login and first-run setup pages, Phase 05.
//!
//! Minimal Leptos pages in the Quiet Productivity tokens (the
//! same paper/surface/ink/border as the shell). No shell, no
//! sidebar: these render before the app boots. After a successful
//! login or setup the page reloads, so the app boots logged in.
//!
//! The setup page only exists while zero users exist; the server
//! answers 409 once the founder account is set, so there is no
//! second founder and no way to re-run setup from here.

use leptos::prelude::*;

use crate::sync::{post_login, post_setup, reload_page};

/// Auth gate state, owned by `App` and provided as context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthState {
    Loading,
    NeedsSetup,
    NeedsLogin,
    LoggedIn,
}

/// One auth form: a labelled username input, a labelled password
/// input, an error line (local validation or the server's answer),
/// and a submit button. `server_error` is owned by the page so the
/// async submit can report back into the same line. The username
/// defaults to "Arya" because there is only one founder account.
#[component]
fn AuthForm(
    title: &'static str,
    subtitle: &'static str,
    button: &'static str,
    server_error: RwSignal<String>,
    on_submit: Callback<(String, String)>,
) -> impl IntoView {
    let username = RwSignal::new("Arya".to_string());
    let password = RwSignal::new(String::new());
    let local_error = RwSignal::new(String::new());
    let submit = move || {
        let name = username.get().trim().to_string();
        if name.is_empty() {
            local_error.set("Nama pengguna wajib diisi.".to_string());
            return;
        }
        let pw = password.get();
        if pw.len() < 8 {
            local_error.set("Kata sandi minimal 8 karakter.".to_string());
            return;
        }
        local_error.set(String::new());
        server_error.set(String::new());
        on_submit.run((name, pw));
    };
    view! {
        <div class="auth-page">
            <div class="auth-card">
                <div class="brand" style="margin-bottom: 16px;">
                    <span class="brand-mark"><img src="/assets/meowlabs-mark-paper.png" alt="Meow Labs" width=32 height=32/></span>
                    <span class="brand-text">
                        <span class="brand-name">"Paws"</span>
                        <span class="brand-tagline">"Workspace, CoPilot, Knowledge"</span>
                    </span>
                </div>
                <h1 class="page-title">{title}</h1>
                <p class="muted">{subtitle}</p>
                <label class="auth-label">
                    "Nama pengguna"
                    <input
                        class="auth-input"
                        type="text"
                        placeholder="Nama pengguna"
                        prop:value=move || username.get()
                        on:input=move |ev| username.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                submit();
                            }
                        }
                    />
                </label>
                <label class="auth-label">
                    "Kata sandi"
                    <input
                        class="auth-input"
                        type="password"
                        placeholder="Kata sandi"
                        prop:value=move || password.get()
                        on:input=move |ev| password.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                submit();
                            }
                        }
                    />
                </label>
                <Show when=move || !local_error.get().is_empty()>
                    <p class="auth-error">{move || local_error.get()}</p>
                </Show>
                <Show when=move || !server_error.get().is_empty()>
                    <p class="auth-error">{move || server_error.get()}</p>
                </Show>
                <button class="btn btn-primary auth-submit" on:click=move |_| submit()>
                    {button}
                </button>
                <p class="muted" style="font-size: 12px; margin-top: 16px;">
                    "Paws menyimpan workspace di server ini (SQLite). Kata sandi hanya ada di server, tidak pernah dikirim ke mana pun."
                </p>
            </div>
        </div>
    }
}

/// First-run setup: set the founder password. The founder is Arya.
#[component]
pub fn SetupPage() -> impl IntoView {
    let server_error = RwSignal::new(String::new());
    let on_submit = Callback::new(move |(name, pw): (String, String)| {
        leptos::task::spawn_local(async move {
            match post_setup(&name, &pw).await {
                Ok(()) => reload_page(),
                Err(e) => server_error.set(e),
            }
        });
    });
    view! {
        <AuthForm
            title="Siapkan Paws"
            subtitle="Ini pertama kali Paws jalan di server ini. Buat kata sandi founder (Arya). Setelah ini, halaman setup tertutup."
            button="Buat kata sandi founder"
            server_error=server_error
            on_submit=on_submit
        />
    }
}

/// Login as the founder.
#[component]
pub fn LoginPage() -> impl IntoView {
    let server_error = RwSignal::new(String::new());
    let on_submit = Callback::new(move |(name, pw): (String, String)| {
        leptos::task::spawn_local(async move {
            match post_login(&name, &pw).await {
                Ok(()) => reload_page(),
                Err(e) => server_error.set(e),
            }
        });
    });
    view! {
        <AuthForm
            title="Masuk ke Paws"
            subtitle="Masuk sebagai Arya, founder workspace Meow Labs."
            button="Masuk"
            server_error=server_error
            on_submit=on_submit
        />
    }
}
