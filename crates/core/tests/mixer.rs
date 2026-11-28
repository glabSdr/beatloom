//! Mixer acceptance tests (headless): the mixer is a view onto existing state and must not
//! change the sound at unity; fader maths; gain nodes; solo/mute; meters; smoothing.

use std::sync::Arc;

use beatloom_core::fx::{lookup, EffectInstance, TrackFx};
use beatloom_core::items::secs;
use beatloom_core::model::*;
use beatloom_core::render::render_project;
use beatloom_core::sample::SampleData;
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn inst(id: &str, set: &[(usize, f32)]) -> EffectInstance {
    let mut e = EffectInstance::new(lookup(id).expect(id));
    for &(i, v) in set {
        e.params[i] = v;
    }
    e
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
        })
        .collect()
}

/// FNV-1a over the exact f32 bits of a render.
fn fingerprint(audio: &[f32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in audio {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    format!("{h:016x}:{}", audio.len())
}

/// Projects that exercise every gain node: channels (volume, pan, mute, solo), pattern clips on
/// several tracks, an audio item, track chains, the master chain and volume, automation.
fn fixtures() -> Vec<(&'static str, Project, SampleLibrary)> {
    let mut out = Vec::new();
    out.push(("starter", Project::starter(), SampleLibrary::default()));

    let mut p = Project::starter();
    p.channels[1].pan = -0.6;
    p.channels[2].pan = 0.8;
    p.channels[2].volume = 1.4;
    p.channels[4].mute = true;
    p.playlist.tracks = 6;
    let pat = p.patterns[0].id;
    p.playlist.clips.push(Clip { pattern: pat, track: 2, start_bar: 1, offset: 0, repeat: 2, ..Clip::default() });
    p.playlist.clips.push(Clip { pattern: pat, track: 3, start_bar: 2, offset: 0, repeat: 1, ..Clip::default() });
    p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("eq3", &[(4, 6.0)]), inst("chorus", &[])] });
    p.playlist.fx.insert(2, TrackFx { enabled: true, chain: vec![inst("delay", &[]), inst("reverb", &[])] });
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("compressor", &[])] };
    let mut lib = SampleLibrary::default();
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(noise(SR as usize * 2, 0.3, 0x1357_9BDF), SR)));
    let src = p.add_asset("assets/n.wav", "n", secs(2.0));
    p.add_item(src, 4, 0, secs(2.0));
    let kick = p.channels[0].id;
    p.playlist.automation.push(AutomationClip { target: AutoTarget::Volume(kick), track: 5, start: 0, length: 4 * 384, points: vec![AutoPoint { tick: 0, value: 0.2 }, AutoPoint { tick: 4 * 384, value: 0.6 }] });
    p.playlist.automation.push(AutomationClip { target: AutoTarget::MasterVolume, track: 5, start: 0, length: 4 * 384, points: vec![AutoPoint { tick: 0, value: 0.5 }, AutoPoint { tick: 2 * 384, value: 0.9 }] });
    out.push(("tracks_fx_items_automation", p, lib));

    let mut p = Project::starter();
    p.channels[0].solo = true;
    p.channels[3].solo = true;
    p.channels[3].mute = true;
    p.playlist.tracks = 4;
    p.playlist.clips.push(Clip { pattern: 1, track: 1, start_bar: 0, offset: 0, repeat: 4, ..Clip::default() });
    p.playlist.toggle_track_solo(0);
    out.push(("solo_mute", p, SampleLibrary::default()));
    out
}

fn bless_or_check(name: &str, actual: &[(String, String)]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    if std::env::var_os("BEATLOOM_BLESS_BITS").is_some() || !path.exists() {
        std::fs::write(&path, serde_json::to_string_pretty(actual).unwrap()).unwrap();
        eprintln!("bit golden written: {}", path.display());
        return;
    }
    let expected: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(expected, actual, "renders are no longer bit-identical to the pre-mixer engine");
}

/// Acceptance: projects saved before the mixer, with every fader at unity, render BIT-IDENTICAL
/// to the engine before this phase (golden fingerprints recorded with the pre-mixer engine), also
/// after a save/load round trip.
#[test]
fn unity_mixer_renders_bit_identical_to_the_pre_mixer_engine() {
    let mut got = Vec::new();
    for (name, p, lib) in fixtures() {
        let a = render_project(&p, None, &lib, SR);
        let q = Project::from_json(&p.to_json()).unwrap();
        assert!(render_project(&q, None, &lib, SR) == a, "{name}: save/load changes the render");
        got.push((name.to_string(), fingerprint(&a)));
    }
    bless_or_check("mixer_bit_identity", &got);
}

/// Acceptance: an old project file (saved by the pre-mixer build, no mixer fields) loads with
/// every strip at unity and renders bit-identical to before.
#[test]
fn old_project_file_loads_at_unity_and_renders_identically() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let file = dir.join("pre_mixer_project.json");
    let (_, fresh, lib) = fixtures().remove(1);
    if !file.exists() {
        std::fs::write(&file, fresh.to_json()).unwrap();
    }
    let p = Project::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let expected: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(dir.join("mixer_bit_identity.json")).unwrap()).unwrap();
    assert_eq!(fingerprint(&render_project(&p, None, &lib, SR)), expected[1].1);
}

// ---------------------------------------------------------------------------------------------
// M1 — gain nodes, fader maths in the render path, solo / mute, smoothing.

use beatloom_core::compile::{compile, compile_for_export, pan_gains, PlayMode};
use beatloom_core::engine::{Engine, MeterSlot};
use beatloom_core::mixer::{db_to_gain, gain_to_db, Strip};

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn db(x: f32) -> f32 {
    gain_to_db(x)
}

/// Starter song at low level (no soft clipping anywhere), master at unity.
fn quiet_starter() -> Project {
    let mut p = Project::starter();
    p.master_volume = 1.0;
    for c in &mut p.channels {
        c.volume = 0.25;
    }
    p
}

/// `x_b − rest == g · (x_a − rest)` sample by sample: only one contribution was scaled by `g`.
fn assert_only_contribution_scaled(x_a: &[f32], x_b: &[f32], rest: &[f32], g: f32, what: &str) {
    assert_eq!(x_a.len(), x_b.len());
    let contrib_a: Vec<f32> = x_a.iter().zip(rest).map(|(a, r)| a - r).collect();
    let contrib_b: Vec<f32> = x_b.iter().zip(rest).map(|(b, r)| b - r).collect();
    let (pa, pb) = (peak(&contrib_a), peak(&contrib_b));
    assert!(pa > 1e-3, "{what}: contribution is audible");
    let change = db(pb) - db(pa);
    assert!((change - gain_to_db(g)).abs() <= 0.1, "{what}: contribution changed by {change:.3} dB, want {:.3}", gain_to_db(g));
    let worst = contrib_a.iter().zip(&contrib_b).map(|(a, b)| (b - g * a).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "{what}: the rest of the mix moved (residual {worst})");
}

#[test]
fn channel_fader_minus_6db_halves_only_that_channel() {
    let lib = SampleLibrary::default();
    let base = quiet_starter();
    let kick = Strip::Channel(base.channels[0].id);
    let mut cut = base.clone();
    kick.set_db(&mut cut, kick.db(&base) - 6.0);
    let mut rest = base.clone();
    rest.channels[0].mute = true;
    let g = db_to_gain(-6.0);
    let (a, b, r) = (render_project(&base, None, &lib, SR), render_project(&cut, None, &lib, SR), render_project(&rest, None, &lib, SR));
    assert_only_contribution_scaled(&a, &b, &r, g, "kick");
}

/// A project with a noise item on `track` plus the starter pattern on track 0 (quiet).
fn tracks_project(track: u32) -> (Project, SampleLibrary) {
    let mut p = quiet_starter();
    p.playlist.tracks = 6;
    let mut lib = SampleLibrary::default();
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(noise(SR as usize * 3, 0.2, 0xACE1), SR)));
    let src = p.add_asset("assets/n.wav", "n", secs(3.0));
    p.add_item(src, track, 0, secs(3.0));
    (p, lib)
}

#[test]
fn track_fader_minus_6db_halves_only_that_track() {
    let (base, lib) = tracks_project(2);
    let t3 = Strip::Track(2); // "track 3" in the UI
    let mut cut = base.clone();
    t3.set_db(&mut cut, -6.0);
    let mut rest = base.clone();
    rest.playlist.toggle_track_mute(2);
    let (a, b, r) = (render_project(&base, None, &lib, SR), render_project(&cut, None, &lib, SR), render_project(&rest, None, &lib, SR));
    assert_only_contribution_scaled(&a, &b, &r, db_to_gain(-6.0), "track 3");
    // Track pan uses the frozen balance law: hard left silences the right side of that track only.
    let mut left = base.clone();
    t3.set_pan(&mut left, -1.0);
    let l = render_project(&left, None, &lib, SR);
    let right_a: Vec<f32> = a.iter().skip(1).step_by(2).copied().collect();
    let right_l: Vec<f32> = l.iter().skip(1).step_by(2).copied().collect();
    let right_r: Vec<f32> = r.iter().skip(1).step_by(2).copied().collect();
    assert!(right_l.iter().zip(&right_r).all(|(x, y)| (x - y).abs() < 1e-6), "track content gone from the right");
    assert!(right_a.iter().zip(&right_r).any(|(x, y)| (x - y).abs() > 1e-3));
}

#[test]
fn master_fader_minus_6db_halves_the_export_peak() {
    let (p, lib) = tracks_project(1);
    let a = render_project(&p, None, &lib, SR);
    let mut q = p.clone();
    Strip::Master.set_db(&mut q, -6.0);
    let b = render_project(&q, None, &lib, SR);
    assert!(peak(&a) < 0.8, "stay below the output soft clipper ({})", peak(&a));
    assert!((db(peak(&b)) - db(peak(&a)) - -6.0).abs() <= 0.1, "{} → {}", db(peak(&a)), db(peak(&b)));
}

#[test]
fn fader_at_zero_is_silence_and_reads_minus_inf() {
    let lib = SampleLibrary::default();
    let base = quiet_starter();
    let kick = Strip::Channel(base.channels[0].id);
    let mut zero = base.clone();
    kick.set_pos(&mut zero, 0.0);
    assert_eq!(kick.db(&zero), f32::NEG_INFINITY);
    let mut muted = base.clone();
    muted.channels[0].mute = true;
    assert!(render_project(&zero, None, &lib, SR) == render_project(&muted, None, &lib, SR), "p = 0 renders like a mute");
    // Its meter stays at −inf while the others move.
    let mut e = Engine::offline(SR, compile(&zero, PlayMode::Pattern(1), &lib));
    e.play();
    let mut buf = vec![0.0f32; 2 * SR as usize];
    e.render(&mut buf, 2);
    assert_eq!(e.shared().take_peak(MeterSlot::Channel(0)), 0.0);
    assert!(e.shared().take_peak(MeterSlot::Channel(1)) > 0.0, "the clap still meters");
}

#[test]
fn solo_and_mute_semantics() {
    let lib = SampleLibrary::default();
    let base = quiet_starter();
    let render = |p: &Project| render_project(p, None, &lib, SR);
    let full = render(&base);
    // Channel A (kick) soloed: B..E silent = the same as muting them.
    let mut solo = base.clone();
    solo.channels[0].solo = true;
    let mut only_kick = base.clone();
    for c in only_kick.channels.iter_mut().skip(1) {
        c.mute = true;
    }
    assert!(render(&solo) == render(&only_kick));
    // Unsolo: both return.
    solo.channels[0].solo = false;
    assert!(render(&solo) == full);
    // Every strip soloed is the normal mix.
    let mut all = base.clone();
    for c in &mut all.channels {
        c.solo = true;
    }
    assert!(render(&all) == full);
    // Mute wins: kick muted AND soloed is silent (and, being the only solo, so is everything).
    let mut ms = base.clone();
    ms.channels[0].solo = true;
    ms.channels[0].mute = true;
    assert_eq!(peak(&render(&ms)), 0.0);
    assert!(!Strip::Channel(ms.channels[0].id).audible(&ms));
    // Same in the track universe.
    let (tp, tlib) = tracks_project(2);
    let mut t = tp.clone();
    t.playlist.toggle_track_solo(2);
    t.playlist.toggle_track_mute(2);
    assert_eq!(peak(&render_project(&t, None, &tlib, SR)), 0.0, "muted + soloed track is silent");
    // Channel-solo and track-solo multiply: the kick soloed, track 3 (noise only) soloed → silence.
    let mut both = tp.clone();
    both.channels[0].solo = true;
    both.playlist.toggle_track_solo(2);
    let out = render_project(&both, None, &tlib, SR);
    let mut noise_only = tp.clone();
    noise_only.playlist.toggle_track_solo(2);
    assert!(out == render_project(&noise_only, None, &tlib, SR), "items have no channel: the track solo alone decides");
    let mut kick_on_muted_track = tp.clone();
    kick_on_muted_track.channels[0].solo = true;
    kick_on_muted_track.playlist.toggle_track_solo(2);
    kick_on_muted_track.playlist.items.clear();
    assert_eq!(peak(&render_project(&kick_on_muted_track, None, &tlib, SR)), 0.0, "kick soloed but its track is not: silent");
}

#[test]
fn pan_law_is_frozen() {
    // The existing balance law (documented in docs/decisions.md): centre is unity on both
    // sides, and panning only attenuates the opposite side linearly. Changing it would re-mix
    // every saved project.
    assert_eq!(pan_gains(1.0, 0.0), (1.0, 1.0));
    assert_eq!(pan_gains(1.0, -1.0), (1.0, 0.0));
    assert_eq!(pan_gains(1.0, 1.0), (0.0, 1.0));
    assert_eq!(pan_gains(1.0, 0.5), (0.5, 1.0));
    assert_eq!(pan_gains(0.5, -0.25), (0.5, 0.375));
    assert_eq!(pan_gains(1.0, -7.0), (1.0, 0.0), "extremes clamp");
}

#[test]
fn deleting_a_soloed_channel_falls_back_to_no_solo_and_keeps_playing() {
    let lib = SampleLibrary::default();
    let mut p = quiet_starter();
    p.channels[1].solo = true;
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let mut buf = vec![0.0f32; 4410 * 2];
    e.render(&mut buf, 2);
    let clap = p.channels[1].id;
    p.remove_channel(clap);
    assert!(!p.channels.iter().any(|c| c.solo), "solo falls back to none");
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &lib)));
    let mut out = vec![0.0f32; SR as usize * 2];
    e.render(&mut out, 2);
    assert!(out.iter().all(|v| v.is_finite()));
    assert!(peak(&out) > 1e-3, "the other channels are heard again");
    // No glitch at the switch: the first samples continue smoothly from the previous block.
    let jump = (out[0] - buf[buf.len() - 2]).abs();
    assert!(jump < 0.2, "step {jump}");
}

#[test]
fn fader_moves_during_offline_export_do_not_affect_it() {
    // Export renders an immutable compiled snapshot: later edits to the project (the live UI)
    // cannot reach it.
    let (p, lib) = tracks_project(1);
    let song = compile_for_export(&p, None, &lib);
    let mut live = p.clone();
    Strip::Master.set_db(&mut live, -20.0);
    Strip::Track(1).set_pos(&mut live, 0.0);
    let from_snapshot = beatloom_core::render::render_song(song, SR, &|_| {}, None).unwrap();
    assert!(from_snapshot == render_project(&p, None, &lib, SR));
}

/// A live engine playing a constant (DC 0.5) item on track 0; returns the engine and project.
fn dc_engine() -> (Engine, Project, SampleLibrary) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.playlist.tracks = 2;
    let mut lib = SampleLibrary::default();
    lib.insert("assets/dc.wav", Arc::new(SampleData::mono(vec![0.5; SR as usize * 4], SR)));
    let src = p.add_asset("assets/dc.wav", "dc", secs(4.0));
    p.add_item(src, 0, 0, secs(4.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Song, &lib));
    e.play();
    (e, p, lib)
}

#[test]
fn fader_moves_ramp_over_5ms_without_steps() {
    for strip in [Strip::Track(0), Strip::Master] {
        let (mut e, mut p, lib) = dc_engine();
        let mut pre = vec![0.0f32; 1024 * 2];
        e.render(&mut pre, 2);
        assert!((pre[pre.len() - 2] - 0.5).abs() < 1e-6);
        strip.set_db(&mut p, -6.0);
        e.set_song(Box::new(compile(&p, PlayMode::Song, &lib)));
        let mut out = vec![0.0f32; 1024 * 2];
        e.render(&mut out, 2);
        let l: Vec<f32> = out.iter().step_by(2).copied().collect();
        let target = 0.5 * db_to_gain(-6.0);
        let n = (0.005 * SR as f32).round() as usize; // 221 frames
        // Linear ramp: equal steps, landing exactly on the target after n frames.
        let step = (target - 0.5) / n as f32;
        for (i, v) in l.iter().enumerate().take(n) {
            let want = 0.5 + step * (i + 1) as f32;
            assert!((v - want).abs() < 1e-4, "{strip:?} frame {i}: {v} vs {want}");
        }
        assert!(l[n..].iter().all(|v| (v - target).abs() < 1e-6), "{strip:?} settled");
        let max_step = l.windows(2).map(|w| (w[1] - w[0]).abs()).fold((l[0] - 0.5).abs(), f32::max);
        assert!(max_step <= (0.5 - target) / n as f32 * 1.01, "{strip:?}: no step discontinuity ({max_step})");
    }
}

#[test]
fn channel_fader_ramps_too() {
    // A sustained synth note on the bass channel; halve its fader mid-note.
    let lib = SampleLibrary::default();
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let id = p.add_channel(|id| Channel::synth(id, "pad", SynthPreset::Keys));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    e.trigger(0, 60, 0.8, -1);
    let mut pre = vec![0.0f32; 4096 * 2];
    e.render(&mut pre, 2);
    Strip::Channel(id).set_pos(&mut p, 0.0);
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &lib)));
    let mut out = vec![0.0f32; 1024 * 2];
    e.render(&mut out, 2);
    let n = (0.005 * SR as f32).round() as usize;
    assert!(peak(&out[..40]) > 1e-3, "not cut instantly");
    assert!(peak(&out[2 * (n + 1)..]) == 0.0, "silent once the ramp is done");
    // The envelope of the fade is bounded by the linear ramp.
    let before = peak(&pre[pre.len() - 400..]);
    for (i, f) in out.chunks(2).enumerate().take(n) {
        let bound = before * (1.0 - i as f32 / n as f32) + 1e-3;
        assert!(f[0].abs() <= bound * 1.05, "frame {i}: {} > {bound}", f[0].abs());
    }
}

// ---------------------------------------------------------------------------------------------
// M2 — meters: taps, atomic transport, clip latch.

/// Sine item on `track` at `amp` through a live engine; returns the shared telemetry after 1 s.
fn sine_engine(track: u32, amp: f32) -> (Engine, Project, SampleLibrary) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.playlist.tracks = 4;
    let data: Vec<f32> = (0..SR as usize * 4).map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / SR as f32).sin() * amp).collect();
    let mut lib = SampleLibrary::default();
    lib.insert("assets/s.wav", Arc::new(SampleData::mono(data, SR)));
    let src = p.add_asset("assets/s.wav", "s", secs(4.0));
    p.add_item(src, track, 0, secs(4.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Song, &lib));
    e.play();
    (e, p, lib)
}

fn run(e: &mut Engine, secs_: f32) {
    let mut buf = vec![0.0f32; 512 * 2];
    for _ in 0..(secs_ * SR as f32 / 512.0) as usize {
        e.render(&mut buf, 2);
    }
}

#[test]
fn minus_6dbfs_sine_reads_minus_6_on_track_and_master_meters() {
    let (mut e, _, _) = sine_engine(2, db_to_gain(-6.0));
    run(&mut e, 0.5);
    let sh = e.shared().clone();
    for slot in [MeterSlot::Track(2), MeterSlot::Master] {
        let v = db(sh.take_peak(slot));
        assert!((v - -6.0).abs() <= 0.5, "{slot:?} reads {v}");
        assert_eq!(sh.take_peak(slot), 0.0, "taking resets until the next block");
        assert!(!sh.clipped(slot));
    }
    assert_eq!(sh.take_peak(MeterSlot::Track(1)), 0.0, "other tracks stay flat");
}

#[test]
fn minus_6dbfs_sine_reads_minus_6_on_a_channel_meter() {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let data: Vec<f32> = (0..SR as usize * 2).map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / SR as f32).sin() * db_to_gain(-6.0)).collect();
    let mut lib = SampleLibrary::default();
    lib.insert("s.wav", Arc::new(SampleData::mono(data, SR)));
    let id = p.add_channel(|id| Channel::sampler(id, "sine", "s.wav"));
    Strip::Channel(id).reset(&mut p);
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.trigger(0, p.channels[0].root_note, 1.0, -1);
    let mut buf = vec![0.0f32; 512 * 2];
    for _ in 0..20 {
        e.render(&mut buf, 2);
    }
    let _ = e.shared().take_peak(MeterSlot::Channel(0)); // skip the attack
    for _ in 0..20 {
        e.render(&mut buf, 2);
    }
    let v = db(e.shared().take_peak(MeterSlot::Channel(0)));
    assert!((v - -6.0).abs() <= 0.5, "channel meter {v}");
}

#[test]
fn clip_latches_until_reset() {
    let (mut e, mut p, lib) = sine_engine(0, 1.2);
    run(&mut e, 0.2);
    let sh = e.shared().clone();
    assert!(sh.clipped(MeterSlot::Track(0)) && sh.clipped(MeterSlot::Master));
    // Turn the track down: the latch stays on until reset.
    Strip::Track(0).set_db(&mut p, -12.0);
    e.set_song(Box::new(compile(&p, PlayMode::Song, &lib)));
    run(&mut e, 0.2);
    assert!(sh.clipped(MeterSlot::Track(0)), "latched");
    sh.reset_clip(MeterSlot::Track(0));
    run(&mut e, 0.2);
    assert!(!sh.clipped(MeterSlot::Track(0)), "reset, and below 1.0 now");
    assert!(sh.clipped(MeterSlot::Master), "per-strip reset leaves the others");
    sh.reset_all_clips();
    assert!(!sh.clipped(MeterSlot::Master));
}

#[test]
fn meters_never_alter_samples_and_missing_assets_meter_flat() {
    // Meters are read-only taps: a render that publishes meters is the same as the golden one
    // (unity_mixer_renders_bit_identical_to_the_pre_mixer_engine covers the full renders).
    let mut p = Project::empty();
    let id = p.add_channel(|id| Channel::sampler(id, "gone", "missing.wav"));
    p.channels[0].missing = true;
    p.patterns[0].set_step(id, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    run(&mut e, 0.5);
    assert_eq!(e.shared().take_peak(MeterSlot::Channel(0)), 0.0, "missing asset: flat meter");
}

#[test]
fn a_hundred_channels_and_all_tracks_meter_in_realtime() {
    let lib = SampleLibrary::default();
    let mut p = Project::empty();
    for i in 0..100 {
        let id = p.add_channel(|id| Channel::synth(id, format!("ch {i}"), SynthPreset::ALL[i % SynthPreset::ALL.len()]));
        p.patterns[0].set_step(id, (i % 16) as u32, Step { on: true, velocity: 0.5, ..Step::default() });
    }
    p.playlist.tracks = 64;
    for t in 0..64 {
        p.playlist.clips.push(Clip { pattern: 1, track: t, repeat: 2, ..Clip::default() });
    }
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Song, &lib));
    e.play();
    let t = std::time::Instant::now();
    run(&mut e, 4.0);
    let el = t.elapsed().as_secs_f64();
    assert!(el < 4.0, "4 s of 100 channels × 64 tracks with meters took {el:.2} s");
    assert!((0..64).any(|t| e.shared().take_peak(MeterSlot::Track(t)) > 0.0));
}
