//! Playlist: pattern clips on tracks along a bar timeline, loop region, song mode.

use beatloom_core::model::{Clip, LoopRegion};
use beatloom_core::time::{bar_beat, snap_tick, PPQ, TICKS_PER_16TH, TICKS_PER_BAR};
use dioxus::html::HasFileData;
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


#[component]
pub fn Playlist() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut zoom = use_signal(|| 1.0f64);
    let bar_w = 44.0 * zoom();
    let px_per_tick = bar_w / TICKS_PER_BAR as f64;
    let snap = ui.read().playlist_snap;
    let mut drag = use_signal(|| None::<ClipDrag>);
    let mut picker = use_signal(|| false);
    let mut idrag = use_signal(|| None::<super::items::ItemDrag>);
    // Rubber band: (client offset x, y of the track area, start x, y, current x, y) in track-area px.
    let mut band = use_signal(|| None::<(f64, f64, f64, f64, f64, f64)>);
    // Horizontal scroll position and viewport width (px), for drawing only visible items.
    let mut view = use_signal(|| (0.0f64, 2400.0f64));
    let mut autodrag = use_signal(|| None::<AutoDrag>);
    let autos: Vec<(usize, beatloom_core::model::AutomationClip, String)> = {
        let p = s.project.read();
        p.playlist
            .automation
            .iter()
            .enumerate()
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
    let lane_tint = if dnd_ok { "rgba(56,189,248,0.14)" } else { "rgba(239,68,68,0.10)" };
    let line_color = if dnd_ok { "oklch(0.72 0.12 195)" } else { "oklch(0.63 0.21 25)" };
    let bpm = s.project.read().bpm;
    let item_ctx = super::items::DragCtx { px_per_tick, snap, track_h: TRACK_H };
    let selected_items = ui.read().selected_items.clone();
    let cursor_tick = ui.read().cursor;
    // Items to draw: inside the visible range (plus a margin), with the drag preview applied.
    let item_views: Vec<ItemView> = {
        let p = s.project.read();
        let (sl, vw) = view();
        let t0 = ((sl - 96.0 - 400.0) / px_per_tick).max(0.0);
        let t1 = (sl + vw + 400.0) / px_per_tick;
        let (f0, f1) = (beatloom_core::items::ticks_to_flicks(t0, p.bpm), beatloom_core::items::ticks_to_flicks(t1, p.bpm));
        let moved: std::collections::HashMap<beatloom_core::ItemId, beatloom_core::AudioItem> =
            idrag().map(|d| super::items::preview(&p, &d, &selected_items, item_ctx)).unwrap_or_default().into_iter().map(|i| (i.id, i)).collect();
        let sel_set = beatloom_core::items::id_set(&selected_items);
        let peaks = s.peaks.read();
        p.playlist
            .items
            .iter()
            .map(|it| moved.get(&it.id).copied().unwrap_or(*it))
            .filter(|it| it.end_time() >= f0 && it.start_time <= f1)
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
        div { class: "flex h-full flex-col outline-none",
            tabindex: 0,
            onkeydown: move |e: KeyboardEvent| {
                if super::items::handle_key(s, &e) {
                    e.prevent_default();
                    e.stop_propagation();
                    return;
                }
                if e.modifiers().alt() && matches!(e.key(), Key::Character(ref c) if c.eq_ignore_ascii_case("p")) {
                    e.prevent_default();
                    let v = !picker();
                    picker.set(v);
                }
            },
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
                            onclick: move |_| { s.edit(|p| { p.remove_clip(idx); }); ui.write().selected_clip = None; }, "Delete" }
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
                Button { variant: if picker() { ButtonVariant::Secondary } else { ButtonVariant::Ghost }, size: ButtonSize::Xs, title: "Picker panel: patterns, audio and automation clips (Alt+P)",
                    onclick: move |_| { let v = !picker(); picker.set(v) }, "Picker" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Add a track",
                    onclick: move |_| s.edit(|p| p.playlist.tracks = (p.playlist.tracks + 1).min(64)), "+ Track" }
                span { class: "min-w-0 truncate text-xs text-muted-foreground", title: "Click: place · Drag: move · Right-click: delete · Right-drag: select items · Double-click: edit · Ruler: click = loop start, Shift+click = loop end, Ctrl+click = edit cursor · Items: S split, G split at grid, Ctrl+D duplicate, Del delete", "Click: place · Right-drag: select items · Ruler: Ctrl+click = edit cursor · S split · Ctrl+D duplicate" }
            }
            div { class: "flex min-h-0 flex-1",
            if picker() { PickerPanel {} }
            div { class: "relative flex-1 overflow-auto",
                tabindex: 0,
                onscroll: move |e: ScrollEvent| {
                    let v = (e.scroll_left(), e.client_width() as f64);
                    if (v.0 - view.peek().0).abs() > 50.0 || v.1 != view.peek().1 { view.set(v); }
                },
                div { style: "width: {width + 96.0}px;",
                    // Ruler
                    div { class: "sticky top-0 z-20 flex h-6 border-b bg-card",
                        div { class: "sticky left-0 z-30 w-24 shrink-0 border-r bg-card" }
                        div {
                            class: "relative",
                            style: "width: {width}px",
                            onmousedown: move |e: MouseEvent| {
                                if e.modifiers().ctrl() || e.modifiers().meta() {
                                    // Ctrl+click: edit cursor (recording start, split, paste) + playhead.
                                    let q = if e.modifiers().alt() { 1 } else { snap };
                                    let t = snap_tick((e.element_coordinates().x / px_per_tick).max(0.0) as u32 + q / 2, q);
                                    ui.write().cursor = t;
                                    let mut a = s.audio;
                                    a.write().send(beatloom_core::engine::Command::Seek(t as f64));
                                    return;
                                }
                                let bar = (e.element_coordinates().x / bar_w).floor().max(0.0) as u32;
                                if e.modifiers().alt() {
                                    // Alt+click: add a time marker on this bar.
                                    s.edit(|p| { let n = p.playlist.markers.len() + 1; beatloom_core::model::add_marker(&mut p.playlist.markers, bar * TICKS_PER_BAR, &format!("Marker {n}")); });
                                    return;
                                }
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
                            for (mi, m) in markers.iter().enumerate() {
                                {
                                    let t = m.tick;
                                    rsx! {
                                        span {
                                            key: "pm-{mi}",
                                            class: "absolute top-0 z-10 cursor-pointer whitespace-nowrap rounded-sm bg-accent/80 px-1 text-[9px] text-black",
                                            style: "left: {t as f64 * px_per_tick}px",
                                            title: "{m.name} — click: jump here · double-click: loop to the next marker · right-click: delete",
                                            onmousedown: move |e: MouseEvent| {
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
                            div { class: "pointer-events-none absolute top-0 h-full bg-destructive", style: "width: 2px; left: {cursor_tick as f64 * px_per_tick}px", title: "Edit cursor" }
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
                            // Drop a browser sample on a track → audio clip, as long as the sample at this tempo.
                            ondragover: move |e: DragEvent| e.prevent_default(),
                            ondrop: move |e: DragEvent| {
                                e.prevent_default();
                                let c = e.element_coordinates();
                                let q = if e.modifiers().alt() { 1 } else { snap };
                                let start = snap_tick((c.x / px_per_tick).max(0.0) as u32, q);
                                let track = ((c.y / TRACK_H).floor().max(0.0) as u32).min(tracks.saturating_sub(1));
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
                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                    // Right-drag on empty space: rubber-band item selection (REAPER marquee).
                                    let (ec, cc) = (e.element_coordinates(), e.client_coordinates());
                                    band.set(Some((cc.x - ec.x, cc.y - ec.y, ec.x, ec.y, ec.x, ec.y)));
                                    return;
                                }
                                if e.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) { return; }
                                ui.write().selected_items.clear();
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
                                if let Some(d) = autodrag() {
                                    let cc = e.client_coordinates();
                                    let q = if e.modifiers().alt() { 1 } else { snap };
                                    let near = |v: f64| snap_tick(v.max(0.0) as u32 + q / 2, q);
                                    match d {
                                        AutoDrag::Move { idx, x0, y0, start0, track0 } => {
                                            let ns = near(start0 as f64 + (cc.x - x0) / px_per_tick);
                                            let nt = (track0 as i64 + ((cc.y - y0) / TRACK_H).round() as i64).clamp(0, tracks as i64 - 1) as u32;
                                            s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(idx) { a.start = ns; a.track = nt; });
                                        }
                                        AutoDrag::Resize { idx, x0, len0 } => {
                                            let nl = near(len0 as f64 + (cc.x - x0) / px_per_tick).max(1);
                                            s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(idx) { a.length = nl; });
                                        }
                                        AutoDrag::Point { idx, pi, ox, oy, h } => {
                                            let t = snap_tick(((cc.x - ox) / px_per_tick).max(0.0) as u32, if e.modifiers().alt() { 1 } else { snap.min(24) });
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
                                if let Some((ox, oy, x0, y0, _, _)) = band() {
                                    let cc = e.client_coordinates();
                                    band.set(Some((ox, oy, x0, y0, cc.x - ox, cc.y - oy)));
                                    return;
                                }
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
                                if let Some((_, _, x0, y0, x1, y1)) = band.take() {
                                    let (l, r) = (x0.min(x1), x0.max(x1));
                                    let (t, b) = (y0.min(y1), y0.max(y1));
                                    let (bpm, sel): (f64, Vec<beatloom_core::ItemId>) = {
                                        let p = s.project.peek();
                                        let sel = p.playlist.items.iter().filter(|it| {
                                            let x = beatloom_core::items::flicks_to_ticks(it.start_time, p.bpm) * px_per_tick;
                                            let w = beatloom_core::items::flicks_to_ticks(it.length, p.bpm) * px_per_tick;
                                            let y = it.track as f64 * TRACK_H;
                                            x < r && x + w > l && y < b && y + TRACK_H > t
                                        }).map(|it| it.id).collect();
                                        (p.bpm, sel)
                                    };
                                    let _ = bpm;
                                    ui.write().selected_items = sel;
                                }
                            },
                            onmouseleave: move |_| { drag.set(None); autodrag.set(None); idrag.set(None); band.set(None); },
                            if dnd_active {
                                // Browser drag in progress: this overlay owns the pointer over the lanes
                                // (and the "new track" row below them) so hit-testing uses one coordinate space.
                                div { class: "absolute left-0 top-0 z-40", style: "width: {width}px; height: {(tracks + 1) as f64 * TRACK_H}px; cursor: copy;",
                                    onmousemove: move |e: MouseEvent| {
                                        let c = e.element_coordinates();
                                        let g = crate::dnd::LaneGeom { px_per_tick, track_h: TRACK_H, tracks, max_tracks: 64, snap };
                                        let t = crate::dnd::hit_test(c.x, c.y, &g, e.modifiers().alt());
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
                                            style: "top: {tracks as f64 * TRACK_H}px; height: {TRACK_H}px; width: 100%; border: 1px dashed oklch(0.31 0.014 265);",
                                            "+ Drop here for a new track" }
                                    }
                                    if let Some(t) = dnd_target {
                                        div { class: "pointer-events-none absolute left-0",
                                            style: "top: {t.track as f64 * TRACK_H}px; height: {TRACK_H}px; width: 100%; background: {lane_tint};" }
                                        div { class: "pointer-events-none absolute",
                                            style: "top: {t.track as f64 * TRACK_H}px; height: {TRACK_H}px; left: {t.tick as f64 * px_per_tick - 1.0}px; width: 2px; background: {line_color};" }
                                    }
                                }
                            }
                            for (idx, clip, name, bars) in clips.clone() {
                                {
                                    let left = clip.start_tick() as f64 * px_per_tick;
                                    let len = clip.len_ticks(bars);
                                    let w = len as f64 * px_per_tick;
                                    let top = clip.track as f64 * TRACK_H;
                                    let h = s.project.read().pattern(clip.pattern).map(|p| p.clip_hue()).unwrap_or(0);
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
                                                // Right-click or Shift-click removes the clip (README / research.md).
                                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) || e.modifiers().shift() {
                                                    s.edit(|p| { p.remove_clip(idx); });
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
                            for (it, iname, missing, pk, is_sel) in item_views.clone() {
                                {super::items::item_block(it, iname, missing, pk, is_sel, track_state.2.track_audible(it.track), item_ctx, bpm, idrag)}
                            }
                            if let Some((_, _, x0, y0, x1, y1)) = band() {
                                div { class: "pointer-events-none absolute z-20 border border-accent",
                                    style: "background: rgba(56,189,248,0.15); left: {x0.min(x1)}px; top: {y0.min(y1)}px; width: {(x1 - x0).abs()}px; height: {(y1 - y0).abs()}px;" }
                            }
                            div { class: "pointer-events-none absolute top-0 z-10 h-full w-px bg-destructive", style: "left: {cursor_tick as f64 * px_per_tick}px" }
                            for (ai, a, alabel) in autos.clone() {
                                {
                                    let w = (a.length as f64 * px_per_tick).max(6.0);
                                    let curve: String = a.points.iter().map(|p| format!("{:.1},{:.1}", p.tick as f64 * px_per_tick, (1.0 - p.value as f64) * AUTO_BODY_H)).collect::<Vec<_>>().join(" ");
                                    let dots: Vec<(f64, f64)> = a.points.iter().map(|p| (p.tick as f64 * px_per_tick, (1.0 - p.value as f64) * AUTO_BODY_H)).collect();
                                    let dim = if track_state.2.track_audible(a.track) { "" } else { " opacity: 0.35;" };
                                    let pts = a.points.clone();
                                    rsx! {
                                        div {
                                            key: "auto-{ai}",
                                            class: "absolute overflow-hidden rounded-md border border-black/50 bg-violet-500/30 text-[10px] text-foreground",
                                            style: "left: {a.start as f64 * px_per_tick}px; top: {a.track as f64 * TRACK_H + 2.0}px; width: {w - 1.0}px; height: {TRACK_H - 4.0}px;{dim}",
                                            oncontextmenu: move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); },
                                            // Header strip: move the clip.
                                            div { class: "h-2.5 cursor-move truncate bg-violet-500/50 px-1 leading-[10px]",
                                                title: "Automation: {alabel} — drag here to move; click below to add or drag points; right-click a point to delete it",
                                                onmousedown: move |e: MouseEvent| {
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
                                                    e.stop_propagation();
                                                    let ec = e.element_coordinates();
                                                    let cc = e.client_coordinates();
                                                    let (ox, oy) = (cc.x - ec.x, cc.y - ec.y);
                                                    let nearest = pts.iter().enumerate().map(|(i, p)| {
                                                        let (px, py) = (p.tick as f64 * px_per_tick, (1.0 - p.value as f64) * AUTO_BODY_H);
                                                        (i, ((px - ec.x).powi(2) + (py - ec.y).powi(2)).sqrt())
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
                                                            let t = snap_tick((ec.x / px_per_tick).max(0.0) as u32, snap.min(24)).min(a.length);
                                                            let v = (1.0 - ec.y / AUTO_BODY_H).clamp(0.0, 1.0) as f32;
                                                            let i = pts.iter().position(|p| p.tick > t).unwrap_or(pts.len());
                                                            s.edit(|p| if let Some(a) = p.playlist.automation.get_mut(ai) { a.points.insert(i, beatloom_core::model::AutoPoint { tick: t, value: v }); });
                                                            i
                                                        }
                                                    };
                                                    autodrag.set(Some(AutoDrag::Point { idx: ai, pi, ox, oy, h: AUTO_BODY_H }));
                                                },
                                                svg { class: "pointer-events-none absolute inset-0", width: "{w}", height: "{AUTO_BODY_H}",
                                                    polyline { points: "{curve}", fill: "none", stroke: "rgb(221,214,254)", stroke_width: "1.5" }
                                                    for (k, (x, y)) in dots.iter().enumerate() {
                                                        circle { key: "{k}", cx: "{x}", cy: "{y}", r: "2.5", fill: "white" }
                                                    }
                                                }
                                            }
                                            div { class: "absolute right-0 top-0 h-full w-1.5 cursor-ew-resize bg-black/20 hover:bg-white/50",
                                                onmousedown: move |e: MouseEvent| {
                                                    e.stop_propagation();
                                                    autodrag.set(Some(AutoDrag::Resize { idx: ai, x0: e.client_coordinates().x, len0: a.length }));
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
        aside { class: "w-52 shrink-0 overflow-y-auto border-r bg-card/60 p-2 text-xs",
            div { class: "flex items-center justify-between pb-1",
                Label { "Patterns" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, disabled: unused.is_empty(), title: "Delete every pattern that no clip uses",
                    onclick: move |_| s.edit(|p| { for id in p.unused_patterns() { if p.patterns.len() > 1 { p.remove_pattern(id) } } }), "Delete unused" }
            }
            for (id, name, h) in pats {
                div { key: "{id}", class: if id == cur { "flex items-center gap-1 rounded bg-primary/20 px-1 py-0.5" } else { "flex items-center gap-1 rounded px-1 py-0.5 hover:bg-secondary" },
                    button { class: "h-3.5 w-3.5 shrink-0 rounded-sm border border-black/40", style: "background: oklch(0.74 0.12 {h});", title: "Recolor",
                        onclick: move |_| s.edit(|p| if let Some(pt) = p.pattern_mut(id) { pt.color = Some(((h + 40) % 360) as u16) }) }
                    input { class: "min-w-0 flex-1 bg-transparent outline-none", value: "{name}",
                        onfocus: move |_| { ui.write().pattern = id; },
                        onchange: move |e: FormEvent| { let v = e.value().trim().to_string(); if !v.is_empty() { s.edit(|p| if let Some(pt) = p.pattern_mut(id) { pt.name = v }) } } }
                    if unused.contains(&id) { Badge { variant: BadgeVariant::Outline, "unused" } }
                }
            }
            if !audio.is_empty() {
                div { class: "pt-3 pb-1", Label { "Audio sources" } }
                for a in audio { div { key: "{a}", class: "truncate px-1 py-0.5", "♪ {a}" } }
            }
            if !autos.is_empty() {
                div { class: "pt-3 pb-1", Label { "Automation clips" } }
                for (i, a) in autos.into_iter().enumerate() { div { key: "{i}", class: "truncate px-1 py-0.5", "∿ {a}" } }
            }
        }
    }
}
