//! Phase 2 acceptance tests: audio items (split, trim, fades, gain, loop, undo, rate, normalize,
//! overlap, scale). All headless.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use beatloom_core::compile::{compile, compile_for_export, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::items::{secs, ticks_to_flicks, AudioItem, FadeShape, ItemId, TIME_BASE};
use beatloom_core::model::*;
use beatloom_core::render::render_project;
use beatloom_core::sample::SampleData;
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("beatloom-items-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("assets")).unwrap();
    d
}

/// Deterministic, non-periodic test signal (so misaligned reads would show).
fn noise(frames: usize, amp: f32) -> Vec<f32> {
    let mut x = 0x1234_5678u32;
    (0..frames)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
        })
        .collect()
}

fn sine(freq: f64, sr: u32, secs_: f64, amp: f32) -> Vec<f32> {
    (0..(sr as f64 * secs_) as usize).map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / sr as f64).sin() as f32 * amp).collect()
}

fn write_wav(path: &Path, data: &[f32], sr: u32) {
    let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for v in data {
        w.write_sample(*v).unwrap();
    }
    w.finalize().unwrap();
}

/// Project with one asset (in memory) and one item; master at unity so the soft clipper stays out of the way.
fn project_with(data: Vec<f32>, item_secs: f64) -> (Project, SampleLibrary, ItemId) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.bpm = 120.0;
    let frames = data.len() as u64;
    let mut lib = SampleLibrary::default();
    lib.insert("assets/src.wav", Arc::new(SampleData::mono(data, SR)));
    let src = p.add_asset("assets/src.wav", "src", beatloom_core::items::frames_to_flicks(frames, SR));
    let id = p.add_item(src, 0, 0, secs(item_secs));
    (p, lib, id)
}

fn left(v: &[f32]) -> Vec<f32> {
    v.iter().step_by(2).copied().collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn checksum(path: &Path) -> u64 {
    // FNV-1a over the file bytes.
    std::fs::read(path).unwrap().iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn split_5s_at_2s_renders_bit_identical() {
    let (mut p, lib, id) = project_with(noise(SR as usize * 6, 0.5), 5.0);
    p.trim_item_left(id, 0); // no-op, offset already 0
    let before = render_project(&p, None, &lib, SR);
    let orig = *p.item(id).unwrap();
    let r = p.split_item(id, secs(2.0)).unwrap();
    let (a, b) = (*p.item(id).unwrap(), *p.item(r).unwrap());
    assert_eq!((a.length, b.length), (secs(2.0), secs(3.0)));
    assert_eq!(a.length + b.length, orig.length, "lengths sum to the original");
    assert_eq!((a.offset, b.offset), (orig.offset, orig.offset + secs(2.0)), "offsets continue");
    let after = render_project(&p, None, &lib, SR);
    assert_eq!(before.len(), after.len());
    assert!(before == after, "split render must be bit-identical");
    // Also at a render rate different from the source rate (interpolated path).
    let (mut q, lib2, id2) = project_with(noise(SR as usize * 6, 0.5), 5.0);
    let b48 = render_project(&q, None, &lib2, 48_000);
    q.split_item(id2, secs(2.0)).unwrap();
    assert!(b48 == render_project(&q, None, &lib2, 48_000), "bit-identical at 48 kHz too");
}

#[test]
fn left_trim_moves_offset_and_never_touches_the_source() {
    let dir = tmp_dir("trim");
    let wav = dir.join("assets/src.wav");
    write_wav(&wav, &noise(SR as usize * 5, 0.5), SR);
    let sum0 = checksum(&wav);
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let src = p.add_asset("assets/src.wav", "src", 0);
    let id = p.add_item(src, 0, secs(1.0), secs(5.0));
    let mut lib = SampleLibrary::new(Some(dir.clone()));
    assert!(lib.resolve_project(&mut p).is_empty());
    let before = *p.item(id).unwrap();
    assert!(p.trim_item_left(id, before.start_time + secs(0.5)));
    let it = *p.item(id).unwrap();
    assert_eq!(it.offset, before.offset + secs(0.5));
    assert_eq!(it.length, before.length - secs(0.5));
    // The audio stays put in time: timeline 2.0 s still plays source 1.0 s.
    let data = lib.get("assets/src.wav").unwrap();
    let out = left(&render_project(&p, None, &lib, SR));
    let s = SR as usize;
    assert_eq!(out[2 * s], data.data[s]);
    assert_eq!(out[s + s / 2 - 1], 0.0, "trimmed part is silent");
    // Render, split, fade, gain, normalize: the file never changes.
    p.split_item(id, secs(3.0));
    p.set_item_fades(id, secs(0.1), secs(0.1));
    p.set_item_gain(id, -6.0);
    p.normalize_item(id, &data);
    let _ = render_project(&p, None, &lib, SR);
    assert_eq!(checksum(&wav), sum0, "source file untouched");
}

#[test]
fn fade_in_100ms_ramps_from_silence() {
    let (mut p, lib, id) = project_with(vec![0.5; SR as usize * 2], 1.0);
    p.set_item_fades(id, secs(0.1), 0);
    let out = left(&render_project(&p, None, &lib, SR));
    let n = (SR / 10) as usize; // 4410 frames
    assert_eq!(out[0], 0.0, "starts from silence");
    assert!(out[..n].windows(2).all(|w| w[1] >= w[0]), "monotonic ramp");
    assert!((out[n / 2] - 0.25).abs() < 0.001, "linear: half way = half level ({})", out[n / 2]);
    assert!((out[n] - 0.5).abs() < 1e-6, "full level after 100 ms");
    // Equal power is louder at the midpoint (sin 45° ≈ 0.707).
    p.item_mut(id).unwrap().fade_in_shape = FadeShape::EqualPower;
    let out = left(&render_project(&p, None, &lib, SR));
    assert!((out[n / 2] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.002);
    // Fade out: the item's last frame is near silence.
    p.set_item_fades(id, 0, secs(0.1));
    let out = left(&render_project(&p, None, &lib, SR));
    let end = SR as usize - 1;
    assert!(out[end].abs() < 1e-3 && out[end - n / 2] > 0.2);
}

#[test]
fn gain_minus_6db_halves_the_peak() {
    let (mut p, lib, id) = project_with(sine(440.0, SR, 1.0, 0.6), 1.0);
    let p0 = peak(&render_project(&p, None, &lib, SR));
    p.set_item_gain(id, -6.0);
    let p1 = peak(&render_project(&p, None, &lib, SR));
    let db = 20.0 * (p1 / p0).log10();
    assert!((db + 6.0).abs() <= 0.1, "{db} dB");
    // −inf silences; +12 is the ceiling.
    p.set_item_gain(id, f32::NEG_INFINITY);
    assert_eq!(peak(&render_project(&p, None, &lib, SR)), 0.0);
    p.set_item_gain(id, 40.0);
    assert_eq!(p.item(id).unwrap().gain_db, 12.0);
}

#[test]
fn loop_source_repeats_a_1s_window_4_times() {
    let (mut p, lib, id) = project_with(noise(SR as usize * 3, 0.5), 1.0);
    p.toggle_item_loop(id);
    assert!(p.trim_item_right(id, secs(4.0)));
    assert_eq!(p.item(id).unwrap().span, secs(1.0));
    let out = left(&render_project(&p, None, &lib, SR));
    let s = SR as usize;
    assert!(out.len() >= 4 * s);
    for k in 1..4 {
        assert!(out[..s] == out[k * s..(k + 1) * s], "repeat {k} equals the window");
    }
    // A split looped item still renders identically.
    let before = render_project(&p, None, &lib, SR);
    p.split_item(id, secs(2.5)).unwrap();
    assert!(before == render_project(&p, None, &lib, SR));
}

#[test]
fn every_item_edit_undoes_exactly() {
    let (base, lib, id) = project_with(noise(SR as usize * 6, 0.5), 5.0);
    let data = lib.get("assets/src.wav").unwrap();
    let _ = id;
    // Each edit targets the first item of the current state.
    fn first(p: &Project) -> AudioItem {
        p.playlist.items[0]
    }
    type Edit = Box<dyn Fn(&mut Project)>;
    let edits: Vec<(&str, Edit)> = vec![
        ("split", Box::new(|p| { let it = first(p); p.split_item(it.id, it.start_time + secs(2.0)); })),
        ("split at grid", Box::new(|p| { let it = first(p); p.split_items_at(&[it.id], &[secs(0.5), secs(1.0), secs(1.5)]); })),
        ("trim left", Box::new(|p| { let it = first(p); p.trim_item_left(it.id, it.start_time + secs(0.1)); })),
        ("trim right", Box::new(|p| { let it = first(p); p.trim_item_right(it.id, it.end_time() - secs(0.1)); })),
        ("fades", Box::new(|p| { let it = first(p); p.set_item_fades(it.id, secs(0.1), secs(0.1)); })),
        ("gain", Box::new(|p| { let it = first(p); p.set_item_gain(it.id, -3.0); })),
        ("loop", Box::new(|p| { let it = first(p); p.toggle_item_loop(it.id); })),
        ("rate", Box::new(|p| { let it = first(p); p.set_item_rate(it.id, 2.0); })),
        ("move", Box::new(|p| { let it = first(p); p.move_items(&[it.id], secs(1.0) as i64, 2); })),
        ("duplicate", Box::new(|p| { let it = first(p); p.duplicate_items(&[it.id], secs(0.5)); })),
        ("paste", Box::new(|p| { let it = first(p); let c = p.copy_items(&[it.id]); p.paste_items(&c, secs(9.0), 1); })),
        ("normalize", Box::new(move |p| { let it = first(p); p.normalize_item(it.id, &data); })),
        ("trim to nothing", Box::new(|p| { let it = first(p); p.trim_item_right(it.id, it.start_time); })),
        ("delete", Box::new(|p| { let it = first(p); p.delete_items(&[it.id]); })),
    ];
    let mut h: History<Project> = History::new(200);
    let mut p = base.clone();
    let mut snapshots = vec![p.to_json()];
    for (i, (name, f)) in edits.iter().enumerate() {
        h.push(name, p.clone(), i as u64 * 10_000); // far apart: no coalescing
        f(&mut p);
        assert_ne!(p.to_json(), *snapshots.last().unwrap(), "{name} changed something");
        snapshots.push(p.to_json());
    }
    for (i, (name, _)) in edits.iter().enumerate().rev() {
        p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), snapshots[i], "undo of {name} restores exactly");
    }
    for (i, (name, _)) in edits.iter().enumerate() {
        p = h.redo(p).unwrap();
        assert_eq!(p.to_json(), snapshots[i + 1], "redo of {name}");
    }
    // ≥ 100 steps.
    let mut h: History<Project> = History::new(200);
    let mut p = base.clone();
    for i in 0..150 {
        h.push("move", p.clone(), i * 10_000);
        p.move_items(&[id], 1, 0);
    }
    for _ in 0..150 {
        p = h.undo(p).unwrap();
    }
    assert_eq!(p.to_json(), base.to_json());
}

#[test]
fn tape_rate_changes_pitch_and_length() {
    let (mut p, lib, id) = project_with(sine(441.0, SR, 4.0, 0.5), 2.0);
    p.set_item_rate(id, 2.0);
    assert_eq!(p.item(id).unwrap().length, secs(1.0), "double speed halves the length");
    let out = left(&render_project(&p, None, &lib, SR));
    let zc = out[..SR as usize - 10].windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f64 / 2.0;
    assert!((zc - 882.0).abs() < 9.0, "pitch doubles: {zc} Hz");
}

#[test]
fn normalize_sets_peak_to_minus_0_1_dbfs() {
    let (mut p, lib, id) = project_with(sine(440.0, SR, 1.0, 0.25), 1.0);
    let data = lib.get("assets/src.wav").unwrap();
    assert!(p.normalize_item(id, &data));
    let pk = peak(&render_project(&p, None, &lib, SR));
    // Master soft clip knee is 0.8; −0.1 dBFS = 0.9886 lands above it, so compare the item gain instead.
    let g = beatloom_core::items::db_to_gain(p.item(id).unwrap().gain_db);
    assert!((20.0 * (0.25 * g).log10() + 0.1).abs() < 0.01);
    assert!(pk > 0.8);
    // Silence cannot be normalized.
    let (mut q, lib2, id2) = project_with(vec![0.0; 1000], 0.01);
    assert!(!q.normalize_item(id2, &lib2.get("assets/src.wav").unwrap()));
}

#[test]
fn overlapping_items_sum() {
    let (mut p, lib, id) = project_with(vec![0.2; SR as usize], 1.0);
    let src = p.item(id).unwrap().source_id;
    p.add_item(src, 0, secs(0.5), secs(0.5));
    let out = left(&render_project(&p, None, &lib, SR));
    assert!((out[100] - 0.2).abs() < 1e-6 && (out[SR as usize * 3 / 4] - 0.4).abs() < 1e-6);
}

#[test]
fn items_mix_with_patterns_through_one_timeline() {
    let (mut p, lib, _) = project_with(vec![0.0; SR as usize], 1.0);
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.playlist.clips.push(Clip { pattern: 1, track: 1, start_bar: 1, ..Clip::default() });
    let song = compile(&p, PlayMode::Song, &lib);
    assert_eq!((song.items.len(), song.events.len()), (1, 1));
    assert_eq!(p.song_bars(), 2, "song covers both clip types");
    // Items sit on the same tracks and obey track mute.
    p.playlist.toggle_track_mute(0);
    assert!(compile(&p, PlayMode::Song, &lib).items.is_empty());
}

#[test]
fn missing_asset_loads_and_is_silent() {
    let dir = tmp_dir("missing");
    let mut p = Project::empty();
    let src = p.add_asset("assets/gone.wav", "gone", secs(2.0));
    p.add_item(src, 0, 0, secs(2.0));
    let path = dir.join("p.beatloom.json");
    p.save(&path).unwrap();
    let mut q = Project::load(&path).unwrap();
    let mut lib = SampleLibrary::new(Some(dir));
    let warn = lib.resolve_project(&mut q);
    assert_eq!(warn.len(), 1);
    assert!(q.assets[0].missing && q.playlist.items.len() == 1);
    assert!(compile_for_export(&q, None, &lib).items.is_empty());
}

#[test]
fn relative_assets_survive_moving_the_project_and_unicode_names() {
    let a = tmp_dir("move-a");
    let name = "assets/тест ♪ ドラム.wav";
    write_wav(&a.join(name), &sine(440.0, SR, 0.5, 0.5), SR);
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let src = p.add_asset(name, "тест", 0);
    p.add_item(src, 0, 0, secs(0.5));
    p.save(&a.join("song.beatloom.json")).unwrap();
    // "Another machine": copy the folder elsewhere and open it there.
    let b = tmp_dir("move-b");
    std::fs::copy(a.join(name), b.join(name)).unwrap();
    std::fs::copy(a.join("song.beatloom.json"), b.join("song.beatloom.json")).unwrap();
    std::fs::remove_dir_all(&a).unwrap();
    let mut q = Project::load(&b.join("song.beatloom.json")).unwrap();
    let mut lib = SampleLibrary::new(Some(b.clone()));
    assert!(lib.resolve_project(&mut q).is_empty(), "found via relative path");
    assert!(peak(&render_project(&q, None, &lib, SR)) > 0.4);
}

#[test]
fn a_thousand_items_render() {
    let (mut p, lib, id) = project_with(noise(SR as usize / 10, 0.1), 0.05);
    let src = p.item(id).unwrap().source_id;
    p.playlist.tracks = 8;
    for i in 0..1000u64 {
        p.add_item(src, (i % 8) as u32, i * secs(0.06), secs(0.05));
    }
    let t = std::time::Instant::now();
    let song = compile_for_export(&p, None, &lib);
    assert_eq!(song.items.len(), 1001);
    let out = render_project(&p, None, &lib, SR);
    assert!(out.len() as f64 / 2.0 / SR as f64 >= 60.0);
    assert!(peak(&out) > 0.05);
    assert!(t.elapsed().as_secs_f64() < 20.0, "rendered 60 s with 1000 items in {:?}", t.elapsed());
    // Bulk edits stay cheap: move all 1000.
    let ids: Vec<ItemId> = p.playlist.items.iter().map(|i| i.id).collect();
    let t = std::time::Instant::now();
    for _ in 0..100 {
        p.move_items(&ids, secs(0.01) as i64, 0);
    }
    assert!(t.elapsed().as_millis() < 2000);
}

#[test]
fn live_engine_seek_into_the_middle_of_an_item() {
    let (p, lib, _) = project_with(noise(SR as usize * 2, 0.5), 2.0);
    let full = render_project(&p, None, &lib, SR);
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Song, &lib));
    e.play();
    e.seek(192.0); // 1 s at 120 BPM
    let mut out = vec![0.0f32; 2000];
    e.render(&mut out, 2);
    assert!(out[..] == full[SR as usize * 2..SR as usize * 2 + 2000], "seek lands sample-accurately");
    assert_eq!(ticks_to_flicks(192.0, 120.0), TIME_BASE);
}

#[test]
fn zipped_project_carries_its_assets() {
    let dir = tmp_dir("zip");
    write_wav(&dir.join("assets/take.wav"), &sine(440.0, SR, 0.5, 0.5), SR);
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let src = p.add_asset("assets/take.wav", "take", 0);
    p.add_item(src, 0, 0, secs(0.5));
    let lib = SampleLibrary::new(Some(dir.clone()));
    let zip = dir.join("song.zip");
    assert!(beatloom_core::library::save_project_zip(&p, &lib, &zip).unwrap().is_empty());
    let out = tmp_dir("zip-out");
    let (mut q, base) = beatloom_core::library::load_project_zip(&zip, &out).unwrap();
    let mut lib2 = SampleLibrary::new(Some(base));
    assert!(lib2.resolve_project(&mut q).is_empty(), "asset extracted next to the project");
    assert_eq!(q.assets[0].path, "assets/take.wav");
    assert!(peak(&render_project(&q, None, &lib2, SR)) > 0.4);
}

#[test]
fn stems_put_items_in_their_own_stem() {
    let (mut p, _lib, _) = project_with(vec![0.3; SR as usize], 1.0);
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.playlist.clips.push(Clip { pattern: 1, ..Clip::default() });
    let jobs = beatloom_core::render::stem_jobs(&p, Path::new("/tmp"), "song", false, beatloom_core::render::ExportFormat::Wav);
    assert_eq!(jobs.len(), 2);
    assert!(jobs[0].1.playlist.items.is_empty(), "channel stem has no items");
    assert!(jobs[1].0.to_string_lossy().ends_with("Audio items.wav"));
    assert!(jobs[1].1.channels.iter().all(|c| c.mute));
}

#[test]
fn ten_thousand_item_drag_is_fast() {
    let (mut p, _lib, id) = project_with(vec![0.1; 4410], 0.1);
    let src = p.item(id).unwrap().source_id;
    for i in 0..10_000u64 {
        p.add_item(src, (i % 8) as u32, i * secs(0.1), secs(0.1));
    }
    let ids: Vec<ItemId> = p.playlist.items.iter().map(|i| i.id).collect();
    let t = std::time::Instant::now();
    // 60 mouse-move frames of a whole-selection drag, plus the commit's undo snapshot.
    for k in 0..60 {
        let mut q = p.clone();
        q.move_items(&ids, k * secs(0.001) as i64, 0);
    }
    let el = t.elapsed();
    assert!(el.as_millis() < 3000, "60 drag frames over 10k items took {el:?}");
    let c = p.copy_items(&ids);
    assert_eq!(p.paste_items(&c, secs(2000.0), 0).len(), 10_001);
}

/// Browser → playlist drop, end to end in core: import (copy + dedupe), one undo step, redo.
#[test]
fn browser_drop_imports_once_and_undoes_in_one_step() {
    let lib_dir = tmp_dir("drop-lib");
    let src = lib_dir.join("vocal ♪.wav");
    write_wav(&src, &sine(440.0, SR, 0.04, 0.5), SR); // 40 ms: shorter than 50 ms works
    let sum0 = checksum(&src);
    let root = tmp_dir("drop-proj");
    let mut p = Project::empty();
    let mut h: History<Project> = History::new(200);
    let bar_5_25 = ticks_to_flicks(4.25 * 384.0, p.bpm); // ruler label "5", a quarter bar in
    let mut ids = Vec::new();
    for k in 0..2 {
        let imp = beatloom_core::assets::import_file(&root, &src, None, None).unwrap();
        let len = beatloom_core::items::frames_to_flicks((SR as f64 * 0.04) as u64, SR);
        h.push("drop", p.clone(), k * 10_000);
        ids.push(p.drop_audio(imp.rel_path(), "vocal ♪", len, 2, bar_5_25));
    }
    assert_eq!(p.playlist.items.len(), 2);
    assert_eq!(p.assets.len(), 1, "two items, one asset");
    let it = *p.item(ids[0]).unwrap();
    assert_eq!((it.track, it.start_time), (2, bar_5_25), "Track 3 at bar 5.25");
    assert!(root.join(&p.assets[0].path).exists());
    assert_eq!(std::fs::read_dir(root.join("assets")).unwrap().count(), 1, "copied once");
    assert_eq!(checksum(&src), sum0, "source untouched");
    // Undo removes the second drop entirely; redo brings it back.
    let after = p.to_json();
    p = h.undo(p).unwrap();
    assert_eq!(p.playlist.items.len(), 1);
    p = h.redo(p).unwrap();
    assert_eq!(p.to_json(), after);
    // Dropping on the row below the last lane creates a track.
    let n = p.playlist.tracks;
    let id = p.drop_audio("assets/vocal ♪.wav", "vocal ♪", secs(0.04), n, 0);
    assert_eq!((p.playlist.tracks, p.item(id).unwrap().track), (n + 1, n));
}
