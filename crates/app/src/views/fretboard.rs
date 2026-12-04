//! Fretboard panel (F10 / top-bar "Fretboard"): a guitar neck that plays a string-model
//! channel. Click a position to audition it through the channel (its gain, pan and the FX chain
//! of the track it plays on); drag across the strings to strum; with Insert on, a click also
//! writes the note into the pattern at the piano-roll cursor. The model (geometry, strum,
//! insert, routing, highlight) is `core::fretboard`; this file draws and wires it.

use std::time::{Duration, Instant};

use beatloom_core::engine::Command;
use beatloom_core::fretboard::{self, Strum, FRETS, INLAYS};
use beatloom_core::model::{ChannelId, PatternId, Project};
use beatloom_core::stringmodel::{self, Tuning};
use dioxus::prelude::*;

use crate::state::{studio, Studio};
use crate::ui::*;

/// Neck geometry (CSS px; the SVG scales crisply on HiDPI).
const LABEL_W: f64 = 40.0;
const OPEN_W: f64 = 32.0;
const NUT_X: f64 = LABEL_W + OPEN_W;
const NECK_W: f64 = 960.0;
/// Scale length in px: fret 24 (at 3/4 of the scale) lands at the end of the neck.
const SCALE_PX: f64 = NECK_W / 0.75;
const ROW_H: f64 = 24.0;
const TOP: f64 = 8.0;
const NUMBERS_H: f64 = 16.0;
const TOTAL_W: f64 = NUT_X + NECK_W + 12.0;
/// A clicked note rings for this long before its note-off (the string decays on its own).
const CLICK_GATE_SECS: f32 = 2.0;
/// Fretboard positions remembered for the highlight.
const PLAYED_MEMORY: usize = 24;

/// X (px) of fret wire `n` (0 = the nut).
pub fn wire_x(n: u8) -> f64 {
    NUT_X + SCALE_PX * fretboard::fret_x(n)
}

/// X (px) where a position's marker is drawn: the open zone for fret 0, else mid-zone.
pub fn marker_x(fret: u8) -> f64 {
    if fret == 0 { LABEL_W + OPEN_W / 2.0 } else { NUT_X + SCALE_PX * fretboard::fret_centre(fret) }
}

/// String `row`'s y (px).
pub fn string_y(row: usize) -> f64 {
    TOP + (row as f64 + 0.5) * ROW_H
}

/// Pointer (px in the neck element) → (row units for the strum, scale fraction for the fret).
pub fn to_model(x: f64, y: f64) -> (f64, f64) {
    ((y - TOP) / ROW_H, (x - NUT_X) / SCALE_PX)
}

/// Pointer → (row, fret) when it is over a string's zone; the label column is not playable.
pub fn hit(x: f64, y: f64, rows: usize) -> Option<(usize, u8)> {
    let (ry, fx) = to_model(x, y);
    if !(LABEL_W..=TOTAL_W).contains(&x) || ry < 0.0 || ry >= rows as f64 {
        return None;
    }
    Some((ry as usize, fretboard::fret_at(fx)))
}

/// The channel the panel plays: the rack selection when it is a string-model channel, else the
/// panel's own choice while it still exists, else the first string-model channel (so deleting
/// the target falls back), else none.
pub fn resolve_target(p: &Project, rack: Option<ChannelId>, chosen: Option<ChannelId>) -> Option<ChannelId> {
    let is_guitar = |id: ChannelId| p.channel(id).is_some_and(|c| c.is_string_model());
    rack.filter(|&id| is_guitar(id)).or(chosen.filter(|&id| is_guitar(id))).or_else(|| p.channels.iter().find(|c| c.is_string_model()).map(|c| c.id))
}

/// Insert mode: one undo step writing the note (core `fretboard::insert_note`). Returns false
/// when there is no pattern (nothing is written, no undo point).
pub fn insert(s: Studio, pattern: PatternId, channel: ChannelId, cursor: u32, snap: u32, pitch: u8, velocity: f32) -> bool {
    if s.project.peek().pattern(pattern).is_none() {
        return false;
    }
    s.edit_step("Fretboard insert", |p| {
        fretboard::insert_note(p, pattern, channel, cursor, snap, pitch, velocity);
    });
    true
}

/// "Bar 2 · beat 3 · tick 12" style insert position (1-based bar and beat).
pub fn cursor_label(tick: u32) -> String {
    let (bar, beat, t) = beatloom_core::time::bar_beat(tick as f64);
    format!("{bar}.{beat}.{t:02}")
}

/// Send one fretboard note to the engine (rack index, routed to the channel's track).
fn play(s: Studio, channel: ChannelId, pitch: u8, velocity: f32, delay_secs: f32) {
    let (index, track) = {
        let p = s.project.peek();
        let Some(i) = p.channels.iter().position(|c| c.id == channel) else { return };
        (i, fretboard::audition_track(&p, channel, s.ui.peek().song_mode))
    };
    s.audio.clone().write().send(Command::PlayNote { channel: index as u16, pitch, velocity, gate_secs: CLICK_GATE_SECS, delay_secs, track });
}

#[component]
pub fn Fretboard() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut chosen = use_signal(|| None::<ChannelId>);
    let mut velocity = use_signal(|| 0.8f32);
    let mut insert_mode = use_signal(|| false);
    let mut hover = use_signal(|| None::<(usize, u8)>);
    let mut strum = use_signal(Strum::default);
    let mut played = use_signal(Vec::<(usize, u8)>::new);
    let mut sounding = use_signal(|| 0u128);
    let epoch = use_hook(Instant::now);

    let target = {
        let p = s.project.read();
        resolve_target(&p, ui.read().channel, *chosen.read())
    };
    // Sounding-note highlight: the engine publishes the watched channel's pitches every block;
    // the panel polls them at 30 Hz while it is open.
    use_future(move || async move {
        loop {
            crate::asyncx::sleep(Duration::from_millis(33)).await;
            let Some(sh) = s.audio.peek().shared() else { continue };
            let t = {
                let p = s.project.peek();
                resolve_target(&p, s.ui.peek().channel, *chosen.peek()).and_then(|id| p.channels.iter().position(|c| c.id == id))
            };
            sh.set_watch(t.map(|i| i as u16));
            let m = sh.sounding();
            if *sounding.peek() != m {
                sounding.set(m);
            }
        }
    });
    use_drop(move || {
        if let Some(sh) = s.audio.peek().shared() {
            sh.set_watch(None);
        }
    });

    let guitars: Vec<(String, String)> = s.project.read().channels.iter().filter(|c| c.is_string_model()).map(|c| (c.id.to_string(), c.name.clone())).collect();
    let tuning = target.and_then(|id| s.project.read().channel(id).map(|c| c.string_patch().map_or(Tuning::Standard, |p| p.tuning))).unwrap_or_default();
    let open = fretboard::rows(tuning);
    let rows = open.len();
    let height = TOP * 2.0 + rows as f64 * ROW_H + NUMBERS_H;
    let lit = fretboard::highlights(tuning, *sounding.read(), &played.read());
    let hover_text = hover.read().and_then(|(r, f)| fretboard::note_at(tuning, r, f).map(|n| format!("String {} · fret {f} · {}", r + 1, fretboard::note_name(n))));
    let (snap, cursor) = (ui.read().snap.max(1), *s.note_cursor.read());

    let mut sound = move |row: usize, fret: u8, delay: f32| {
        let Some(ch) = target else { return };
        let Some(pitch) = fretboard::note_at(tuning, row, fret) else { return };
        play(s, ch, pitch, *velocity.peek(), delay);
        let mut pl = played.write();
        pl.retain(|&(r, f)| fretboard::note_at(tuning, r, f) != Some(pitch));
        pl.push((row, fret));
        if pl.len() > PLAYED_MEMORY {
            pl.remove(0);
        }
    };

    rsx! {
        section { class: "flex flex-col border-t bg-card", "aria-label": "Fretboard",
            div { class: "flex items-center gap-2 border-b px-3 py-1",
                span { class: "bl-label", "Fretboard" }
                if guitars.is_empty() {
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Add a string-model guitar channel to play",
                        onclick: move |_| {
                            let mut id = 0;
                            s.edit_step("Create guitar channel", |p| id = crate::views::guitar::create_guitar_channel(p));
                            ui.write().channel = Some(id);
                            chosen.set(Some(id));
                        },
                        "Create Guitar Channel" }
                } else {
                    Select { class: "h-7 w-40 text-xs", value: target.map(|t| t.to_string()).unwrap_or_default(), options: guitars,
                        title: "The guitar channel the fretboard plays",
                        onchange: move |v: String| if let Ok(id) = v.parse::<ChannelId>() { chosen.set(Some(id)); ui.write().channel = Some(id); } }
                    span { class: "bl-label", "Tuning" }
                    Select { class: "h-7 w-36 text-xs", value: (tuning as usize).to_string(),
                        options: Tuning::LABELS.iter().enumerate().map(|(i, l)| (i.to_string(), l.to_string())).collect::<Vec<_>>(),
                        title: "Stored in this channel's patch",
                        onchange: move |v: String| if let (Ok(i), Some(ch)) = (v.parse::<f32>(), target) {
                            s.edit_step("Guitar tuning", |p| crate::views::guitar::set_param(p, ch, stringmodel::param("string.tuning").unwrap(), i));
                            played.write().clear();
                        } }
                    span { class: "bl-label", "Velocity" }
                    div { class: "w-24", title: "Velocity {(*velocity.read() * 100.0).round()} %",
                        Slider { min: 1.0, max: 100.0, step: 1.0, value: (*velocity.read() * 100.0).round() as f64,
                            oninput: move |v: f64| velocity.set((v / 100.0) as f32) } }
                    span { class: "bl-value w-8", "{(*velocity.read() * 100.0).round()}" }
                    span { class: "bl-label", "Insert" }
                    Switch { checked: *insert_mode.read(), title: "On: a click also writes the note into the pattern at the piano-roll cursor (snap applies, one step long)",
                        onchange: move |v: bool| insert_mode.set(v) }
                    if *insert_mode.read() {
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Cursor one snap step back", onclick: move |_| { let c = *s.note_cursor.peek(); let mut nc = s.note_cursor; nc.set(c.saturating_sub(snap) / snap * snap); }, "‹" }
                        span { class: "bl-value", title: "Insert position (piano-roll cursor)", "{cursor_label(cursor / snap * snap)}" }
                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Cursor one snap step forward", onclick: move |_| { let c = *s.note_cursor.peek(); let mut nc = s.note_cursor; nc.set(c / snap * snap + snap); }, "›" }
                    }
                }
                span { class: "grow" }
                span { class: "bl-value text-muted-foreground", "{hover_text.clone().unwrap_or_default()}" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Hide the fretboard (F10)",
                    onclick: move |_| ui.write().fretboard_open = false, "✕" }
            }
            if target.is_some() {
                div { class: "overflow-x-auto px-3 py-2",
                    div { class: "relative select-none", style: "width: {TOTAL_W}px; height: {height}px; cursor: pointer;",
                        onmousedown: move |e: MouseEvent| {
                            let c = e.element_coordinates();
                            let Some((row, fret)) = hit(c.x, c.y, rows) else { return };
                            let (ry, fx) = to_model(c.x, c.y);
                            strum.write().begin(ry, fx, epoch.elapsed().as_secs_f64(), rows);
                            sound(row, fret, 0.0);
                            if *insert_mode.peek() {
                                let (Some(ch), Some(pitch)) = (target, fretboard::note_at(tuning, row, fret)) else { return };
                                let pat = s.current_pattern();
                                if !insert(s, pat, ch, *s.note_cursor.peek(), snap, pitch, *velocity.peek()) {
                                    s.notify("No pattern to insert into", true);
                                }
                            }
                        },
                        onmousemove: move |e: MouseEvent| {
                            let c = e.element_coordinates();
                            let h = hit(c.x, c.y, rows);
                            if *hover.peek() != h { hover.set(h); }
                            if !strum.peek().active() { return; }
                            if e.held_buttons().is_empty() { strum.write().end(); return; }
                            let (ry, fx) = to_model(c.x, c.y);
                            let hits = strum.write().moved(ry, fx, epoch.elapsed().as_secs_f64(), rows);
                            for h in hits { sound(h.row, h.fret, h.delay_secs); }
                        },
                        onmouseup: move |_| strum.write().end(),
                        onmouseleave: move |_| { strum.write().end(); hover.set(None); },
                        svg { class: "pointer-events-none absolute left-0 top-0", width: "{TOTAL_W}", height: "{height}",
                            // Neck.
                            rect { x: "{NUT_X}", y: "{TOP}", width: "{NECK_W}", height: "{rows as f64 * ROW_H}", fill: "var(--bl-bg-raised)" }
                            // Inlays (double at the octaves).
                            for n in INLAYS {
                                g { key: "i{n}",
                                    if fretboard::double_inlay(n) {
                                        circle { cx: "{marker_x(n)}", cy: "{TOP + rows as f64 * ROW_H / 3.0}", r: "4", fill: "var(--bl-border)" }
                                        circle { cx: "{marker_x(n)}", cy: "{TOP + rows as f64 * ROW_H * 2.0 / 3.0}", r: "4", fill: "var(--bl-border)" }
                                    } else {
                                        circle { cx: "{marker_x(n)}", cy: "{TOP + rows as f64 * ROW_H / 2.0}", r: "4", fill: "var(--bl-border)" }
                                    }
                                }
                            }
                            // Fret wires, then the nut.
                            for n in 1..=FRETS {
                                line { key: "f{n}", x1: "{wire_x(n)}", y1: "{TOP}", x2: "{wire_x(n)}", y2: "{TOP + rows as f64 * ROW_H}", stroke: "var(--bl-border)", stroke_width: "1.5" }
                            }
                            rect { x: "{NUT_X - 4.0}", y: "{TOP}", width: "4", height: "{rows as f64 * ROW_H}", fill: "var(--bl-text-muted)" }
                            // Strings (thickness by gauge) and their open-note labels.
                            for (row, midi) in open.iter().copied().enumerate() {
                                g { key: "s{row}",
                                line { x1: "{LABEL_W}", y1: "{string_y(row)}", x2: "{NUT_X + NECK_W}", y2: "{string_y(row)}", stroke: "var(--bl-text-secondary)", stroke_width: "{fretboard::gauge_px(midi)}" }
                                text { x: "4", y: "{string_y(row) + 4.0}", fill: "var(--bl-text-secondary)", font_size: "11", style: "font-variant-numeric: tabular-nums;", "{fretboard::note_name(midi)}" }
                                }
                            }
                            // Fret numbers at the inlays.
                            for n in INLAYS {
                                text { key: "n{n}", x: "{marker_x(n)}", y: "{height - 4.0}", fill: "var(--bl-text-muted)", font_size: "11", text_anchor: "middle", style: "font-variant-numeric: tabular-nums;", "{n}" }
                            }
                            // Hover and sounding notes (accent).
                            if let Some((r, f)) = *hover.read() {
                                circle { cx: "{marker_x(f)}", cy: "{string_y(r)}", r: "8", fill: "none", stroke: "var(--bl-accent-dim)", stroke_width: "1.5" }
                            }
                            for (r, f) in lit {
                                circle { key: "h{r}-{f}", cx: "{marker_x(f)}", cy: "{string_y(r)}", r: "7", fill: "var(--bl-accent)" }
                            }
                        }
                    }
                }
            } else {
                div { class: "px-3 py-2 text-xs text-muted-foreground", "No guitar channel yet: create one to play the neck." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::model::{Channel, History};
    use beatloom_core::stringmodel::StringPatch;

    #[test]
    fn neck_pixels_follow_the_fret_law() {
        assert_eq!(wire_x(0), NUT_X);
        assert!((wire_x(12) - (NUT_X + SCALE_PX / 2.0)).abs() < 1e-9, "fret 12 at half the scale");
        assert!((wire_x(24) - (NUT_X + NECK_W)).abs() < 1e-9, "fret 24 ends the neck");
        assert!((0..FRETS).all(|n| wire_x(n + 1) > wire_x(n)));
        // Hit-testing round-trips every marker.
        for row in 0..6 {
            for fret in 0..=FRETS {
                assert_eq!(hit(marker_x(fret), string_y(row), 6), Some((row, fret)), "row {row} fret {fret}");
            }
        }
        assert_eq!(hit(10.0, string_y(0), 6), None, "the label column does not play");
        assert_eq!(hit(marker_x(3), TOP + 6.0 * ROW_H + 1.0, 6), None, "below the last string");
    }

    #[test]
    fn the_target_follows_the_rack_and_falls_back_when_deleted() {
        let mut p = Project::empty();
        let synth = p.add_user_channel(|id| Channel::synth(id, "S", beatloom_core::model::SynthPreset::ALL[0]));
        assert_eq!(resolve_target(&p, Some(synth), None), None, "no guitar → none (the panel offers Create)");
        let a = p.add_user_channel(|id| Channel::string_model(id, "A", StringPatch::default()));
        let b = p.add_user_channel(|id| Channel::string_model(id, "B", StringPatch::default()));
        assert_eq!(resolve_target(&p, Some(b), Some(a)), Some(b), "rack selection wins when it is a guitar");
        assert_eq!(resolve_target(&p, Some(synth), Some(b)), Some(b), "else the panel's choice");
        assert_eq!(resolve_target(&p, Some(synth), None), Some(a), "else the first guitar");
        p.remove_channel(b);
        assert_eq!(resolve_target(&p, Some(b), Some(b)), Some(a), "deleted target falls back");
    }

    #[test]
    fn insert_adds_one_note_at_the_cursor_and_one_undo_removes_it() {
        // The same steps `insert` takes through `Studio::edit_step`: one history push per insert.
        let mut p = Project::empty();
        let ch = p.add_user_channel(|id| Channel::string_model(id, "G", StringPatch::default()));
        let before = p.clone();
        let mut h: History<Project> = History::new(50);
        h.push("Fretboard insert (0)", p.clone(), 0);
        let i = fretboard::insert_note(&mut p, 1, ch, 50, 24, fretboard::note_at(Tuning::Standard, 5, 5).unwrap(), 0.8).unwrap();
        let n = p.pattern(1).unwrap().notes[i];
        assert_eq!((p.pattern(1).unwrap().notes.len(), n.start, n.length, n.pitch), (1, 48, 24, 45));
        assert_eq!(h.labels().len(), 1);
        assert_eq!(h.undo(p).unwrap(), before, "one undo removes it");
    }
}
