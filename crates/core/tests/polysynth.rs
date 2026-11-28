//! Poly-synth acceptance tests (headless): spectra by Goertzel (single-bin DFT, hand-written),
//! envelope shapes, filter, LFO, voices, glide, determinism, legacy bit-identity.

use beatloom_core::envelope::Adsr;
use beatloom_core::instrument::{Instrument, NoteCtx, VoiceState};
use beatloom_core::polysynth::dsp::PolySynth;
use beatloom_core::polysynth::{FilterKind, OscSpec, SynthPatch, Wave};

const SR: u32 = 44_100;

/// Goertzel: amplitude (peak, linear) of the sinusoid at `freq` Hz in `x`.
fn goertzel(x: &[f32], freq: f64, sr: u32) -> f64 {
    let w = std::f64::consts::TAU * freq / sr as f64;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s = v as f64 + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let power = s1 * s1 + s2 * s2 - c * s1 * s2;
    2.0 * power.max(0.0).sqrt() / x.len() as f64
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-300).log10()
}

fn freq(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// Render one voice of `patch` (left channel) for `secs`; note-off after `off` seconds.
fn voice(patch: &SynthPatch, pitch: u8, velocity: f32, secs: f64, off: Option<f64>, sr: u32) -> Vec<f32> {
    let inst = PolySynth::new(patch.clone());
    let mut v = VoiceState::default();
    inst.start(&mut v, &NoteCtx { pitch, velocity, sample_rate: sr as f32, transpose: 0.0, adsr: Adsr::default(), seed: 7 });
    let n = (secs * sr as f64) as usize;
    let off = off.map(|s| (s * sr as f64) as usize);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if Some(i) == off {
            v.env.release();
        }
        let mut f = [0.0f32; 2];
        if !inst.next(&mut v, &mut f) {
            out.resize(n, 0.0);
            break;
        }
        out.push(f[0]);
    }
    out
}

fn one_osc(wave: Wave) -> SynthPatch {
    let mut p = SynthPatch::init();
    p.osc[0] = OscSpec { wave, octave: 0, semitone: 0, fine: 0.0, level: 1.0 };
    p
}

// ---------------------------------------------------------------------------------------------
// S1 — oscillators, polyBLEP, envelopes.

#[test]
fn sine_a4_dominates_and_neighbour_semitones_are_40db_down() {
    let x = voice(&SynthPatch::init(), 69, 1.0, 10.0, None, SR);
    let a = goertzel(&x, 440.0, SR);
    assert!((db(a) - 0.0).abs() < 0.1, "A4 at full scale: {:.2} dB", db(a));
    for n in [68.0, 70.0] {
        let b = goertzel(&x, freq(n), SR);
        assert!(db(a) - db(b) >= 40.0, "semitone {n}: {:.1} dB below", db(a) - db(b));
    }
}

#[test]
fn saw_harmonics_fall_6db_per_octave() {
    let x = voice(&one_osc(Wave::Saw), 69, 1.0, 2.0, None, SR);
    let x = &x[SR as usize / 10..];
    let h1 = goertzel(x, 440.0, SR);
    for n in 1..=10 {
        let h = goertzel(x, 440.0 * n as f64, SR);
        let want = -20.0 * (n as f64).log10();
        let got = db(h) - db(h1);
        assert!((got - want).abs() <= 1.5, "harmonic {n}: {got:.2} dB, ideal {want:.2}");
    }
}

#[test]
fn saw_at_c7_aliases_stay_below_minus_40dbfs() {
    // C7 = MIDI 96 = 2093.0 Hz. Harmonics n·f above Nyquist fold to 44100 − n·f.
    let f = freq(96.0);
    let x = voice(&one_osc(Wave::Saw), 96, 1.0, 2.0, None, SR);
    let x = &x[SR as usize / 10..];
    let mut worst = f64::MIN;
    for n in 1.. {
        let h = n as f64 * f;
        if h <= SR as f64 / 2.0 {
            continue;
        }
        if h >= SR as f64 {
            break;
        }
        let alias = SR as f64 - h;
        let a = db(goertzel(x, alias, SR));
        worst = worst.max(a);
        assert!(a < -40.0, "alias of harmonic {n} at {alias:.0} Hz: {a:.1} dBFS");
    }
    eprintln!("worst alias {worst:.1} dBFS");
}

#[test]
fn square_has_odd_harmonics_only_falling_6db_per_octave() {
    let x = voice(&one_osc(Wave::Square), 57, 1.0, 2.0, None, SR); // A3 = 220 Hz
    let x = &x[SR as usize / 10..];
    let h1 = goertzel(x, 220.0, SR);
    for n in 1..=9 {
        let h = goertzel(x, 220.0 * n as f64, SR);
        if n % 2 == 1 {
            let want = -20.0 * (n as f64).log10();
            assert!((db(h) - db(h1) - want).abs() <= 1.5, "odd harmonic {n}: {:.2}", db(h) - db(h1));
        } else {
            assert!(db(h1) - db(h) >= 50.0, "even harmonic {n} only {:.1} dB down", db(h1) - db(h));
        }
    }
}

#[test]
fn attack_reaches_full_level_on_time_and_release_reaches_minus_60db() {
    let mut p = SynthPatch::init();
    p.amp_env = Adsr { attack: 0.1, decay: 0.001, sustain: 1.0, release: 0.25 };
    // DC-like probe: a 1 Hz sine starting at phase 0.25 would be awkward; use the envelope of a
    // 2 kHz sine (peak per 1 ms window).
    let x = voice(&p, 107, 1.0, 1.0, Some(0.5), SR); // B7 ≈ 3951 Hz
    let win = |t: f64| {
        let i = (t * SR as f64) as usize;
        x[i.saturating_sub(22)..i + 22].iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let block = 512.0 / SR as f64;
    assert!(win(0.1 - block - 0.001) < 0.99, "not yet full before 100 ms − one block");
    assert!(win(0.1 + block) > 0.999, "full at 100 ms + one block: {}", win(0.1 + block));
    assert!(win(0.05) > 0.45 && win(0.05) < 0.55, "linear attack: half way at 50 ms");
    // 250 ms after note-off: ≤ −60 dBFS.
    let after = &x[((0.75 + 0.0005) * SR as f64) as usize..];
    let peak = after.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(db(peak as f64) <= -60.0, "{:.1} dBFS 250 ms after note-off", db(peak as f64));
}

#[test]
fn note_off_during_attack_releases_from_the_current_value_without_a_click() {
    use beatloom_core::polysynth::dsp::ExpEnv;
    let sr = SR as f32;
    let a = Adsr { attack: 0.1, decay: 0.1, sustain: 0.8, release: 0.25 };
    let mut e = ExpEnv::default();
    e.start(&a, sr);
    let mut prev = 0.0;
    let mut max_delta = 0.0f64;
    let mut levels = Vec::new();
    for i in 0..(0.3 * SR as f64) as usize {
        if i == (0.04 * SR as f64) as usize {
            e.release(); // at 40 % of the attack
        }
        let v = e.next();
        max_delta = max_delta.max((v - prev).abs());
        levels.push(v);
        prev = v;
    }
    let at_off = levels[(0.04 * SR as f64) as usize - 1];
    assert!((at_off - 0.4).abs() < 1e-3, "{at_off}");
    // The release starts from 0.4 (not from 1 or the sustain): the next value is one release step.
    let next = levels[(0.04 * SR as f64) as usize];
    assert!(next < at_off && at_off - next < 1e-3, "{at_off} → {next}");
    // No inter-sample jump larger than the larger of the two ramp steps.
    let release_step = at_off * (1.0 - beatloom_core::polysynth::dsp::exp_mul(0.25, sr));
    assert!(max_delta <= e.attack_step().max(release_step) + 1e-12, "max delta {max_delta}");
    // Retrigger restarts from 0.
    e.start(&a, sr);
    assert!(e.next() <= e.attack_step() + 1e-12);
}

#[test]
fn edge_settings_are_bounded_and_silent_where_they_should_be() {
    // All levels zero: silence, no NaN.
    let mut p = SynthPatch::init();
    p.osc[0].level = 0.0;
    let x = voice(&p, 60, 1.0, 0.2, None, SR);
    assert!(x.iter().all(|v| *v == 0.0));
    // C0 and B8 with ±2 octaves and ±100 cents on every oscillator: finite, bounded.
    let mut p = SynthPatch::init();
    for (k, w) in [Wave::Saw, Wave::Square, Wave::Triangle].into_iter().enumerate() {
        p.osc[k] = OscSpec { wave: w, octave: if k == 0 { 2 } else { -2 }, semitone: 12, fine: if k == 1 { -100.0 } else { 100.0 }, level: 1.0 };
    }
    for pitch in [12u8, 119, 0, 127] {
        let x = voice(&p, pitch, 1.0, 0.3, Some(0.2), SR);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 3.5), "pitch {pitch}");
    }
    // Release 0 is clamped to 1 ms: the fade takes ≥ 44 samples, no step.
    let mut p = SynthPatch::init();
    p.amp_env.release = 0.0;
    let x = voice(&p, 33, 1.0, 0.3, Some(0.2), SR); // 55 Hz: slow wave, steps would show
    let i = (0.2 * SR as f64) as usize;
    let d = x[i - 1..i + 60].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(d < 0.05, "release-0 delta {d}");
    // 48 kHz: times in ms convert with the project rate.
    let mut p = SynthPatch::init();
    p.amp_env.attack = 0.1;
    let x = voice(&p, 107, 1.0, 0.3, None, 48_000);
    let i = (0.1 * 48_000.0) as usize + 512;
    assert!(x[i..i + 48].iter().fold(0.0f32, |m, v| m.max(v.abs())) > 0.98);
    let j = (0.05 * 48_000.0) as usize;
    let half = x[j - 24..j + 24].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((half - 0.5).abs() < 0.03, "48 kHz half-attack {half}");
}
