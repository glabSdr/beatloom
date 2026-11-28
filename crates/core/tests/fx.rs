//! Track FX acceptance tests (headless): bypass identity, effect maths, safety nets,
//! determinism, performance, save/load policy, ramp law, mute, master chain.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use beatloom_core::compile::{compile, compile_for_export, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::fx::{lookup, ChainRt, Effect, EffectInstance, ParamSpec, TrackFx};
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

fn chain(effects: Vec<EffectInstance>, enabled: bool, sr: u32, bpm: f64) -> ChainRt {
    let mut c = TrackFx { enabled, chain: effects }.compile().expect("non-empty chain");
    c.prepare(sr, bpm);
    c
}

fn run(c: &mut ChainRt, input: &[f32]) -> Vec<f32> {
    input
        .iter()
        .map(|&x| {
            let mut io = [x, x];
            c.process(&mut io);
            io[0]
        })
        .collect()
}

fn impulse(n: usize) -> Vec<f32> {
    let mut v = vec![0.0; n];
    v[0] = 1.0;
    v
}

fn sine(freq: f32, amp: f32, n: usize, sr: u32) -> Vec<f32> {
    (0..n).map(|i| (std::f32::consts::TAU * freq * i as f32 / sr as f32).sin() * amp).collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn dbv(x: f32) -> f32 {
    20.0 * x.log10()
}

/// A project with one audio item (a noisy test signal) on `track`, master at unity.
fn item_project(track: u32, secs_len: f64, amp: f32) -> (Project, SampleLibrary) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.playlist.tracks = 8;
    let n = (SR as f64 * secs_len) as usize;
    let mut x = 0x1357_9BDFu32;
    let data: Vec<f32> = (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
        })
        .collect();
    let mut lib = SampleLibrary::default();
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(data, SR)));
    let src = p.add_asset("assets/n.wav", "n", secs(secs_len));
    p.add_item(src, track, 0, secs(secs_len));
    (p, lib)
}

#[test]
fn bypassed_chain_renders_bit_identical_to_no_chain() {
    let (p, lib) = item_project(2, 2.0, 0.3);
    let dry = render_project(&p, None, &lib, SR);
    let mut q = p.clone();
    q.playlist.fx.insert(2, TrackFx { enabled: false, chain: vec![inst("delay", &[]), inst("reverb", &[]), inst("distortion", &[])] });
    assert!(dry == render_project(&q, None, &lib, SR), "chain power off = no chain at all");
    // An empty chain, and a chain on a track with no clips, change nothing either.
    let mut r = p.clone();
    r.playlist.fx.insert(2, TrackFx::default());
    r.playlist.fx.insert(5, TrackFx { enabled: true, chain: vec![inst("eq3", &[])] });
    assert!(dry == render_project(&r, None, &lib, SR));
}

#[test]
fn bypassed_effect_is_skipped_bit_exactly() {
    let (p, lib) = item_project(0, 2.0, 0.3);
    let mut a = p.clone();
    a.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![EffectInstance { enabled: false, ..inst("eq3", &[(1, 12.0)]) }, inst("delay", &[])] });
    let mut b = p.clone();
    b.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("delay", &[])] });
    assert!(render_project(&a, None, &lib, SR) == render_project(&b, None, &lib, SR), "[EQ(bypassed), Delay] == [Delay]");
}

#[test]
fn delay_250ms_free_time_lands_at_sample_11025() {
    // Sync = time, 250 ms, no feedback, 100 % wet.
    let mut c = chain(vec![inst("delay", &[(0, 0.0), (1, 250.0), (3, 0.0), (4, 1.0)])], true, SR, 120.0);
    let out = run(&mut c, &impulse(20_000));
    let hits: Vec<usize> = out.iter().enumerate().filter(|(_, v)| v.abs() > 1e-3).map(|(i, _)| i).collect();
    assert_eq!(hits, vec![11_025]);
    assert!((out[11_025] - 1.0).abs() < 1e-6);
}

#[test]
fn delay_3_16_at_120_bpm_is_375_ms_also_at_48k() {
    // Note sync, value "3/16 (1/8D)" (index 6). 48 kHz: 375 ms = 18 000 samples exactly.
    let mut c = chain(vec![inst("delay", &[(0, 1.0), (2, 6.0), (3, 0.0), (4, 1.0)])], true, 48_000, 120.0);
    let out = run(&mut c, &impulse(30_000));
    let at = out.iter().position(|v| v.abs() > 0.5).unwrap();
    assert_eq!(at, 18_000);
    // Tempo follows the project: 3/16 at 90 BPM = 500 ms.
    let mut c = chain(vec![inst("delay", &[(0, 1.0), (2, 6.0), (3, 0.0), (4, 1.0)])], true, 48_000, 90.0);
    assert_eq!(run(&mut c, &impulse(30_000)).iter().position(|v| v.abs() > 0.5), Some(24_000));
}

#[test]
fn feedback_0_5_gives_halving_echoes() {
    let mut c = chain(vec![inst("delay", &[(0, 0.0), (1, 100.0), (3, 0.5), (4, 1.0)])], true, SR, 120.0);
    let out = run(&mut c, &impulse(SR as usize * 2));
    let d = 4410;
    for k in 0..10 {
        let a = out[(k + 1) * d];
        let want = 0.5f32.powi(k as i32);
        assert!((dbv(a) - dbv(want)).abs() <= 0.5, "echo {k}: {a} vs {want}");
    }
    // Feedback is clamped below 1: the loop always decays.
    let mut c = chain(vec![inst("delay", &[(1, 10.0), (3, 5.0), (4, 1.0)])], true, SR, 120.0);
    let tail = run(&mut c, &impulse(SR as usize * 10));
    assert!(peak(&tail[SR as usize * 9..]) < peak(&tail[..SR as usize]));
}

#[test]
fn compressor_static_curve() {
    let run_level = |thr: f32, ratio: f32, in_db: f32| {
        let mut c = chain(vec![inst("compressor", &[(0, thr), (1, ratio), (2, 1.0), (3, 300.0), (4, 0.0)])], true, SR, 120.0);
        let out = run(&mut c, &sine(1000.0, 10f32.powf(in_db / 20.0), SR as usize * 2, SR));
        dbv(peak(&out[SR as usize..]))
    };
    // The brief's case, read literally: a −20 dB sine under a −10 dB threshold is BELOW the
    // threshold, and a downward compressor leaves it alone: −20 dB out.
    assert!((run_level(-10.0, 4.0, -20.0) + 20.0).abs() <= 1.0);
    // The intended 4:1 law, above threshold: 10 dB over a −20 dB threshold → 2.5 dB over.
    let out = run_level(-20.0, 4.0, -10.0);
    assert!((out + 17.5).abs() <= 1.0, "{out} dB");
    // And 0 dB into −10 dB / 4:1 → −7.5 dB.
    assert!((run_level(-10.0, 4.0, 0.0) + 7.5).abs() <= 1.0);
    // Gain-reduction meter.
    let mut c = chain(vec![inst("compressor", &[(0, -20.0), (1, 4.0)])], true, SR, 120.0);
    run(&mut c, &sine(1000.0, 0.316, SR as usize, SR));
    assert!((c.meter(0).unwrap() - 7.5).abs() < 1.0);
}

/// T60 from the energy decay curve (Schroeder backward integration), extrapolated from the
/// −5 … −35 dB range.
fn t60(out: &[f32], sr: u32) -> f32 {
    let mut edc = vec![0.0f64; out.len()];
    let mut acc = 0.0f64;
    for i in (0..out.len()).rev() {
        acc += (out[i] as f64).powi(2);
        edc[i] = acc;
    }
    let e0 = edc[0];
    let at = |db: f64| edc.iter().position(|e| 10.0 * (e / e0).log10() <= db).unwrap();
    let (a, b) = (at(-5.0), at(-35.0));
    ((b - a) as f32 / sr as f32) * 2.0
}

#[test]
fn reverb_decay_2s_reaches_minus_60_db_about_2s_later() {
    let mut c = chain(vec![inst("reverb", &[(0, 0.5), (1, 2.0), (2, 1.0)])], true, SR, 120.0);
    let out = run(&mut c, &impulse(SR as usize * 6));
    let t = t60(&out, SR);
    assert!((t - 2.0).abs() <= 0.4, "T60 {t} s");
    // Ten reverbs on one track still decay and stay finite.
    let mut c = chain((0..10).map(|_| inst("reverb", &[(2, 0.3)])).collect(), true, SR, 120.0);
    let out = run(&mut c, &impulse(SR as usize));
    assert!(out.iter().all(|v| v.is_finite()));
}

#[test]
fn neutral_overdrive_is_transparent() {
    let x = sine(220.0, 0.5, SR as usize / 2, SR);
    let mut c = chain(vec![inst("overdrive", &[(0, 0.0), (1, 1.0), (2, 1.0)])], true, SR, 120.0);
    let y = run(&mut c, &x);
    let worst = x.iter().zip(&y).filter(|(a, _)| a.abs() > 0.05).map(|(a, b)| (dbv(b.abs()) - dbv(a.abs())).abs()).fold(0.0f32, f32::max);
    assert!(worst <= 0.1, "{worst} dB");
}

#[test]
fn bank_1_effects_do_what_they_say() {
    let x = sine(1000.0, 0.5, SR as usize, SR);
    let lvl = |c: &mut ChainRt, x: &[f32]| dbv(peak(&run(c, x)[SR as usize / 2..]));
    // Gain/Pan: −6 dB, hard right.
    let mut c = chain(vec![inst("gain_pan", &[(0, -6.0), (1, 1.0)])], true, SR, 120.0);
    let mut io = [0.5, 0.5];
    c.process(&mut io);
    assert_eq!(io[0], 0.0);
    assert!((dbv(io[1] / 0.5) + 6.0).abs() < 0.01);
    // Filter: 1 kHz through a 200 Hz low-pass is ~−28 dB (12 dB/oct over 2.3 octaves);
    // through a 200 Hz high-pass it passes.
    assert!(lvl(&mut chain(vec![inst("filter", &[(0, 0.0), (1, 200.0)])], true, SR, 120.0), &x) < -30.0);
    assert!((lvl(&mut chain(vec![inst("filter", &[(0, 1.0), (1, 200.0)])], true, SR, 120.0), &x) + 6.0).abs() < 0.5);
    // EQ: +12 dB peak at 1 kHz.
    assert!((lvl(&mut chain(vec![inst("eq3", &[(2, 1000.0), (4, 12.0)])], true, SR, 120.0), &x) - (-6.0 + 12.0)).abs() < 0.5);
    // EQ flat = exact pass-through.
    let mut flat = chain(vec![inst("eq3", &[])], true, SR, 120.0);
    assert!(run(&mut flat, &x) == x);
    // Distortion: hard clip ceiling at full drive; Overdrive saturates towards ±1.
    let hot = sine(100.0, 0.9, SR as usize, SR);
    assert!(peak(&run(&mut chain(vec![inst("distortion", &[(0, 1.0)])], true, SR, 120.0), &hot)) <= 1.0);
    let od = run(&mut chain(vec![inst("overdrive", &[(0, 1.0)])], true, SR, 120.0), &sine(100.0, 0.2, SR as usize, SR));
    assert!(peak(&od) > 0.6 && peak(&od) <= 1.0);
    // Chorus: wet differs from dry, stays bounded.
    let ch = run(&mut chain(vec![inst("chorus", &[(2, 1.0)])], true, SR, 120.0), &x);
    assert!(ch != x && peak(&ch) <= 0.51);
}

#[test]
fn nan_and_inf_never_reach_the_output() {
    let mut x = sine(440.0, 0.3, 4410, SR);
    x[100] = f32::NAN;
    x[200] = f32::INFINITY;
    x[300] = f32::NEG_INFINITY;
    for id in ["gain_pan", "eq3", "filter", "overdrive", "distortion", "compressor", "chorus", "delay", "reverb"] {
        let mut c = chain(vec![inst(id, &[])], true, SR, 120.0);
        let y = run(&mut c, &x);
        assert!(y.iter().all(|v| v.is_finite()), "{id}");
    }
    // End to end: a NaN sample in an item, through a track chain and the master.
    let (mut p, mut lib) = item_project(0, 0.2, 0.3);
    let mut data = lib.get("assets/n.wav").unwrap().data.clone();
    data[500] = f32::NAN;
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(data, SR)));
    p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("delay", &[]), inst("reverb", &[])] });
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("compressor", &[])] };
    assert!(render_project(&p, None, &lib, SR).iter().all(|v| v.is_finite()));
}

#[test]
fn denormal_input_does_not_slow_the_chain_down() {
    let all = || chain(["eq3", "filter", "compressor", "chorus", "delay", "reverb"].iter().map(|id| inst(id, &[])).collect(), true, SR, 120.0);
    let n = SR as usize * 3;
    let tiny: Vec<f32> = (0..n).map(|i| if i % 2 == 0 { 1e-40 } else { -1e-40 }).collect(); // f32 subnormals
    let normal = sine(440.0, 0.3, n, SR);
    let time = |x: &[f32]| {
        let mut c = all();
        let t = std::time::Instant::now();
        let y = run(&mut c, x);
        (t.elapsed(), y)
    };
    let (t_norm, _) = time(&normal);
    let (t_tiny, y) = time(&tiny);
    assert!(y.iter().all(|v| v.is_finite()));
    assert!(t_tiny.as_secs_f64() < t_norm.as_secs_f64() * 3.0 + 0.05, "denormals {t_tiny:?} vs normal {t_norm:?}");
}

fn fx_project() -> (Project, SampleLibrary) {
    let (mut p, lib) = item_project(0, 3.0, 0.2);
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    let b = p.add_channel(|id| Channel::synth(id, "bass", SynthPreset::Bass));
    for i in [0, 4, 8, 12] {
        p.patterns[0].set_step(k, i, Step { on: true, velocity: 1.0, ..Step::default() });
    }
    p.patterns[0].notes.push(Note { channel: b, pitch: 36, start: 0, length: 96, velocity: 0.8, ..Note::default() });
    p.playlist.clips.push(Clip { pattern: 1, track: 1, repeat: 2, ..Clip::default() });
    p.playlist.clips.push(Clip { pattern: 1, track: 2, start_bar: 0, offset: 48, repeat: 2, ..Clip::default() });
    p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("eq3", &[(4, 6.0)]), inst("chorus", &[])] });
    p.playlist.fx.insert(1, TrackFx { enabled: true, chain: vec![inst("compressor", &[]), inst("overdrive", &[]), inst("filter", &[])] });
    p.playlist.fx.insert(2, TrackFx { enabled: true, chain: vec![inst("delay", &[(0, 1.0), (2, 6.0)]), inst("reverb", &[])] });
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("eq3", &[(6, -3.0)]), inst("compressor", &[]), inst("gain_pan", &[(0, -1.0)])] };
    (p, lib)
}

#[test]
fn renders_with_effects_are_deterministic_and_round_trip() {
    let (p, lib) = fx_project();
    let a = render_project(&p, None, &lib, SR);
    let b = render_project(&p, None, &lib, SR);
    assert!(a == b, "bit-identical with effects");
    // Save / load: params exact, same render.
    let q = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(q.playlist.fx, p.playlist.fx);
    assert_eq!(q.master_fx, p.master_fx);
    assert!(render_project(&q, None, &lib, SR) == a);
    // The effects did something.
    let mut dry = p.clone();
    dry.playlist.fx.clear();
    dry.master_fx = TrackFx::default();
    assert!(render_project(&dry, None, &lib, SR) != a);
}

#[test]
fn ten_effects_on_four_tracks_render_60s_well_under_realtime() {
    let (mut p, lib) = fx_project();
    p.playlist.fx.insert(3, TrackFx { enabled: true, chain: vec![inst("distortion", &[]), inst("gain_pan", &[])] });
    let n: usize = p.playlist.fx.values().map(|f| f.chain.len()).sum();
    assert!(n >= 9 && p.playlist.fx.len() == 4);
    // Stretch the arrangement to 60 s (30 bars at 120 BPM).
    p.playlist.clips[0].repeat = 30;
    assert_eq!(p.song_bars(), 30);
    let t = std::time::Instant::now();
    let out = render_project(&p, None, &lib, SR);
    let el = t.elapsed().as_secs_f64();
    assert_eq!(out.len(), SR as usize * 60 * 2);
    assert!(el < 15.0, "60 s rendered in {el:.2} s (must beat 4× realtime)");
}

#[test]
fn unknown_effect_ids_load_as_missing_and_render() {
    let j = r#"{"bpm":120,"playlist":{"tracks":4,"fx":{"1":{"enabled":true,"chain":[
        {"effect_id":"vst3.FabFilter Pro-Q","enabled":true,"params":[0.5,0.25]},
        {"effect_id":"delay","enabled":true,"params":[0,250,8,0.3,0.4]}]}}}}"#;
    let p = Project::from_json(j).unwrap();
    let chain = &p.playlist.fx[&1].chain;
    assert!(chain[0].missing && !chain[1].missing);
    let song = compile(&p, PlayMode::Song, &SampleLibrary::default());
    assert_eq!(song.track_fx[1].as_ref().unwrap().slots.len(), 1, "missing slot bypassed");
    assert!(!render_project(&p, None, &SampleLibrary::default(), SR).is_empty());
    // Saved back unchanged.
    let q = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(q.playlist.fx[&1].chain[0].effect_id, "vst3.FabFilter Pro-Q");
    assert_eq!(q.playlist.fx[&1].chain[0].params, vec![0.5, 0.25]);
}

#[test]
fn bypass_toggled_every_100ms_respects_the_ramp_law() {
    // Full-scale input through a chain whose wet signal is within ±1; the chain power
    // flips every 100 ms exactly as the engine does it (new compiled chain adopting the old one).
    let x = sine(997.0, 1.0, SR as usize * 2, SR);
    // Wet and dry are both smooth but very different (−12 dB): a hard switch would jump by
    // ~0.75 per sample, against the sine's own slope of ~0.14.
    let make = |on: bool| TrackFx { enabled: on, chain: vec![inst("gain_pan", &[(0, -12.0)]), inst("eq3", &[(4, -3.0)])] }.compile().unwrap();
    // Largest sample-to-sample jump of the steady signals (always on / always off).
    let steady_step = |on: bool| {
        let mut c = make(on);
        c.prepare(SR, 120.0);
        let y = run(&mut c, &x);
        y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    let baseline = steady_step(true).max(steady_step(false));
    let mut cur = make(true);
    cur.prepare(SR, 120.0);
    let mut worst = 0.0f32;
    let mut max_step = 0.0f32;
    let mut prev = 0.0f32;
    for (i, &v) in x.iter().enumerate() {
        if i > 0 && i % 4410 == 0 {
            let mut next = make((i / 4410) % 2 == 0);
            let fresh = next.adopt(&mut cur);
            next.prepare_slots(fresh, SR, 120.0);
            cur = next;
        }
        let mut io = [v, v];
        cur.process(&mut io);
        worst = worst.max(io[0].abs());
        max_step = max_step.max((io[0] - prev).abs());
        prev = io[0];
    }
    assert!(dbv(worst) <= 1.0, "peak {} dB", dbv(worst));
    // No click: toggling never makes a jump larger than the steady signals already contain.
    assert!(max_step <= baseline * 1.05, "max step {max_step} vs steady {baseline}");
}

/// Counts processed frames (shared counter).
struct Counting(Arc<AtomicU64>);
impl Effect for Counting {
    fn id(&self) -> &'static str {
        "test.counting"
    }
    fn params(&self) -> &'static [ParamSpec] {
        &[]
    }
    fn prepare(&mut self, _sr: u32) {}
    fn process(&mut self, _io: &mut [f32; 2], _p: &[f32]) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn a_muted_track_s_chain_is_never_processed() {
    let (mut p, lib) = item_project(0, 0.5, 0.3);
    let src = p.playlist.items[0].source_id;
    p.add_item(src, 1, 0, secs(0.5));
    for t in [0, 1] {
        p.playlist.fx.insert(t, TrackFx { enabled: true, chain: vec![inst("gain_pan", &[])] });
    }
    p.playlist.toggle_track_mute(0);
    let mut song = compile_for_export(&p, None, &lib);
    assert!(song.track_fx[0].is_none(), "muted track: no chain compiled");
    let counters: Vec<Arc<AtomicU64>> = (0..2).map(|_| Arc::new(AtomicU64::new(0))).collect();
    for (t, c) in song.track_fx.iter_mut().enumerate().take(2) {
        if let Some(c) = c {
            c.slots[0].effect = Box::new(Counting(counters[t].clone()));
        }
    }
    let mut e = Engine::offline(SR, song);
    e.play();
    let mut buf = vec![0.0f32; 1000 * 2];
    e.render(&mut buf, 2);
    assert_eq!(counters[0].load(Ordering::Relaxed), 0, "muted: not processed");
    assert_eq!(counters[1].load(Ordering::Relaxed), 1000, "audible: every frame");
    // Solo works the same way.
    p.playlist.toggle_track_mute(0);
    p.playlist.toggle_track_solo(0);
    let s = compile_for_export(&p, None, &lib);
    assert!(s.track_fx[0].is_some() && s.track_fx[1].is_none());
}

#[test]
fn master_chain_minus_6db_halves_the_export_peak() {
    let (mut p, lib) = item_project(3, 1.0, 0.4); // peak ≈ 0.4: below the soft-clip knee
    let p0 = peak(&render_project(&p, None, &lib, SR));
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("gain_pan", &[(0, -6.0)])] };
    let p1 = peak(&render_project(&p, None, &lib, SR));
    assert!((dbv(p1 / p0) + 6.0).abs() <= 0.1, "{} dB", dbv(p1 / p0));
    // Track and master chains together.
    p.playlist.fx.insert(3, TrackFx { enabled: true, chain: vec![inst("gain_pan", &[(0, -6.0)])] });
    let p2 = peak(&render_project(&p, None, &lib, SR));
    assert!((dbv(p2 / p0) + 12.0).abs() <= 0.1);
}

#[test]
fn pattern_mode_audio_goes_through_the_master_chain_only() {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let dry = render_project(&p, None, &SampleLibrary::default(), SR);
    p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("gain_pan", &[(0, -60.0)])] });
    assert!(render_project(&p, None, &SampleLibrary::default(), SR) == dry, "no playlist track in pattern mode");
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("gain_pan", &[(0, -6.0)])] };
    let wet = render_project(&p, None, &SampleLibrary::default(), SR);
    assert!((dbv(peak(&wet) / peak(&dry)) + 6.0).abs() < 0.2);
}

#[test]
fn two_effects_of_the_same_type_and_params_at_the_extremes() {
    for id in ["gain_pan", "eq3", "filter", "overdrive", "distortion", "compressor", "chorus", "delay", "reverb"] {
        let def = lookup(id).unwrap();
        let lo: Vec<(usize, f32)> = def.params.iter().enumerate().map(|(i, p)| (i, p.min)).collect();
        let hi: Vec<(usize, f32)> = def.params.iter().enumerate().map(|(i, p)| (i, p.max)).collect();
        let mut c = chain(vec![inst(id, &lo), inst(id, &hi)], true, 48_000, 120.0);
        let y = run(&mut c, &sine(440.0, 0.5, 9600, 48_000));
        assert!(y.iter().all(|v| v.is_finite()), "{id} at min/max");
    }
}
