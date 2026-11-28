//! Mixer panel (F9): one strip per channel (rack order), per playlist track and the master
//! (pinned right). Strips are views onto the project — see `crate::mixer` and `core::mixer`.

use std::time::Duration;

use beatloom_core::mixer::{meter_band, meter_fraction, parse_db, strips, MeterBand, Strip, UNITY_POS};
use dioxus::prelude::*;

use crate::mixer::{fader_key_delta, strip_view, wheel_delta_db, wheel_delta_pan, FaderDrag, Gesture, MeterBoard, PanDrag, FADER_PX};
use crate::state::studio;
use crate::ui::*;

/// Shared state of the open panel.
#[derive(Clone, Copy)]
struct MixerCtx {
    board: Signal<MeterBoard>,
    fader: Signal<Option<FaderDrag>>,
    pan: Signal<Option<PanDrag>>,
    gesture: Signal<Gesture>,
    /// The strip whose dB readout is being typed into.
    typing: Signal<Option<Strip>>,
}

/// Strip width (CSS px).
const STRIP_W: u32 = 72;

#[component]
pub fn Mixer() -> Element {
    let s = studio();
    let ctx = use_context_provider(|| MixerCtx {
        board: Signal::new(MeterBoard::default()),
        fader: Signal::new(None),
        pan: Signal::new(None),
        gesture: Signal::new(Gesture::default()),
        typing: Signal::new(None),
    });

    // Meter poll at 30 Hz while the panel is open; ballistics run here, never on the audio thread.
    use_future(move || async move {
        let mut board = ctx.board;
        let mut last = std::time::Instant::now();
        loop {
            crate::asyncx::sleep(Duration::from_millis(33)).await;
            let now = std::time::Instant::now();
            let dt = now.duration_since(last).as_secs_f32();
            last = now;
            let shared = s.audio.peek().shared();
            let p = s.project.peek();
            let all = strips(&p);
            match shared {
                Some(sh) => board.write().poll(&sh, &p, &all, dt),
                None => board.write().idle(dt),
            }
        }
    });

    let (channels, tracks): (Vec<Strip>, Vec<Strip>) = {
        let p = s.project.read();
        (p.channels.iter().map(|c| Strip::Channel(c.id)).collect(), (0..p.playlist.tracks).map(Strip::Track).collect())
    };
    let any_clip = ctx.board.read().any_clip();
    let mut fader = ctx.fader;
    let mut pan = ctx.pan;
    let mut gesture = ctx.gesture;
    let dragging = fader.read().is_some() || pan.read().is_some();

    rsx! {
        section {
            class: "flex flex-col border-t bg-card",
            style: "height: 300px;",
            "aria-label": "Mixer",
            div { class: "flex items-center gap-2 border-b px-3 py-1",
                span { class: "bl-label", "Mixer" }
                span { class: "grow" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs,
                    title: "Clear every clip indicator",
                    disabled: !any_clip,
                    onclick: move |_| if let Some(sh) = s.audio.peek().shared() { sh.reset_all_clips() },
                    "Reset clips" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Hide the mixer (F9)",
                    onclick: move |_| s.ui.clone().write().mixer_open = false, "✕" }
            }
            div { class: "flex flex-1 min-h-0",
                // Channels and tracks scroll horizontally; the master never scrolls away.
                div { class: "flex flex-1 min-w-0 overflow-x-auto overflow-y-hidden",
                    if !channels.is_empty() {
                        StripGroup { label: "Channels", strips: channels }
                    }
                    StripGroup { label: "Tracks", strips: tracks }
                }
                div { class: "flex flex-col border-l",
                    div { class: "bl-label px-2 pt-1", "Master" }
                    MixerStrip { strip: Strip::Master }
                }
            }
            // Pointer capture while dragging a fader or knob: moves anywhere on screen keep
            // adjusting, release anywhere ends the gesture.
            if dragging {
                div {
                    class: "fixed inset-0 z-50",
                    style: "cursor: ns-resize;",
                    onmousemove: move |e: MouseEvent| {
                        let y = e.client_coordinates().y;
                        let fine = e.modifiers().shift();
                        let fd = *fader.peek();
                        let pd = *pan.peek();
                        if let Some(d) = fd {
                            let pos = d.pos_at(y, fine);
                            if (pos - d.strip.pos(&s.project.peek())).abs() > 1e-6 {
                                s.edit_gesture(&mut gesture.write(), "Mixer fader", |p| d.strip.set_pos(p, pos));
                            }
                        } else if let Some(d) = pd {
                            let v = d.pan_at(y, fine);
                            if d.strip.pan(&s.project.peek()).is_some_and(|cur| (cur - v).abs() > 1e-6) {
                                s.edit_gesture(&mut gesture.write(), "Mixer pan", |p| d.strip.set_pan(p, v));
                            }
                        }
                    },
                    onmouseup: move |_| {
                        fader.set(None);
                        pan.set(None);
                        gesture.set(Gesture::default());
                    },
                }
            }
        }
    }
}

#[component]
fn StripGroup(label: &'static str, strips: Vec<Strip>) -> Element {
    rsx! {
        div { class: "flex flex-col border-r",
            div { class: "bl-label px-2 pt-1", "{label}" }
            div { class: "flex",
                for st in strips {
                    MixerStrip { key: "{st:?}", strip: st }
                }
            }
        }
    }
}

#[component]
fn MixerStrip(strip: Strip) -> Element {
    let s = studio();
    let ctx: MixerCtx = use_context();
    let mut text = use_signal(String::new);
    let p = s.project.read();
    if !strip.exists(&p) {
        return rsx! {};
    }
    let v = strip_view(&p, strip);
    drop(p);
    let is_master = strip == Strip::Master;
    let mut fader = ctx.fader;
    let mut pan_drag = ctx.pan;
    let mut typing = ctx.typing;
    let dragging_this = fader.read().is_some_and(|d| d.strip == strip);
    let cap_top = (1.0 - v.pos) * (FADER_PX - 12.0);
    let unity_top = (1.0 - UNITY_POS) * (FADER_PX - 12.0) + 6.0;
    let dim = if v.audible { "" } else { "opacity: 0.55;" };
    let typing_this = *typing.read() == Some(strip);
    let db_text = v.db_text.clone();

    rsx! {
        div {
            class: "flex flex-col items-center gap-1 px-1 py-2",
            style: "width: {STRIP_W}px; {dim}",
            // Name (truncated; full name on hover).
            div { class: "bl-label w-full truncate text-center", title: "{v.name}", "{v.name}" }
            // Pan knob (vertical drag, wheel ±1 %, double-click = centre).
            if let Some(pan) = v.pan {
                {
                    let angle = pan * 135.0;
                    rsx! {
                        div {
                            class: "bl-knob relative size-6 cursor-ns-resize",
                            tabindex: 0,
                            role: "slider",
                            "aria-label": "{v.name} pan",
                            "aria-valuemin": "-100",
                            "aria-valuemax": "100",
                            "aria-valuenow": "{(pan * 100.0).round()}",
                            title: "Pan {v.pan_text} — drag, wheel, double-click to centre",
                            onmousedown: move |e: MouseEvent| {
                                e.prevent_default();
                                pan_drag.set(Some(PanDrag { strip, start_y: e.client_coordinates().y, start_pan: pan }));
                            },
                            ondoubleclick: move |_| s.edit_step("Mixer pan centre", |p| strip.set_pan(p, 0.0)),
                            onwheel: move |e: WheelEvent| {
                                e.prevent_default();
                                e.stop_propagation();
                                let d = wheel_delta_pan(e.delta().strip_units().y);
                                s.edit(|p| if let Some(cur) = strip.pan(p) { strip.set_pan(p, cur + d) });
                            },
                            div { class: "pointer-events-none absolute left-0 top-0 h-full w-full",
                                style: "transform: rotate({angle}deg);",
                                div { class: "absolute bg-foreground", style: "left: calc(50% - 1px); top: 2px; width: 2px; height: 8px;" }
                            }
                        }
                        span { class: "bl-value text-muted-foreground", "{v.pan_text}" }
                    }
                }
            } else {
                div { class: "size-6" }
                span { class: "bl-value", " " }
            }
            // Fader beside its meter.
            div { class: "flex items-stretch gap-1", style: "height: {FADER_PX}px;",
                div {
                    class: "bl-fader relative cursor-ns-resize",
                    style: "width: 20px;",
                    tabindex: 0,
                    role: "slider",
                    "aria-label": "{v.name} level",
                    "aria-valuetext": "{v.db_text} dB",
                    "aria-valuenow": "{(v.pos * 100.0).round()}",
                    "aria-valuemin": "0",
                    "aria-valuemax": "100",
                    title: "{v.name}: {v.db_text} dB — drag (Shift = fine), wheel ±0.5 dB, double-click = 0 dB",
                    onmousedown: move |e: MouseEvent| {
                        e.prevent_default();
                        let start_pos = strip.pos(&s.project.peek());
                        fader.set(Some(FaderDrag { strip, start_y: e.client_coordinates().y, start_pos }));
                    },
                    ondoubleclick: move |_| s.edit_step("Mixer fader reset", |p| strip.reset(p)),
                    onwheel: move |e: WheelEvent| {
                        e.prevent_default();
                        e.stop_propagation();
                        let d = wheel_delta_db(e.delta().strip_units().y);
                        if d != 0.0 { s.edit(|p| strip.nudge_db(p, d)); }
                    },
                    onkeydown: move |e: KeyboardEvent| {
                        if let Some(d) = fader_key_delta(&e.key()) {
                            e.prevent_default();
                            e.stop_propagation();
                            s.edit(|p| strip.nudge_db(p, d));
                        }
                    },
                    // 0 dB mark.
                    div { class: "pointer-events-none absolute left-0 right-0 h-px bg-border", style: "top: {unity_top}px;" }
                    div {
                        class: if dragging_this { "bl-fader-cap dragging pointer-events-none absolute" } else { "bl-fader-cap pointer-events-none absolute" },
                        style: "left: 1px; right: 1px; height: 12px; top: {cap_top}px;",
                    }
                }
                StripMeter { strip }
            }
            // Mute / Solo (filled accent when active).
            if !is_master {
                div { class: "flex gap-1",
                    button {
                        class: if v.muted { "bl-btn-ms-on h-5 w-6 text-[10px] font-medium" } else { "bl-btn h-5 w-6 text-[10px] font-medium" },
                        title: if v.muted { "Unmute {v.name}" } else { "Mute {v.name}" },
                        "aria-pressed": "{v.muted}",
                        onclick: move |_| s.edit_step("Mixer mute", |p| strip.toggle_mute(p)),
                        "M"
                    }
                    button {
                        class: if v.soloed { "bl-btn-ms-on h-5 w-6 text-[10px] font-medium" } else { "bl-btn h-5 w-6 text-[10px] font-medium" },
                        title: if v.soloed { "Unsolo {v.name}" } else { "Solo {v.name}" },
                        "aria-pressed": "{v.soloed}",
                        onclick: move |_| s.edit_step("Mixer solo", |p| strip.toggle_solo(p)),
                        "S"
                    }
                }
            } else {
                div { class: "h-5" }
            }
            // dB readout; click to type a value (Enter applies, Escape cancels, invalid = no change).
            if typing_this {
                input {
                    class: "bl-value h-5 w-full rounded-md border border-input bg-secondary px-1 text-center outline-none select-text",
                    value: "{text}",
                    autofocus: true,
                    spellcheck: false,
                    "aria-label": "{v.name} level in dB",
                    oninput: move |e: FormEvent| text.set(e.value()),
                    onkeydown: move |e: KeyboardEvent| {
                        e.stop_propagation();
                        match e.key() {
                            Key::Enter => {
                                if let Some(db) = parse_db(&text.peek()) {
                                    s.edit_step("Mixer level", |p| strip.set_db(p, db));
                                }
                                typing.set(None);
                            }
                            Key::Escape => typing.set(None),
                            _ => {}
                        }
                    },
                    onblur: move |_| typing.set(None),
                }
            } else {
                button {
                    class: "bl-value bl-btn-ghost h-5 w-full",
                    title: "Click to type a level in dB",
                    onclick: move |_| {
                        text.set(db_text.clone());
                        typing.set(Some(strip));
                    },
                    "{v.db_text}"
                }
            }
        }
    }
}

/// Peak meter with hold tick and clip LED (click the LED to reset that strip's clip latch).
#[component]
fn StripMeter(strip: Strip) -> Element {
    let s = studio();
    let ctx: MixerCtx = use_context();
    let (b, clipped) = ctx.board.read().get(strip);
    let h = FADER_PX - 12.0;
    let level = meter_fraction(b.level_db);
    let (f18, f6) = (meter_fraction(-18.0), meter_fraction(-6.0));
    // Three stacked segments, each filled up to the level.
    let seg = |lo: f32, hi: f32| ((level.min(hi) - lo).max(0.0) * h, lo * h);
    let (g_h, g_b) = seg(0.0, f18);
    let (a_h, a_b) = seg(f18, f6);
    let (r_h, r_b) = seg(f6, 1.0);
    let hold = meter_fraction(b.hold_db);
    let hold_cls = match meter_band(b.hold_db) {
        MeterBand::Signal => "bl-meter-signal",
        MeterBand::Accent => "bl-meter-accent",
        MeterBand::Record => "bl-meter-record",
    };
    let readout = if b.level_db.is_finite() { format!("{:.1} dBFS", b.level_db) } else { "-inf dBFS".into() };
    rsx! {
        div { class: "flex flex-col items-center gap-1",
            button {
                class: "flex size-3 items-center justify-center",
                title: if clipped { "Clipped — click to reset" } else { "No clipping" },
                onclick: move |_| if let Some(sh) = s.audio.peek().shared() { crate::mixer::reset_clip(&sh, &s.project.peek(), strip) },
                span { class: if clipped { "bl-meter-clip" } else { "bl-led" } }
            }
            div { class: "bl-meter relative", style: "width: 8px; height: {h}px;", title: "{readout}",
                div { class: "bl-meter-signal absolute left-0 right-0", style: "bottom: {g_b}px; height: {g_h}px;" }
                div { class: "bl-meter-accent absolute left-0 right-0", style: "bottom: {a_b}px; height: {a_h}px;" }
                div { class: "bl-meter-record absolute left-0 right-0", style: "bottom: {r_b}px; height: {r_h}px;" }
                if hold > 0.0 {
                    div { class: "{hold_cls} absolute left-0 right-0 h-px", style: "bottom: {hold * h}px;" }
                }
            }
        }
    }
}
