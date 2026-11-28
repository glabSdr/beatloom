//! Playlist: pattern clips and audio items on tracks, rendered through a virtual viewport
//! (`viewport::NavState`): zoom to the cursor, wheel / Shift+wheel scrolling, middle-drag pan,
//! adaptive grid and ruler, culling. Everything is positioned in viewport pixels.

use beatloom_core::model::{Clip, LoopRegion};
use beatloom_core::time::{bar_beat, snap_tick, PPQ, TICKS_PER_16TH, TICKS_PER_BAR};
use dioxus::html::HasFileData;
use dioxus::prelude::*;

use crate::state::{studio, View};
use crate::ui::*;

pub const TRACK_H: f64 = 34.0;
/// Track header column width (name, M, S, FX, ⏻).
const HEADER_W: f64 = 140.0;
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

/// Dragging on an automation clip.
#[derive(Clone, Copy, PartialEq)]
enum AutoDrag {
    Move { idx: usize, x0: f64, y0: f64, start0: u32, track0: u32 },
    Resize { idx: usize, x0: f64, len0: u32 },
    /// A breakpoint; `ox, oy` = client position of the curve area's top-left, `h` its height.
    Point { idx: usize, pi: usize, ox: f64, oy: f64, h: f64 },
}

/// An audio item ready to draw: (item, name, missing, peaks, selected).
type ItemView = (beatloom_core::AudioItem, String, bool, Option<std::sync::Arc<beatloom_core::peaks::Peaks>>, bool);

/// Height of the curve area inside an automation clip.
const AUTO_BODY_H: f64 = TRACK_H - 14.0;


/// Clamp an element spanning viewport x `[left, left + w)` to the viewport plus a margin, so huge
/// clips at high zoom never produce multi-million-pixel layout coordinates. Returns the visible
/// left, the visible width, and the shift of the element's own content (`left - visible left`).
pub fn clamp_span(left: f64, w: f64, vw: f64) -> (f64, f64, f64) {
    const MARGIN: f64 = 200.0;
    let l = left.max(-MARGIN);
    let r = (left + w).min(vw + MARGIN);
    (l, (r - l).max(0.0), left - l)
}

#[component]
pub fn Playlist() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut nav = s.nav_pl;
    let nv = nav();
    let bpm = s.project.read().bpm;
    let ppt = beatloom_core::nav::px_per_tick(nv.view.zoom_x, bpm);
    let (x_off, y_off, vw, vh) = (nv.x_off(), nv.view.scroll_y, nv.w, nv.h);
    // Viewport x of a tick, and the tick under a viewport x.
    let vx = move |tick: f64| tick * ppt - x_off;
    let tick_at = move |x: f64| ((x + x_off) / ppt).max(0.0);
    // Visible time window in ticks (with a margin), for culling.
    let (win0, win1) = ((x_off - 400.0) / ppt, (x_off + vw + 400.0) / ppt);
    let snap = ui.read().playlist_snap;
    let mut drag = use_signal(|| None::<ClipDrag>);
    let mut picker = use_signal(|| false);
    let mut idrag = use_signal(|| None::<super::items::ItemDrag>);
    // Rubber band in absolute lane px: (start x, y, current x, y).
    let mut band = use_signal(|| None::<(f64, f64, f64, f64)>);
    let mut autodrag = use_signal(|| None::<AutoDrag>);
    let mut lanes_el = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // Re-measure the lane area (size and client origin) after mount / resize.
    let measure = move || {
        if let Some(el) = lanes_el.peek().clone() {
            spawn(async move {
                if let Ok(r) = el.get_client_rect().await {
                    let mut n = nav.write();
                    n.origin = (r.origin.x, r.origin.y);
                    n.w = r.size.width.max(1.0);
                    n.h = r.size.height.max(1.0);
                }
            });
        }
    };
    let autos: Vec<(usize, beatloom_core::model::AutomationClip, String)> = {
        let p = s.project.read();
        p.playlist
            .automation
            .iter()
            .enumerate()
            .filter(|(_, a)| (a.start + a.length) as f64 >= win0 && a.start as f64 <= win1)
            .map(|(i, a)| {
                let who = a.target.channel().and_then(|c| p.channel(c)).map(|c| format!("{} · ", c.name)).unwrap_or_default();
                (i, a.clone(), format!("{who}{}", a.target.param_label()))
            })
            .collect()
    };
    let auto_targets: Vec<(String, String)> = {
        let p = s.project.read();
        std::iter::once(("".to_string(), "+ Automation…".to_string()))
            .chain(std::iter::once(("m".to_string(), "Main volume".to_string())))
            .chain(p.channels.iter().flat_map(|c| {
                [("v", "Volume"), ("p", "Pan"), ("c", "Cutoff")].map(|(k, l)| (format!("{k}:{}", c.id), format!("{} · {l}", c.name)))
            }))
            .collect()
    };
    let (dnd_active, dnd_target, dnd_ok) = {
        let d = s.dnd.read();
        (d.dragging().is_some(), d.target, d.can_drop())
    };
    let lane_tint = if dnd_ok { "color-mix(in srgb, var(--bl-accent) 14%, transparent)" } else { "color-mix(in srgb, var(--bl-text-muted) 10%, transparent)" };
    let line_color = if dnd_ok { "var(--bl-accent)" } else { "var(--bl-text-muted)" };
    let item_ctx = super::items::DragCtx { px_per_tick: ppt, snap, track_h: TRACK_H, x_off, y_off, vw };
    let selected_items = ui.read().selected_items.clone();
    let selected_clips = ui.read().selected_clips.clone();
    let cursor_tick = s.cursor.read().ticks(bpm) as u32;
    let cursor_x = s.cursor.read().ticks(bpm) * ppt - x_off;
    // Ruler drag: the edit cursor follows the mouse (scrub position, no audio scrubbing).
    let mut ruler_drag = use_signal(|| false);
    // Place the edit cursor at viewport x (snapped like everything else; Snap "None" = exact).
    let place_cursor = move |x: f64, seek: bool| {
        let (end, _) = crate::commands::playlist_content(s);
        let snap = s.ui.peek().playlist_snap;
        let bpm = s.project.peek().bpm;
        let t = nav.peek().view.time_at(x);
        s.set_cursor(beatloom_core::cursor::EditCursor::place(t, snap, bpm, end), seek);
    };
    // Items to draw: the culled render list, with the drag preview applied.
    let item_views: Vec<ItemView> = {
        let p = s.project.read();
        let moved: std::collections::HashMap<beatloom_core::ItemId, beatloom_core::AudioItem> =
            idrag().map(|d| super::items::preview(&p, &d, &selected_items, item_ctx)).unwrap_or_default().into_iter().map(|i| (i.id, i)).collect();
        let shown: Vec<beatloom_core::AudioItem> = p.playlist.items.iter().map(|it| moved.get(&it.id).copied().unwrap_or(*it)).collect();
        let sel_set = beatloom_core::items::id_set(&selected_items);
        let peaks = s.peaks.read();
        crate::viewport::visible_items(&shown, &nv.view, vw, 400.0)
            .into_iter()
            .map(|i| shown[i])
            .map(|it| {
                let a = p.asset(it.source_id);
                let name = a.map(|a| a.name.clone()).unwrap_or_default();
                let missing = a.is_none_or(|a| a.missing);
                let pk = a.and_then(|a| peaks.get(&a.path));
                (it, name, missing, pk, sel_set.contains(&it.id))
            })
            .collect()
    };
    let cur_pat = s.current_pattern();
    let sel_clip = ui.read().selected_clip;

    let track_state = {
        let p = s.project.read();
        (p.playlist.muted_tracks.clone(), p.playlist.solo_tracks.clone(), p.playlist.clone())
    };
    let markers: Vec<beatloom_core::model::Marker> = s.project.read().playlist.markers.clone();
    let master_fx = s.project.read().master_fx.clone();
    let (clips, all_clip_count, tracks, loop_region, pats) = {
        let p = s.project.read();
        let clips: Vec<(usize, Clip, String, u32)> = p
            .playlist
            .clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| p.pattern(c.pattern).map(|pt| (i, *c, pt.name.clone(), pt.bars())))
            .collect();
        (clips, p.playlist.clips.len(), p.playlist.tracks, p.playlist.loop_region, p.patterns.iter().map(|x| (x.id, x.name.clone())).collect::<Vec<_>>())
    };
    let sel = sel_clip.and_then(|i| clips.iter().find(|c| c.0 == i).cloned());
    let visible_clips: Vec<(usize, Clip, String, u32)> = clips.iter().filter(|(_, c, _, bars)| ((c.start_tick() + c.len_ticks(*bars)) as f64) >= win0 && (c.start_tick() as f64) <= win1).cloned().collect();
    let _ = all_clip_count;
    let (tick, playing) = *s.transport.read();
    let song_mode = ui.read().song_mode;
    let playhead = (playing && song_mode).then(|| vx(tick));
    let cur_name = pats.iter().find(|p| p.0 == cur_pat).map(|p| p.1.clone()).unwrap_or_default();
    let grid = beatloom_core::nav::grid_lines(&nv.view, bpm, vw);
    let labels = beatloom_core::nav::ruler_labels(&nv.view, bpm, vw);
    use beatloom_core::nav::GridLevel;
    let ruler_ticks: Vec<(u32, f64, u32)> = grid.iter().filter(|g| g.2 != GridLevel::Sub).map(|g| (g.0, g.1, if g.2 == GridLevel::Bar { 8 } else { 4 })).collect();
    let grid_cols: Vec<(u32, f64, &str)> = grid
        .iter()
        .map(|g| (g.0, g.1, match g.2 { GridLevel::Bar => "color-mix(in srgb, var(--bl-text-primary) 16%, transparent)", GridLevel::Beat => "color-mix(in srgb, var(--bl-text-primary) 7%, transparent)", GridLevel::Sub => "color-mix(in srgb, var(--bl-text-primary) 3.5%, transparent)" }))
        .collect();
    let zoom_rel = nv.view.zoom_x / beatloom_core::nav::ZOOM_DEFAULT_PLAYLIST;
    let lanes_h = tracks as f64 * TRACK_H;
    let bg = format!("background-image: repeating-linear-gradient(to bottom, color-mix(in srgb, var(--bl-bg-base) 35%, transparent) 0 1px, transparent 1px {TRACK_H}px); background-position: 0 {}px;", -y_off);
    let content = move || crate::commands::playlist_content(s);

    rsx! {
        div { class: "flex h-full flex-col outline-none",
            tabindex: 0,
            onkeydown: move |e: KeyboardEvent| {
                if e.modifiers().alt() && matches!(e.key(), Key::Character(ref c) if c.eq_ignore_ascii_case("p")) {
                    e.prevent_default();
                    let v = !picker();
                    picker.set(v);
                }
            },
            div { class: "flex items-center gap-3 whitespace-nowrap border-b bg-card/40 px-3 py-1 text-sm",
                span { class: "text-xs text-muted-foreground", "Painting:" }
                Badge { variant: BadgeVariant::Default, "{cur_name}" }
                div { class: "flex items-center gap-1",
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Zoom out (Ctrl+− / Ctrl+wheel / pinch)", onclick: move |_| { crate::commands::dispatch(s, crate::keys::Action::ZoomOut); }, "−" }
                    span { class: "w-12 text-center font-mono text-xs text-muted-foreground", title: "Zoom (Ctrl+0: reset)", "×{zoom_rel:.2}" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Zoom in (Ctrl+= / Ctrl+wheel / pinch)", onclick: move |_| { crate::commands::dispatch(s, crate::keys::Action::ZoomIn); }, "+" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Fit the whole project (Ctrl+1)", onclick: move |_| { crate::commands::dispatch(s, crate::keys::Action::ZoomFit); }, "Fit" }
                }
                Label { "Snap" }
                Select { class: "h-7 w-20", value: snap.to_string(),
                    options: SNAPS.iter().map(|(t, l)| (t.to_string(), l.to_string())).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(t) = v.parse() { ui.write().playlist_snap = t } }
                if let Some((idx, clip, name, _)) = sel.clone() {
                    div { class: "flex items-center gap-2 rounded-md border px-2 py-1",
                        span { class: "text-xs", {let (b, bt, st) = bar_beat(clip.start_tick() as f64); format!("{name} @ {b}:{bt}:{st:02}")} }
                        if selected_clips.len() > 1 { Badge { variant: BadgeVariant::Secondary, "{selected_clips.len()} clips" } }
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
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Delete the selected clips (Del)",
                            onclick: move |_| { crate::commands::dispatch(s, crate::keys::Action::Delete); }, "Delete" }
                    }
                }
                super::items::ItemToolbar {}
                div { class: "flex-1" }
                if let Some(r) = loop_region {
                    Badge { variant: BadgeVariant::Secondary, "Loop {r.start_bar + 1}–{r.end_bar}" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| s.edit(|p| p.playlist.loop_region = None), "Clear loop" }
                }
                Select {
                    class: "h-7 w-40",
                    title: "Create an automation clip for a parameter",
                    value: "",
                    options: auto_targets,
                    onchange: move |v: String| {
                        use beatloom_core::model::AutoTarget;
                        let id = |s: &str| s.split(':').nth(1).and_then(|x| x.parse().ok());
                        let target = match v.chars().next() {
                            Some('m') => Some(AutoTarget::MasterVolume),
                            Some('v') => id(&v).map(AutoTarget::Volume),
                            Some('p') => id(&v).map(AutoTarget::Pan),
                            Some('c') => id(&v).map(AutoTarget::Cutoff),
                            _ => None,
                        };
                        if let Some(t) = target {
                            s.edit(|p| {
                                let start = p.playlist.loop_region.map(|r| r.start_bar * TICKS_PER_BAR).unwrap_or(0);
                                let len = p.song_bars().max(4) * TICKS_PER_BAR;
                                let track = p.playlist.tracks;
                                p.add_automation_clip(t, track, start, len);
                            });
                        }
                    },
                }
                Button { variant: if picker() { ButtonVariant::Active } else { ButtonVariant::Ghost }, size: ButtonSize::Xs, title: "Picker panel: patterns, audio and automation clips (Alt+P)",
                    onclick: move |_| { let v = !picker(); picker.set(v) }, "Picker" }
                div { class: "flex items-center gap-1 rounded-md border px-2", style: "height: 24px;",
                    span { class: "text-xs text-muted-foreground", "Master" }
                    {super::fx::header_buttons(s, crate::state::FxTarget::Master, &master_fx)}
                }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a track",
                    onclick: move |_| s.edit(|p| p.playlist.tracks = (p.playlist.tracks + 1).min(64)), "+ Track" }
                span { class: "min-w-0 truncate text-xs text-muted-foreground",
                    title: "Ruler: click / drag = edit cursor (seeks while playing) · Ctrl+click = loop start · Shift+click = loop end · Alt+click = marker · ←/→ = cursor by snap, Ctrl+←/→ = by bar · S = split at the edit cursor · Click: place pattern · Drag: move · Shift/Ctrl+click: select · Right-drag: select · Right-click: delete · Wheel / Shift+wheel / Ctrl+wheel: scroll / time / zoom · Middle-drag: pan",
                    "Ruler: click = edit cursor · ←/→ move it · S split at cursor · Ctrl+wheel zoom" }
            }
            div { class: "flex min-h-0 flex-1",
            if picker() { PickerPanel {} }
            // Editor body: wheel, middle-drag pan. Everything below renders in viewport pixels.
            div { class: "relative flex min-w-0 flex-1 flex-col overflow-hidden",
                onwheel: move |e: WheelEvent| {
                    e.prevent_default();
                    let (dx, dy, mode) = crate::viewport::wheel_delta(&e);
                    let m = e.modifiers();
                    let (secs, h) = content();
                    nav.write().wheel(dx, dy, mode, m.ctrl() || m.meta(), m.shift(), e.client_coordinates().x, secs, h);
                },
                onmousedown: move |e: MouseEvent| {
                    if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) {
                        e.prevent_default();
                        let cc = e.client_coordinates();
                        nav.write().start_pan(cc.x, cc.y);
                    }
                },
                onmousemove: move |e: MouseEvent| {
                    if ruler_drag() {
                        let x = e.client_coordinates().x - nav.peek().origin.0;
                        place_cursor(x, false);
                        return;
                    }
                    if nav.peek().pan.is_some() {
                        let cc = e.client_coordinates();
                        let (secs, h) = content();
                        nav.write().pan_to(cc.x, cc.y, secs, h);
                    }
                },
                onmouseup: move |_| {
                    if ruler_drag() {
                        ruler_drag.set(false);
                        // A drag during playback seeks to where it ended.
                        let c = *s.cursor.peek();
                        s.set_cursor(c, true);
                    }
                    if nav.peek().pan.is_some() { nav.write().end_pan() }
                },
                onmouseleave: move |_| {
                    // A ruler drag that leaves the window keeps the last position.
                    ruler_drag.set(false);
                    if nav.peek().pan.is_some() { nav.write().end_pan() }
                },
                // Ruler: adaptive bar.beat labels, loop region, markers, edit cursor.
                div { class: "flex h-6 shrink-0 border-b bg-card",
                    div { class: "shrink-0 border-r bg-card px-1 text-[10px] leading-6 text-muted-foreground", style: "width: {HEADER_W}px;", title: "Position under the edit cursor (bar.beat)",
                        "▸ {beatloom_core::nav::bar_beat_label(cursor_tick)}" }
                    div {
                        class: "relative flex-1 overflow-hidden",
                        onmousedown: move |e: MouseEvent| {
                            if e.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) { return; }
                            let x = e.element_coordinates().x;
                            let bar = (tick_at(x) / TICKS_PER_BAR as f64).floor() as u32;
                            let m = e.modifiers();
                            if m.alt() {
                                // Alt+click: add a time marker on this bar.
                                s.edit(|p| { let n = p.playlist.markers.len() + 1; beatloom_core::model::add_marker(&mut p.playlist.markers, bar * TICKS_PER_BAR, &format!("Marker {n}")); });
                                return;
                            }
                            if m.ctrl() || m.meta() || m.shift() {
                                // Ctrl+click: loop start · Shift+click: loop end.
                                let shift = m.shift();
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
                                return;
                            }
                            // Click / drag: the edit cursor (seeks while playing).
                            place_cursor(x, true);
                            ruler_drag.set(true);
                        },
                        for (gt, gx, tick_h) in ruler_ticks.iter().copied() {
                            div { key: "rt-{gt}", class: "pointer-events-none absolute bottom-0 w-px",
                                style: "left: {gx}px; height: {tick_h}px; background: color-mix(in srgb, var(--bl-text-primary) 30%, transparent);" }
                        }
                        for (lt, lx, ltext) in labels.iter().cloned() {
                            div { key: "rl-{lt}", class: "pointer-events-none absolute top-0 pl-1 text-[10px] text-muted-foreground", style: "left: {lx}px", "{ltext}" }
                        }
                        if let Some(r) = loop_region {
                            {
                                let (l, w, _) = clamp_span(vx((r.start_bar * TICKS_PER_BAR) as f64), (r.end_bar - r.start_bar) as f64 * TICKS_PER_BAR as f64 * ppt, vw);
                                rsx! { div { class: "pointer-events-none absolute top-0 h-full bg-accent/30 border-x border-accent", style: "left: {l}px; width: {w}px" } }
                            }
                        }
                        for (mi, m) in markers.iter().enumerate() {
                            {
                                let t = m.tick;
                                let mx = vx(t as f64);
                                rsx! {
                                    if mx > -200.0 && mx < vw + 10.0 {
                                        span {
                                            key: "pm-{mi}",
                                            class: "absolute top-0 z-10 cursor-pointer whitespace-nowrap rounded-md border border-primary/60 bg-card px-1 text-[9px] text-primary",
                                            style: "left: {mx}px",
                                            title: "{m.name} — click: jump here · double-click: loop to the next marker · right-click: delete",
                                            onmousedown: move |e: MouseEvent| {
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                                e.stop_propagation();
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                    s.edit(|p| { beatloom_core::model::remove_marker_near(&mut p.playlist.markers, t, 0); });
                                                } else {
                                                    let mut a = s.audio;
                                                    a.write().send(beatloom_core::engine::Command::Seek(t as f64));
                                                }
                                            },
                                            ondoubleclick: move |e: MouseEvent| { e.stop_propagation(); s.edit(|p| { p.playlist.loop_from_marker(mi); }); },
                                            oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                            "{m.name}"
                                        }
                                    }
                                }
                            }
                        }
                        // Edit cursor: thin, light, with a handle; playhead: transport accent.
                        div { class: "pointer-events-none absolute top-0 h-full", style: "left: {cursor_x}px; width: 1px; background: color-mix(in srgb, var(--bl-text-primary) 85%, transparent);" }
                        div { class: "pointer-events-none absolute top-0", style: "left: {cursor_x - 5.0}px; width: 0; height: 0; border-left: 5px solid transparent; border-right: 5px solid transparent; border-top: 7px solid color-mix(in srgb, var(--bl-text-primary) 90%, transparent);" }
                        if let Some(x) = playhead {
                            div { class: "pointer-events-none absolute top-0 h-full bg-accent", style: "left: {x - 0.5}px; width: 2px;" }
                        }
                    }
                }
                div { class: "flex min-h-0 flex-1",
                    // Track headers (scroll vertically with the lanes).
                    div { class: "relative shrink-0 overflow-hidden border-r bg-card", style: "width: {HEADER_W}px;",
                        div { style: "transform: translateY({-y_off}px);",
                            for t in 0..tracks {
                                {
                                    let (muted, soloed) = (track_state.0.contains(&t), track_state.1.contains(&t));
                                    let tfx = track_state.2.fx.get(&t).cloned().unwrap_or_default();
                                    rsx! {
                                        div { key: "{t}", class: "flex items-center gap-1 px-2 text-xs text-muted-foreground border-b border-black/30", style: "height: {TRACK_H}px",
                                            span { class: "flex-1 truncate", "Track {t + 1}" }
                                            button { class: if muted { "bl-btn-active h-4 w-4 text-[9px] font-medium line-through" } else { "bl-btn-ghost h-4 w-4 text-[9px] font-medium" },
                                                title: if muted { "Unmute track" } else { "Mute track" }, onclick: move |_| s.edit(|p| p.playlist.toggle_track_mute(t)), "M" }
                                            button { class: if soloed { "bl-btn-active h-4 w-4 text-[9px] font-medium" } else { "bl-btn-ghost h-4 w-4 text-[9px] font-medium" },
                                                title: "Solo track", onclick: move |_| s.edit(|p| p.playlist.toggle_track_solo(t)), "S" }
                                            {super::fx::header_buttons(s, crate::state::FxTarget::Track(t), &tfx)}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Lanes (the canvas): viewport-sized; children are positioned in viewport px.
                    div {
                        class: "relative flex-1 overflow-hidden",
                        style: "{bg}",
                        onmounted: move |e: MountedEvent| { lanes_el.set(Some(e.data())); measure(); },
                        onresize: move |_| measure(),
                        oncontextmenu: move |e: MouseEvent| e.prevent_default(),
                        ondragover: move |e: DragEvent| e.prevent_default(),
                        ondrop: move |e: DragEvent| {
                            e.prevent_default();
                            let c = e.element_coordinates();
                            let q = if e.modifiers().alt() { 1 } else { snap };
                            let start = snap_tick(tick_at(c.x) as u32, q);
                            let track = (((c.y + y_off) / TRACK_H).floor().max(0.0) as u32).min(tracks.saturating_sub(1));
                            // Files dropped from the desktop (Browser drags use the pointer state machine).
                            let os_files = e.files();
                            spawn(async move {
                                let mut jobs: Vec<Result<crate::files::Imported, String>> = Vec::new();
                                for f in os_files {
                                    let path = f.path();
                                    if path.is_file() {
                                        jobs.push(crate::files::import_audio(s, path).await);
                                    } else {
                                        match f.read_bytes().await {
                                            Ok(b) => jobs.push(crate::files::import_bytes(s, f.name(), b.to_vec()).await),
                                            Err(err) => jobs.push(Err(format!("cannot read {}: {err}", f.name()))),
                                        }
                                    }
                                }
                                // Several files go one after another on the same track.
                                let mut at = { let bpm = s.project.peek().bpm; beatloom_core::items::ticks_to_flicks(start as f64, bpm) };
                                let mut new_ids = Vec::new();
                                for job in jobs {
                                    match job {
                                        Ok((rel, name, data)) => {
                                            let len = beatloom_core::items::frames_to_flicks(data.frames() as u64, data.sample_rate).max(1);
                                            let mut id = 0;
                                            s.edit(|p| id = p.drop_audio(&rel, &name, len, track, at));
                                            new_ids.push(id);
                                            at += len;
                                            s.notify(format!("Imported {name}"), false);
                                        }
                                        Err(err) => s.notify(err, true),
                                    }
                                }
                                if !new_ids.is_empty() { ui.write().selected_items = new_ids; }
                            });
                        },
                        onmousedown: move |e: MouseEvent| {
                            let c = e.element_coordinates();
                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                // Right-drag on empty space: rubber-band selection (REAPER marquee).
                                let (x, y) = (c.x + x_off, c.y + y_off);
                                band.set(Some((x, y, x, y)));
                                return;
                            }
                            if e.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) { return; }
                            let track = ((c.y + y_off) / TRACK_H).floor().max(0.0) as u32;
                            {
                                let mut u = ui.write();
                                u.selected_items.clear();
                                u.selected_clips.clear();
                            }
                            if track >= tracks { return; }
                            let q = if e.modifiers().alt() { 1 } else { snap };
                            let tick = snap_tick(tick_at(c.x) as u32, q);
                            let pat = s.current_pattern();
                            let mut idx = 0;
                            let mut clip = Clip { pattern: pat, track, start_bar: 0, offset: 0, repeat: 1, ..Clip::default() };
                            clip.set_start_tick(tick);
                            s.edit(|p| { p.playlist.clips.push(clip); idx = p.playlist.clips.len() - 1; });
                            ui.write().selected_clip = Some(idx);
                        },
                        onmousemove: move |e: MouseEvent| {
                            if let Some(d) = autodrag() {
                                let cc = e.client_coordinates();
                                let q = if e.modifiers().alt() { 1 } else { snap };
                                let near = |v: f64| snap_tick(v.max(0.0) as u32 + q / 2, q);
                                match d {
                                    AutoDrag::Move { idx, x0, y0, start0, track0 } => {
                                        let ns = near(start0 as f64 + (cc.x - x0) / ppt);
                                        let nt = (track0 as i64 + ((cc.y - y0) / TRACK_H).round() as i64).clamp(0, tracks as i64 - 1) as u32;
                                        s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(idx) { a.start = ns; a.track = nt; });
                                    }
                                    AutoDrag::Resize { idx, x0, len0 } => {
                                        let nl = near(len0 as f64 + (cc.x - x0) / ppt).max(1);
                                        s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(idx) { a.length = nl; });
                                    }
                                    AutoDrag::Point { idx, pi, ox, oy, h } => {
                                        let t = snap_tick(((cc.x - ox) / ppt).max(0.0) as u32, if e.modifiers().alt() { 1 } else { snap.min(24) });
                                        let v = (1.0 - (cc.y - oy) / h).clamp(0.0, 1.0) as f32;
                                        s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(idx) {
                                            let lo = if pi > 0 { a.points[pi - 1].tick } else { 0 };
                                            let hi = a.points.get(pi + 1).map_or(a.length, |n| n.tick);
                                            if let Some(pt) = a.points.get_mut(pi) { pt.tick = t.clamp(lo, hi); pt.value = v; }
                                        });
                                    }
                                }
                                return;
                            }
                            if let Some(mut d) = idrag() {
                                let cc = e.client_coordinates();
                                d.x = cc.x;
                                d.y = cc.y;
                                d.alt = e.modifiers().alt();
                                d.shift = e.modifiers().shift();
                                idrag.set(Some(d));
                                return;
                            }
                            if let Some((x0, y0, _, _)) = band() {
                                // Band follows the pointer in absolute lane px (client delta from the lanes' origin).
                                let cc = e.client_coordinates();
                                let o = nav.peek().origin;
                                band.set(Some((x0, y0, cc.x - o.0 + x_off, cc.y - o.1 + y_off)));
                                return;
                            }
                            let Some(d) = drag() else { return };
                            let cc = e.client_coordinates();
                            let q = if e.modifiers().alt() { 1 } else { snap };
                            let dt = (cc.x - d.x0) / ppt;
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
                        onmouseup: move |_| {
                            drag.set(None);
                            autodrag.set(None);
                            if let Some(d) = idrag.take() {
                                if d.moved() {
                                    let sel = ui.peek().selected_items.clone();
                                    s.edit(|p| super::items::apply_drag(p, &d, &sel, item_ctx));
                                    // Trims to nothing delete the item: drop it from the selection.
                                    let live = super::items::live_selection(s);
                                    ui.write().selected_items = live;
                                }
                            }
                            if let Some((x0, y0, x1, y1)) = band.take() {
                                let (l, r) = (x0.min(x1), x0.max(x1));
                                let (t, b) = (y0.min(y1), y0.max(y1));
                                let p = s.project.peek();
                                let in_band = |x: f64, w: f64, track: u32| { let y = track as f64 * TRACK_H; x < r && x + w > l && y < b && y + TRACK_H > t };
                                let items: Vec<beatloom_core::ItemId> = p.playlist.items.iter().filter(|it| {
                                    in_band(beatloom_core::items::flicks_to_ticks(it.start_time, p.bpm) * ppt, beatloom_core::items::flicks_to_ticks(it.length, p.bpm) * ppt, it.track)
                                }).map(|it| it.id).collect();
                                let clips: Vec<usize> = p.playlist.clips.iter().enumerate().filter(|(_, c)| {
                                    let bars = p.pattern(c.pattern).map(|x| x.bars()).unwrap_or(1);
                                    in_band(c.start_tick() as f64 * ppt, c.len_ticks(bars) as f64 * ppt, c.track)
                                }).map(|(i, _)| i).collect();
                                drop(p);
                                let mut u = ui.write();
                                u.selected_clip = clips.first().copied();
                                u.selected_clips = clips;
                                u.selected_items = items;
                            }
                        },
                        onmouseleave: move |_| { drag.set(None); autodrag.set(None); idrag.set(None); band.set(None); },
                        // Adaptive grid: bar lines brighter than beats and subdivisions (≤ ~50 lines).
                        for (gt, gx, gcol) in grid_cols.iter().copied() {
                            div { key: "g-{gt}", class: "pointer-events-none absolute top-0 h-full w-px",
                                style: "left: {gx}px; background: {gcol};" }
                        }
                        if lanes_h - y_off < vh {
                            // Below the last lane.
                            div { class: "pointer-events-none absolute left-0 w-full", style: "top: {lanes_h - y_off}px; bottom: 0; background: color-mix(in srgb, var(--bl-bg-base) 25%, transparent);" }
                        }
                        if dnd_active {
                            // Browser drag in progress: this overlay owns the pointer over the lanes
                            // (and the "new track" row below them) so hit-testing uses one coordinate space.
                            div { class: "absolute inset-0 z-40", style: "cursor: copy;",
                                onmousemove: move |e: MouseEvent| {
                                    let c = e.element_coordinates();
                                    let g = crate::dnd::LaneGeom { px_per_tick: ppt, track_h: TRACK_H, tracks, max_tracks: 64, snap };
                                    let t = crate::dnd::hit_test(c.x + x_off, c.y + y_off, &g, e.modifiers().alt());
                                    let mut d = s.dnd;
                                    if d.peek().target != t { d.write().hover(t); }
                                },
                                onmouseleave: move |_| { let mut d = s.dnd; if d.peek().target.is_some() { d.write().hover(None); } },
                                onmouseup: move |_| {
                                    let mut d = s.dnd;
                                    let dropped = d.write().release_on_lanes();
                                    if let Some((path, t)) = dropped {
                                        crate::files::drop_on_timeline(s, path, t.track, t.tick);
                                    }
                                },
                                if tracks < 64 {
                                    div { class: "pointer-events-none absolute left-0 flex items-center px-2 text-xs text-muted-foreground",
                                        style: "top: {lanes_h - y_off}px; height: {TRACK_H}px; width: 100%; border: 1px dashed var(--bl-border);",
                                        "+ Drop here for a new track" }
                                }
                                if let Some(t) = dnd_target {
                                    div { class: "pointer-events-none absolute left-0",
                                        style: "top: {t.track as f64 * TRACK_H - y_off}px; height: {TRACK_H}px; width: 100%; background: {lane_tint};" }
                                    div { class: "pointer-events-none absolute",
                                        style: "top: {t.track as f64 * TRACK_H - y_off}px; height: {TRACK_H}px; left: {vx(t.tick as f64) - 1.0}px; width: 2px; background: {line_color};" }
                                }
                            }
                        }
                        for (idx, clip, name, bars) in visible_clips.clone() {
                            {
                                let len = clip.len_ticks(bars);
                                let (left, w, inner) = clamp_span(vx(clip.start_tick() as f64), len as f64 * ppt, vw);
                                let top = clip.track as f64 * TRACK_H - y_off;
                                let h = s.project.read().pattern(clip.pattern).map(|p| p.clip_hue()).unwrap_or(0);
                                let is_sel = sel_clip == Some(idx) || selected_clips.contains(&idx);
                                let dim = if track_state.2.track_audible(clip.track) { "" } else { " opacity: 0.35;" };
                                // Pattern boundaries inside the clip (the pattern loops; slip shifts them), visible ones only.
                                let plen = bars * TICKS_PER_BAR;
                                let first = plen - clip.slip % plen;
                                let repeat_marks: Vec<f64> = (0..).map(|k| first + k * plen).take_while(|x| *x < len).filter(|x| *x > 0).map(|r| inner + r as f64 * ppt).skip_while(|x| *x < -2.0).take_while(|x| *x < w + 2.0).take(60).collect();
                                let show_left = inner > -2.0;
                                let show_right = inner + len as f64 * ppt < w + 2.0;
                                rsx! {
                                    div {
                                        key: "{idx}",
                                        class: if is_sel { "absolute overflow-hidden rounded-md border-2 border-primary text-[11px] text-foreground" } else { "absolute overflow-hidden rounded-md border border-black/40 text-[11px] text-foreground" },
                                        style: "left: {left}px; top: {top + 2.0}px; width: {(w - 1.0).max(1.0)}px; height: {TRACK_H - 4.0}px; background: color-mix(in oklch, var(--bl-bg-hover) 70%, oklch(0.7 0.12 {h}));{dim}",
                                        title: "{name} × {clip.repeat}",
                                        onmousedown: move |e: MouseEvent| {
                                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                            e.stop_propagation();
                                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                s.edit_step("Delete clip", |p| { p.remove_clip(idx); });
                                                let mut u = ui.write();
                                                u.selected_clip = None;
                                                u.selected_clips.clear();
                                                return;
                                            }
                                            let m = e.modifiers();
                                            let toggle = m.shift() || m.ctrl() || m.meta();
                                            {
                                                let mut u = ui.write();
                                                let cur: Vec<usize> = u.selected_clips.iter().copied().chain(u.selected_clip).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                                                let next = crate::viewport::click_select(&cur, idx, m.shift(), m.ctrl() || m.meta());
                                                u.selected_clip = if next.contains(&idx) { Some(idx) } else { next.first().copied() };
                                                u.selected_clips = next;
                                                u.pattern = clip.pattern;
                                                if !toggle && !u.selected_clips.contains(&idx) { u.selected_clips = vec![idx]; }
                                            }
                                            if toggle { return; }
                                            let cc = e.client_coordinates();
                                            drag.set(Some(ClipDrag { idx, x0: cc.x, y0: cc.y, tick0: clip.start_tick(), track0: clip.track, mode: EdgeDrag::Move }));
                                        },
                                        ondoubleclick: move |_| { let mut u = ui.write(); u.pattern = clip.pattern; u.view = View::PianoRoll; },
                                        oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                        span { class: "pointer-events-none px-1 font-medium", style: "position: relative; left: {(-inner).max(0.0).min((w - 40.0).max(0.0))}px;", "{name}" }
                                        for (k, r) in repeat_marks.iter().enumerate() {
                                            div { key: "{k}", class: "pointer-events-none absolute top-0 h-full w-px bg-black/40", style: "left: {r}px" }
                                        }
                                        // Edge handles: left = slip-edit, right = resize.
                                        if show_left {
                                            div { class: "absolute top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50", style: "left: {inner.max(0.0)}px;",
                                                title: "Drag: slip-edit the start (content stays in place)",
                                                onmousedown: move |e: MouseEvent| {
                                                    if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                                    e.stop_propagation();
                                                    ui.write().selected_clip = Some(idx);
                                                    let cc = e.client_coordinates();
                                                    drag.set(Some(ClipDrag { idx, x0: cc.x, y0: cc.y, tick0: clip.start_tick(), track0: clip.track, mode: EdgeDrag::Left { slip0: clip.slip, len0: len } }));
                                                },
                                            }
                                        }
                                        if show_right {
                                            div { class: "absolute right-0 top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50",
                                                title: "Drag: resize the clip (the pattern loops inside it)",
                                                onmousedown: move |e: MouseEvent| {
                                                    if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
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
                        }
                        for (it, iname, missing, pk, is_sel) in item_views.clone() {
                            {super::items::item_block(it, iname, missing, pk, is_sel, track_state.2.track_audible(it.track), item_ctx, bpm, idrag)}
                        }
                        if let Some((x0, y0, x1, y1)) = band() {
                            div { class: "pointer-events-none absolute z-20 border border-accent",
                                style: "background: color-mix(in srgb, var(--bl-accent) 15%, transparent); left: {x0.min(x1) - x_off}px; top: {y0.min(y1) - y_off}px; width: {(x1 - x0).abs()}px; height: {(y1 - y0).abs()}px;" }
                        }
                        div { class: "pointer-events-none absolute top-0 z-10 h-full", style: "left: {cursor_x}px; width: 1px; background: color-mix(in srgb, var(--bl-text-primary) 70%, transparent);", title: "Edit cursor" }
                        for (ai, a, alabel) in autos.clone() {
                            {
                                let full_w = (a.length as f64 * ppt).max(6.0);
                                let (left, w, inner) = clamp_span(vx(a.start as f64), full_w, vw);
                                let curve: String = a.points.iter().map(|p| format!("{:.1},{:.1}", inner + p.tick as f64 * ppt, (1.0 - p.value as f64) * AUTO_BODY_H)).collect::<Vec<_>>().join(" ");
                                let dots: Vec<(f64, f64)> = a.points.iter().map(|p| (inner + p.tick as f64 * ppt, (1.0 - p.value as f64) * AUTO_BODY_H)).filter(|(x, _)| *x > -10.0 && *x < w + 10.0).collect();
                                let dim = if track_state.2.track_audible(a.track) { "" } else { " opacity: 0.35;" };
                                let pts = a.points.clone();
                                let show_right = inner + full_w < w + 2.0;
                                rsx! {
                                    div {
                                        key: "auto-{ai}",
                                        class: "absolute overflow-hidden rounded-md border border-black/50 bg-violet-500/30 text-[10px] text-foreground",
                                        style: "left: {left}px; top: {a.track as f64 * TRACK_H - y_off + 2.0}px; width: {(w - 1.0).max(1.0)}px; height: {TRACK_H - 4.0}px;{dim}",
                                        oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                        // Header strip: move the clip.
                                        div { class: "h-2.5 cursor-move truncate bg-violet-500/50 px-1 leading-[10px]",
                                            title: "Automation: {alabel} — drag here to move; click below to add or drag points; right-click a point to delete it",
                                            onmousedown: move |e: MouseEvent| {
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                                e.stop_propagation();
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                    s.edit(|p| { if ai < p.playlist.automation.len() { p.playlist.automation.remove(ai); } });
                                                    return;
                                                }
                                                let cc = e.client_coordinates();
                                                autodrag.set(Some(AutoDrag::Move { idx: ai, x0: cc.x, y0: cc.y, start0: a.start, track0: a.track }));
                                            },
                                            "{alabel}"
                                        }
                                        // Curve area: add / drag / delete points.
                                        div { class: "relative cursor-crosshair", style: "height: {AUTO_BODY_H}px;",
                                            onmousedown: move |e: MouseEvent| {
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                                e.stop_propagation();
                                                let ec = e.element_coordinates();
                                                let cc = e.client_coordinates();
                                                // Clip-local x (the element may be clamped at the viewport edge).
                                                let lx = ec.x - inner;
                                                let (ox, oy) = (cc.x - lx, cc.y - ec.y);
                                                let nearest = pts.iter().enumerate().map(|(i, p)| {
                                                    let (px, py) = (p.tick as f64 * ppt, (1.0 - p.value as f64) * AUTO_BODY_H);
                                                    (i, ((px - lx).powi(2) + (py - ec.y).powi(2)).sqrt())
                                                }).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, d)| *d < 8.0).map(|(i, _)| i);
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                                    match nearest {
                                                        Some(i) if pts.len() > 1 => s.edit(|p| { if let Some(a) = p.playlist.automation.get_mut(ai) { a.points.remove(i); } }),
                                                        _ => s.edit(|p| { if ai < p.playlist.automation.len() { p.playlist.automation.remove(ai); } }),
                                                    }
                                                    return;
                                                }
                                                let pi = match nearest {
                                                    Some(i) => i,
                                                    None => {
                                                        let t = snap_tick((lx / ppt).max(0.0) as u32, snap.min(24)).min(a.length);
                                                        let v = (1.0 - ec.y / AUTO_BODY_H).clamp(0.0, 1.0) as f32;
                                                        let i = pts.iter().position(|p| p.tick > t).unwrap_or(pts.len());
                                                        s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(ai) { a.points.insert(i, beatloom_core::model::AutoPoint { tick: t, value: v }); });
                                                        i
                                                    }
                                                };
                                                autodrag.set(Some(AutoDrag::Point { idx: ai, pi, ox, oy, h: AUTO_BODY_H }));
                                            },
                                            svg { class: "pointer-events-none absolute inset-0", width: "{w}", height: "{AUTO_BODY_H}",
                                                polyline { points: "{curve}", fill: "none", stroke: "var(--bl-accent)", stroke_width: "1.5" }
                                                for (k, (x, y)) in dots.iter().enumerate() {
                                                    circle { key: "{k}", cx: "{x}", cy: "{y}", r: "2.5", fill: "white" }
                                                }
                                            }
                                        }
                                        if show_right {
                                            div { class: "absolute right-0 top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50",
                                                onmousedown: move |e: MouseEvent| {
                                                    if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) { return; }
                                                    e.stop_propagation();
                                                    autodrag.set(Some(AutoDrag::Resize { idx: ai, x0: e.client_coordinates().x, len0: a.length }));
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(x) = playhead {
                            div { class: "pointer-events-none absolute top-0 z-10 h-full bg-accent", style: "left: {x - 0.5}px; width: 2px;" }
                        }
                    }
                }
            }
            }
        }
    }
}

/// FL "Picker Panel": every pattern, audio source and automation clip, with rename,
/// recolor and "unused" handling. Click a pattern to paint with it.
#[component]
fn PickerPanel() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let (pats, unused, audio, autos) = {
        let p = s.project.read();
        let pats: Vec<(u32, String, u32)> = p.patterns.iter().map(|x| (x.id, x.name.clone(), x.clip_hue())).collect();
        let audio: Vec<String> = p
            .assets
            .iter()
            .map(|a| {
                let n = p.playlist.items.iter().filter(|i| i.source_id == a.id).count();
                format!("{}{} · {n} item{}", a.name, if a.missing { " (missing)" } else { "" }, if n == 1 { "" } else { "s" })
            })
            .collect();
        let autos: Vec<String> = p
            .playlist
            .automation
            .iter()
            .map(|a| format!("{}{}", a.target.channel().and_then(|c| p.channel(c)).map(|c| format!("{} · ", c.name)).unwrap_or_default(), a.target.param_label()))
            .collect();
        (pats, p.unused_patterns(), audio, autos)
    };
    let cur = s.current_pattern();
    rsx! {
        aside { class: "w-52 shrink-0 overflow-y-auto border-r bg-card p-3 text-xs",
            div { class: "flex items-center justify-between pb-1",
                Label { "Patterns" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, disabled: unused.is_empty(), title: "Delete every pattern that no clip uses",
                    onclick: move |_| s.edit(|p| { for id in p.unused_patterns() { if p.patterns.len() > 1 { p.remove_pattern(id) } } }), "Delete unused" }
            }
            for (id, name, h) in pats {
                div { key: "{id}", class: if id == cur { "flex items-center gap-1 rounded bg-primary/20 px-1 py-1" } else { "flex items-center gap-1 rounded px-1 py-1 hover:bg-secondary" },
                    button { class: "h-3.5 w-3.5 shrink-0 rounded-sm border border-black/40", style: "background: color-mix(in oklch, var(--bl-bg-hover) 70%, oklch(0.7 0.12 {h}));", title: "Recolor",
                        onclick: move |_| s.edit(|p| if let Some(pt) = p.pattern_mut(id) { pt.color = Some(((h + 40) % 360) as u16) }) }
                    input { class: "min-w-0 flex-1 bg-transparent outline-none", value: "{name}",
                        onfocus: move |_| { ui.write().pattern = id; },
                        onchange: move |e: FormEvent| { let v = e.value().trim().to_string(); if !v.is_empty() { s.edit(|p| if let Some(pt) = p.pattern_mut(id) { pt.name = v }) } } }
                    if unused.contains(&id) { Badge { variant: BadgeVariant::Outline, "unused" } }
                }
            }
            if !audio.is_empty() {
                div { class: "pt-3 pb-1", Label { "Audio sources" } }
                for a in audio { div { key: "{a}", class: "truncate px-1 py-1", "♪ {a}" } }
            }
            if !autos.is_empty() {
                div { class: "pt-3 pb-1", Label { "Automation clips" } }
                for (i, a) in autos.into_iter().enumerate() { div { key: "{i}", class: "truncate px-1 py-1", "∿ {a}" } }
            }
        }
    }
}
