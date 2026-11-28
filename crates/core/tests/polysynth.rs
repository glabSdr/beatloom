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

// ---------------------------------------------------------------------------------------------
// S2 — filter, filter env, key track, velocity, LFO, voices, mono / legato / glide.

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::model::{Channel, Project};
use beatloom_core::polysynth::LfoTarget;
use beatloom_core::SampleLibrary;

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn lp_500hz_on_a_440hz_saw_is_12db_per_octave() {
    // A 440 Hz saw has no 1 kHz partial; the first partial above 1 kHz is the 3rd (1320 Hz).
    let dry = voice(&one_osc(Wave::Saw), 69, 1.0, 1.0, None, SR);
    let mut p = one_osc(Wave::Saw);
    p.filter.cutoff_hz = 500.0;
    let wet = voice(&p, 69, 1.0, 1.0, None, SR);
    let att = |hz: f64| db(goertzel(&dry[4410..], hz, SR)) - db(goertzel(&wet[4410..], hz, SR));
    assert!(att(1320.0) >= 12.0, "3rd partial (1320 Hz) only {:.1} dB down", att(1320.0));
    // Well above the cutoff the slope is 12 dB per octave (1760 → 3520 Hz).
    let slope = att(3520.0) - att(1760.0);
    assert!((slope - 12.0).abs() <= 1.5, "slope {slope:.2} dB/oct");
    // The fundamental, just below the cutoff, loses what a Butterworth loses there:
    // 10·log10(1 + (440/500)⁴) = 2.04 dB.
    assert!((att(440.0) - 2.04).abs() < 0.5, "fundamental {:.2} dB", att(440.0));
    // High-pass mirrors it.
    p.filter.kind = FilterKind::HighPass;
    p.filter.cutoff_hz = 2000.0;
    let hp = voice(&p, 69, 1.0, 1.0, None, SR);
    assert!(db(goertzel(&dry[4410..], 440.0, SR)) - db(goertzel(&hp[4410..], 440.0, SR)) >= 20.0);
}

#[test]
fn maximum_resonance_stays_bounded_and_never_self_oscillates() {
    let mut p = one_osc(Wave::Saw);
    p.osc[1] = OscSpec { wave: Wave::Square, octave: 1, semitone: 7, fine: 100.0, level: 1.0 };
    p.noise_level = 1.0;
    p.filter = beatloom_core::polysynth::FilterSpec { kind: FilterKind::LowPass, cutoff_hz: 300.0, q: 1.0, env_amount: 8.0, key_track: 1.0 };
    p.filter_env = Adsr { attack: 0.001, decay: 0.05, sustain: 0.0, release: 0.05 };
    p.lfo = beatloom_core::polysynth::LfoSpec { wave: Wave::Square, rate_hz: 20.0, depth: 1.0, target: LfoTarget::Cutoff };
    for pitch in [12u8, 60, 108, 127] {
        let x = voice(&p, pitch, 1.0, 1.0, Some(0.6), SR);
        assert!(x.iter().all(|v| v.is_finite()), "pitch {pitch}: NaN");
        assert!(peak(&x) <= 8.0, "pitch {pitch}: peak {}", peak(&x));
    }
    // No self-oscillation: mid-note, the input is removed (every level edited to 0; the voice
    // ramps there in 5 ms). With the amp envelope still fully open, the filter output dies away.
    let mut held = p.clone();
    held.lfo.depth = 0.0;
    held.amp_env = Adsr { attack: 0.001, decay: 0.001, sustain: 1.0, release: 1.0 };
    let a = PolySynth::new(held.clone());
    let mut silent = held.clone();
    silent.osc[0].level = 0.0;
    silent.osc[1].level = 0.0;
    silent.noise_level = 0.0;
    let b = PolySynth::new(silent);
    let mut v = VoiceState::default();
    a.start(&mut v, &NoteCtx { pitch: 60, velocity: 1.0, sample_rate: SR as f32, transpose: 0.0, adsr: Adsr::default(), seed: 3 });
    let mut f = [0.0f32; 2];
    for _ in 0..SR / 2 {
        a.next(&mut v, &mut f);
    }
    let mut tail = Vec::new();
    for _ in 0..SR / 2 {
        assert!(b.next(&mut v, &mut f), "voice still held");
        tail.push(f[0]);
    }
    assert!(peak(&tail[..2205]) > 0.0);
    assert!(peak(&tail[SR as usize / 5..]) < 1e-6, "resonance rings on by itself: {}", peak(&tail[SR as usize / 5..]));
    // With no input at all, maximum resonance produces nothing.
    p.osc[0].level = 0.0;
    p.osc[1].level = 0.0;
    p.noise_level = 0.0;
    assert_eq!(peak(&voice(&p, 60, 1.0, 0.5, None, SR)), 0.0);
    // LFO 20 Hz at maximum depth on every target: bounded, finite.
    for target in LfoTarget::ALL {
        let mut q = SynthPatch::init();
        q.lfo = beatloom_core::polysynth::LfoSpec { wave: Wave::Saw, rate_hz: 20.0, depth: 1.0, target };
        let x = voice(&q, 69, 1.0, 0.5, None, SR);
        // Pitch and amp cannot raise the level; a cutoff slammed by a 20 Hz saw makes the
        // time-varying biquad overshoot a little, never more than a few dB.
        let limit = if target == LfoTarget::Cutoff { 1.5 } else { 1.0 + 1e-6 };
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= limit), "{target:?}: peak {}", peak(&x));
    }
}

#[test]
fn velocity_quarter_is_12db_down_at_full_sensitivity() {
    let p = SynthPatch::init();
    let loud = peak(&voice(&p, 69, 1.0, 0.3, None, SR)[4410..]);
    let soft = peak(&voice(&p, 69, 0.25, 0.3, None, SR)[4410..]);
    let ratio = db(loud as f64) - db(soft as f64);
    assert!((ratio - db(4.0)).abs() <= 0.5, "ratio {ratio:.2} dB, want 12.04");
    let mut flat = p.clone();
    flat.velocity_sensitivity = 0.0;
    assert_eq!(peak(&voice(&flat, 69, 0.25, 0.3, None, SR)), peak(&voice(&flat, 69, 1.0, 0.3, None, SR)), "sensitivity 0 ignores velocity");
}

#[test]
fn key_track_and_filter_envelope_move_the_cutoff() {
    // Brightness = 3rd harmonic relative to the fundamental.
    let bright = |p: &SynthPatch, pitch: u8, from: f64, to: f64| {
        let x = voice(p, pitch, 1.0, to, None, SR);
        let x = &x[(from * SR as f64) as usize..];
        let f = freq(pitch as f64);
        db(goertzel(x, 3.0 * f, SR)) - db(goertzel(x, f, SR))
    };
    let mut p = one_osc(Wave::Saw);
    p.filter.cutoff_hz = 400.0;
    // Key track 0: an octave higher note is darker (its partials sit further above the cutoff).
    let (lo, hi) = (bright(&p, 57, 0.1, 0.5), bright(&p, 69, 0.1, 0.5));
    assert!(hi < lo - 6.0, "kt 0: {lo:.1} vs {hi:.1}");
    // Key track 100 %: the cutoff follows the note, brightness stays the same.
    p.filter.key_track = 1.0;
    let (lo, hi) = (bright(&p, 57, 0.1, 0.5), bright(&p, 69, 0.1, 0.5));
    assert!((hi - lo).abs() < 1.0, "kt 100 %: {lo:.1} vs {hi:.1}");
    // Filter envelope: +4 octaves decaying to 0 → bright at the start, dark at the end.
    let mut e = one_osc(Wave::Saw);
    e.filter.cutoff_hz = 300.0;
    e.filter.env_amount = 4.0;
    e.filter_env = Adsr { attack: 0.001, decay: 0.3, sustain: 0.0, release: 0.1 };
    let start = bright(&e, 57, 0.0, 0.05);
    let end = bright(&e, 57, 0.6, 1.0);
    assert!(start > end + 10.0, "env opens then closes: {start:.1} → {end:.1}");
    // Negative amount closes the filter instead (slow decay, so the first 50 ms are closed).
    e.filter.cutoff_hz = 4000.0;
    e.filter.env_amount = -4.0;
    e.filter_env.decay = 3.0;
    assert!(bright(&e, 57, 0.0, 0.05) < bright(&e, 57, 0.6, 1.0) - 10.0);
}

fn zero_crossings(x: &[f32]) -> usize {
    x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
}

#[test]
fn lfo_pitch_vibrato_moves_the_frequency_by_its_depth() {
    let mut p = SynthPatch::init();
    p.lfo = beatloom_core::polysynth::LfoSpec { wave: Wave::Square, rate_hz: 1.0, depth: 1.0, target: LfoTarget::Pitch };
    // Square LFO: first half second +100 cents, second half −100 cents.
    let x = voice(&p, 69, 1.0, 1.0, None, SR);
    let up = zero_crossings(&x[2205..19845]) as f64 / 0.4;
    let down = zero_crossings(&x[24255..41895]) as f64 / 0.4;
    assert!((up - freq(70.0)).abs() < 5.0, "up {up}");
    assert!((down - freq(68.0)).abs() < 5.0, "down {down}");
}

/// A poly-synth channel in a live (offline) engine.
fn engine_with(patch: SynthPatch) -> (Engine, Project) {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.add_user_channel(|id| Channel::poly_synth(id, "Poly", patch, None));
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
fn eight_note_chord_sounds_eight_voices_and_a_ninth_steals_the_oldest_smoothly() {
    let mut patch = SynthPatch::init();
    patch.osc[0].level = 0.1;
    let (mut e, _) = engine_with(patch);
    for (k, pitch) in [48u8, 52, 55, 59, 60, 64, 67, 71].into_iter().enumerate() {
        e.trigger(0, pitch, 1.0, -1);
        run(&mut e, 64 + k);
    }
    assert_eq!(e.voice_pitches(0).len(), 8);
    let before = run(&mut e, 2048);
    e.trigger(0, 74, 1.0, -1);
    let after = run(&mut e, 2048);
    assert_eq!(e.voice_pitches(0), vec![52, 55, 59, 60, 64, 67, 71, 74], "the oldest (48) was stolen");
    assert_eq!(e.active_voices(), 8, "its fade-out has finished");
    // Ramped out: no sample step larger than the chord's own steepest slope (+ a small margin).
    // Ramped out, no click: no sample step beyond the sum of every sounding sine's steepest
    // slope (2π·f·A per sample) plus the stolen voice's fade step (A / 64).
    let amp = 0.1f32;
    let slope = |pitches: &[u8]| pitches.iter().map(|&n| std::f32::consts::TAU * freq(n as f64) as f32 * amp / SR as f32).sum::<f32>();
    let bound = slope(&[48, 52, 55, 59, 60, 64, 67, 71, 74]) + amp / 64.0;
    let normal = before.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let at_steal = after.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(normal <= slope(&[48, 52, 55, 59, 60, 64, 67, 71]) + 1e-4);
    assert!(at_steal <= bound + 1e-4, "steal step {at_steal} > bound {bound}");
}

#[test]
fn mono_glide_200ms_ramps_between_two_notes_a_fifth_apart() {
    let mut patch = SynthPatch::init();
    patch.mono = true;
    patch.glide_ms = 200.0;
    let (mut e, _) = engine_with(patch);
    e.trigger(0, 57, 1.0, -1); // A3 220 Hz
    run(&mut e, SR as usize / 2);
    e.trigger(0, 64, 1.0, -1); // E4 329.6 Hz
    let x = run(&mut e, SR as usize / 2);
    assert_eq!(e.voice_pitches(0).len(), 1, "mono");
    // Zero-crossing rate in 25 ms windows.
    let w = SR as usize / 40;
    let rate: Vec<f64> = x.chunks_exact(w).map(|c| zero_crossings(c) as f64 * 40.0).collect();
    assert!((rate[0] - 220.0).abs() < 60.0, "starts near A3: {}", rate[0]);
    assert!(rate[3] > rate[0] + 20.0 && rate[3] < 320.0, "half-way at ~100 ms: {:?}", &rate[..10]);
    assert!((rate[9] - 329.6).abs() < 45.0, "arrives by ~225 ms: {}", rate[9]);
    assert!(rate[10..].iter().all(|r| (r - 329.6).abs() < 45.0), "stays: {:?}", &rate[10..]);
    // Monotonic rise over the glide.
    assert!(rate[..9].windows(2).all(|p| p[1] >= p[0] - 41.0));
    // Glide 0: the pitch changes at once.
    let mut patch = SynthPatch::init();
    patch.mono = true;
    let (mut e, _) = engine_with(patch);
    e.trigger(0, 57, 1.0, -1);
    run(&mut e, 4410);
    e.trigger(0, 64, 1.0, -1);
    let x = run(&mut e, SR as usize / 4);
    let r = zero_crossings(&x[1024..1024 + SR as usize / 10]) as f64 * 10.0;
    assert!((r - 329.6).abs() < 15.0, "{r}");
}

#[test]
fn legato_keeps_the_envelope_running_and_retrigger_restarts_from_zero() {
    let mut patch = SynthPatch::init();
    patch.mono = true;
    patch.legato = true;
    patch.amp_env = Adsr { attack: 0.2, decay: 0.001, sustain: 1.0, release: 0.1 };
    let (mut e, _) = engine_with(patch.clone());
    e.trigger(0, 57, 1.0, -1);
    let a = run(&mut e, (0.1 * SR as f64) as usize);
    e.trigger(0, 64, 1.0, -1);
    let b = run(&mut e, (0.05 * SR as f64) as usize);
    assert_eq!(e.voice_pitches(0), vec![64], "one voice, re-pitched");
    let end_a = peak(&a[a.len() - 300..]);
    let start_b = peak(&b[..300]);
    assert!(start_b >= end_a * 0.95, "no retrigger: level continues ({end_a} → {start_b})");
    // Without legato, mono retriggers: the new note's envelope starts from 0.
    patch.legato = false;
    let (mut e, _) = engine_with(patch);
    e.trigger(0, 57, 1.0, -1);
    run(&mut e, (0.1 * SR as f64) as usize);
    e.trigger(0, 64, 1.0, -1);
    let b = run(&mut e, 600);
    // Samples 100..200: the old voice has faded (64 samples) and the new attack is at ≤ 200/8820.
    assert!(peak(&b[100..200]) < 0.03, "re-attacks from 0: {}", peak(&b[100..200]));
}

#[test]
fn polyphony_limits_hold_under_a_flood_of_notes() {
    // 100 note-ons in 10 ms on a 16-voice patch, then on polyphony 1 without mono.
    for voices in [16u8, 1] {
        let mut patch = SynthPatch::init();
        patch.polyphony = voices;
        patch.osc[0].level = 0.05;
        let (mut e, _) = engine_with(patch);
        for k in 0..100 {
            e.trigger(0, 30 + (k % 60) as u8, 1.0, -1);
            run(&mut e, 4);
        }
        let x = run(&mut e, 4410);
        assert!(e.voice_pitches(0).len() <= voices as usize);
        assert!(x.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn rapid_parameter_changes_ramp_without_steps() {
    // Sustained 55 Hz sine; its level flips 1.0 ↔ 0.5 every 10 ms (100 changes per second).
    let mut patch = SynthPatch::init();
    patch.amp_env.attack = 0.001;
    let (mut e, mut p) = engine_with(patch);
    e.trigger(0, 33, 1.0, -1);
    run(&mut e, 4410);
    let lib = SampleLibrary::default();
    let mut x = Vec::new();
    for k in 0..100 {
        p.channels[0].synth_patch_mut().unwrap().osc[0].level = if k % 2 == 0 { 0.5 } else { 1.0 };
        e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &lib)));
        x.extend(run(&mut e, 441));
    }
    let vol = p.channels[0].volume;
    let sine_slope = (std::f32::consts::TAU * 55.0 / SR as f32) * vol;
    let ramp_step = 0.5 / (0.005 * SR as f32) * vol;
    let worst = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(worst <= sine_slope + ramp_step + 1e-4, "worst step {worst} > {}", sine_slope + ramp_step);
}

#[test]
fn sixteen_voices_three_oscillators_and_filter_render_60s_under_4x_realtime() {
    let mut patch = SynthPatch::init();
    patch.polyphony = 16;
    patch.osc = [
        OscSpec { wave: Wave::Saw, octave: 0, semitone: 0, fine: -7.0, level: 0.3 },
        OscSpec { wave: Wave::Square, octave: -1, semitone: 0, fine: 5.0, level: 0.3 },
        OscSpec { wave: Wave::Triangle, octave: 1, semitone: 7, fine: 0.0, level: 0.2 },
    ];
    patch.filter.cutoff_hz = 1200.0;
    patch.filter.q = 0.5;
    patch.filter.env_amount = 3.0;
    patch.lfo.depth = 0.3;
    patch.lfo.target = LfoTarget::Cutoff;
    let (mut e, _) = engine_with(patch);
    for k in 0..16 {
        e.trigger(0, 36 + 3 * k as u8, 0.6, -1);
    }
    let t = std::time::Instant::now();
    let mut buf = vec![0.0f32; 1024];
    for _ in 0..(60 * SR as usize / 512) {
        e.render(&mut buf, 2);
    }
    let el = t.elapsed().as_secs_f64();
    assert_eq!(e.voice_pitches(0).len(), 16);
    assert!(el < 15.0, "60 s took {el:.2} s (must be under 15 s = 4× realtime)");
    eprintln!("60 s of 16 voices: {el:.2} s");
}
