//! Piano roll: note grid for the selected channel in the current pattern.

use beatloom_core::model::{ChannelId, CtrlParam, Note, MAX_NOTE_COLOR};
use beatloom_core::time::{is_black_key, note_name, Chord, Scale, PITCH_MAX, PITCH_MIN, PPQ, TICKS_PER_BAR};
use dioxus::prelude::*;

use crate::state::studio;
use crate::ui::*;

const ROW_H: f64 = 14.0;
/// Event-editor lane height.
const LANE_H: f64 = 64.0;

/// What the event-editor lane edits.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lane {
    Velocity,
    Pan,
    Release,
    Ctrl(CtrlParam),
}

impl Lane {
    const ALL: [Lane; 5] = [Lane::Velocity, Lane::Pan, Lane::Release, Lane::Ctrl(CtrlParam::Pitch), Lane::Ctrl(CtrlParam::Cutoff)];
    fn label(self) -> &'static str {
        match self {
            Lane::Velocity => "Velocity",
            Lane::Pan => "Pan",
            Lane::Release => "Release",
            Lane::Ctrl(p) => p.label(),
        }
    }
}
const SNAPS: [(u32, &str); 5] = [(96, "1/4"), (48, "1/8"), (24, "1/16"), (12, "1/32"), (1, "None")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag {
    None,
    Move { idx: usize, x0: f64, y0: f64, start0: u32, pitch0: u8 },
    Resize { idx: usize, x0: f64, len0: u32 },
    /// Moving every selected note; start positions are in `group_base`.
    Group { x0: f64, y0: f64 },
    /// Ctrl-drag rectangle: element-space start, client-space start, current element-space end.
    Lasso { ex0: f64, ey0: f64, cx0: f64, cy0: f64, ex1: f64, ey1: f64 },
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
    // Multi-selection (note indices in the pattern) and the base positions of a group drag.
    let mut multi = use_signal(Vec::<usize>::new);
    let mut group_base = use_signal(Vec::<(usize, u32, u8)>::new);
    let mut cursor_tick = use_signal(|| 0u32);
    let mut last_len = use_signal(|| 24u32);
    let mut moved = use_signal(|| false);
    let mut show_ghosts = use_signal(|| true);
    let mut q_strength = use_signal(|| 100u32);
    // Scale highlighting (None = off) with root pitch class, and the chord stamp tool (None = off).
    let mut scale = use_signal(|| None::<Scale>);
    let mut scale_root = use_signal(|| 0u8);
    let mut stamp = use_signal(|| None::<Chord>);
    let mut color = use_signal(|| 0u8);
    let mut slide_mode = use_signal(|| false);
    let mut lane = use_signal(|| Lane::Velocity);
    // Index of the controller point being dragged in the lane.
    let mut lane_drag = use_signal(|| None::<usize>);

    let (notes, pat_bars, ch_name) = {
        let p = s.project.read();
        let notes: Vec<(usize, Note)> = p
            .pattern(pat_id)
            .map(|pt| pt.notes.iter().copied().enumerate().filter(|(_, n)| n.channel == ch_id).collect())
            .unwrap_or_default();
        (notes, p.pattern(pat_id).map(|p| p.bars()).unwrap_or(1), p.channel(ch_id).map(|c| c.name.clone()).unwrap_or_default())
    };
    // Ghost channels: the other channels' notes, greyed out and not editable.
    let markers: Vec<beatloom_core::model::Marker> = s.project.read().pattern(pat_id).map(|pt| pt.markers.clone()).unwrap_or_default();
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
        multi.set(Vec::new());
    };
    let mut start_group_drag = move |idx: Vec<usize>, x0: f64, y0: f64| {
        let p = s.project.peek();
        let base = p.pattern(pat_id).map(|pt| idx.iter().filter_map(|&i| pt.notes.get(i).map(|n| (i, n.start, n.pitch))).collect()).unwrap_or_default();
        drop(p);
        group_base.set(base);
        drag.set(Drag::Group { x0, y0 });
    };
    let grid_q = move || if snap > 1 { snap } else { 24 };
    // Selection shortcuts: Ctrl+A / C / V / B, Delete (handled here so the global keys don't see them).
    let on_key = move |e: KeyboardEvent| {
        let ctrl = e.modifiers().ctrl() || e.modifiers().meta();
        let key = e.key();
        let ch = |c: &str| matches!(&key, Key::Character(k) if k.eq_ignore_ascii_case(c));
        let handled = if ctrl && ch("a") {
            let all: Vec<usize> = s.project.peek().pattern(pat_id).map(|pt| pt.notes.iter().enumerate().filter(|(_, n)| n.channel == ch_id).map(|(i, _)| i).collect()).unwrap_or_default();
            multi.set(all);
            true
        } else if ctrl && ch("c") {
            let clip = s.project.peek().pattern(pat_id).map(|pt| pt.copy_notes(&multi.peek())).unwrap_or_default();
            ui.write().note_clipboard = clip;
            true
        } else if ctrl && ch("v") {
            let clip = ui.peek().note_clipboard.clone();
            let at = cursor_tick();
            let mut new = Vec::new();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.paste_notes(&clip, at, ch_id) });
            multi.set(new);
            true
        } else if ctrl && ch("b") {
            let sel = multi.peek().clone();
            let mut new = Vec::new();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.duplicate_notes(&sel, grid_q()) });
            multi.set(new);
            true
        } else if ctrl && ch("u") {
            let sel = multi.peek().clone();
            let mut new = Vec::new();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.chop_notes(&sel, grid_q()) });
            multi.set(new);
            true
        } else if e.modifiers().alt() && ch("s") {
            let sel = multi.peek().clone();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.strum_notes(&sel, 6, true) });
            true
        } else if e.modifiers().alt() && ch("a") {
            let sel = multi.peek().clone();
            let mut new = Vec::new();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.arpeggiate_notes(&sel, grid_q(), true) });
            multi.set(new);
            true
        } else if e.modifiers().alt() && ch("m") {
            let sel = multi.peek().clone();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.toggle_mute(&sel) });
            true
        } else if matches!(key, Key::Delete | Key::Backspace) && !multi.peek().is_empty() {
            let sel = multi.peek().clone();
            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.delete_notes(&sel) });
            multi.set(Vec::new());
            selected.set(None);
            true
        } else {
            false
        };
        if handled {
            e.prevent_default();
            e.stop_propagation();
        }
    };

    let (tick, playing) = *s.transport.read();
    let song_mode = ui.read().song_mode;
    let playhead = if playing && !song_mode { Some(tick % (pat_bars * TICKS_PER_BAR) as f64 * px) } else { None };

    let lasso_rect = match drag() {
        Drag::Lasso { ex0, ey0, ex1, ey1, .. } => Some((ex0.min(ex1), ey0.min(ey1), (ex1 - ex0).abs(), (ey1 - ey0).abs())),
        _ => None,
    };
    let n_sel = multi.read().len();

    rsx! {
        div { class: "flex h-full flex-col outline-none", tabindex: 0, onkeydown: on_key,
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
                Label { "Scale" }
                Select { class: "h-7 w-36", value: scale().map(|s| s.label().to_string()).unwrap_or_default(),
                    options: std::iter::once(("".to_string(), "Off".to_string())).chain(Scale::ALL.iter().map(|s| (s.label().to_string(), s.label().to_string()))).collect::<Vec<_>>(),
                    onchange: move |v: String| scale.set(Scale::ALL.iter().copied().find(|s| s.label() == v)) }
                Select { class: "h-7 w-16", value: scale_root().to_string(), title: "Scale key",
                    options: (0u8..12).map(|r| (r.to_string(), note_name(r + 60).trim_end_matches('4').to_string())).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(r) = v.parse() { scale_root.set(r) } }
                Label { "Stamp" }
                Select { class: "h-7 w-28", value: stamp().map(|c| c.label().to_string()).unwrap_or_default(), title: "Click places this chord instead of a single note",
                    options: std::iter::once(("".to_string(), "Off".to_string())).chain(Chord::ALL.iter().map(|c| (c.label().to_string(), c.label().to_string()))).collect::<Vec<_>>(),
                    onchange: move |v: String| stamp.set(Chord::ALL.iter().copied().find(|c| c.label() == v)) }
                Label { "Color" }
                Select { class: "h-7 w-24", value: color().to_string(), title: "Colour group for new notes",
                    options: (0..=MAX_NOTE_COLOR).map(|c| (c.to_string(), format!("Color {}", c + 1))).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(c) = v.parse() { color.set(c) } }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Put the selected notes into this colour group",
                    onclick: move |_| { let (sel, c) = (multi.peek().clone(), color()); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.set_color(&sel, c) }) }, "Paint sel." }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Select every note of this channel in this colour group",
                    onclick: move |_| { let v = s.project.peek().pattern(pat_id).map(|pt| pt.notes_with_color(ch_id, color())).unwrap_or_default(); multi.set(v) }, "Select color" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a time marker at the last clicked position",
                    onclick: move |_| { let t = cursor_tick(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { let n = pt.markers.len() + 1; beatloom_core::model::add_marker(&mut pt.markers, t, &format!("Marker {n}")) }) }, "+ Marker" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a key marker (uses the Scale and key selected above)",
                    onclick: move |_| {
                        let t = cursor_tick();
                        let name = match scale() { Some(sc) => format!("Key: {} {}", note_name(scale_root() + 60).trim_end_matches('4'), sc.label()), None => "Key".to_string() };
                        s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { beatloom_core::model::add_marker(&mut pt.markers, t, &name) })
                    }, "Key marker" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a marker on every bar of the pattern",
                    onclick: move |_| s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { let len = pt.length_ticks(); beatloom_core::model::add_markers_every(&mut pt.markers, TICKS_PER_BAR, len, "Bar") }), "Every bar" }
                Label { "Slide" }
                Switch { checked: slide_mode(), title: "New notes are slide notes (they bend the sounding note instead of starting one)", onchange: move |v| slide_mode.set(v) }
                if n_sel > 0 {
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Toggle portamento on the selected notes (glide from the previous note)",
                        onclick: move |_| { let sel = multi.peek().clone(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { for i in sel { if let Some(n) = pt.notes.get_mut(i) { n.porta = !n.porta } } }) }, "Porta sel." }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Toggle slide on the selected notes",
                        onclick: move |_| { let sel = multi.peek().clone(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { for i in sel { if let Some(n) = pt.notes.get_mut(i) { n.slide = !n.slide } } }) }, "Slide sel." }
                }
                Label { "Lane" }
                Select { class: "h-7 w-24", value: lane().label().to_string(), title: "Event editor lane under the grid",
                    options: Lane::ALL.iter().map(|l| (l.label().to_string(), l.label().to_string())).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Some(l) = Lane::ALL.iter().copied().find(|l| l.label() == v) { lane.set(l) } }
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
                if n_sel > 1 { Badge { variant: BadgeVariant::Secondary, "{n_sel} selected" } }
                if n_sel > 0 {
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Chop the selection into snap-sized pieces (Ctrl+U)",
                        onclick: move |_| { let sel = multi.peek().clone(); let mut new = Vec::new(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.chop_notes(&sel, grid_q()) }); multi.set(new) }, "Chop" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Strum the selected chords upward (Alt+S)",
                        onclick: move |_| { let sel = multi.peek().clone(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.strum_notes(&sel, 6, true) }) }, "Strum ↑" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Strum the selected chords downward",
                        onclick: move |_| { let sel = multi.peek().clone(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.strum_notes(&sel, 6, false) }) }, "Strum ↓" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Arpeggiate the selected chords in snap steps (Alt+A)",
                        onclick: move |_| { let sel = multi.peek().clone(); let mut new = Vec::new(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.arpeggiate_notes(&sel, grid_q(), true) }); multi.set(new) }, "Arp ↑" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Arpeggiate downward",
                        onclick: move |_| { let sel = multi.peek().clone(); let mut new = Vec::new(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.arpeggiate_notes(&sel, grid_q(), false) }); multi.set(new) }, "Arp ↓" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Mute / unmute the selected notes (Alt+M)",
                        onclick: move |_| { let sel = multi.peek().clone(); s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.toggle_mute(&sel) }) }, "Mute" }
                }
                div { class: "flex-1" }
                span { class: "min-w-0 truncate text-xs text-muted-foreground", title: "{ch_name} · {notes.len()} notes · Click: add · Drag: move · Drag edge: resize · Right-click: delete · Alt: no snap · Ctrl+drag: select · Ctrl+click: add to selection · Shift+drag: copy · Ctrl+A/C/V/B, Del", "{ch_name} · {notes.len()} notes · Click: add · Drag: move · Ctrl+drag: select · Shift+drag: copy · Ctrl+C/V/B · Del" }
            }
            // Keys + grid share one scroll container
            div { class: "relative flex-1 overflow-auto",
                // Time-marker strip (click: set paste position · right-click: delete).
                div { class: "sticky top-0 z-30 h-4 border-b bg-card/95 text-[9px]", style: "width: {width + 56.0}px;",
                    oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                    for (mi, m) in markers.iter().enumerate() {
                        {
                            let t = m.tick;
                            rsx! {
                                span {
                                    key: "mk-{mi}",
                                    class: "absolute top-0 cursor-pointer whitespace-nowrap border-l border-accent px-0.5 text-accent hover:bg-accent/20",
                                    style: "left: {56.0 + t as f64 * px}px",
                                    title: "{m.name} (click: paste here · right-click: delete)",
                                    onmousedown: move |e: MouseEvent| {
                                        if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { beatloom_core::model::remove_marker_near(&mut pt.markers, t, 0); });
                                        } else {
                                            cursor_tick.set(t);
                                        }
                                    },
                                    "{m.name}"
                                }
                            }
                        }
                    }
                }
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
                            cursor_tick.set(start);
                            if e.modifiers().ctrl() || e.modifiers().meta() {
                                let cc = e.client_coordinates();
                                drag.set(Drag::Lasso { ex0: c.x, ey0: c.y, cx0: cc.x, cy0: cc.y, ex1: c.x, ey1: c.y });
                                return;
                            }
                            multi.set(Vec::new());
                            let pitch = pitch_at(c.y);
                            if let Some(chord) = stamp() {
                                let (len, vel) = (last_len().max(1), ui.peek().new_note_velocity);
                                let mut new = Vec::new();
                                let c = color();
                                s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { new = pt.stamp(ch_id, pitch, start, len, chord, vel); pt.set_color(&new, c) });
                                multi.set(new);
                                s.preview_note(ch_id, pitch);
                                return;
                            }
                            let len = last_len().max(1);
                            let vel = ui.peek().new_note_velocity;
                            let mut idx = 0;
                            s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                                pt.notes.push(Note { channel: ch_id, pitch, start, length: len, velocity: vel, color: color(), slide: slide_mode(), ..Note::default() });
                                idx = pt.notes.len() - 1;
                            });
                            selected.set(Some(idx));
                            multi.set(vec![idx]);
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
                                Drag::Group { x0, y0 } => {
                                    let dt = (((cc.x - x0) / px) as i64 / q) * q;
                                    let dp = -((cc.y - y0) / ROW_H).round() as i64;
                                    let base = group_base.peek().clone();
                                    s.edit(move |p| if let Some(pt) = p.pattern_mut(pat_id) {
                                        for (i, st0, p0) in base {
                                            if let Some(n) = pt.notes.get_mut(i) {
                                                n.start = (st0 as i64 + dt).max(0) as u32;
                                                n.pitch = (p0 as i64 + dp).clamp(PITCH_MIN as i64, PITCH_MAX as i64) as u8;
                                            }
                                        }
                                    });
                                }
                                Drag::Lasso { ex0, ey0, cx0, cy0, .. } => {
                                    drag.set(Drag::Lasso { ex0, ey0, cx0, cy0, ex1: ex0 + (cc.x - cx0), ey1: ey0 + (cc.y - cy0) });
                                }
                                Drag::None => {}
                            }
                        },
                        onmouseup: move |_| {
                            if let Drag::Lasso { ex0, ey0, ex1, ey1, .. } = drag() {
                                let (t0, t1) = ((ex0.min(ex1) / px).max(0.0) as u32, (ex0.max(ex1) / px).max(0.0) as u32 + 1);
                                let (hi, lo) = (pitch_at(ey0.min(ey1)), pitch_at(ey0.max(ey1)));
                                let sel = s.project.peek().pattern(pat_id).map(|pt| pt.notes_in_rect(ch_id, t0, t1, lo, hi)).unwrap_or_default();
                                selected.set(sel.first().copied());
                                multi.set(sel);
                            }
                            if let Drag::Resize { idx, .. } | Drag::Move { idx, .. } = drag() {
                                if let Some(n) = s.project.peek().pattern(pat_id).and_then(|p| p.notes.get(idx)) {
                                    last_len.set(n.length);
                                }
                            }
                            drag.set(Drag::None);
                        },
                        onmouseleave: move |_| drag.set(Drag::None),
                        oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                        if let Some(sc) = scale() {
                            for r in 0..rows() {
                                {
                                    let pitch = PITCH_MAX - r as u8;
                                    rsx! {
                                        if !sc.contains(pitch, scale_root()) {
                                            div { key: "scale-{pitch}", class: "pointer-events-none absolute left-0 right-0 bg-black/35", style: "top: {r as f64 * ROW_H}px; height: {ROW_H}px;" }
                                        } else if (pitch as i32 - scale_root() as i32).rem_euclid(12) == 0 {
                                            div { key: "scale-{pitch}", class: "pointer-events-none absolute left-0 right-0 bg-primary/10", style: "top: {r as f64 * ROW_H}px; height: {ROW_H}px;" }
                                        }
                                    }
                                }
                            }
                        }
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
                                let is_sel = multi.read().contains(&idx) || selected() == Some(idx);
                                let alpha = 0.35 + 0.65 * n.velocity;
                                let hue_style = if n.color > 0 { format!(" background-color: oklch(0.72 0.15 {});", n.color as u32 * 22 + 20) } else { String::new() };
                                let slide_style = if n.slide { " border-style: dashed; border-color: white;" } else { "" };
                                let muted_style = if n.muted { " filter: grayscale(1); opacity: 0.3; background-image: repeating-linear-gradient(45deg, transparent 0 3px, rgba(0,0,0,0.4) 3px 5px);" } else { "" };
                                rsx! {
                                    div {
                                        key: "{idx}",
                                        class: if is_sel { "absolute rounded-[3px] border border-white bg-primary text-[9px] text-primary-foreground overflow-hidden" } else { "absolute rounded-[3px] border border-black/40 bg-primary text-[9px] text-primary-foreground overflow-hidden" },
                                        style: "left: {left}px; top: {top + 1.0}px; width: {w}px; height: {ROW_H - 2.0}px; opacity: {alpha};{hue_style}{slide_style}{muted_style}",
                                        title: "{note_name(n.pitch)} vel {(n.velocity * 100.0).round()}%",
                                        onmousedown: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                delete_note(idx);
                                                return;
                                            }
                                            let cc = e.client_coordinates();
                                            let m = e.modifiers();
                                            if m.ctrl() || m.meta() {
                                                // Ctrl+click: add to / remove from the selection.
                                                let mut v = multi.peek().clone();
                                                if let Some(pos) = v.iter().position(|&i| i == idx) { v.remove(pos); } else { v.push(idx); }
                                                multi.set(v);
                                                selected.set(Some(idx));
                                                return;
                                            }
                                            let in_sel = multi.peek().contains(&idx);
                                            let group: Vec<usize> = if in_sel { multi.peek().clone() } else { vec![idx] };
                                            selected.set(Some(idx));
                                            if m.shift() {
                                                // Shift+drag: copy the selection and drag the copies.
                                                let mut new = Vec::new();
                                                s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                                                    let clip = pt.copy_notes(&group);
                                                    let at = group.iter().filter_map(|&i| pt.notes.get(i).map(|n| n.start)).min().unwrap_or(0);
                                                    new = pt.paste_notes(&clip, at, ch_id);
                                                });
                                                multi.set(new.clone());
                                                start_group_drag(new, cc.x, cc.y);
                                            } else if group.len() > 1 {
                                                start_group_drag(group, cc.x, cc.y);
                                            } else {
                                                multi.set(vec![idx]);
                                                drag.set(Drag::Move { idx, x0: cc.x, y0: cc.y, start0: n.start, pitch0: n.pitch });
                                            }
                                            s.preview_note(ch_id, n.pitch);
                                        },
                                        oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                        span { class: "pointer-events-none pl-0.5", if n.slide { "↗" } if n.porta { "⌒" } if w > 26.0 { "{note_name(n.pitch)}" } }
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
                        if let Some((x, y, w, h)) = lasso_rect {
                            div { class: "pointer-events-none absolute border border-primary bg-primary/15", style: "left: {x}px; top: {y}px; width: {w}px; height: {h}px;" }
                        }
                        for (mi, m) in markers.iter().enumerate() {
                            div { key: "ml-{mi}", class: "pointer-events-none absolute top-0 h-full border-l border-dashed border-accent/50", style: "left: {m.tick as f64 * px}px" }
                        }
                        // pattern end marker
                        div { class: "pointer-events-none absolute top-0 h-full bg-black/40",
                            style: "left: {pat_bars as f64 * TICKS_PER_BAR as f64 * px}px; width: {TICKS_PER_BAR as f64 * px}px" }
                        if let Some(x) = playhead {
                            div { class: "pointer-events-none absolute top-0 h-full w-px bg-accent", style: "left: {x}px" }
                        }
                    }
                }
                // Event editor lane (sticky at the bottom, scrolls horizontally with the grid).
                {
                    let l = lane();
                    let ctrl_pts: Vec<(usize, u32, f32)> = match l {
                        Lane::Ctrl(param) => s.project.read().pattern(pat_id).map(|pt| pt.ctrl.iter().enumerate().filter(|(_, c)| c.channel == ch_id && c.param == param).map(|(i, c)| (i, c.tick, c.value)).collect()).unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    let curve: String = ctrl_pts.iter().map(|(_, t, v)| format!("{:.1},{:.1}", *t as f64 * px, (1.0 - *v as f64) * LANE_H)).collect::<Vec<_>>().join(" ");
                    let mut set_from = move |x: f64, y: f64, drag_existing: bool| {
                        let tick = (x / px).max(0.0) as u32;
                        let v = (1.0 - y / LANE_H).clamp(0.0, 1.0) as f32;
                        match lane() {
                            Lane::Ctrl(param) => {
                                let t = ((tick + 6) / 12) * 12; // 1/32 grid
                                let mut target = if drag_existing { lane_drag() } else { None };
                                s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                                    match target.and_then(|i| pt.ctrl.get_mut(i)) {
                                        Some(c) => { c.tick = t; c.value = v; }
                                        None => { pt.ctrl.push(beatloom_core::model::CtrlPoint { channel: ch_id, param, tick: t, value: v }); target = Some(pt.ctrl.len() - 1); }
                                    }
                                });
                                lane_drag.set(target);
                            }
                            other => s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                                if let Some(i) = pt.note_at_tick(ch_id, tick) {
                                    let n = &mut pt.notes[i];
                                    match other { Lane::Velocity => n.velocity = v.max(0.02), Lane::Pan => n.pan = v * 2.0 - 1.0, _ => n.release = v }
                                }
                            }),
                        }
                    };
                    rsx! {
                        div { class: "sticky bottom-0 z-30 flex border-t bg-card/95", style: "width: {width + 56.0}px; height: {LANE_H}px;",
                            div { class: "sticky left-0 z-10 flex w-14 shrink-0 items-center justify-center border-r bg-card text-[10px] text-muted-foreground", "{l.label()}" }
                            div { class: "relative", style: "width: {width}px; height: {LANE_H}px;",
                                oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                                onmousedown: move |e: MouseEvent| {
                                    let c = e.element_coordinates();
                                    if let Lane::Ctrl(_) = lane() {
                                        // Grab the nearest point (within 8 px) or add one; right-click deletes.
                                        let near = ctrl_pts.iter().map(|(i, t, v)| (*i, ((*t as f64 * px - c.x).powi(2) + ((1.0 - *v as f64) * LANE_H - c.y).powi(2)).sqrt())).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, d)| *d < 8.0).map(|(i, _)| i);
                                        if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                            if let Some(i) = near { s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { if i < pt.ctrl.len() { pt.ctrl.remove(i); } }); }
                                            return;
                                        }
                                        lane_drag.set(near);
                                        set_from(c.x, c.y, near.is_some());
                                    } else {
                                        set_from(c.x, c.y, false);
                                    }
                                },
                                onmousemove: move |e: MouseEvent| {
                                    if e.held_buttons().contains(dioxus::html::input_data::MouseButton::Primary) {
                                        let c = e.element_coordinates();
                                        set_from(c.x, c.y, true);
                                    }
                                },
                                onmouseup: move |_| {
                                    lane_drag.set(None);
                                    s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.ctrl.sort_by_key(|c| c.tick) });
                                },
                                if matches!(l, Lane::Pan | Lane::Ctrl(CtrlParam::Pitch)) {
                                    div { class: "pointer-events-none absolute left-0 right-0 h-px bg-foreground/20", style: "top: {LANE_H / 2.0}px" }
                                }
                                if let Lane::Ctrl(_) = l {
                                    svg { class: "pointer-events-none absolute inset-0", width: "{width}", height: "{LANE_H}",
                                        polyline { points: "{curve}", fill: "none", stroke: "rgb(250,204,21)", stroke_width: "1.5" }
                                        for (k, (_, t, v)) in ctrl_pts.iter().enumerate() {
                                            circle { key: "{k}", cx: "{*t as f64 * px}", cy: "{(1.0 - *v as f64) * LANE_H}", r: "3", fill: "white" }
                                        }
                                    }
                                } else {
                                    for (idx, n) in notes.clone() {
                                        {
                                            let v = match l { Lane::Velocity => n.velocity as f64, Lane::Pan => (n.pan as f64 + 1.0) / 2.0, _ => n.release as f64 };
                                            let (top, h) = if l == Lane::Pan { if v >= 0.5 { ((1.0 - v) * LANE_H, (v - 0.5) * LANE_H) } else { (LANE_H / 2.0, (0.5 - v) * LANE_H) } } else { ((1.0 - v) * LANE_H, v * LANE_H) };
                                            rsx! {
                                                div { key: "ev-{idx}", class: "pointer-events-none absolute w-1 rounded-t bg-primary", style: "left: {n.start as f64 * px}px; top: {top}px; height: {h.max(1.0)}px;" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
