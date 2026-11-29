//! Guitar phase acceptance tests (headless): the `Pluck` oscillator (Karplus–Strong string) and
//! the guitar factory presets. Tuning by a hand-written Goertzel peak search, decay by the
//! fundamental's level over time, determinism, legacy safety, serialization.

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::envelope::Adsr;
use beatloom_core::instrument::{Instrument, NoteCtx, VoiceState};
use beatloom_core::model::{Channel, Note, Project};
use beatloom_core::polysynth::dsp::PolySynth;
use beatloom_core::polysynth::presets::{factory, find};
use beatloom_core::polysynth::{visible_params, LfoTarget, OscSpec, PluckSpec, Section, SynthPatch, Wave};
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn preset(id: &str) -> SynthPatch {
    find(&format!("factory:{id}"), &[]).unwrap_or_else(|| panic!("factory:{id}")).patch.clone()
}

fn freq(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-300).log10()
}

/// Goertzel amplitude at `f` Hz of `x` (already windowed, f64).
fn goertzel(x: &[f64], f: f64, sr: u32) -> f64 {
    let w = std::f64::consts::TAU * f / sr as f64;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s = v + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() * 2.0 / x.len() as f64
}

fn hann(x: &[f32]) -> Vec<f64> {
    let n = x.len() as f64;
    x.iter().enumerate().map(|(i, &v)| v as f64 * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos()) * 2.0).collect()
}

/// The strongest frequency within ±`cents` of `f0` (0.25-cent steps), Hann-windowed.
fn peak_freq(x: &[f32], f0: f64, cents: f64, sr: u32) -> f64 {
    let w = hann(x);
    let mut best = (f0, -1.0);
    let steps = (cents * 4.0) as i32;
    for k in -steps..=steps {
        let f = f0 * (k as f64 / 4.0 / 1200.0).exp2();
        let a = goertzel(&w, f, sr);
        if a > best.1 {
            best = (f, a);
        }
    }
    best.0
}

fn cents(f: f64, want: f64) -> f64 {
    1200.0 * (f / want).log2()
}

/// Render one voice of `patch` for `secs` (left channel); note-off at `off` seconds.
fn voice_seeded(patch: &SynthPatch, pitch: u8, velocity: f32, secs: f64, off: Option<f64>, sr: u32, seed: u32) -> Vec<f32> {
    let inst = PolySynth::new(patch.clone());
    let mut v = VoiceState::default();
    inst.start(&mut v, &NoteCtx { pitch, velocity, sample_rate: sr as f32, transpose: 0.0, adsr: Adsr::default(), seed: 7, excite_seed: seed });
    let n = (secs * sr as f64) as usize;
    let off = off.map(|s| (s * sr as f64) as usize);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if Some(i) == off {
            v.env.release();
        }
        let mut f = [0.0f32; 2];
        let alive = inst.next(&mut v, &mut f);
        out.push(f[0]);
        if !alive {
            out.resize(n, 0.0);
            break;
        }
    }
    out
}

fn voice(patch: &SynthPatch, pitch: u8, secs: f64, sr: u32) -> Vec<f32> {
    voice_seeded(patch, pitch, 1.0, secs, None, sr, 12345)
}

/// A single plucked string on OSC1 with the given parameters (filter open, sustain 1).
fn string_patch(decay_s: f32, brightness_hz: f32) -> SynthPatch {
    let mut p = SynthPatch::init();
    p.osc[0] = OscSpec { wave: Wave::Pluck, octave: 0, semitone: 0, fine: 0.0, level: 1.0 };
    p.pluck[0] = PluckSpec { decay_s, brightness_hz, hardness_hz: 8000.0, position: 0.12 };
    p
}

/// Level (dB) of the component at `f` in Hann windows of `win` s, hop `win/2`: (centre s, dB).
fn track(x: &[f32], f: f64, win: f64, sr: u32) -> Vec<(f64, f64)> {
    let n = (win * sr as f64) as usize;
    (0..).map(|k| k * n / 2).take_while(|s| s + n <= x.len()).map(|s| ((s + n / 2) as f64 / sr as f64, db(goertzel(&hann(&x[s..s + n]), f, sr)))).collect()
}

/// When the fundamental has fallen 60 dB below its first window (seconds after note-on).
fn minus_60db_time(x: &[f32], f: f64, win: f64, sr: u32) -> f64 {
    let t = track(x, f, win, sr);
    let l0 = t[0].1;
    t.iter().find(|(_, l)| *l <= l0 - 60.0).map(|(c, _)| *c - t[0].0).unwrap_or(f64::INFINITY)
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

// ---------------------------------------------------------------------------------------------
// G1 — the string: tuning, decay, determinism.

#[test]
fn electric_guitar_a4_and_e5_and_bass_e1_are_in_tune_within_10_cents() {
    let gtr = preset("electric-guitar");
    for (note, hz) in [(69u8, 440.0), (76, 659.26)] {
        let x = voice(&gtr, note, 1.5, SR);
        let f = peak_freq(&x[2205..], hz, 60.0, SR);
        assert!(cents(f, hz).abs() <= 10.0, "Electric Guitar {note}: {f:.2} Hz ({:+.1} ct)", cents(f, hz));
        eprintln!("Electric Guitar {note}: {f:.3} Hz ({:+.2} ct)", cents(f, hz));
    }
    let bass = preset("bass-guitar");
    let x = voice(&bass, 28, 4.5, SR);
    let f = peak_freq(&x[2205..], 41.2034, 60.0, SR);
    assert!(cents(f, 41.2034).abs() <= 10.0, "Bass Guitar E1: {f:.3} Hz ({:+.1} ct)", cents(f, 41.2034));
    eprintln!("Bass Guitar E1: {f:.3} Hz ({:+.2} ct)", cents(f, 41.2034));
}

#[test]
fn strings_stay_in_tune_across_the_range_and_at_48khz() {
    // Integer delays would be ~20 cents off at 2 kHz; the fractional, phase-compensated delay is not.
    let p = string_patch(2.0, 8000.0);
    let mut worst = 0.0f64;
    for sr in [44_100u32, 48_000] {
        for note in [33u8, 45, 57, 69, 81, 88, 96, 100] {
            let hz = freq(note as f64);
            let x = voice(&p, note, 1.0, sr);
            let f = peak_freq(&x[sr as usize / 20..], hz, 60.0, sr);
            assert!(cents(f, hz).abs() <= 10.0, "note {note} at {sr}: {:+.1} ct", cents(f, hz));
            worst = worst.max(cents(f, hz).abs());
        }
    }
    eprintln!("worst tuning error A1…E8: {worst:.2} cents");
}

#[test]
fn decay_3s_reaches_minus_60db_at_3s() {
    let p = string_patch(3.0, 6000.0);
    let x = voice(&p, 57, 4.5, SR);
    let t = minus_60db_time(&x, 220.0, 0.1, SR);
    assert!((2.4..=3.6).contains(&t), "−60 dB after {t:.2} s (want 3 s ± 20 %)");
    // The whole output (all partials) is below −60 dBFS by then too.
    let end = (3.6 * SR as f64) as usize;
    let tail = x[end..end + 4410].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(db(tail as f64) < -60.0, "{:.1} dBFS at 3.6 s", db(tail as f64));
    eprintln!("decay 3 s: fundamental −60 dB after {t:.3} s");
}

#[test]
fn palm_mute_250ms_reaches_minus_60db_within_250ms() {
    let p = preset("electric-guitar-palm");
    assert_eq!(p.pluck[0].decay_s, 0.25);
    let x = voice(&p, 52, 0.6, SR); // E3
    let t = minus_60db_time(&x, freq(52.0), 0.02, SR);
    assert!((0.2..=0.3).contains(&t), "−60 dB after {t:.3} s (want 0.25 s ± 20 %)");
    let tail = x[(0.32 * SR as f64) as usize..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(db(tail as f64) < -50.0, "{:.1} dBFS after 320 ms", db(tail as f64));
}

#[test]
fn darker_brightness_makes_partials_from_the_4th_up_at_least_6db_quieter() {
    let dark = voice(&string_patch(3.0, 2500.0), 57, 0.6, SR);
    let bright = voice(&string_patch(3.0, 6000.0), 57, 0.6, SR);
    let (a, b) = (&dark[2205..24255], &bright[2205..24255]); // 50..550 ms
    let (wa, wb) = (hann(a), hann(b));
    // KS partials are slightly inharmonic: take each one's peak within ±40 cents.
    let peak = |w: &[f64], f: f64| (-40..=40).map(|c| goertzel(w, f * (c as f64 / 1200.0).exp2(), SR)).fold(0.0, f64::max);
    for k in 4..=10 {
        let f = 220.0 * k as f64;
        let (d, br) = (db(peak(&wa, f)), db(peak(&wb, f)));
        assert!(br - d >= 6.0, "partial {k}: dark {d:.1} dB vs bright {br:.1} dB");
    }
    let (d1, b1) = (db(peak(&wa, 220.0)), db(peak(&wb, 220.0)));
    assert!((d1 - b1).abs() < 3.0, "the fundamental is about the same: {d1:.1} vs {b1:.1}");
}

#[test]
fn same_seed_renders_identically_and_other_seeds_differ() {
    let p = preset("electric-guitar");
    let a = voice_seeded(&p, 64, 1.0, 0.5, None, SR, 1);
    assert_eq!(a, voice_seeded(&p, 64, 1.0, 0.5, None, SR, 1));
    assert_ne!(a[..2000], voice_seeded(&p, 64, 1.0, 0.5, None, SR, 2)[..2000]);
}

#[test]
fn bass_e1_held_10s_has_no_dc_drift_and_no_nan() {
    let x = voice(&preset("bass-guitar"), 28, 10.0, SR);
    assert!(x.iter().all(|v| v.is_finite()));
    let mean = x.iter().map(|&v| v as f64).sum::<f64>() / x.len() as f64;
    assert!(mean.abs() < 1e-4, "mean {mean:e}");
    // The string itself has rung out by 9 s (decay 4 s); the sub sine (sustain 1.0, as specified)
    // is all that is left while the note is held.
    let mut string_only = preset("bass-guitar");
    string_only.osc[1].level = 0.0;
    let s = voice(&string_only, 28, 10.0, SR);
    assert!(s[9 * SR as usize..].iter().all(|v| v.abs() < 1e-3), "string rung out by 9 s");
    let mean = s.iter().map(|&v| v as f64).sum::<f64>() / s.len() as f64;
    assert!(mean.abs() < 1e-4, "string alone: mean {mean:e}");
    let sub = x[9 * SR as usize..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((sub - 0.25).abs() < 0.01, "sub sine only: {sub}");
}

// ---------------------------------------------------------------------------------------------
// G2 — voice lifecycle, engine, edge cases.

fn engine_with(patch: SynthPatch) -> (Engine, Project) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.add_user_channel(|id| Channel::poly_synth(id, "Gtr", patch, None));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    (e, p)
}

fn run(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for c in out.chunks_mut(512 * 2) {
        e.render(c, 2);
    }
    out.iter().step_by(2).copied().collect()
}

#[test]
fn the_same_note_at_two_times_gets_different_bursts_and_still_renders_reproducibly() {
    let mut p = preset("electric-guitar");
    p.pluck[0].decay_s = 0.1;
    let render = || {
        let (mut e, _) = engine_with(p.clone());
        e.trigger(0, 64, 1.0, (0.2 * SR as f64) as i64);
        let a = run(&mut e, SR as usize);
        e.trigger(0, 64, 1.0, (0.2 * SR as f64) as i64);
        let b = run(&mut e, SR as usize);
        (a, b)
    };
    let (a, b) = render();
    assert!(a[..2000].iter().any(|v| v.abs() > 0.05));
    assert_ne!(a[..2000], b[..2000], "no machine-gun: the second pluck is a new burst");
    assert_eq!(render(), (a, b), "but the render is reproducible");
}

#[test]
fn note_off_during_the_ring_hands_over_to_the_release_without_a_click() {
    let p = preset("electric-guitar");
    let x = voice_seeded(&p, 57, 1.0, 1.5, Some(0.5), SR, 99);
    let off = (0.5 * SR as f64) as usize;
    let before = max_step(&x[off - 2205..off]);
    let after = max_step(&x[off..off + 2205]);
    assert!(after <= before * 1.01 + 1e-6, "release step {after} > ringing step {before}");
    // The release (300 ms to −60 dB) has silenced the voice well before 1.5 s.
    assert!(x[(1.2 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3));
}

#[test]
fn stealing_a_ringing_string_ramps_it_out_without_a_click() {
    let mut p = preset("electric-guitar");
    p.polyphony = 1;
    let (mut e, _) = engine_with(p);
    e.trigger(0, 45, 1.0, -1);
    let ring = run(&mut e, SR as usize / 2);
    // The steal: the old string fades over 64 samples while the new burst starts.
    e.trigger(0, 47, 1.0, -1);
    let x = run(&mut e, 4096);
    assert_eq!(e.voice_pitches(0), vec![47]);
    // The ringing string's steepest step, plus the new pluck's own (a fresh burst, peak 1).
    let fresh = {
        let (mut f, _) = engine_with({
            let mut q = preset("electric-guitar");
            q.polyphony = 1;
            q
        });
        run(&mut f, ring.len());
        f.trigger(0, 47, 1.0, -1);
        max_step(&run(&mut f, 4096)[..64])
    };
    let old = max_step(&ring[ring.len() - 2205..]);
    assert!(max_step(&x[..64]) <= old + fresh + 1e-4, "steal {} > {old} + {fresh}", max_step(&x[..64]));
}

#[test]
fn retrigger_mid_ring_restarts_the_string_with_a_new_burst() {
    let mut p = preset("electric-guitar");
    p.mono = true;
    let (mut e, _) = engine_with(p);
    e.trigger(0, 57, 1.0, -1);
    let a = run(&mut e, SR as usize / 4);
    e.trigger(0, 57, 1.0, -1);
    let b = run(&mut e, SR as usize / 4);
    assert_eq!(e.voice_pitches(0).len(), 1);
    assert!(b.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    // The new burst sounds at full strength again (the old string had decayed).
    let lvl = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32;
    assert!(lvl(&b[200..2400]) > lvl(&a[a.len() - 2200..]) * 1.5);
}

#[test]
fn glide_across_a_fifth_bends_the_string_and_stays_stable() {
    let mut p = preset("electric-guitar");
    p.mono = true;
    p.legato = true;
    p.glide_ms = 200.0;
    let (mut e, _) = engine_with(p);
    e.trigger(0, 57, 1.0, -1); // A3
    run(&mut e, SR as usize / 4);
    e.trigger(0, 64, 1.0, -1); // E4, legato: the same string bends
    let x = run(&mut e, SR as usize);
    assert!(x.iter().all(|v| v.is_finite() && v.abs() < 2.0), "stable");
    let f = peak_freq(&x[(0.4 * SR as f64) as usize..], 329.63, 300.0, SR);
    assert!(cents(f, 329.63).abs() <= 10.0, "arrives at E4: {f:.1} Hz");
    let early = peak_freq(&x[..2205], 261.0, 700.0, SR);
    assert!(early < 300.0, "starts low and bends up: {early:.1} Hz in the first 50 ms");
}

#[test]
fn layered_strings_pluck_plus_sub_and_velocity() {
    // Two plucked slots, 7 cents apart: both sound, each with its own burst (a chorus-like beat).
    let mut p = string_patch(2.0, 6000.0);
    p.osc[1] = OscSpec { wave: Wave::Pluck, octave: 0, semitone: 0, fine: 7.0, level: 1.0 };
    let x = voice(&p, 57, 1.0, SR);
    assert!(x.iter().all(|v| v.is_finite() && v.abs() < 3.0));
    // Bass Guitar: the sub sine adds steady weight at the fundamental under the string.
    let bass = preset("bass-guitar");
    let mut no_sub = bass.clone();
    no_sub.osc[1].level = 0.0;
    let (a, b) = (voice(&bass, 40, 2.0, SR), voice(&no_sub, 40, 2.0, SR));
    let late = |x: &[f32]| goertzel(&hann(&x[SR as usize..]), freq(40.0), SR);
    assert!(late(&a) > late(&b) * 1.5, "sub weight");
    // Velocity 0.25 at full sensitivity is 12 dB down (the string is linear).
    let mut full = preset("electric-guitar");
    full.velocity_sensitivity = 1.0;
    let hi = voice_seeded(&full, 57, 1.0, 0.3, None, SR, 5);
    let lo = voice_seeded(&full, 57, 0.25, 0.3, None, SR, 5);
    for (h, l) in hi.iter().zip(&lo).skip(10) {
        assert!((h * 0.25 - l).abs() <= 1e-6, "{h} {l}");
    }
}

#[test]
fn edge_settings_lfo_release_zero_extremes_and_a_flood() {
    // LFO on the cutoff of a plucked string, release at its minimum, C0 and B8.
    let mut p = preset("electric-guitar");
    p.filter.cutoff_hz = 2000.0;
    p.lfo = beatloom_core::polysynth::LfoSpec { wave: Wave::Sine, rate_hz: 6.0, depth: 1.0, target: LfoTarget::Cutoff };
    p.amp_env.release = 0.0;
    let p = p.sanitized();
    for note in [12u8, 24, 107, 119] {
        let x = voice_seeded(&p, note, 1.0, 1.0, Some(0.5), SR, 3);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0), "note {note}");
        assert!(x[(0.55 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3), "release 1 ms ends it, note {note}");
    }
    // 100 note-ons in 10 ms: the pool survives, the limit holds.
    let (mut e, _) = engine_with(preset("electric-guitar"));
    for k in 0..100 {
        e.trigger(0, 30 + (k % 60) as u8, 1.0, -1);
        run(&mut e, 4);
    }
    let x = run(&mut e, 4410);
    assert!(e.voice_pitches(0).len() <= 8);
    assert!(x.iter().all(|v| v.is_finite()));
}

#[test]
fn string_controls_show_only_for_pluck_slots() {
    let mut p = SynthPatch::init();
    let keys = |p: &SynthPatch, s: Section| visible_params(s, p).map(|x| x.key).collect::<Vec<_>>();
    assert!(!keys(&p, Section::Osc1).iter().any(|k| k.contains("pluck")));
    p.osc[0].wave = Wave::Pluck;
    assert_eq!(keys(&p, Section::Osc1).iter().filter(|k| k.contains(".pluck.")).count(), 4);
    assert!(!keys(&p, Section::Osc2).iter().any(|k| k.contains("pluck")), "only the pluck slot");
    // The wave select offers Pluck for oscillators; the LFO never does.
    let wave = beatloom_core::polysynth::param("osc1.wave").unwrap();
    let lfo = beatloom_core::polysynth::param("lfo.wave").unwrap();
    let labels = |p: &beatloom_core::polysynth::PatchParam| match p.spec.kind { beatloom_core::fx::ParamKind::Choice(l) => l.to_vec(), _ => vec![] };
    assert!(labels(wave).contains(&"Pluck") && !labels(lfo).contains(&"Pluck"));
}

#[test]
fn sixteen_pluck_voices_render_60s_under_4x_realtime() {
    let mut p = preset("electric-guitar");
    p.polyphony = 16;
    p.pluck[0].decay_s = 8.0;
    let (mut e, _) = engine_with(p);
    for k in 0..16 {
        e.trigger(0, 28 + 3 * k as u8, 0.8, -1);
    }
    let t = std::time::Instant::now();
    let mut buf = vec![0.0f32; 1024];
    for _ in 0..(60 * SR as usize / 512) {
        e.render(&mut buf, 2);
    }
    let el = t.elapsed().as_secs_f64();
    assert_eq!(e.voice_pitches(0).len(), 16);
    assert!(el < 15.0, "60 s took {el:.2} s (must be under 15 s = 4× realtime)");
    eprintln!("60 s of 16 pluck voices: {el:.2} s");
}

// ---------------------------------------------------------------------------------------------
// Determinism of whole projects, legacy safety, serialization.

fn guitar_project() -> Project {
    let mut p = Project::empty();
    p.bpm = 100.0;
    for (i, id) in ["electric-guitar", "bass-guitar", "electric-guitar-palm", "bass-guitar-mute"].into_iter().enumerate() {
        let pr = find(&format!("factory:{id}"), &[]).unwrap().clone();
        let ch = p.add_user_channel(|cid| Channel::poly_synth(cid, pr.name.clone(), pr.patch.clone(), Some(pr.id.clone())));
        let base = if i % 2 == 0 { 52 } else { 28 };
        for k in 0..4u32 {
            // The same pitch repeats: every repeat must still be a fresh burst.
            p.patterns[0].notes.push(Note { channel: ch, pitch: base + (k % 2) as u8 * 7, start: k * 48 + i as u32 * 3, length: 40, velocity: 0.6 + 0.1 * k as f32, ..Default::default() });
        }
    }
    p
}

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

#[test]
fn the_same_guitar_project_renders_bit_identical_wavs() {
    use beatloom_core::render::{render_project, wav_bytes, BitDepth};
    let lib = SampleLibrary::default();
    let p = guitar_project();
    let a = render_project(&p, None, &lib, SR);
    let b = render_project(&p, None, &lib, SR);
    assert!(wav_bytes(&a, SR, BitDepth::TwentyFour) == wav_bytes(&b, SR, BitDepth::TwentyFour));
    assert!(a.iter().any(|v| v.abs() > 0.05), "the guitars sound");
    assert!(render_project(&Project::from_json(&p.to_json()).unwrap(), None, &lib, SR) == a, "save / load keeps the render");
    // Golden for this phase onwards (recorded on first run).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/guitar_bit_identity.json");
    let fp = fingerprint(&a);
    if std::env::var_os("BEATLOOM_BLESS_BITS").is_some() || !path.exists() {
        std::fs::write(&path, format!("\"{fp}\"\n")).unwrap();
    }
    assert_eq!(serde_json::from_str::<String>(&std::fs::read_to_string(&path).unwrap()).unwrap(), fp);
}

#[test]
fn a_pluck_patch_round_trips_exactly_and_old_patches_save_unchanged() {
    for pr in factory() {
        let json = serde_json::to_string(&pr.patch).unwrap();
        let back: SynthPatch = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pr.patch, "{}", pr.name);
        // Patches without strings never write the new field: byte-identical to before.
        let has_pluck = pr.patch.osc.iter().any(|o| o.wave == Wave::Pluck);
        assert_eq!(json.contains("\"pluck\":["), has_pluck, "{}", pr.name);
    }
    let mut p = string_patch(1.234_567, 3210.5);
    p.pluck[0].position = 0.333;
    let back = beatloom_core::polysynth::PatchField::new(p.clone());
    let s = serde_json::to_string(&back).unwrap();
    assert_eq!(serde_json::from_str::<beatloom_core::polysynth::PatchField>(&s).unwrap().patch, Some(p));
    // An app from before this phase has no "pluck" wave: its strict wave enum rejects the patch,
    // which its PatchField keeps verbatim and plays as INIT (the unknown-value policy, tested in
    // polysynth.rs `missing_presets_and_unknown_waves_load_as_missing_and_play_init`).
    #[derive(serde::Deserialize, Debug)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OldWave {
        Sine,
        Triangle,
        Saw,
        Square,
    }
    assert!(serde_json::from_str::<OldWave>("\"pluck\"").is_err());
    assert!(s.contains("\"wave\":\"pluck\""));
}

#[test]
fn projects_from_before_this_phase_render_as_recorded() {
    // The legacy and poly-synth goldens (recorded before this phase) are checked in polysynth.rs;
    // here: a pre-phase project file loads with no strings anywhere and default string params.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let old = Project::from_json(&std::fs::read_to_string(dir.join("pre_mixer_project.json")).unwrap()).unwrap();
    assert!(old.channels.iter().filter_map(|c| c.synth_patch()).all(|p| p.pluck == [PluckSpec::default(); 3]));
    for pr in factory().iter().take(8) {
        assert!(pr.patch.osc.iter().all(|o| o.wave != Wave::Pluck), "{} never selects pluck", pr.name);
    }
}
