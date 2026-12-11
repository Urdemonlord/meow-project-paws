//! Phase 18: the Paws theme for singlestage, and the bridge that keeps
//! singlestage's light/dark mode following Paws' own theme setting.
//!
//! Values follow FigCraft v52 DS-01: every value below is taken
//! from `style.css` (`:root` for light, `[data-theme="dark"]` for dark).
//! Only the variable *names* are singlestage/shadcn ones.
//!
//! ## Name collisions (read before editing)
//!
//! singlestage and Paws share four variable names with different
//! meanings, and singlestage's `ThemeProvider` writes its theme into
//! a plain unlayered `:root` rule that renders *after* `style.css` in
//! the document, so whatever this theme declares wins over `style.css`
//! for the whole page, on screens that have not migrated yet:
//!
//! * `--muted` — Paws: muted *text* (`#6E6759` / `#A39A87`); shadcn: a
//!   muted *surface* background. This theme keeps the Paws text value,
//!   so unmigrated screens keep readable muted text. Consequence:
//!   singlestage surfaces that use `bg-muted` (TabsList, Kbd, Empty,
//!   table header) render in that mid-taupe instead of a pale wash.
//!   `PawsTabsList` / `PawsSkeleton` override their own background
//!   with an inline style for exactly this reason.
//! * `--accent`: Paws: the strong action colour; shadcn: a subtle
//!   hover background. This theme keeps the Paws value (`#155DFC`
//!   light, `#2B7FFF` dark) with white `--accent-foreground`, so
//!   legacy consumers (unread dot, selected-agent border, focus)
//!   stay visible: `#155DFC` on white is 5.25:1. The pale
//!   `#EFF6FF` wash lives on as `--accent-soft` / `--blue-50` in
//!   style.css only. Consequence: singlestage hover surfaces
//!   (`bg-accent`) render strong blue with white text, and the
//!   Skeleton (`bg-accent`) renders blue; `PawsSkeleton` overrides
//!   its own background.
//! * `--surface` / `--border` — same meaning in both systems; this
//!   theme sets them to exactly the Paws values, so nothing changes.
//!
//! singlestage also hardcodes `DARK_COMMON` in dark mode, which would
//! otherwise hijack `--muted`, `--accent`, `--surface` and `--border`
//! with neutral oklch values. The `dark` block below re-asserts the
//! Paws values *after* `DARK_COMMON` (same `<style>`, later wins), so
//! dark mode keeps the warm Paws tokens.
//!
//! ## Mode
//!
//! Paws has ONE theme setting (`localStorage` key `paws-theme`:
//! `light` / `dark` / `system`, default `system`). `ThemeProvider`'s
//! `mode` prop is only the *initial* value; later changes go through
//! `ThemeProviderContext.mode`. `ThemeModeSync` (rendered inside the
//! provider) registers that signal here, and `apply_theme` in `app.rs`
//! pushes every change into it, so Settings keeps working exactly as
//! before with no second theme setting. No font is loaded from the
//! internet: the system stack from `style.css` still wins, because
//! singlestage's base font rules live in a CSS layer and `style.css`
//! is unlayered.
//!
//! `--warning` (missing in `style.css`, audit P8) is defined in both
//! modes here and in `style.css` itself: light `#B45309` (the amber
//! already in the palette), dark `#F5B544` (the dark token from the
//! `style.css` comment).

use std::borrow::Cow;
use std::cell::RefCell;

use leptos::prelude::*;
use singlestage::Theme::Theme as SsTheme;
use singlestage::{Mode, ThemeProviderContext};

use crate::app::saved_theme;

/// The Paws theme (FigCraft v52 DS-01 tokens) as a singlestage `Theme`.
pub const PAWS_THEME: SsTheme = SsTheme {
    common: Cow::Borrowed(
        r#"
  --radius: 8px;
  --chart-1: #0B7285;
  --chart-2: #C84870;
  --chart-3: #B45309;
  --chart-4: #3C6300;
  --chart-5: #155DFC;
"#,
    ),
    light: Cow::Borrowed(
        r#"
  --background: #FAF7F2;
  --foreground: #121212;
  --card: #FFFFFF;
  --card-foreground: #121212;
  --popover: #FFFFFF;
  --popover-foreground: #121212;
  --primary: #155DFC;
  --primary-foreground: #FFFFFF;
  --secondary: #F3EFE7;
  --secondary-foreground: #121212;
  --muted: #6A6A6A;
  --muted-foreground: #6A6A6A;
  --accent: #155DFC;
  --accent-foreground: #FFFFFF;
  --destructive: #DC2626;
  --destructive-foreground: #FFFFFF;
  --border: #EBEBEB;
  --input: #6A6A6A;
  --ring: #155DFC;
  --sidebar: #1F2227;
  --sidebar-foreground: #D8D5CF;
  --sidebar-primary: #155DFC;
  --sidebar-primary-foreground: #FFFFFF;
  --sidebar-accent: #2A2E35;
  --sidebar-accent-foreground: #FFFFFF;
  --sidebar-border: #31363F;
  --sidebar-ring: #2B7FFF;
  --surface: #FFFFFF;
  --surface-foreground: #121212;
  --code: #FFFFFF;
  --code-foreground: #121212;
  --code-highlight: #F3EFE7;
  --code-number: #6A6A6A;
  --selection: #155DFC;
  --selection-foreground: #FFFFFF;
  --warning: #B45309;
"#,
    ),
    dark: Cow::Borrowed(
        r#"
  --background: #1E1A15;
  --foreground: #F3EFE7;
  --card: #2A251F;
  --card-foreground: #F3EFE7;
  --popover: #2A251F;
  --popover-foreground: #F3EFE7;
  --primary: #155DFC;
  --primary-foreground: #FFFFFF;
  --secondary: #332C24;
  --secondary-foreground: #F3EFE7;
  --muted: #A39A87;
  --muted-foreground: #A39A87;
  --accent: #2B7FFF;
  --accent-foreground: #FFFFFF;
  --destructive: #F87171;
  --destructive-foreground: #221D17;
  --border: #453B2F;
  --input: #A39A87;
  --ring: #93C5FD;
  --sidebar: #232529;
  --sidebar-foreground: #F3EFE7;
  --sidebar-primary: #5865F2;
  --sidebar-primary-foreground: #FFFFFF;
  --sidebar-accent: #453B2F;
  --sidebar-accent-foreground: #F3EFE7;
  --sidebar-border: #453B2F;
  --sidebar-ring: #93C5FD;
  --surface: #2A251F;
  --surface-foreground: #F3EFE7;
  --code: #2A251F;
  --code-foreground: #F3EFE7;
  --code-highlight: #332C24;
  --code-number: #A39A87;
  --selection: #F3EFE7;
  --selection-foreground: #221D17;
  --warning: #F5B544;
"#,
    ),
};

/// Initial `mode` prop for `ThemeProvider`, from the saved Paws theme:
/// `light` / `dark` pass through, `system` becomes singlestage `auto`
/// (follows the OS `prefers-color-scheme` query, same as Paws).
pub fn paws_mode_initial() -> &'static str {
    match saved_theme().as_str() {
        "dark" => "dark",
        "light" => "light",
        _ => "auto",
    }
}

thread_local! {
    /// The live `ThemeProviderContext.mode` signal, once `ThemeModeSync`
    /// has mounted inside the provider. `None` before login (the
    /// provider only wraps the authed shell) and after logout.
    /// WASM is single-threaded, so a thread-local cell is enough; this
    /// is the only way the free function `apply_theme` (called from
    /// Settings) can reach a signal owned by the provider.
    static PAWS_THEME_MODE: RefCell<Option<RwSignal<Mode>>> = const { RefCell::new(None) };
}

fn register_theme_mode(mode: RwSignal<Mode>) {
    PAWS_THEME_MODE.with(|cell| *cell.borrow_mut() = Some(mode));
}

/// Push a Paws theme change (`light` / `dark` / `system`) into the
/// singlestage provider, if it is mounted. No-op before login.
pub fn sync_theme_mode(theme: &str) {
    let mode = Mode::from(theme);
    PAWS_THEME_MODE.with(|cell| {
        if let Some(signal) = *cell.borrow() {
            signal.set(mode);
        }
    });
}

/// Mounted as the first child of `ThemeProvider`. Registers the
/// provider's mode signal (see `sync_theme_mode`) and aligns it with
/// the saved Paws theme once, in case the prop mapping and the saved
/// value ever disagree. Renders nothing.
#[component]
pub fn ThemeModeSync() -> impl IntoView {
    let ctx = use_context::<ThemeProviderContext>()
        .expect("ThemeModeSync must render inside ThemeProvider");
    register_theme_mode(ctx.mode);
    ctx.mode.set(Mode::from(saved_theme().as_str()));
    view! { <></> }
}
