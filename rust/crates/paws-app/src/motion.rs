//! Motion reel transitions (17 Dec 2026), adapted from the
//! @theecommguy transition reel to real Paws surfaces: number
//! odometer, avatar fan-out, swipe actions, text decode. Drag
//! lift, toast stack, checkmark draw, and delete collapse live in
//! `style.css` plus their owning pages. Most animation is
//! transform/opacity. Two small surfaces animate layout on
//! purpose: the avatar fan-out spread (margin and names width)
//! and the delete collapse (height and spacing, so the column
//! closes without a jump). The checkmark strokes paint. Every
//! animation stops under prefers-reduced-motion: the CSS media
//! query kills transitions, and the JS-driven pieces (decode,
//! delete delay) check `reduced_motion()` first. Dark-mode wipe
//! and carousel depth are deliberately skipped: light theme is
//! forced (13 Dec decision) and Paws has no carousel surface.

use leptos::prelude::*;
use std::time::Duration;
use wasm_bindgen::JsCast;

use crate::components::MemberAvatar;

/// True when the user asked the OS for reduced motion.
pub fn reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        })
        .map(|m| m.matches())
        .unwrap_or(false)
}

/// Decimal digits of `n`, most significant first. Zero is `[0]`.
fn digits_of(n: usize) -> Vec<u8> {
    if n == 0 {
        return vec![0];
    }
    let mut digits = Vec::new();
    let mut rest = n;
    while rest > 0 {
        digits.push((rest % 10) as u8);
        rest /= 10;
    }
    digits.reverse();
    digits
}

/// Digit at `pos` counting from the right (0 = ones). Positions
/// past the most significant digit read as 0, so a keyed digit
/// column keeps its identity when the number gains a digit.
fn digit_at(n: usize, pos: usize) -> u8 {
    let mut rest = n;
    for _ in 0..pos {
        rest /= 10;
    }
    (rest % 10) as u8
}

/// Number odometer: each digit is a 0-9 strip that rolls to the
/// value. Rolls from 0 on mount and on every change, so dashboard
/// stats and nav badges read as counters, not swaps. The real
/// value is the accessible label; the strips are decorative.
#[component]
pub fn OdometerNumber(#[prop(into)] value: Signal<usize>) -> impl IntoView {
    // Shown value lags the real one by one frame so the strips
    // always have a start position to roll from.
    let shown = RwSignal::new(0usize);
    Effect::new(move |_| {
        let target = value.get();
        if reduced_motion() {
            shown.set(target);
        } else {
            set_timeout(move || shown.set(target), Duration::from_millis(60));
        }
    });
    view! {
        <span class="odometer" role="img" aria-label=move || value.get().to_string()>
            <For
                each=move || {
                    let len = digits_of(shown.get().max(value.get())).len();
                    (0..len).rev().collect::<Vec<usize>>()
                }
                key=|pos| *pos
                children=move |pos| {
                    view! {
                        <span class="odo-digit" aria-hidden="true">
                            <span
                                class="odo-strip"
                                style=move || {
                                    format!(
                                        "transform: translateY(-{}em)",
                                        digit_at(shown.get(), pos)
                                    )
                                }
                            >
                                {(0..10).map(|d| view! { <span>{d}</span> }).collect_view()}
                            </span>
                        </span>
                    }
                }
            />
        </span>
    }
}

const DECODE_CHARS: &[u8] = b"ABCDEFGHKMNPRSTUVXYZ0123456789#/";
/// Ticks until the decode fully settles (45ms each, ~540ms total).
const DECODE_TICKS: usize = 12;

/// One decode frame: characters settle left to right, unsettled
/// letters show a deterministic scramble glyph, spaces and
/// punctuation never scramble. At `tick >= DECODE_TICKS` the frame
/// is the target text exactly.
fn decode_frame(target: &str, tick: usize) -> String {
    let chars: Vec<char> = target.chars().collect();
    let settled = chars.len() * tick.min(DECODE_TICKS) / DECODE_TICKS;
    chars
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if i < settled || !c.is_alphanumeric() {
                *c
            } else {
                DECODE_CHARS[(i * 7 + tick * 13) % DECODE_CHARS.len()] as char
            }
        })
        .collect()
}

/// Text decode for the dashboard hero name: scramble glyphs settle
/// into the real text once per change. The real text is the
/// accessible label from the first frame. Reduced motion shows
/// the text immediately, no scramble.
#[component]
pub fn DecodeText(#[prop(into)] text: Signal<String>) -> impl IntoView {
    let shown = RwSignal::new(String::new());
    let generation = RwSignal::new(0u32);
    Effect::new(move |_| {
        let target = text.get();
        let gen = generation.get_untracked() + 1;
        generation.set(gen);
        if reduced_motion() || target.is_empty() {
            shown.set(target);
            return;
        }
        fn step(
            shown: RwSignal<String>,
            generation: RwSignal<u32>,
            gen: u32,
            target: String,
            tick: usize,
        ) {
            if generation.get_untracked() != gen {
                return;
            }
            shown.set(decode_frame(&target, tick));
            if tick < DECODE_TICKS {
                set_timeout(
                    move || step(shown, generation, gen, target, tick + 1),
                    Duration::from_millis(45),
                );
            }
        }
        step(shown, generation, gen, target, 0);
    });
    view! {
        <span role="img" aria-label=move || text.get()>
            <span aria-hidden="true">{move || shown.get()}</span>
        </span>
    }
}

/// Avatar fan-out: overlapping member avatars that spread into a
/// row on hover, keyboard focus, or tap (the whole stack is one
/// 44px button, so touch and keyboard get the same reveal as the
/// mouse). Names appear next to the stack while it is open.
#[component]
pub fn AvatarFanout(#[prop(into)] members: Signal<Vec<(String, String)>>) -> impl IntoView {
    let open = RwSignal::new(false);
    let label = move || {
        let names: Vec<String> = members.get().into_iter().map(|(_, name)| name).collect();
        format!("Team members: {}", names.join(", "))
    };
    view! {
        <button
            type="button"
            class="avatar-fanout"
            class:open=move || open.get()
            aria-expanded=move || open.get().to_string()
            aria-label=label
            on:click=move |_| open.update(|o| *o = !*o)
        >
            <For
                each=move || members.get()
                key=|(id, _)| id.clone()
                children=move |(id, name)| {
                    view! {
                        <span class="fan-item">
                            <MemberAvatar id=id name=name size=32/>
                        </span>
                    }
                }
            />
            <span class="fan-names" aria-hidden="true">
                {move || {
                    members
                        .get()
                        .into_iter()
                        .map(|(_, name)| name)
                        .collect::<Vec<_>>()
                        .join(" · ")
                }}
            </span>
        </button>
    }
}

/// Swipe travel clamp: left only, at most the action width.
fn clamp_swipe(dx: f64) -> f64 {
    dx.clamp(-88.0, 0.0)
}

/// Release past 40% of the action width snaps open, else closed.
fn snap_open(offset: f64) -> bool {
    offset < -35.0
}

/// Swipe actions for a mobile list row: drag left to reveal one
/// 88px action button behind the row. The button is a real button
/// (44px tall, keyboard focus opens the row), so swipe is a
/// shortcut, never the only path. Vertical scroll stays native
/// via `touch-action: pan-y` in CSS.
#[component]
pub fn SwipeRow(
    #[prop(into)] action_label: String,
    on_action: Callback<()>,
    children: Children,
) -> impl IntoView {
    let offset = RwSignal::new(0.0f64);
    let dragging = RwSignal::new(false);
    let start_x = RwSignal::new(0.0f64);
    let start_offset = RwSignal::new(0.0f64);
    // Only the pointer that started the drag may move or end it.
    let active_pointer = RwSignal::new(None::<i32>);
    // A real swipe must not fall through to the row link click.
    let swiped = RwSignal::new(false);
    let close = move || offset.set(0.0);
    view! {
        <div
            class="swipe-row"
            class:dragging=move || dragging.get()
            on:click=move |ev: leptos::ev::MouseEvent| {
                // Keyboard activation has detail 0 and no
                // pointerdown to clear stale suppression; it
                // always clicks. Pointer clicks right after a
                // swipe are the ones suppressed.
                if swiped.get_untracked() && ev.detail() > 0 {
                    ev.prevent_default();
                    ev.stop_propagation();
                }
                swiped.set(false);
            }
        >
            <button
                type="button"
                class="swipe-action"
                aria-label=action_label.clone()
                on:focus=move |_| offset.set(-88.0)
                on:click=move |_| {
                    close();
                    on_action.run(());
                }
            >
                {action_label.clone()}
            </button>
            <div
                class="swipe-surface"
                style=move || format!("transform: translateX({}px)", offset.get())
                on:pointerdown=move |ev: leptos::ev::PointerEvent| {
                    if active_pointer.get_untracked().is_some() {
                        return;
                    }
                    // A new press starts clean: swipe click
                    // suppression only covers the click right
                    // after a swipe, never the next tap.
                    swiped.set(false);
                    // Capture the pointer on the original target,
                    // not the surface: a release outside the row
                    // still bubbles to the pointerup handler, so
                    // dragging cannot stick, and ordinary clicks
                    // on the checkbox or task link keep their
                    // target and still fire.
                    if let Some(target) = ev.target() {
                        if let Ok(el) = target.dyn_into::<web_sys::Element>() {
                            let _ = el.set_pointer_capture(ev.pointer_id());
                        }
                    }
                    active_pointer.set(Some(ev.pointer_id()));
                    dragging.set(true);
                    start_x.set(ev.client_x() as f64);
                    start_offset.set(offset.get_untracked());
                }
                on:pointermove=move |ev: leptos::ev::PointerEvent| {
                    if dragging.get_untracked()
                        && active_pointer.get_untracked() == Some(ev.pointer_id())
                    {
                        let dx = ev.client_x() as f64 - start_x.get_untracked();
                        offset.set(clamp_swipe(start_offset.get_untracked() + dx));
                    }
                }
                on:pointerup=move |ev: leptos::ev::PointerEvent| {
                    if dragging.get_untracked()
                        && active_pointer.get_untracked() == Some(ev.pointer_id())
                    {
                        dragging.set(false);
                        active_pointer.set(None);
                        let current = offset.get_untracked();
                        // Swiped means this drag moved the row,
                        // not that the row sits open: a tap on an
                        // already open row must still reach the
                        // checkbox and the title link.
                        if (current - start_offset.get_untracked()).abs() > 10.0 {
                            swiped.set(true);
                        }
                        offset.set(if snap_open(current) { -88.0 } else { 0.0 });
                    }
                }
                on:pointercancel=move |ev: leptos::ev::PointerEvent| {
                    if active_pointer.get_untracked() == Some(ev.pointer_id()) {
                        dragging.set(false);
                        active_pointer.set(None);
                        // A cancelled drag returns to where it
                        // started, open stays open, closed stays
                        // closed.
                        offset.set(start_offset.get_untracked());
                    }
                }
                on:lostpointercapture=move |ev: leptos::ev::PointerEvent| {
                    // Capture can end without pointerup (browser
                    // gesture takeover). Never leave dragging on.
                    if dragging.get_untracked()
                        && active_pointer.get_untracked() == Some(ev.pointer_id())
                    {
                        dragging.set(false);
                        active_pointer.set(None);
                        offset.set(start_offset.get_untracked());
                    }
                }
            >
                {children()}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{clamp_swipe, decode_frame, digit_at, digits_of, snap_open, DECODE_TICKS};

    #[test]
    fn digits_of_covers_zero_and_multi_digit() {
        assert_eq!(digits_of(0), vec![0]);
        assert_eq!(digits_of(7), vec![7]);
        assert_eq!(digits_of(360), vec![3, 6, 0]);
    }

    #[test]
    fn digit_at_counts_from_the_right() {
        assert_eq!(digit_at(360, 0), 0);
        assert_eq!(digit_at(360, 1), 6);
        assert_eq!(digit_at(360, 2), 3);
        assert_eq!(digit_at(360, 3), 0);
    }

    #[test]
    fn decode_settles_exactly_and_keeps_punctuation() {
        assert_eq!(decode_frame("Arya.", DECODE_TICKS), "Arya.");
        let first = decode_frame("Arya Afendi.", 0);
        assert!(first.ends_with('.'));
        assert!(first.contains(' '));
        assert_eq!(first.chars().count(), "Arya Afendi.".chars().count());
        // Settled prefix grows with the tick.
        let mid = decode_frame("Arya Afendi.", DECODE_TICKS / 2);
        assert!(mid.starts_with("Arya A"));
    }

    #[test]
    fn swipe_clamps_left_and_snaps_past_threshold() {
        assert_eq!(clamp_swipe(50.0), 0.0);
        assert_eq!(clamp_swipe(-50.0), -50.0);
        assert_eq!(clamp_swipe(-200.0), -88.0);
        assert!(!snap_open(-35.0));
        assert!(snap_open(-36.0));
    }
}
