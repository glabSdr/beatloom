//! Audio items on the playlist: drawing (waveform, fades, gain, loop marks) and REAPER-style
//! editing gestures. Drags are previewed locally and committed with one `Studio::edit` on mouse
//! up, so a drag is one undo step and moving thousands of items never clones the project per move.

use beatloom_core::items::{flicks_to_ticks, secs, ticks_to_flicks, to_secs, AudioItem, FadeShape, ItemId, GAIN_DB_MAX, GAIN_DB_MIN};
use beatloom_core::model::Project;
use beatloom_core::time::{snap_tick, TICKS_PER_16TH};
use dioxus::prelude::*;

use crate::state::{studio, Studio};
use crate::ui::*;

/// Edge hot zone width (px) for trimming.
pub const EDGE_PX: f64 = 6.0;
/// Fade handle size (px).
const FADE_HANDLE: f64 = 8.0;
/// Gain shown as −inf at or below this (dB) while dragging.
const GAIN_FLOOR_UI: f32 = -60.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DragKind {
    Move,
    TrimLeft,
    TrimRight,
    FadeIn,
    FadeOut,
    Gain,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ItemDrag {
    pub kind: DragKind,
    /// The item grabbed (anchor for snapping).
    pub id: ItemId,
    pub x0: f64,
    pub y0: f64,
    pub x: f64,
    pub y: f64,
    /// Alt: no snap. Shift (gain): fine steps.
    pub alt: bool,
    pub shift: bool,
}

impl ItemDrag {
    pub fn moved(&self) -> bool {
        (self.x - self.x0).abs() >= 2.0 || (self.y - self.y0).abs() >= 2.0
    }
}

/// Geometry and settings a drag needs.
#[derive(Clone, Copy, PartialEq)]
pub struct DragCtx {
    pub px_per_tick: f64,
    pub snap: u32,
    pub track_h: f64,
}

/// Nearest grid line (the snap used by item moves and Browser drops).
pub fn snap_near(ticks: f64, q: u32) -> u32 {
    let q = q.max(1);
    snap_tick(ticks.max(0.0) as u32 + q / 2, q)
}

/// Apply a drag to the project (commit, or a preview on a copy).
pub fn apply_drag(p: &mut Project, d: &ItemDrag, selected: &[ItemId], ctx: DragCtx) {
    let Some(it) = p.item(d.id).copied() else { return };
    let bpm = p.bpm;
    let q = if d.alt { 1 } else { ctx.snap.max(1) };
    let dx_ticks = (d.x - d.x0) / ctx.px_per_tick;
    let start_ticks = flicks_to_ticks(it.start_time, bpm);
    let end_ticks = flicks_to_ticks(it.end_time(), bpm);
    let to_t = |ticks: f64| ticks_to_flicks(ticks.max(0.0), bpm);
    match d.kind {
        DragKind::Move => {
            let ns = if d.alt { to_t(start_ticks + dx_ticks) } else { to_t(snap_near(start_ticks + dx_ticks, q) as f64) };
            let dt = ns as i64 - it.start_time as i64;
            let dtrack = ((d.y - d.y0) / ctx.track_h).round() as i32;
            let ids: Vec<ItemId> = if selected.contains(&d.id) { selected.to_vec() } else { vec![d.id] };
            // Keep the whole selection inside the timeline.
            let set = beatloom_core::items::id_set(&ids);
            let min_start = p.playlist.items.iter().filter(|i| set.contains(&i.id)).map(|i| i.start_time).min().unwrap_or(0) as i64;
            p.move_items(&ids, dt.max(-min_start), dtrack);
        }
        DragKind::TrimLeft => {
            let ns = if d.alt { to_t(start_ticks + dx_ticks) } else { to_t(snap_near(start_ticks + dx_ticks, q) as f64) };
            p.trim_item_left(d.id, ns);
        }
        DragKind::TrimRight => {
            let ne = if d.alt { to_t(end_ticks + dx_ticks) } else { to_t(snap_near(end_ticks + dx_ticks, q) as f64) };
            p.trim_item_right(d.id, ne);
        }
        DragKind::FadeIn => {
            let fi = to_t((d.x - d.x0) / ctx.px_per_tick + flicks_to_ticks(it.fade_in, bpm));
            p.set_item_fades(d.id, fi, it.fade_out);
        }
        DragKind::FadeOut => {
            let fo = to_t(-(d.x - d.x0) / ctx.px_per_tick + flicks_to_ticks(it.fade_out, bpm));
            p.set_item_fades(d.id, it.fade_in, fo);
        }
        DragKind::Gain => {
            let per_px = if d.shift { 0.05 } else { 0.25 };
            let base = it.gain_db.max(GAIN_FLOOR_UI);
            let db = (base - ((d.y - d.y0) as f32) * per_px).min(GAIN_DB_MAX);
            p.set_item_gain(d.id, if db <= GAIN_FLOOR_UI { GAIN_DB_MIN } else { db });
        }
    }
}

/// Items as they look mid-drag: the affected items with the drag applied (others unchanged).
pub fn preview(p: &Project, d: &ItemDrag, selected: &[ItemId], ctx: DragCtx) -> Vec<AudioItem> {
    let ids: Vec<ItemId> = if d.kind == DragKind::Move && selected.contains(&d.id) { selected.to_vec() } else { vec![d.id] };
    let mut mini = Project { assets: p.assets.clone(), bpm: p.bpm, ..Project::empty() };
    mini.playlist.tracks = p.playlist.tracks;
    let set = beatloom_core::items::id_set(&ids);
    mini.playlist.items = p.playlist.items.iter().filter(|i| set.contains(&i.id)).copied().collect();
    apply_drag(&mut mini, d, selected, ctx);
    mini.playlist.items
}

pub fn gain_label(db: f32) -> String {
    if db <= GAIN_DB_MIN { "-inf dB".into() } else { format!("{db:+.1} dB") }
}

/// SVG path for the waveform of `it` (`w`×`h` px), from cached peaks; empty when unavailable.
fn waveform_path(it: &AudioItem, peaks: &beatloom_core::peaks::Peaks, w: f64, h: f64, px_per_sec: f64) -> String {
    let cols = ((w / 2.0).ceil() as usize).clamp(1, 4000);
    let gain = beatloom_core::items::db_to_gain(it.gain_db).min(4.0) as f64;
    let mid = h / 2.0;
    let span = to_secs(it.span).max(1e-6);
    let mut top = Vec::with_capacity(cols);
    let mut bot = Vec::with_capacity(cols);
    for c in 0..cols {
        let x = c as f64 * 2.0;
        let rel = x / px_per_sec * it.rate;
        let rel1 = (x + 2.0) / px_per_sec * it.rate;
        let (a, b) = if it.loop_source {
            let ph = to_secs(it.loop_phase);
            ((rel + ph) % span, ((rel + ph) % span) + (rel1 - rel))
        } else {
            (rel, rel1)
        };
        let off = to_secs(it.offset);
        let (lo, hi) = peaks.range(off + a, off + b).unwrap_or((0.0, 0.0));
        top.push((x, mid - (hi as f64 * gain).clamp(-1.0, 1.0) * mid));
        bot.push((x, mid - (lo as f64 * gain).clamp(-1.0, 1.0) * mid));
    }
    let mut d = String::with_capacity(cols * 24);
    for (i, (x, y)) in top.iter().enumerate() {
        d.push_str(&format!("{}{x:.1},{y:.1} ", if i == 0 { "M" } else { "L" }));
    }
    for (x, y) in bot.iter().rev() {
        d.push_str(&format!("L{x:.1},{y:.1} "));
    }
    d.push('Z');
    d
}

/// Shaded area above a fade curve (fade-in from the left edge, fade-out from the right).
fn fade_path(shape: FadeShape, len_px: f64, w: f64, h: f64, fade_in: bool) -> String {
    if len_px < 0.5 {
        return String::new();
    }
    let n = 12;
    let mut d = String::new();
    let (x0, x1) = if fade_in { (0.0, len_px) } else { (w - len_px, w) };
    d.push_str(&format!("M{x0:.1},0 "));
    for k in 0..=n {
        let f = k as f32 / n as f32;
        let x = x0 + (x1 - x0) * f as f64;
        let g = if fade_in { shape.curve(f) } else { shape.curve(1.0 - f) };
        d.push_str(&format!("L{x:.1},{:.1} ", (1.0 - g as f64) * h));
    }
    d.push_str(&format!("L{x1:.1},0 Z"));
    d
}

/// One item block. `it` is already the previewed state when it is being dragged.
#[allow(clippy::too_many_arguments)]
pub fn item_block(it: AudioItem, name: String, missing: bool, peaks: Option<std::sync::Arc<beatloom_core::peaks::Peaks>>, selected: bool, audible: bool, ctx: DragCtx, bpm: f64, mut drag: Signal<Option<ItemDrag>>) -> Element {
    let s = studio();
    let left = flicks_to_ticks(it.start_time, bpm) * ctx.px_per_tick;
    let w = (flicks_to_ticks(it.length, bpm) * ctx.px_per_tick).max(3.0);
    let h = ctx.track_h - 4.0;
    let top = it.track as f64 * ctx.track_h + 2.0;
    let px_per_sec = ctx.px_per_tick * bpm * beatloom_core::time::PPQ as f64 / 60.0;
    let wave_h = h - 10.0;
    let wave = if missing || w < 4.0 { String::new() } else { peaks.as_ref().map(|p| waveform_path(&it, p, w, wave_h, px_per_sec)).unwrap_or_default() };
    let (fi, fo) = it.effective_fades();
    let (fi_px, fo_px) = (to_secs(fi) * px_per_sec, to_secs(fo) * px_per_sec);
    let fin_path = fade_path(it.fade_in_shape, fi_px, w, h, true);
    let fout_path = fade_path(it.fade_out_shape, fo_px, w, h, false);
    let loop_marks: Vec<f64> = if it.loop_source {
        let span_px = to_secs(it.span) / it.rate * px_per_sec;
        let first = span_px - (to_secs(it.loop_phase) / it.rate * px_per_sec) % span_px.max(1e-9);
        (0..).map(|k| first + k as f64 * span_px).take_while(|x| *x < w).filter(|x| *x > 0.5).take(400).collect()
    } else {
        Vec::new()
    };
    let id = it.id;
    let bg = if missing { "rgba(239,68,68,0.25)" } else { "rgba(56,189,248,0.22)" };
    let border = if selected { "2px solid white" } else { "1px solid rgba(0,0,0,0.5)" };
    let dim = if audible { "" } else { "opacity: 0.35;" };
    let title = format!(
        "{name}{} — drag: move · edges: trim · top corners: fades (Ctrl+click: shape) · gain label: drag up/down · right-click: delete",
        if missing { " (missing file)" } else { "" }
    );
    let mut start = move |kind: DragKind, e: &MouseEvent| {
        let cc = e.client_coordinates();
        let m = e.modifiers();
        drag.set(Some(ItemDrag { kind, id, x0: cc.x, y0: cc.y, x: cc.x, y: cc.y, alt: m.alt(), shift: m.shift() }));
    };
    let select_on_press = move |e: &MouseEvent| {
        let m = e.modifiers();
        let mut ui = s.ui;
        let mut u = ui.write();
        if m.shift() || m.ctrl() || m.meta() {
            if let Some(pos) = u.selected_items.iter().position(|x| *x == id) {
                u.selected_items.remove(pos);
            } else {
                u.selected_items.push(id);
            }
        } else if !u.selected_items.contains(&id) {
            u.selected_items = vec![id];
        }
    };
    rsx! {
        div {
            key: "item-{id}",
            class: "absolute overflow-hidden rounded-md text-[10px] text-foreground",
            style: "left: {left}px; top: {top}px; width: {w}px; height: {h}px; background: {bg}; border: {border};{dim}",
            title: "{title}",
            oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
            onmousedown: move |e: MouseEvent| {
                e.stop_propagation();
                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                    let mut ids = s.ui.peek().selected_items.clone();
                    if !ids.contains(&id) { ids = vec![id]; }
                    s.edit(|p| p.delete_items(&ids));
                    let mut ui = s.ui;
                    ui.write().selected_items.retain(|x| !ids.contains(x));
                    return;
                }
                select_on_press(&e);
                start(DragKind::Move, &e);
            },
            svg { class: "pointer-events-none absolute left-0", style: "top: 10px;", width: "{w}", height: "{wave_h}",
                if !wave.is_empty() { path { d: "{wave}", fill: "rgba(186,230,253,0.85)" } }
                line { x1: "0", y1: "{wave_h / 2.0}", x2: "{w}", y2: "{wave_h / 2.0}", stroke: "rgba(255,255,255,0.15)", stroke_width: "1" }
            }
            svg { class: "pointer-events-none absolute left-0 top-0", width: "{w}", height: "{h}",
                if !fin_path.is_empty() { path { d: "{fin_path}", fill: "rgba(0,0,0,0.45)" } }
                if !fout_path.is_empty() { path { d: "{fout_path}", fill: "rgba(0,0,0,0.45)" } }
                for (k, x) in loop_marks.iter().enumerate() {
                    line { key: "{k}", x1: "{x}", y1: "0", x2: "{x}", y2: "{h}", stroke: "rgba(255,255,255,0.35)", stroke_dasharray: "2 2" }
                }
            }
            span { class: "pointer-events-none absolute left-0 top-0 truncate px-1 font-medium", style: "max-width: {(w - 40.0).max(0.0)}px;",
                if it.loop_source { "⟳ " } "{name}"
                if missing { " · missing" }
            }
            // Gain handle: drag up / down.
            if w > 60.0 {
                span { class: "absolute top-0 rounded bg-black/40 px-1 font-mono text-[9px]",
                    style: "right: {FADE_HANDLE + 2.0}px; cursor: ns-resize;",
                    title: "Item gain — drag up/down (Shift: fine), or type it in the toolbar",
                    onmousedown: move |e: MouseEvent| { e.stop_propagation(); select_on_press(&e); start(DragKind::Gain, &e); },
                    "{gain_label(it.gain_db)}"
                }
            }
            // Trim edges (below the fade handles).
            div { class: "absolute left-0 cursor-ew-resize", style: "background: rgba(255,255,255,0.12); top: {FADE_HANDLE}px; bottom: 0; width: {EDGE_PX}px;",
                title: "Trim the start (the audio stays in place)",
                onmousedown: move |e: MouseEvent| { e.stop_propagation(); select_on_press(&e); start(DragKind::TrimLeft, &e); } }
            div { class: "absolute right-0 cursor-ew-resize", style: "background: rgba(255,255,255,0.12); top: {FADE_HANDLE}px; bottom: 0; width: {EDGE_PX}px;",
                title: if it.loop_source { "Trim / extend the end (the loop repeats)" } else { "Trim the end" },
                onmousedown: move |e: MouseEvent| { e.stop_propagation(); select_on_press(&e); start(DragKind::TrimRight, &e); } }
            // Fade handles at the top corners (where the fade ends).
            div { class: "absolute top-0 rounded border border-black/40",
                style: "background: rgba(255,255,255,0.7); cursor: pointer; left: {(fi_px - FADE_HANDLE / 2.0).clamp(0.0, (w - FADE_HANDLE).max(0.0))}px; width: {FADE_HANDLE}px; height: {FADE_HANDLE}px;",
                title: "Fade in: drag · Ctrl+click: {it.fade_in_shape.label()} → other shape",
                onmousedown: move |e: MouseEvent| {
                    e.stop_propagation();
                    if e.modifiers().ctrl() || e.modifiers().meta() {
                        s.edit(|p| if let Some(x) = p.item_mut(id) { x.fade_in_shape = toggle_shape(x.fade_in_shape) });
                        return;
                    }
                    select_on_press(&e);
                    start(DragKind::FadeIn, &e);
                } }
            div { class: "absolute top-0 rounded border border-black/40",
                style: "background: rgba(255,255,255,0.7); cursor: pointer; left: {(w - fo_px - FADE_HANDLE / 2.0).clamp(0.0, (w - FADE_HANDLE).max(0.0))}px; width: {FADE_HANDLE}px; height: {FADE_HANDLE}px;",
                title: "Fade out: drag · Ctrl+click: {it.fade_out_shape.label()} → other shape",
                onmousedown: move |e: MouseEvent| {
                    e.stop_propagation();
                    if e.modifiers().ctrl() || e.modifiers().meta() {
                        s.edit(|p| if let Some(x) = p.item_mut(id) { x.fade_out_shape = toggle_shape(x.fade_out_shape) });
                        return;
                    }
                    select_on_press(&e);
                    start(DragKind::FadeOut, &e);
                } }
        }
    }
}

fn toggle_shape(s: FadeShape) -> FadeShape {
    match s {
        FadeShape::Linear => FadeShape::EqualPower,
        FadeShape::EqualPower => FadeShape::Linear,
    }
}

/// Ids of the selected items that still exist.
pub fn live_selection(s: Studio) -> Vec<ItemId> {
    let sel = s.ui.peek().selected_items.clone();
    let p = s.project.peek();
    sel.into_iter().filter(|id| p.item(*id).is_some()).collect()
}

/// Split targets: the selection, or every item under the edit cursor when nothing is selected.
fn split_targets(s: Studio, at: u64) -> Vec<ItemId> {
    let sel = live_selection(s);
    if !sel.is_empty() {
        return sel;
    }
    s.project.peek().playlist.items.iter().filter(|i| i.start_time < at && at < i.end_time()).map(|i| i.id).collect()
}

pub fn split_at_cursor(s: Studio) {
    let at = { let bpm = s.project.peek().bpm; ticks_to_flicks(s.ui.peek().cursor as f64, bpm) };
    let ids = split_targets(s, at);
    let inside = { let p = s.project.peek(); ids.iter().any(|id| p.item(*id).is_some_and(|i| i.start_time < at && at < i.end_time())) };
    if !inside {
        s.notify("Put the edit cursor (Ctrl+click the ruler) inside an item to split it", true);
        return;
    }
    let mut out = Vec::new();
    s.edit(|p| out = p.split_items_at(&ids, &[at]));
    let mut ui = s.ui;
    ui.write().selected_items = out;
}

/// Split the selected items at every grid line inside them (snap grid; 1/16 when snap is off).
pub fn split_at_grid(s: Studio) {
    let ids = live_selection(s);
    if ids.is_empty() {
        s.notify("Select items to split at the grid", true);
        return;
    }
    let grid = match s.ui.peek().playlist_snap { 1 => TICKS_PER_16TH, g => g };
    let cuts: Vec<u64> = {
        let p = s.project.peek();
        let end = ids.iter().filter_map(|id| p.item(*id)).map(|i| flicks_to_ticks(i.end_time(), p.bpm)).fold(0.0, f64::max);
        (1..).map(|k| k as f64 * grid as f64).take_while(|t| *t < end).map(|t| ticks_to_flicks(t, p.bpm)).collect()
    };
    let mut out = Vec::new();
    s.edit(|p| out = p.split_items_at(&ids, &cuts));
    let mut ui = s.ui;
    ui.write().selected_items = out;
}

pub fn duplicate(s: Studio) {
    let ids = live_selection(s);
    if ids.is_empty() {
        return;
    }
    let grid = { let p = s.project.peek(); ticks_to_flicks(s.ui.peek().playlist_snap.max(1) as f64, p.bpm) };
    let mut out = Vec::new();
    s.edit(|p| out = p.duplicate_items(&ids, grid));
    let mut ui = s.ui;
    ui.write().selected_items = out;
}

pub fn delete_selected(s: Studio) {
    let ids = live_selection(s);
    if ids.is_empty() {
        return;
    }
    s.edit(|p| p.delete_items(&ids));
    let mut ui = s.ui;
    ui.write().selected_items.clear();
}

pub fn copy(s: Studio) {
    let ids = live_selection(s);
    if ids.is_empty() {
        return;
    }
    let clip = s.project.peek().copy_items(&ids);
    let n = clip.len();
    let mut ui = s.ui;
    ui.write().item_clipboard = clip;
    s.notify(format!("Copied {n} item{}", if n == 1 { "" } else { "s" }), false);
}

/// Paste at the edit cursor, on the track of the first selected item (else track 1).
pub fn paste(s: Studio) {
    let clip = s.ui.peek().item_clipboard.clone();
    if clip.is_empty() {
        return;
    }
    let (at, track) = {
        let p = s.project.peek();
        let track = live_selection(s).first().and_then(|id| p.item(*id)).map(|i| i.track).unwrap_or(0);
        (ticks_to_flicks(s.ui.peek().cursor as f64, p.bpm), track)
    };
    let mut out = Vec::new();
    s.edit(|p| out = p.paste_items(&clip, at, track));
    let mut ui = s.ui;
    ui.write().selected_items = out;
}

pub fn normalize_selected(s: Studio) {
    let ids = live_selection(s);
    let jobs: Vec<(ItemId, std::sync::Arc<beatloom_core::sample::SampleData>)> = {
        let p = s.project.peek();
        let lib = s.library.peek();
        ids.iter().filter_map(|id| p.item(*id)).filter_map(|i| p.asset(i.source_id).and_then(|a| lib.get(&a.path)).map(|d| (i.id, d))).collect()
    };
    if jobs.is_empty() {
        s.notify("Select items with a loaded source to normalize", true);
        return;
    }
    let mut silent = 0;
    s.edit(|p| {
        for (id, d) in &jobs {
            if !p.normalize_item(*id, d) {
                silent += 1;
            }
        }
    });
    if silent > 0 {
        s.notify(format!("{silent} silent item(s) left unchanged"), false);
    }
}

/// Playlist keyboard shortcuts for items. Returns true when the key was handled.
pub fn handle_key(s: Studio, e: &KeyboardEvent) -> bool {
    let m = e.modifiers();
    let ctrl = m.ctrl() || m.meta();
    match e.key() {
        Key::Character(c) if !ctrl && c.eq_ignore_ascii_case("s") => split_at_cursor(s),
        Key::Character(c) if !ctrl && c.eq_ignore_ascii_case("g") => split_at_grid(s),
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("d") => duplicate(s),
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("c") => copy(s),
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("v") => paste(s),
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => {
            let all: Vec<ItemId> = s.project.peek().playlist.items.iter().map(|i| i.id).collect();
            let mut ui = s.ui;
            ui.write().selected_items = all;
        }
        Key::Delete | Key::Backspace if !live_selection(s).is_empty() => delete_selected(s),
        _ => return false,
    }
    true
}

/// Toolbar for the selected items: numeric gain / fades / rate, shapes, loop, and actions.
#[component]
pub fn ItemToolbar() -> Element {
    let s = studio();
    let sel = s.ui.read().selected_items.clone();
    let (items, bpm): (Vec<AudioItem>, f64) = {
        let p = s.project.read();
        (sel.iter().filter_map(|id| p.item(*id).copied()).collect(), p.bpm)
    };
    let Some(first) = items.first().copied() else { return rsx! {} };
    let _ = bpm;
    let n = items.len();
    let ids: Vec<ItemId> = items.iter().map(|i| i.id).collect();
    let name = s.project.read().asset(first.source_id).map(|a| a.name.clone()).unwrap_or_default();
    let gain_text = if first.gain_db <= GAIN_DB_MIN { "-inf".to_string() } else { format!("{:.1}", first.gain_db) };
    let ms = |t: u64| format!("{:.0}", to_secs(t) * 1000.0);
    let ids_g = ids.clone();
    let ids_l = ids.clone();
    let ids_r = ids.clone();
    rsx! {
        div { class: "flex items-center gap-1.5 rounded-md border px-2 py-0.5",
            span { class: "truncate text-xs", style: "max-width: 8rem;", title: "{name}", if n == 1 { "♪ {name}" } else { "{n} items" } }
            Label { "Gain dB" }
            Input { class: "h-6 w-16 font-mono text-xs", value: gain_text,
                onchange: move |v: String| {
                    let t = v.trim().to_ascii_lowercase();
                    let db = if t == "-inf" || t == "inf" { Some(GAIN_DB_MIN) } else { t.parse::<f32>().ok() };
                    match db {
                        Some(db) => s.edit(|p| for id in &ids_g { p.set_item_gain(*id, db) }),
                        None => s.notify("Gain must be a number of dB (or -inf)", true),
                    }
                } }
            if n == 1 {
                Label { "Fade in ms" }
                Input { class: "h-6 w-14 font-mono text-xs", value: ms(first.fade_in),
                    onchange: move |v: String| if let Ok(x) = v.trim().parse::<f64>() { s.edit(|p| { let fo = p.item(first.id).map_or(0, |i| i.fade_out); p.set_item_fades(first.id, secs(x / 1000.0), fo) }) } }
                Select { class: "h-6 w-24 text-xs", value: if first.fade_in_shape == FadeShape::Linear { "lin" } else { "eq" },
                    options: vec![("lin".to_string(), "Linear".to_string()), ("eq".to_string(), "Equal power".to_string())],
                    onchange: move |v: String| s.edit(|p| if let Some(x) = p.item_mut(first.id) { x.fade_in_shape = if v == "eq" { FadeShape::EqualPower } else { FadeShape::Linear } }) }
                Label { "out" }
                Input { class: "h-6 w-14 font-mono text-xs", value: ms(first.fade_out),
                    onchange: move |v: String| if let Ok(x) = v.trim().parse::<f64>() { s.edit(|p| { let fi = p.item(first.id).map_or(0, |i| i.fade_in); p.set_item_fades(first.id, fi, secs(x / 1000.0)) }) } }
                Select { class: "h-6 w-24 text-xs", value: if first.fade_out_shape == FadeShape::Linear { "lin" } else { "eq" },
                    options: vec![("lin".to_string(), "Linear".to_string()), ("eq".to_string(), "Equal power".to_string())],
                    onchange: move |v: String| s.edit(|p| if let Some(x) = p.item_mut(first.id) { x.fade_out_shape = if v == "eq" { FadeShape::EqualPower } else { FadeShape::Linear } }) }
                Label { "Rate" }
                Input { class: "h-6 w-14 font-mono text-xs", value: format!("{:.3}", first.rate),
                    onchange: move |v: String| match v.trim().trim_start_matches('x').parse::<f64>() {
                        Ok(r) if r.is_finite() && r > 0.0 => s.edit(|p| p.set_item_rate(first.id, r)),
                        _ => s.notify("Rate must be a number between 0.25 and 4", true),
                    } }
            }
            Button { variant: if first.loop_source { ButtonVariant::Secondary } else { ButtonVariant::Ghost }, size: ButtonSize::Xs,
                title: "Loop source: repeat the item's source window when you extend it",
                onclick: move |_| s.edit(|p| for id in &ids_l { p.toggle_item_loop(*id) }), "⟳ Loop" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Normalize the peak to −0.1 dBFS (sets the gain)", onclick: move |_| normalize_selected(s), "Normalize" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Split at the edit cursor (S)", onclick: move |_| split_at_cursor(s), "Split" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Split at every grid line (G)", onclick: move |_| split_at_grid(s), "Split grid" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Duplicate to the next grid slot (Ctrl+D)", onclick: move |_| duplicate(s), "Duplicate" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Copy (Ctrl+C); paste at the edit cursor with Ctrl+V", onclick: move |_| copy(s), "Copy" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Delete (Del)", onclick: move |_| { let _ = &ids_r; delete_selected(s) }, "Delete" }
        }
    }
}
