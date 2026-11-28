//! S = split at the edit cursor: targets, item maths, guards, one undo step, render invariants,
//! pattern-clip splits and load compatibility.

use std::sync::Arc;

use beatloom_core::cursor::EditCursor;
use beatloom_core::items::{secs, ticks_to_flicks, AudioItem, ItemId};
use beatloom_core::model::*;
use beatloom_core::render::render_project;
use beatloom_core::sample::SampleData;
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn noise(n: usize) -> Vec<f32> {
    let mut x = 0xACE1_u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * 0.3
        })
        .collect()
}

/// 120 BPM (bar = 2 s), master at unity, one 10 s source.
fn base() -> (Project, SampleLibrary, u32) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let mut lib = SampleLibrary::default();
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(noise(SR as usize * 10), SR)));
    let src = p.add_asset("assets/n.wav", "n", secs(10.0));
    (p, lib, src)
}

/// The cursor as the app computes it: seconds → flicks (items) and ticks (clips).
fn at(p: &Project, cursor: EditCursor) -> (u64, u32) {
    (beatloom_core::items::secs(cursor.secs), cursor.ticks(p.bpm).round() as u32)
}

fn split(p: &mut Project, cursor: EditCursor, sel_items: &[ItemId], sel_clips: &[usize]) -> (Vec<ItemId>, Vec<usize>) {
    let (f, t) = at(p, cursor);
    p.split_at_cursor(f, t, sel_items, sel_clips)
}

#[test]
fn four_second_item_at_bar_2_split_at_bar_2_5() {
    let (mut p, lib, src) = base();
    let id = p.add_item(src, 0, secs(2.0), secs(4.0)); // bar 2 (1-based) starts at 2 s
    p.item_mut(id).unwrap().offset = secs(1.0);
    let before = render_project(&p, None, &lib, SR);
    let orig = *p.item(id).unwrap();
    // Cursor at bar 2.5: half a bar (1 s) into the item, placed with snap 1/16.
    let cursor = EditCursor::place(3.0 + 0.01, 24, p.bpm, 60.0);
    assert_eq!(cursor.secs, 3.0);
    let (ids, _) = split(&mut p, cursor, &[], &[]);
    assert_eq!(ids.len(), 2);
    let (l, r) = (*p.item(ids[0]).unwrap(), *p.item(ids[1]).unwrap());
    assert_eq!((l.start_time, l.length, l.offset), (orig.start_time, secs(1.0), orig.offset), "left: length = dt (half a bar)");
    assert_eq!((r.start_time, r.length, r.offset), (secs(3.0), secs(3.0), orig.offset + secs(1.0)), "right: start = cursor, offset += dt");
    assert!(render_project(&p, None, &lib, SR) == before, "left + right render bit-identical to the original");
}

#[test]
fn no_selection_splits_everything_crossing_and_one_undo_restores() {
    let (mut p, _lib, src) = base();
    for t in 0..3 {
        p.add_item(src, t, secs(1.0 + t as f64 * 0.1), secs(4.0));
    }
    p.add_item(src, 4, secs(10.0), secs(1.0)); // not crossing
    let snapshot = p.to_json();
    let mut h: History<Project> = History::new(10);
    h.push("Split", p.clone(), 0);
    let (ids, _) = split(&mut p, EditCursor { secs: 3.0 }, &[], &[]);
    assert_eq!(ids.len(), 6, "three items, two halves each");
    assert_eq!(p.playlist.items.len(), 7);
    p = h.undo(p).unwrap();
    assert_eq!(p.to_json(), snapshot, "one undo restores exactly");
}

#[test]
fn a_selection_limits_the_split() {
    let (mut p, _lib, src) = base();
    let ids: Vec<ItemId> = (0..3).map(|t| p.add_item(src, t, secs(1.0), secs(4.0))).collect();
    let (out, _) = split(&mut p, EditCursor { secs: 3.0 }, &[ids[1]], &[]);
    assert_eq!(out.len(), 2);
    assert_eq!(p.playlist.items.len(), 4, "only the selected item split");
    assert_eq!(p.item(ids[0]).unwrap().length, secs(4.0));
    assert_eq!(p.item(ids[2]).unwrap().length, secs(4.0));
}

#[test]
fn cursor_on_an_edge_or_within_a_millisecond_is_a_no_op() {
    let (mut p, _lib, src) = base();
    let id = p.add_item(src, 0, secs(2.0), secs(4.0));
    let snapshot = p.to_json();
    for c in [2.0, 6.0, 2.0005, 5.9995, 0.0, 30.0] {
        let (f, t) = at(&p, EditCursor { secs: c });
        assert_eq!(p.split_targets(f, t, &[], &[]), (vec![], vec![]), "cursor {c}: nothing to split (no undo step)");
        assert_eq!(split(&mut p, EditCursor { secs: c }, &[], &[]), (vec![], vec![]));
    }
    assert_eq!(p.to_json(), snapshot);
    // Repeated S at the same position: the second press finds edges and does nothing.
    split(&mut p, EditCursor { secs: 3.0 }, &[], &[]);
    let after_first = p.to_json();
    assert_eq!(split(&mut p, EditCursor { secs: 3.0 }, &[], &[]).0.len(), 0);
    assert_eq!(p.to_json(), after_first);
    assert!(p.playlist.items.iter().all(|i| i.length >= beatloom_core::items::MIN_ITEM_LEN));
    let _ = id;
}

#[test]
fn looped_items_split_bit_identically() {
    let (mut p, lib, src) = base();
    let id = p.add_item(src, 1, secs(0.5), secs(1.0));
    p.toggle_item_loop(id);
    p.trim_item_right(id, secs(6.5)); // a 1 s window looped 6×
    let before = render_project(&p, None, &lib, SR);
    // Split inside the 3rd repetition, off the window boundary.
    let c = EditCursor::place(3.3, 24, p.bpm, 60.0);
    let (ids, _) = split(&mut p, c, &[], &[]);
    assert_eq!(ids.len(), 2);
    let r = *p.item(ids[1]).unwrap();
    assert!(r.loop_source && r.offset == 0 && r.span == secs(1.0));
    assert!(render_project(&p, None, &lib, SR) == before, "concatenated render = unsplit");
}

#[test]
fn fades_follow_the_cut_and_are_clamped_to_the_parts() {
    let (mut p, _lib, src) = base();
    let id = p.add_item(src, 0, 0, secs(4.0));
    p.set_item_fades(id, secs(3.0), secs(3.0)); // longer than either part
    let (ids, _) = split(&mut p, EditCursor { secs: 1.0 }, &[], &[]);
    let (l, r) = (*p.item(ids[0]).unwrap(), *p.item(ids[1]).unwrap());
    assert_eq!((l.fade_in, l.fade_out), (secs(1.0), 0), "left keeps its fade-in, clamped to its length");
    assert_eq!((r.fade_in, r.fade_out), (0, secs(3.0)), "right keeps the fade-out (fits its 3 s)");
}

#[test]
fn missing_asset_items_split_like_any_other() {
    let (mut p, _lib, _) = base();
    let gone = p.add_asset("assets/gone.wav", "gone", secs(5.0));
    p.assets.iter_mut().find(|a| a.id == gone).unwrap().missing = true;
    p.add_item(gone, 2, secs(1.0), secs(3.0));
    assert_eq!(split(&mut p, EditCursor { secs: 2.0 }, &[], &[]).0.len(), 2);
}

#[test]
fn a_thousand_items_split_fast_and_undo_restores_all() {
    let (mut p, _lib, src) = base();
    p.playlist.tracks = 64;
    for i in 0..1000u32 {
        p.add_item(src, i % 64, secs(1.0 + (i % 7) as f64 * 0.01), secs(4.0));
    }
    let snapshot = p.to_json();
    let mut h: History<Project> = History::new(10);
    let t = std::time::Instant::now();
    h.push("Split", p.clone(), 0);
    let (ids, _) = split(&mut p, EditCursor { secs: 3.0 }, &[], &[]);
    let el = t.elapsed();
    assert_eq!(ids.len(), 2000);
    assert!(el.as_millis() < 100, "split of 1,000 items took {el:?}");
    assert_eq!(h.undo(p).unwrap().to_json(), snapshot);
}

/// A pattern with a kick on every beat and a bass note across the bar's middle.
fn pattern_project() -> (Project, SampleLibrary) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    let b = p.add_channel(|id| Channel::synth(id, "bass", SynthPreset::Bass));
    for i in [0, 4, 8, 12] {
        p.patterns[0].set_step(k, i, Step { on: true, velocity: 1.0, ..Step::default() });
    }
    p.patterns[0].notes.push(Note { channel: b, pitch: 40, start: 144, length: 96, velocity: 0.8, ..Note::default() });
    p.playlist.clips.push(Clip { pattern: 1, track: 2, start_bar: 1, repeat: 2, ..Clip::default() });
    (p, SampleLibrary::default())
}

#[test]
fn pattern_clips_split_anywhere_and_render_identically() {
    let (mut p, lib) = pattern_project();
    let before = render_project(&p, None, &lib, SR);
    let events_before: Vec<(u32, u8)> = beatloom_core::compile(&p, beatloom_core::PlayMode::Song, &lib).events.iter().map(|e| (e.tick as u32, e.pitch)).collect();
    // Bar 2 + 1.5 beats (a 1/16 grid point, not a bar line): tick 384 + 144.
    let cursor = EditCursor::place(beatloom_core::cursor::ticks_to_secs(528.0, p.bpm), 24, p.bpm, 60.0);
    let (_, clips) = split(&mut p, cursor, &[], &[]);
    assert_eq!(clips.len(), 2);
    let (l, r) = (p.playlist.clips[clips[0]], p.playlist.clips[clips[1]]);
    assert_eq!((l.start_tick(), l.length, l.slip), (384, Some(144), 0), "left plays the pattern's opening 1.5 beats");
    assert_eq!((r.start_tick(), r.slip, r.track), (528, 144, 2), "right continues from the split point");
    let events_after: Vec<(u32, u8)> = beatloom_core::compile(&p, beatloom_core::PlayMode::Song, &lib).events.iter().map(|e| (e.tick as u32, e.pitch)).collect();
    assert_eq!(events_after, events_before);
    assert!(render_project(&p, None, &lib, SR) == before, "split clips render bit-identically");
    // Selected-clip limit and the one-step guard.
    let (mut q, _) = pattern_project();
    q.playlist.clips.push(Clip { pattern: 1, track: 3, start_bar: 1, ..Clip::default() });
    let (_, c) = split(&mut q, cursor, &[], &[1]);
    assert_eq!((c.len(), q.playlist.clips.len()), (2, 3), "only the selected clip");
    let (f, t) = at(&q, EditCursor { secs: beatloom_core::cursor::ticks_to_secs(384.0 + 12.0, q.bpm) });
    assert!(q.split_targets(f, t, &[], &[]).1.is_empty(), "less than one step from the start: no-op");
}

#[test]
fn projects_saved_before_this_phase_load_unchanged() {
    // A v1-era clip without slip / length fields.
    let old = r#"{"bpm":128,"patterns":[{"id":1,"name":"P"}],"playlist":{"clips":[{"pattern":1,"track":0,"start_bar":2,"repeat":3}]}}"#;
    let p = Project::from_json(old).unwrap();
    let c = p.playlist.clips[0];
    assert_eq!((c.slip, c.length, c.start_tick()), (0, None, 768));
    let json = p.to_json();
    assert!(!json.contains("slip") && !json.contains("\"length\""), "no new fields written for unsplit clips");
    assert!(!json.contains("cursor"), "the edit cursor is session state, never saved");
    // A split clip's offset is in ticks (musical), so a BPM change keeps the musical position.
    let (mut q, lib) = pattern_project();
    let c = EditCursor { secs: beatloom_core::cursor::ticks_to_secs(528.0, q.bpm) };
    split(&mut q, c, &[], &[]);
    q.bpm = 90.0;
    let ev: Vec<u32> = beatloom_core::compile(&q, beatloom_core::PlayMode::Song, &lib).events.iter().map(|e| e.tick as u32).collect();
    assert!(ev.contains(&528), "the bass note still starts at the split point (tick 528)");
}

#[test]
fn split_then_move_then_undo_restores_everything() {
    let (mut p, _lib, src) = base();
    p.add_item(src, 0, secs(1.0), secs(4.0));
    let snapshot = p.to_json();
    let mut h: History<Project> = History::new(10);
    h.push("Split", p.clone(), 0);
    let (ids, _) = split(&mut p, EditCursor { secs: 2.0 }, &[], &[]);
    h.push("Move", p.clone(), 10_000);
    p.move_items(&[ids[1]], ticks_to_flicks(96.0, p.bpm) as i64, 3);
    let a: AudioItem = *p.item(ids[1]).unwrap();
    assert_eq!(a.track, 3);
    p = h.undo(p).unwrap();
    p = h.undo(p).unwrap();
    assert_eq!(p.to_json(), snapshot);
}
