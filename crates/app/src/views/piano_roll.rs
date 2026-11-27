//! Piano roll: note grid for the selected channel in the current pattern.

use beatloom_core::model::{ChannelId, Note};
use beatloom_core::time::{is_black_key, note_name, PITCH_MAX, PITCH_MIN, PPQ, TICKS_PER_BAR};
use dioxus::prelude::*;

use crate::state::studio;
use crate::ui::*;

const ROW_H: f64 = 14.0;
const SNAPS: [(u32, &str); 5] = [(96, "1/4"), (48, "1/8"), (24, "1/16"), (12, "1/32"), (1, "None")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag {
    None,
    Move { idx: usize, x0: f64, y0: f64, start0: u32, pitch0: u8 },
    Resize { idx: usize, x0: f64, len0: u32 },
}

fn rows() -> u32 {
    (PITCH_MAX - PITCH_MIN + 1) as u32
}

fn pitch_at(y: f64) -> u8 {
    let row = (y / ROW_H).floor().clamp(0.0, rows() as f64 - 1.0) as u8;
    PITCH_MAX - row
}

fn grid_background(px_per_tick: f64, snap: u32) -> String {
    let snap_px = (snap.max(6) as f64 * px_per_tick).max(4.0);
    let beat_px = PPQ as f64 * px_per_tick;
    let bar_px = TICKS_PER_BAR as f64 * px_per_tick;
    // Black-key rows inside one octave, top row = B.
    let oct = ROW_H * 12.0;
    let mut stops = Vec::new();
    for r in 0..12u8 {
        let pitch = 11 - r; // B..C
        let c = if is_black_key(pitch) { "rgba(0,0,0,0.28)" } else { "rgba(255,255,255,0.025)" };
        stops.push(format!("{c} {}px {}px", r as f64 * ROW_H, (r + 1) as f64 * ROW_H));
    }
    format!(
        "background-image: \
         repeating-linear-gradient(to right, rgba(255,255,255,0.22) 0 1px, transparent 1px {bar_px}px), \
         repeating-linear-gradient(to right, rgba(255,255,255,0.10) 0 1px, transparent 1px {beat_px}px), \
         repeating-linear-gradient(to right, rgba(255,255,255,0.04) 0 1px, transparent 1px {snap_px}px), \
         repeating-linear-gradient(to bottom, rgba(0,0,0,0.35) 0 1px, transparent 1px {ROW_H}px), \
         linear-gradient(to bottom, {}); \
         background-size: auto, auto, auto, auto, 100% {oct}px;",
        stops.join(", ")
    )
}

#[component]
pub fn PianoRoll() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let Some(ch_id) = s.selected_channel() else {
        return rsx! { div { class: "p-6 text-sm text-muted-foreground", "Add a channel in the Channel Rack first." } };
    };
    let pat_id = s.current_pattern();
    let snap = ui.read().snap;
    let mut zoom = use_signal(|| 1.0f64);
    let px = 22.0 / 24.0 * zoom();
    let mut drag = use_signal(|| Drag::None);
    let mut selected = use_signal(|| None::<usize>);
    let mut last_len = use_signal(|| 24u32);
    let mut moved = use_signal(|| false);
    let mut show_ghosts = use_signal(|| true);
    let mut q_strength = use_signal(|| 100u32);

    let (notes, pat_bars, ch_name) = {
        let p = s.project.read();
        let notes: Vec<(usize, Note)> = p
            .pattern(pat_id)
            .map(|pt| pt.notes.iter().copied().enumerate().filter(|(_, n)| n.channel == ch_id).collect())
            .unwrap_or_default();
        (notes, p.pattern(pat_id).map(|p| p.bars()).unwrap_or(1), p.channel(ch_id).map(|c| c.name.clone()).unwrap_or_default())
    };
    // Ghost channels: the other channels' notes, greyed out and not editable.
    let ghosts: Vec<Note> = if show_ghosts() {
        s.project.read().pattern(pat_id).map(|pt| pt.ghost_notes(ch_id).copied().collect()).unwrap_or_default()
    } else {
        Vec::new()
    };
    let channels: Vec<(String, String)> = s.project.read().channels.iter().map(|c| (c.id.to_string(), c.name.clone())).collect();
    let show_bars = pat_bars + 1;
    let width = show_bars as f64 * TICKS_PER_BAR as f64 * px;
    let height = rows() as f64 * ROW_H;
    let bg = grid_background(px, snap);
    let sel_note = selected().and_then(|i| notes.iter().find(|(j, _)| *j == i).map(|(_, n)| *n));
    let new_vel = ui.read().new_note_velocity;

    let edit_note = move |idx: usize, f: Box<dyn FnOnce(&mut Note)>| {
        s.edit(move |p| if let Some(n) = p.pattern_mut(pat_id).and_then(|pt| pt.notes.get_mut(idx)) { f(n) })
    };
    let mut delete_note = move |idx: usize| {
        s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { if idx < pt.notes.len() { pt.notes.remove(idx); } });
        selected.set(None);
    };

    let (tick, playing) = *s.transport.read();
    let song_mode = ui.read().song_mode;
    let playhead = if playing && !song_mode { Some(tick % (pat_bars * TICKS_PER_BAR) as f64 * px) } else { None };

    rsx! {
        div { class: "flex h-full flex-col",
            // Toolbar
            div { class: "flex items-center gap-3 whitespace-nowrap border-b bg-card/40 px-3 py-1.5 text-sm",
                Label { "Channel" }
                Select { class: "h-7 w-40", value: ch_id.to_string(), options: channels,
                    onchange: move |v: String| if let Ok(id) = v.parse::<ChannelId>() { ui.write().channel = Some(id); selected.set(None); } }
                Label { "Snap" }
                Select { class: "h-7 w-20", value: snap.to_string(),
                    options: SNAPS.iter().map(|(t, l)| (t.to_string(), l.to_string())).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(t) = v.parse() { ui.write().snap = t } }
                Label { "Zoom" }
                div { class: "w-24 shrink-0", Slider { min: 0.4, max: 3.0, step: 0.1, value: zoom(), oninput: move |v| zoom.set(v) } }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Quantize starts and lengths of this channel's notes to the snap grid",
                    onclick: move |_| { let g = if snap > 1 { snap } else { 24 }; let k = q_strength() as f32 / 100.0; s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.quantize(ch_id, g, k, false) }) }, "Quantize" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Quantize start times only",
                    onclick: move |_| { let g = if snap > 1 { snap } else { 24 }; let k = q_strength() as f32 / 100.0; s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.quantize(ch_id, g, k, true) }) }, "Q starts" }
                Select { class: "h-7 w-20", value: q_strength().to_string(), title: "Quantize strength",
                    options: [100u32, 75, 50, 25].iter().map(|v| (v.to_string(), format!("{v}%"))).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(x) = v.parse() { q_strength.set(x) } }
                Label { "Ghosts" }
                Switch { checked: show_ghosts(), title: "Show other channels' notes (ghost channels)", onchange: move |v| show_ghosts.set(v) }
                Label { "New velocity" }
                div { class: "w-24 shrink-0", Slider { min: 0.05, max: 1.0, step: 0.05, value: new_vel as f64, oninput: move |v: f64| ui.write().new_note_velocity = v as f32 } }
                if let (Some(n), Some(idx)) = (sel_note, selected()) {
                    div { class: "flex items-center gap-2 rounded-md border px-2 py-0.5",
                        span { class: "font-mono text-xs", "{note_name(n.pitch)} · start {n.start} · len {n.length}" }
                        Label { "Vel" }
                        div { class: "w-20 shrink-0", Slider { min: 0.05, max: 1.0, step: 0.05, value: n.velocity as f64,
                            oninput: move |v: f64| edit_note(idx, Box::new(move |n| n.velocity = v as f32)) } }
                        Label { "Pan" }
                        div { class: "w-16 shrink-0", title: "Pan {(n.pan * 100.0).round()}", Slider { min: -100.0, max: 100.0, step: 1.0, value: (n.pan * 100.0).round() as f64,
                            oninput: move |v: f64| edit_note(idx, Box::new(move |n| n.pan = (v / 100.0) as f32)) } }
                        Label { "Rel" }
                        div { class: "w-16 shrink-0", title: "Release velocity {(n.release * 100.0).round()}% (50% = channel release)", Slider { min: 0.0, max: 100.0, step: 1.0, value: (n.release * 100.0).round() as f64,
                            oninput: move |v: f64| edit_note(idx, Box::new(move |n| n.release = (v / 100.0) as f32)) } }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| delete_note(idx), "Delete" }
                    }
                }
                div { class: "flex-1" }
                span { class: "min-w-0 truncate text-xs text-muted-foreground", title: "{ch_name} · {notes.len()} notes · Click: add · Drag: move · Drag edge: resize · Right-click: delete · Alt: no snap", "{ch_name} · {notes.len()} notes · Click: add · Drag: move · Drag edge: resize · Right-click: delete · Alt: no snap" }
            }
            // Keys + grid share one scroll container
            div { class: "relative flex-1 overflow-auto",
                div { class: "flex", style: "width: {width + 56.0}px; height: {height}px;",
                    // Keyboard (sticky)
                    div { class: "sticky left-0 z-20 w-14 shrink-0 border-r bg-card",
                        for r in 0..rows() {
                            {
                                let pitch = PITCH_MAX - r as u8;
                                let black = is_black_key(pitch);
                                let label = if pitch % 12 == 0 { note_name(pitch) } else { String::new() };
                                rsx! {
                                    div {
                                        key: "{pitch}",
                                        class: if black { "flex items-center justify-end pr-1 text-[9px] bg-black/70 text-muted-foreground border-b border-black/40 hover:bg-primary/40" } else { "flex items-center justify-end pr-1 text-[9px] bg-zinc-200/90 text-zinc-700 border-b border-black/20 hover:bg-primary/60" },
                                        style: "height: {ROW_H}px",
                                        onmousedown: move |_| s.preview_note(ch_id, pitch),
                                        onmounted: move |e: MountedEvent| if pitch == 72 { spawn(async move { let _ = e.data().scroll_to(ScrollBehavior::Instant).await; }); },
                                        "{label}"
                                    }
                                }
                            }
                        }
                    }
                    // Grid
                    div {
                        class: "relative",
                        style: "width: {width}px; height: {height}px; {bg}",
                        onmousedown: move |e: MouseEvent| {
                            if e.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) { return; }
                            let c = e.element_coordinates();
                            let q = if e.modifiers().alt() { 1 } else { snap.max(1) };
                            let start = ((c.x / px) as u32 / q) * q;
                            let pitch = pitch_at(c.y);
                            let len = last_len().max(1);
                            let vel = ui.peek().new_note_velocity;
                            let mut idx = 0;
                            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                                pt.notes.push(Note { channel: ch_id, pitch, start, length: len, velocity: vel, ..Note::default() });
                                idx = pt.notes.len() - 1;
                            });
                            selected.set(Some(idx));
                            s.preview_note(ch_id, pitch);
                            // Dragging right after placing resizes the new note.
                            let cc = e.client_coordinates();
                            drag.set(Drag::Resize { idx, x0: cc.x, len0: len });
                            moved.set(false);
                        },
                        onmousemove: move |e: MouseEvent| {
                            let d = drag();
                            if d == Drag::None { return; }
                            let cc = e.client_coordinates();
                            let q = if e.modifiers().alt() { 1 } else { snap.max(1) } as i64;
                            moved.set(true);
                            match d {
                                Drag::Move { idx, x0, y0, start0, pitch0 } => {
                                    let dt = (((cc.x - x0) / px) as i64 / q) * q;
                                    let dp = -((cc.y - y0) / ROW_H).round() as i64;
                                    let ns = (start0 as i64 + dt).max(0) as u32;
                                    let np = (pitch0 as i64 + dp).clamp(PITCH_MIN as i64, PITCH_MAX as i64) as u8;
                                    edit_note(idx, Box::new(move |n| { n.start = ns; n.pitch = np; }));
                                }
                                Drag::Resize { idx, x0, len0 } => {
                                    let dt = (((cc.x - x0) / px) as i64 / q) * q;
                                    let nl = (len0 as i64 + dt).max(q.max(1)) as u32;
                                    edit_note(idx, Box::new(move |n| n.length = nl));
                                }
                                Drag::None => {}
                            }
                        },
                        onmouseup: move |_| {
                            if let Drag::Resize { idx, .. } | Drag::Move { idx, .. } = drag() {
                                if let Some(n) = s.project.peek().pattern(pat_id).and_then(|p| p.notes.get(idx)) {
                                    last_len.set(n.length);
                                }
                            }
                            drag.set(Drag::None);
                        },
                        onmouseleave: move |_| drag.set(Drag::None),
                        oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                        for (gi, g) in ghosts.iter().enumerate() {
                            div {
                                key: "ghost-{gi}",
                                class: "pointer-events-none absolute rounded-[3px] border border-white/20 bg-white/15",
                                style: "left: {g.start as f64 * px}px; top: {(PITCH_MAX - g.pitch.clamp(PITCH_MIN, PITCH_MAX)) as f64 * ROW_H + 1.0}px; width: {(g.length as f64 * px).max(3.0)}px; height: {ROW_H - 2.0}px;",
                            }
                        }
                        for (idx, n) in notes.clone() {
                            {
                                let left = n.start as f64 * px;
                                let w = (n.length as f64 * px).max(3.0);
                                let top = (PITCH_MAX - n.pitch.clamp(PITCH_MIN, PITCH_MAX)) as f64 * ROW_H;
                                let is_sel = selected() == Some(idx);
                                let alpha = 0.35 + 0.65 * n.velocity;
                                rsx! {
                                    div {
                                        key: "{idx}",
                                        class: if is_sel { "absolute rounded-[3px] border border-white bg-primary text-[9px] text-primary-foreground overflow-hidden" } else { "absolute rounded-[3px] border border-black/40 bg-primary text-[9px] text-primary-foreground overflow-hidden" },
                                        style: "left: {left}px; top: {top + 1.0}px; width: {w}px; height: {ROW_H - 2.0}px; opacity: {alpha};",
                                        title: "{note_name(n.pitch)} vel {(n.velocity * 100.0).round()}%",
                                        onmousedown: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                delete_note(idx);
                                                return;
                                            }
                                            selected.set(Some(idx));
                                            let cc = e.client_coordinates();
                                            drag.set(Drag::Move { idx, x0: cc.x, y0: cc.y, start0: n.start, pitch0: n.pitch });
                                            s.preview_note(ch_id, n.pitch);
                                        },
                                        oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                        span { class: "pointer-events-none pl-0.5", if w > 26.0 { "{note_name(n.pitch)}" } }
                                        div {
                                            class: "absolute right-0 top-0 h-full w-1.5 cursor-ew-resize bg-white/30",
                                            onmousedown: move |e: MouseEvent| {
                                                e.stop_propagation();
                                                selected.set(Some(idx));
                                                drag.set(Drag::Resize { idx, x0: e.client_coordinates().x, len0: n.length });
                                            },
                                        }
                                    }
                                }
                            }
                        }
                        // pattern end marker
                        div { class: "pointer-events-none absolute top-0 h-full bg-black/40",
                            style: "left: {pat_bars as f64 * TICKS_PER_BAR as f64 * px}px; width: {TICKS_PER_BAR as f64 * px}px" }
                        if let Some(x) = playhead {
                            div { class: "pointer-events-none absolute top-0 h-full w-px bg-accent", style: "left: {x}px" }
                        }
                    }
                }
            }
        }
    }
}
