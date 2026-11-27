//! Playlist: pattern clips on tracks along a bar timeline, loop region, song mode.

use beatloom_core::model::{Clip, LoopRegion};
use beatloom_core::time::{bar_beat, snap_tick, PPQ, TICKS_PER_16TH, TICKS_PER_BAR};
use dioxus::prelude::*;

use crate::state::{studio, View};
use crate::ui::*;

const TRACK_H: f64 = 34.0;
/// Playlist snap grid in ticks (Alt while placing/dragging = no snap).
const SNAPS: [(u32, &str); 5] = [(TICKS_PER_BAR, "Bar"), (PPQ, "Beat"), (PPQ / 2, "1/8"), (TICKS_PER_16TH, "1/16"), (1, "None")];

#[derive(Clone, Copy, PartialEq)]
struct ClipDrag {
    idx: usize,
    x0: f64,
    y0: f64,
    tick0: u32,
    track0: u32,
    mode: EdgeDrag,
}

/// What a clip drag changes (FL Playlist "Resizing & Slip-editing Clips").
#[derive(Clone, Copy, PartialEq)]
enum EdgeDrag {
    Move,
    /// Right edge: clip length.
    Right { len0: u32 },
    /// Left edge: start and slip move together, the content stays in place.
    Left { slip0: u32, len0: u32 },
}

fn hue(id: u32) -> u32 {
    (id.wrapping_mul(67) + 30) % 360
}

#[component]
pub fn Playlist() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut zoom = use_signal(|| 1.0f64);
    let bar_w = 44.0 * zoom();
    let px_per_tick = bar_w / TICKS_PER_BAR as f64;
    let snap = ui.read().playlist_snap;
    let mut drag = use_signal(|| None::<ClipDrag>);
    let cur_pat = s.current_pattern();
    let sel_clip = ui.read().selected_clip;

    let track_state = {
        let p = s.project.read();
        (p.playlist.muted_tracks.clone(), p.playlist.solo_tracks.clone(), p.playlist.clone())
    };
    let (clips, tracks, song_bars, loop_region, pats) = {
        let p = s.project.read();
        let clips: Vec<(usize, Clip, String, u32)> = p
            .playlist
            .clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| p.pattern(c.pattern).map(|pt| (i, *c, pt.name.clone(), pt.bars())))
            .collect();
        (clips, p.playlist.tracks, p.song_bars(), p.playlist.loop_region, p.patterns.iter().map(|x| (x.id, x.name.clone())).collect::<Vec<_>>())
    };
    let total_bars = (song_bars + 8).max(32);
    let width = total_bars as f64 * bar_w;
    let (tick, playing) = *s.transport.read();
    let song_mode = ui.read().song_mode;
    let playhead = (playing && song_mode).then(|| tick / TICKS_PER_BAR as f64 * bar_w);
    let sel = sel_clip.and_then(|i| clips.iter().find(|c| c.0 == i).cloned());
    let cur_name = pats.iter().find(|p| p.0 == cur_pat).map(|p| p.1.clone()).unwrap_or_default();

    let bg = format!(
        "background-image: repeating-linear-gradient(to right, rgba(255,255,255,0.16) 0 1px, transparent 1px {}px), \
         repeating-linear-gradient(to right, rgba(255,255,255,0.05) 0 1px, transparent 1px {bar_w}px), \
         repeating-linear-gradient(to bottom, rgba(0,0,0,0.35) 0 1px, transparent 1px {TRACK_H}px);",
        bar_w * 4.0
    );

    rsx! {
        div { class: "flex h-full flex-col",
            div { class: "flex items-center gap-3 whitespace-nowrap border-b bg-card/40 px-3 py-1.5 text-sm",
                span { class: "text-xs text-muted-foreground", "Painting:" }
                Badge { variant: BadgeVariant::Default, "{cur_name}" }
                Label { "Zoom" }
                div { class: "w-24 shrink-0", Slider { min: 0.4, max: 3.0, step: 0.1, value: zoom(), oninput: move |v| zoom.set(v) } }
                Label { "Snap" }
                Select { class: "h-7 w-20", value: snap.to_string(),
                    options: SNAPS.iter().map(|(t, l)| (t.to_string(), l.to_string())).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(t) = v.parse() { ui.write().playlist_snap = t } }
                if let Some((idx, clip, name, _)) = sel.clone() {
                    div { class: "flex items-center gap-1.5 rounded-md border px-2 py-0.5",
                        span { class: "text-xs", {let (b, bt, st) = bar_beat(clip.start_tick() as f64); format!("{name} @ {b}:{bt}:{st:02}")} }
                        Label { "Repeat" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| s.edit(|p| if let Some(c) = p.playlist.clips.get_mut(idx) { c.repeat = c.repeat.saturating_sub(1).max(1); c.length = None; c.slip = 0; }), "−" }
                        span { class: "font-mono text-xs w-5 text-center", "{clip.repeat}" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| s.edit(|p| if let Some(c) = p.playlist.clips.get_mut(idx) { c.repeat = (c.repeat + 1).min(1000); c.length = None; c.slip = 0; }), "+" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Chop the clip into one-bar clips",
                            onclick: move |_| s.edit(|p| { p.playlist_chop_clip(idx, TICKS_PER_BAR); }), "Chop bars" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Chop the clip into one-beat clips",
                            onclick: move |_| s.edit(|p| { p.playlist_chop_clip(idx, PPQ); }), "Chop beats" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Clone the pattern and point this clip to the copy",
                            onclick: move |_| {
                                let mut newp = None;
                                s.edit(|p| if let Some(pid) = p.playlist.clips.get(idx).map(|c| c.pattern) {
                                    if let Some(np) = p.clone_pattern(pid) { p.playlist.clips[idx].pattern = np; newp = Some(np); }
                                });
                                if let Some(np) = newp { ui.write().pattern = np; }
                            }, "Make unique" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs,
                            onclick: move |_| { s.edit(|p| { if idx < p.playlist.clips.len() { p.playlist.clips.remove(idx); } }); ui.write().selected_clip = None; }, "Delete" }
                    }
                }
                div { class: "flex-1" }
                if let Some(r) = loop_region {
                    Badge { variant: BadgeVariant::Secondary, "Loop {r.start_bar + 1}–{r.end_bar}" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| s.edit(|p| p.playlist.loop_region = None), "Clear loop" }
                }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a track",
                    onclick: move |_| s.edit(|p| p.playlist.tracks = (p.playlist.tracks + 1).min(64)), "+ Track" }
                span { class: "min-w-0 truncate text-xs text-muted-foreground", title: "Click: place · Drag: move · Right-click: delete · Double-click: edit · Ruler: click = loop start, Shift+click = loop end", "Click: place · Drag: move · Right-click: delete · Double-click: edit · Ruler: click = loop start, Shift+click = loop end" }
            }
            div { class: "relative flex-1 overflow-auto",
                div { style: "width: {width + 96.0}px;",
                    // Ruler
                    div { class: "sticky top-0 z-20 flex h-6 border-b bg-card",
                        div { class: "sticky left-0 z-30 w-24 shrink-0 border-r bg-card" }
                        div {
                            class: "relative",
                            style: "width: {width}px",
                            onmousedown: move |e: MouseEvent| {
                                let bar = (e.element_coordinates().x / bar_w).floor().max(0.0) as u32;
                                let shift = e.modifiers().shift();
                                s.edit(|p| {
                                    let cur = p.playlist.loop_region;
                                    p.playlist.loop_region = if shift {
                                        let start = cur.map(|r| r.start_bar).unwrap_or(0).min(bar);
                                        Some(LoopRegion { start_bar: start, end_bar: bar + 1 })
                                    } else {
                                        let end = cur.map(|r| r.end_bar).filter(|e| *e > bar).unwrap_or(bar + 4);
                                        Some(LoopRegion { start_bar: bar, end_bar: end })
                                    };
                                });
                            },
                            if let Some(r) = loop_region {
                                div { class: "pointer-events-none absolute top-0 h-full bg-accent/30 border-x border-accent",
                                    style: "left: {r.start_bar as f64 * bar_w}px; width: {(r.end_bar - r.start_bar) as f64 * bar_w}px" }
                            }
                            for b in 0..total_bars {
                                div { key: "{b}", class: "pointer-events-none absolute top-0 text-[10px] text-muted-foreground pl-1",
                                    style: "left: {b as f64 * bar_w}px", if b % 4 == 0 || zoom() > 1.4 { "{b + 1}" } }
                            }
                        }
                    }
                    div { class: "flex",
                        // Track headers
                        div { class: "sticky left-0 z-10 w-24 shrink-0 border-r bg-card",
                            for t in 0..tracks {
                                {
                                    let (muted, soloed) = (track_state.0.contains(&t), track_state.1.contains(&t));
                                    rsx! {
                                        div { key: "{t}", class: "flex items-center gap-1 px-2 text-xs text-muted-foreground border-b border-black/30", style: "height: {TRACK_H}px",
                                            span { class: "flex-1 truncate", "Track {t + 1}" }
                                            button { class: if muted { "h-4 w-4 rounded text-[9px] font-bold bg-muted text-muted-foreground line-through" } else { "h-4 w-4 rounded text-[9px] font-bold bg-success/80 text-black" },
                                                title: if muted { "Unmute track" } else { "Mute track" }, onclick: move |_| s.edit(|p| p.playlist.toggle_track_mute(t)), "M" }
                                            button { class: if soloed { "h-4 w-4 rounded text-[9px] font-bold bg-warning text-black" } else { "h-4 w-4 rounded text-[9px] font-bold bg-muted text-muted-foreground" },
                                                title: "Solo track", onclick: move |_| s.edit(|p| p.playlist.toggle_track_solo(t)), "S" }
                                        }
                                    }
                                }
                            }
                        }
                        div {
                            class: "relative",
                            style: "width: {width}px; height: {tracks as f64 * TRACK_H}px; {bg}",
                            oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                            onmousedown: move |e: MouseEvent| {
                                if e.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) { return; }
                                let c = e.element_coordinates();
                                let q = if e.modifiers().alt() { 1 } else { snap };
                                let tick = snap_tick((c.x / px_per_tick).max(0.0) as u32, q);
                                let track = (c.y / TRACK_H).floor().max(0.0) as u32;
                                let pat = s.current_pattern();
                                let mut idx = 0;
                                let mut clip = Clip { pattern: pat, track, start_bar: 0, offset: 0, repeat: 1, ..Clip::default() };
                                clip.set_start_tick(tick);
                                s.edit(|p| { p.playlist.clips.push(clip); idx = p.playlist.clips.len() - 1; });
                                ui.write().selected_clip = Some(idx);
                            },
                            onmousemove: move |e: MouseEvent| {
                                let Some(d) = drag() else { return };
                                let cc = e.client_coordinates();
                                let q = if e.modifiers().alt() { 1 } else { snap };
                                let dt = (cc.x - d.x0) / px_per_tick;
                                // Round to the nearest grid line so small drags don't jump a whole cell.
                                let near = |v: f64| snap_tick(v.max(0.0) as u32 + q / 2, q);
                                match d.mode {
                                    EdgeDrag::Move => {
                                        let nt_tick = near(d.tick0 as f64 + dt);
                                        let nt = (d.track0 as i64 + ((cc.y - d.y0) / TRACK_H).round() as i64).clamp(0, tracks as i64 - 1) as u32;
                                        s.edit(|p| if let Some(c) = p.playlist.clips.get_mut(d.idx) { c.set_start_tick(nt_tick); c.track = nt; });
                                    }
                                    EdgeDrag::Right { len0 } => {
                                        let nl = near(len0 as f64 + dt).max(q.max(1));
                                        s.edit(|p| if let Some(c) = p.playlist.clips.get_mut(d.idx) { c.length = Some(nl); });
                                    }
                                    EdgeDrag::Left { slip0, len0 } => {
                                        let ns = near(d.tick0 as f64 + dt);
                                        let delta = (ns as i64 - d.tick0 as i64).clamp(-(slip0.min(d.tick0) as i64), len0 as i64 - q.max(1) as i64);
                                        s.edit(|p| if let Some(c) = p.playlist.clips.get_mut(d.idx) {
                                            c.set_start_tick((d.tick0 as i64 + delta) as u32);
                                            c.slip = (slip0 as i64 + delta) as u32;
                                            c.length = Some((len0 as i64 - delta) as u32);
                                        });
                                    }
                                }
                            },
                            onmouseup: move |_| drag.set(None),
                            onmouseleave: move |_| drag.set(None),
                            for (idx, clip, name, bars) in clips.clone() {
                                {
                                    let left = clip.start_tick() as f64 * px_per_tick;
                                    let len = clip.len_ticks(bars);
                                    let w = len as f64 * px_per_tick;
                                    let top = clip.track as f64 * TRACK_H;
                                    let h = hue(clip.pattern);
                                    let is_sel = sel_clip == Some(idx);
                                    let dim = if track_state.2.track_audible(clip.track) { "" } else { " opacity: 0.35;" };
                                    // Pattern boundaries inside the clip (the pattern loops; slip shifts them).
                                    let plen = bars * TICKS_PER_BAR;
                                    let first = plen - clip.slip % plen;
                                    let repeat_marks: Vec<u32> = (0..).map(|k| first + k * plen).take_while(|x| *x < len).filter(|x| *x > 0).collect();
                                    rsx! {
                                        div {
                                            key: "{idx}",
                                            class: if is_sel { "absolute overflow-hidden rounded-md border-2 border-white text-[11px] text-black shadow-lg" } else { "absolute overflow-hidden rounded-md border border-black/40 text-[11px] text-black" },
                                            style: "left: {left}px; top: {top + 2.0}px; width: {w - 1.0}px; height: {TRACK_H - 4.0}px; background: oklch(0.74 0.12 {h});{dim}",
                                            title: "{name} × {clip.repeat}",
                                            onmousedown: move |e: MouseEvent| {
                                                e.stop_propagation();
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                    s.edit(|p| { if idx < p.playlist.clips.len() { p.playlist.clips.remove(idx); } });
                                                    ui.write().selected_clip = None;
                                                    return;
                                                }
                                                { let mut u = ui.write(); u.selected_clip = Some(idx); u.pattern = clip.pattern; }
                                                if e.modifiers().ctrl() || e.modifiers().meta() {
                                                    // Ctrl+click: slice the clip here (FL Slice tool).
                                                    let q = if e.modifiers().alt() { 1 } else { snap };
                                                    let rel = snap_tick((e.element_coordinates().x / px_per_tick).max(0.0) as u32 + q / 2, q);
                                                    let mut ok = None;
                                                    s.edit(|p| ok = p.playlist_slice_clip(idx, clip.start_tick() + rel));
                                                    if ok.is_none() { s.notify("Slice point must be inside the clip (check the snap)", true) }
                                                    return;
                                                }
                                                let cc = e.client_coordinates();
                                                drag.set(Some(ClipDrag { idx, x0: cc.x, y0: cc.y, tick0: clip.start_tick(), track0: clip.track, mode: EdgeDrag::Move }));
                                            },
                                            ondoubleclick: move |_| { let mut u = ui.write(); u.pattern = clip.pattern; u.view = View::PianoRoll; },
                                            oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                            span { class: "pointer-events-none px-1 font-medium", "{name}" }
                                            for r in repeat_marks {
                                                div { key: "{r}", class: "pointer-events-none absolute top-0 h-full w-px bg-black/40", style: "left: {r as f64 * px_per_tick}px" }
                                            }
                                            // Edge handles: left = slip-edit, right = resize.
                                            div { class: "absolute left-0 top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50",
                                                title: "Drag: slip-edit the start (content stays in place)",
                                                onmousedown: move |e: MouseEvent| {
                                                    e.stop_propagation();
                                                    ui.write().selected_clip = Some(idx);
                                                    let cc = e.client_coordinates();
                                                    drag.set(Some(ClipDrag { idx, x0: cc.x, y0: cc.y, tick0: clip.start_tick(), track0: clip.track, mode: EdgeDrag::Left { slip0: clip.slip, len0: len } }));
                                                },
                                            }
                                            div { class: "absolute right-0 top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50",
                                                title: "Drag: resize the clip (the pattern loops inside it)",
                                                onmousedown: move |e: MouseEvent| {
                                                    e.stop_propagation();
                                                    ui.write().selected_clip = Some(idx);
                                                    let cc = e.client_coordinates();
                                                    drag.set(Some(ClipDrag { idx, x0: cc.x, y0: cc.y, tick0: clip.start_tick(), track0: clip.track, mode: EdgeDrag::Right { len0: len } }));
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(x) = playhead {
                                div { class: "pointer-events-none absolute top-0 h-full w-px bg-accent", style: "left: {x}px" }
                            }
                        }
                    }
                }
            }
        }
    }
}
