mod app;
mod auth;
mod components;
mod data;
mod icons;
mod markdown;
mod motion;
mod notifications;
mod pages;
mod palette;
mod sync;
mod theme;

use leptos::mount::mount_to_body;
use wasm_bindgen::prelude::*;

/// WASM entry point. Trunk builds this crate as a cdylib and loads it
/// from the generated index.html.
#[wasm_bindgen(start)]
pub fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(app::App);
}
