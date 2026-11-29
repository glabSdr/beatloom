//! Kick phase acceptance tests (headless): the `Kick` oscillator (pitch-swept sine, click,
//! drive) and the kick factory presets. Tuning by a hand-written Goertzel peak search, the sweep
//! by zero crossings against the analytic curve, determinism, legacy safety, serialization.

use beatloom_core::envelope::Adsr;
use beatloom_core::instrument::{Instrument, NoteCtx, VoiceState};
use beatloom_core::polysynth::dsp::PolySynth;
use beatloom_core::polysynth::kick::sweep_tau;
use beatloom_core::polysynth::{KickSpec, OscSpec, SynthPatch, Wave};

const SR: u32 = 44_100;

fn freq(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-300).log10()
}

/// Goertzel amplitude at `f` Hz of `x` (already windowed).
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

/// A kick on OSC1 at full level, filter open, one-shot amp decay `decay_s`.
fn kick_patch(spec: KickSpec, decay_s: f32) -> SynthPatch {
    let mut p = SynthPatch::init();
    p.osc[0] = OscSpec { wave: Wave::Kick, octave: 0, semitone: 0, fine: 0.0, level: 1.0 };
    p.kick[0] = spec;
    p.amp_env = Adsr { attack: 0.001, decay: decay_s, sustain: 0.0, release: 0.05 };
    p
}

/// A plain swept sine: no click, no drive.
fn pure(tune: u8, start_oct: f32, time_ms: f32) -> KickSpec {
    KickSpec { tune, key_track: true, pitch_start_oct: start_oct, pitch_time_ms: time_ms, click: 0.0, drive: 0.0 }
}

/// Render one voice for `secs` (left channel); note-off at `off` seconds.
fn voice_full(patch: &SynthPatch, pitch: u8, velocity: f32, secs: f64, off: Option<f64>, sr: u32, seed: u32) -> Vec<f32> {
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
    voice_full(patch, pitch, 1.0, secs, None, sr, 12345)
}

/// Zero crossings (both directions), linearly interpolated, in seconds.
fn crossings(x: &[f32], sr: u32) -> Vec<f64> {
    let mut out = vec![0.0];
    for i in 1..x.len() {
        let (a, b) = (x[i - 1] as f64, x[i] as f64);
        if (a < 0.0 && b >= 0.0) || (a > 0.0 && b <= 0.0) {
            out.push((i - 1) as f64 / sr as f64 + a / (a - b) / sr as f64);
        }
    }
    out
}

/// Analytic mean frequency of the sweep over [t1, t2].
fn sweep_mean(f_end: f64, start_oct: f64, tau: f64, t1: f64, t2: f64) -> f64 {
    let d = f_end * (start_oct.exp2() - 1.0);
    f_end + d * tau * ((-t1 / tau).exp() - (-t2 / tau).exp()) / (t2 - t1)
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Energy of the second difference (a +12 dB/oct "broadband" weighting) over `x`.
fn hf_energy(x: &[f32]) -> f64 {
    x.windows(3).map(|w| ((w[2] - 2.0 * w[1] + w[0]) as f64).powi(2)).sum::<f64>() / x.len() as f64
}

// ---------------------------------------------------------------------------------------------
// K1 — the drum: tuning, sweep, discontinuities, drive, click, decay, determinism.

#[test]
fn kick_tunes_to_f1_c2_and_a1_within_10_cents_at_44k1_and_48k() {
    for sr in [44_100, 48_000] {
        for (tune, name) in [(29u8, "F1"), (36, "C2"), (33, "A1")] {
            let p = kick_patch(KickSpec { tune, ..KickSpec::default() }, 1.5);
            // The root note plays TUNE; the post-sweep portion (100 ms on).
            let x = voice(&p, 60, 1.1, sr);
            let want = freq(tune as f64);
            let f = peak_freq(&x[sr as usize / 10..], want, 60.0, sr);
            assert!(cents(f, want).abs() <= 10.0, "{name} @ {sr}: {f:.3} Hz ({:+.1} ct)", cents(f, want));
            eprintln!("{name} @ {sr}: {f:.3} Hz ({:+.2} ct)", cents(f, want));
        }
    }
}

#[test]
fn key_track_on_offsets_tune_by_the_played_note_and_off_always_plays_tune() {
    let on = kick_patch(KickSpec::default(), 1.5);
    for (note, semis) in [(62u8, 2.0), (55, -5.0), (72, 12.0)] {
        let want = freq(29.0 + semis);
        let f = peak_freq(&voice(&on, note, 1.1, SR)[4410..], want, 60.0, SR);
        assert!(cents(f, want).abs() <= 10.0, "key track on, note {note}: {f:.2} Hz, want {want:.2}");
    }
    let off = kick_patch(KickSpec { key_track: false, ..KickSpec::default() }, 1.5);
    let first = voice(&off, 40, 1.1, SR);
    for note in [24u8, 40, 60, 77, 100] {
        let x = voice(&off, note, 1.1, SR);
        let f = peak_freq(&x[4410..], freq(29.0), 60.0, SR);
        assert!(cents(f, freq(29.0)).abs() <= 10.0, "key track off, note {note}: {f:.2} Hz");
        assert_eq!(x, first, "key track off: every hit is the same drum");
    }
}

#[test]
fn pitch_time_60ms_starts_high_and_lands_on_tune_by_80ms() {
    let (start_oct, time_ms) = (2.5, 60.0);
    let p = kick_patch(pure(29, start_oct, time_ms), 1.5);
    let x = voice(&p, 60, 0.3, SR);
    let f0 = freq(29.0);
    let z = crossings(&x, SR);
    // Mean instantaneous frequency over the first ~10 ms: half-cycles / time to the last crossing.
    let k = z.iter().rposition(|&t| t <= 0.010).unwrap();
    let mean = (k as f64 / 2.0) / z[k];
    assert!(mean >= 2.0 * f0, "first 10 ms: mean {mean:.1} Hz < 2 × {f0:.2}");
    // The full period that spans 80 ms.
    let i = z.iter().position(|&t| t >= 0.080).unwrap();
    let f80 = 1.0 / (z[i + 1] - z[i - 1]);
    assert!(cents(f80, f0).abs() <= 10.0, "80 ms: {f80:.3} Hz ({:+.1} ct)", cents(f80, f0));
    eprintln!("first 10 ms: {:.2}× the fundamental; at 80 ms {:+.2} ct", mean / f0, cents(f80, f0));
}

#[test]
fn the_sweep_follows_the_exponential_curve_and_the_chirp_bug_would_not() {
    let (start_oct, time_ms, sr) = (3.0f32, 40.0f32, SR as f64);
    let f_end = freq(33.0);
    let tau = sweep_tau(start_oct, time_ms);
    let x = voice(&kick_patch(pure(33, start_oct, time_ms), 1.0), 60, 0.2, SR);
    // Every half-cycle's measured frequency against the analytic mean over that half-cycle.
    let check = |x: &[f32]| -> f64 {
        let z = crossings(x, SR);
        z.windows(2).take_while(|w| w[1] < 0.12).map(|w| {
            let measured = 0.5 / (w[1] - w[0]);
            (measured / sweep_mean(f_end, start_oct as f64, tau, w[0], w[1]) - 1.0).abs()
        }).fold(0.0, f64::max)
    };
    let err = check(&x);
    assert!(err < 0.01, "worst half-cycle {:.2}% off the curve", err * 100.0);
    // Negative control: the closed-form chirp sin(2π·f(t)·t) on the same curve misses it badly.
    let bug: Vec<f32> = (0..x.len()).map(|n| {
        let t = n as f64 / sr;
        let f = f_end * (1.0 + (start_oct as f64).exp2().mul_add(1.0, -1.0) * (-t / tau).exp());
        (std::f64::consts::TAU * f * t).sin() as f32
    }).collect();
    assert!(check(&bug) > 0.2, "the chirp bug would fail this test ({:.1}%)", check(&bug) * 100.0);
    eprintln!("sweep: worst half-cycle {:.3}% (chirp bug: {:.0}%)", err * 100.0, check(&bug) * 100.0);
}

#[test]
fn no_sample_step_exceeds_the_sines_own_slope() {
    let sr = SR as f64;
    for (tune, start_oct, time_ms) in [(29u8, 2.5f32, 60.0f32), (36, 4.0, 1.0), (33, 3.0, 25.0), (12, 4.0, 150.0)] {
        let f_end = freq(tune as f64);
        let x = voice(&kick_patch(pure(tune, start_oct, time_ms), 0.5), 60, 0.3, SR);
        // A unit sine at the sweep's highest frequency moves at most 2π·f/sr per sample.
        let f_max = (f_end * (start_oct as f64).exp2()).min(0.45 * sr);
        let bound = std::f64::consts::TAU * f_max / sr;
        let step = max_step(&x) as f64;
        assert!(step <= bound * 1.001 + 1e-6, "{tune}/{start_oct}/{time_ms}: step {step:.5} > {bound:.5}");
    }
    // Negative control: a control-rate closed form (f updated every 8 samples, phase = f·t)
    // jumps far beyond it once t grows.
    let (f_end, start_oct, tau) = (freq(29.0), 2.5f64, sweep_tau(2.5, 60.0));
    let bug: Vec<f32> = (0..(0.3 * sr) as usize).map(|n| {
        let t = n as f64 / sr;
        let tc = (n / 8 * 8) as f64 / sr;
        let f = f_end * (1.0 + (start_oct.exp2() - 1.0) * (-tc / tau).exp());
        (std::f64::consts::TAU * f * t).sin() as f32
    }).collect();
    let bound = std::f64::consts::TAU * f_end * start_oct.exp2() / sr;
    assert!(max_step(&bug) as f64 > 1.5 * bound, "the stepped chirp would fail");
}

#[test]
fn drive_0_is_a_pure_sine_and_drive_100_adds_2f_and_3f() {
    let f0 = freq(33.0);
    let level = |drive: f32| {
        let x = voice(&kick_patch(KickSpec { tune: 33, click: 0.0, drive, ..KickSpec::default() }, 4.0), 60, 1.0, SR);
        let w = hann(&x[(0.2 * SR as f64) as usize..(0.8 * SR as f64) as usize]);
        let h = |m: f64| db(goertzel(&w, m * f0, SR));
        (h(1.0), h(2.0), h(3.0))
    };
    let (f1, f2, f3) = level(0.0);
    assert!(f1 - f2 >= 40.0 && f1 - f3 >= 40.0, "drive 0: 2f {:.1} dB, 3f {:.1} dB below", f1 - f2, f1 - f3);
    let (g1, g2, g3) = level(1.0);
    assert!(g2 - g1 >= -20.0 && g3 - g1 >= -20.0, "drive 100%: 2f {:+.1} dB, 3f {:+.1} dB", g2 - g1, g3 - g1);
    eprintln!("drive 0: 2f {:+.1} 3f {:+.1} dB; drive 100%: 2f {:+.1} 3f {:+.1} dB", f2 - f1, f3 - f1, g2 - g1, g3 - g1);
}

#[test]
fn click_0_is_only_the_sweep_and_click_100_is_a_short_broadband_burst() {
    let ms = |m: f64| (m * SR as f64 / 1000.0) as usize;
    let with = |click: f32, seed: u32| voice_full(&kick_patch(KickSpec { click, drive: 0.0, ..KickSpec::default() }, 1.5), 60, 1.0, 0.3, None, SR, seed);
    // No click: the first 5 ms do not depend on the noise seed at all, and the swept sine has
    // no more broadband energy than its own slope allows.
    let a = with(0.0, 1);
    assert_eq!(a[..ms(5.0)], with(0.0, 99)[..ms(5.0)], "no noise without click");
    let b = with(1.0, 1);
    let burst = hf_energy(&b[..ms(3.0)]);
    let steady = hf_energy(&b[ms(200.0)..ms(203.0)]);
    let sweep = hf_energy(&a[..ms(3.0)]);
    assert!(db(burst.sqrt()) - db(steady.sqrt()) >= 12.0, "click vs steady state: {:.1} dB", db(burst.sqrt()) - db(steady.sqrt()));
    assert!(db(burst.sqrt()) - db(sweep.sqrt()) >= 12.0, "click vs the sweep alone: {:.1} dB", db(burst.sqrt()) - db(sweep.sqrt()));
    // ≤ 3 ms: after it only the filter's last ringing differs (−80 dB by 4 ms), then nothing.
    let diff = |r: std::ops::Range<usize>| r.map(|i| (a[i] - b[i]).abs()).fold(0.0f32, f32::max);
    assert!(diff(ms(4.0)..a.len()) < 1e-4, "the burst is over after 3 ms: {}", diff(ms(4.0)..a.len()));
    eprintln!("click 100%: {:+.1} dB over steady state, {:+.1} dB over the sweep", db(burst.sqrt()) - db(steady.sqrt()), db(burst.sqrt()) - db(sweep.sqrt()));
}

#[test]
fn decay_1500ms_falls_below_minus_60_dbfs_at_1500ms() {
    let p = kick_patch(KickSpec::default(), 1.5);
    let x = voice(&p, 60, 3.0, SR);
    let win = SR as usize / 100;
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // The first 10 ms window after which the output stays ≤ −60 dBFS.
    let t = (0..x.len() / win).rposition(|k| peak(&x[k * win..(k + 1) * win]) > 1e-3).map(|k| (k + 1) as f64 / 100.0).unwrap();
    assert!((1.2..=1.8).contains(&t), "−60 dBFS at {t:.2} s");
    eprintln!("decay 1.5 s: ≤ −60 dBFS from {t:.2} s");
}

#[test]
fn the_click_is_seeded_repeat_hits_differ_and_one_seed_renders_identically() {
    let p = kick_patch(KickSpec { click: 0.6, ..KickSpec::default() }, 0.4);
    let a = voice_full(&p, 60, 1.0, 0.5, None, SR, 1234);
    assert_eq!(a, voice_full(&p, 60, 1.0, 0.5, None, SR, 1234));
    assert_ne!(a[..132], voice_full(&p, 60, 1.0, 0.5, None, SR, 4321)[..132]);
}

#[test]
fn a_4s_decay_at_e1_has_no_dc_drift_and_no_nan() {
    for drive in [0.0, 0.25, 1.0] {
        let p = kick_patch(KickSpec { tune: 28, click: 0.3, drive, ..KickSpec::default() }, 4.0);
        let x = voice(&p, 60, 6.0, SR);
        assert!(x.iter().all(|v| v.is_finite()));
        let mean = x.iter().map(|&v| v as f64).sum::<f64>() / x.len() as f64;
        assert!(mean.abs() < 1e-4, "drive {drive}: mean {mean:e}");
        eprintln!("E1, 4 s, drive {drive}: mean {mean:e}");
    }
}

// ---------------------------------------------------------------------------------------------
// K2 — engine: self-choke, no glide, one-shot vs HOLD, rolls, edge cases, registry.

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::model::{Channel, Note, Project};
use beatloom_core::polysynth::{visible_params, LfoSpec, LfoTarget, Section};
use beatloom_core::SampleLibrary;

fn engine_with(patch: SynthPatch) -> Engine {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.add_user_channel(|id| Channel::poly_synth(id, "Kick", patch, None));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    e
}

fn run(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for c in out.chunks_mut(512 * 2) {
        e.render(c, 2);
    }
    out.iter().step_by(2).copied().collect()
}

/// A long-ringing drum, so a choke is visible.
fn ringing(choke: bool) -> SynthPatch {
    let mut p = kick_patch(KickSpec::default(), 3.0);
    p.kick_choke = choke;
    p
}

#[test]
fn self_choke_on_ramps_the_ringing_voice_out_within_one_block() {
    let second = |first: bool, choke: bool| {
        let mut e = engine_with(ringing(choke));
        if first {
            e.trigger(0, 60, 1.0, -1);
        }
        run(&mut e, 512 * 20);
        e.trigger(0, 62, 1.0, -1);
        let x = run(&mut e, 512 * 4);
        (x, e.voice_pitches(0))
    };
    let (alone, _) = second(false, true);
    let (choked, pitches) = second(true, true);
    assert_eq!(pitches, vec![62], "the first hit is gone");
    // The old voice fades over 64 samples; from then on only the new hit sounds.
    assert_eq!(choked[64..], alone[64..], "choked within 64 samples (one block is 512)");
    assert_ne!(choked[..64], alone[..64], "a ramp, not a cut");
    assert!(max_step(&choked[..64]) <= max_step(&alone[..64]) + 0.1, "no click from the ramp");
    // SELF-CHOKE off: polyphonic tails.
    let (tails, pitches) = second(true, false);
    assert_eq!(pitches.len(), 2);
    assert_ne!(tails[64..], alone[64..]);
}

#[test]
fn kick_patches_never_glide() {
    let render = |glide_ms: f32| {
        let mut p = kick_patch(KickSpec::default(), 0.5);
        p.mono = true;
        p.legato = true;
        p.glide_ms = glide_ms;
        let mut e = engine_with(p);
        e.trigger(0, 60, 1.0, -1);
        let a = run(&mut e, 4096);
        e.trigger(0, 67, 1.0, -1);
        (a, run(&mut e, SR as usize / 2))
    };
    assert_eq!(render(300.0), render(0.0), "glide time has no effect on a kick patch");
}

#[test]
fn one_shot_ignores_note_length_and_hold_sustains_until_note_off() {
    let p = kick_patch(KickSpec::default(), 0.4);
    // One-shot: a 50 ms note and an endless one render the same full decay.
    let short = voice_full(&p, 60, 1.0, 1.0, Some(0.05), SR, 5);
    assert_eq!(short, voice_full(&p, 60, 1.0, 1.0, None, SR, 5));
    // Even with sustain up, a one-shot decays to silence.
    let mut q = p.clone();
    q.amp_env.sustain = 0.7;
    assert!(voice_full(&q, 60, 1.0, 2.0, None, SR, 5)[(1.5 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-4));
    // HOLD: the tone sustains while held (8 s), stays tuned and centred, and note-off releases.
    q.kick_hold = true;
    q.amp_env.release = 0.15;
    let x = voice_full(&q, 60, 1.0, 9.0, Some(8.0), SR, 5);
    let s = SR as usize;
    let rms = |r: &[f32]| (r.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / r.len() as f64).sqrt();
    let (early, late) = (rms(&x[s..2 * s]), rms(&x[7 * s..8 * s]));
    assert!(early > 0.3 && (late / early - 1.0).abs() < 0.01, "held tone {early:.3} → {late:.3}");
    let f = peak_freq(&x[6 * s..8 * s], freq(29.0), 60.0, SR);
    assert!(cents(f, freq(29.0)).abs() <= 10.0, "held tone at {f:.2} Hz");
    // DC of the held part: a Hann-weighted mean (a plain mean of a sustained 44 Hz tone keeps a
    // partial-cycle residue of ~A/(2π·f·T) ≈ 3e-4 that is not DC).
    let w = hann(&x[s..8 * s]);
    let mean = w.iter().sum::<f64>() / w.len() as f64;
    assert!(mean.abs() < 1e-4, "held tone mean {mean:e}");
    assert!(x[(8.4 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3), "note-off releases");
    // Note-off during the sweep (HOLD): the release takes over from wherever the level is.
    let y = voice_full(&q, 60, 1.0, 1.0, Some(0.01), SR, 5);
    assert!(y.iter().all(|v| v.is_finite()) && y[(0.5 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3));
}

#[test]
fn rolls_of_100_note_ons_survive_the_pool() {
    for choke in [true, false] {
        let mut e = engine_with(ringing(choke));
        for k in 0..100 {
            e.trigger(0, 55 + (k % 12) as u8, 1.0, -1);
            let x = run(&mut e, 64);
            assert!(x.iter().all(|v| v.is_finite() && v.abs() < 8.0));
        }
        let n = e.voice_pitches(0).len();
        assert!(if choke { n == 1 } else { n <= 8 }, "choke {choke}: {n} voices");
        assert!(run(&mut e, 4410).iter().all(|v| v.is_finite()));
    }
}

#[test]
fn edge_settings_retrigger_extremes_layers_lfo_release_zero_velocity() {
    let ok = |x: &[f32], what: &str| assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0), "{what}");
    // PITCH TIME 1 ms, decay 20 ms, TUNE at C0 and B8, release 0 (clamped to 1 ms).
    for tune in [12u8, 119] {
        let mut p = kick_patch(KickSpec { tune, pitch_time_ms: 1.0, pitch_start_oct: 4.0, click: 1.0, drive: 1.0, ..KickSpec::default() }, 0.02);
        p.amp_env.release = 0.0;
        let p = p.sanitized();
        let x = voice(&p, 60, 0.5, SR);
        ok(&x, "extreme tune");
        assert!(x[(0.1 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-4), "decay 20 ms is over by 100 ms, tune {tune}");
    }
    // B8 is reachable; above 0.45·sr (B8 + 2 oct) the slot mutes instead of aliasing.
    let mut hi = kick_patch(KickSpec { tune: 119, click: 0.0, ..KickSpec::default() }, 0.3);
    hi.osc[0].octave = 2;
    assert!(voice(&hi, 60, 0.2, SR).iter().all(|v| *v == 0.0));
    // Velocity 0.25 scales the hit (velocity sensitivity 1).
    let p = kick_patch(KickSpec::default(), 0.3);
    let full = voice_full(&p, 60, 1.0, 0.3, None, SR, 9);
    let soft = voice_full(&p, 60, 0.25, 0.3, None, SR, 9);
    for (a, b) in full.iter().zip(&soft).step_by(97) {
        assert!((a * 0.25 - b).abs() < 1e-6);
    }
    // Two kick slots layered (detuned by fine) plus a sub sine; LFO on the amp.
    let mut l = kick_patch(KickSpec::default(), 0.8);
    l.osc[1] = OscSpec { wave: Wave::Kick, octave: 0, semitone: 0, fine: 7.0, level: 0.6 };
    l.kick[1] = KickSpec { pitch_time_ms: 25.0, click: 0.5, ..KickSpec::default() };
    l.osc[2] = OscSpec { wave: Wave::Sine, octave: -1, semitone: 5, fine: 0.0, level: 0.3 };
    l.lfo = LfoSpec { wave: Wave::Triangle, rate_hz: 8.0, depth: 0.5, target: LfoTarget::Amp };
    let x = voice(&l, 60, 1.0, SR);
    ok(&x, "layered");
    assert!(x.iter().any(|v| v.abs() > 0.5));
    assert!(x[(0.95 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3), "the one-shot ends the sub too");
    // Retrigger mid-sweep (5 ms in), choke on: no blow-up, the new hit starts from the top.
    let mut e = engine_with(kick_patch(KickSpec::default(), 0.5));
    e.trigger(0, 60, 1.0, -1);
    run(&mut e, 220);
    e.trigger(0, 60, 1.0, -1);
    ok(&run(&mut e, SR as usize / 2), "retrigger");
    // 48 kHz project rate.
    let x = voice(&kick_patch(KickSpec::default(), 0.5), 60, 0.6, 48_000);
    ok(&x, "48 kHz");
}

#[test]
fn kick_controls_show_only_for_kick_slots() {
    let mut p = SynthPatch::init();
    let keys = |p: &SynthPatch, s: Section| visible_params(s, p).map(|x| x.key).collect::<Vec<_>>();
    assert!(!keys(&p, Section::Osc1).iter().any(|k| k.contains("kick")));
    assert!(!keys(&p, Section::Voice).iter().any(|k| k.contains("kick")), "no drum switches without a kick");
    p.osc[2].wave = Wave::Kick;
    assert_eq!(keys(&p, Section::Osc3).iter().filter(|k| k.contains(".kick.")).count(), 6);
    assert!(!keys(&p, Section::Osc1).iter().chain(&keys(&p, Section::Osc2)).any(|k| k.contains("kick")), "only the kick slot");
    assert_eq!(keys(&p, Section::Voice).iter().filter(|k| k.contains("kick")).count(), 2, "self-choke + hold");
    // TUNE is a note list C0..B8; the wave list offers Kick for oscillators, never for the LFO.
    let labels = |k: &str| match beatloom_core::polysynth::param(k).unwrap().spec.kind {
        beatloom_core::fx::ParamKind::Choice(l) => l.to_vec(),
        _ => vec![],
    };
    let tune = labels("osc3.kick.tune");
    assert_eq!((tune.len(), tune[0], tune[17], *tune.last().unwrap()), (108, "C0", "F1", "B8"));
    assert!(labels("osc1.wave").contains(&"Kick") && !labels("lfo.wave").contains(&"Kick"));
}

#[test]
fn sixteen_kick_voices_render_60s_under_4x_realtime() {
    let mut p = ringing(false);
    p.polyphony = 16;
    p.amp_env.decay = 10.0;
    p.kick_hold = true;
    p.amp_env.sustain = 0.5;
    let mut e = engine_with(p);
    for k in 0..16 {
        e.trigger(0, 48 + k as u8, 0.8, -1);
    }
    let t = std::time::Instant::now();
    let mut buf = vec![0.0f32; 1024];
    for _ in 0..(60 * SR as usize / 512) {
        e.render(&mut buf, 2);
    }
    let el = t.elapsed().as_secs_f64();
    assert_eq!(e.voice_pitches(0).len(), 16);
    assert!(el < 15.0, "60 s took {el:.2} s (must be under 15 s = 4× realtime)");
    eprintln!("60 s of 16 kick voices: {el:.2} s");
}

#[test]
fn a_kick_slot_round_trips_exactly_and_old_patches_save_unchanged() {
    let mut p = kick_patch(KickSpec { tune: 31, key_track: false, pitch_start_oct: 3.25, pitch_time_ms: 42.5, click: 0.333, drive: 0.777 }, 0.9);
    p.kick_choke = false;
    p.kick_hold = true;
    let s = serde_json::to_string(&beatloom_core::polysynth::PatchField::new(p.clone())).unwrap();
    assert_eq!(serde_json::from_str::<beatloom_core::polysynth::PatchField>(&s).unwrap().patch, Some(p));
    assert!(s.contains("\"wave\":\"kick\"") && s.contains("\"kick_hold\":true") && s.contains("\"kick_choke\":false"));
    // Patches without a kick write none of the new fields: byte-identical to before.
    let init = serde_json::to_string(&SynthPatch::init()).unwrap();
    assert!(!init.contains("kick"), "{init}");
    // An app from before this phase has no "kick" wave: its strict wave enum rejects the patch,
    // which its PatchField keeps verbatim and plays as INIT (the unknown-value policy).
    #[derive(serde::Deserialize, Debug)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OldWave {
        Sine,
        Triangle,
        Saw,
        Square,
        Pluck,
    }
    assert!(serde_json::from_str::<OldWave>("\"kick\"").is_err());
}

#[test]
fn projects_from_before_this_phase_never_select_kick() {
    // The legacy, poly-synth and guitar goldens are checked in polysynth.rs and guitar.rs (all
    // recorded before this phase and unchanged). Here: a pre-phase project loads with no kick
    // anywhere, default drum fields, and its voices are not one-shots and never choke.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let old = Project::from_json(&std::fs::read_to_string(dir.join("pre_mixer_project.json")).unwrap()).unwrap();
    for p in old.channels.iter().filter_map(|c| c.synth_patch()) {
        assert!(!p.has_kick() && !p.one_shot() && !p.self_choke());
        assert_eq!(p.kick, [KickSpec::default(); 3]);
    }
    for pr in beatloom_core::polysynth::presets::factory().iter().take(12) {
        assert!(!pr.patch.has_kick(), "{} never selects kick", pr.name);
    }
}

fn kick_project() -> Project {
    let mut p = Project::empty();
    p.bpm = 120.0;
    let ch = p.add_user_channel(|id| Channel::poly_synth(id, "Kick", kick_patch(KickSpec { click: 0.5, drive: 0.4, ..KickSpec::default() }, 0.4), None));
    for k in 0..8u32 {
        // The same pitch on every beat: every hit must still get a fresh click.
        p.patterns[0].notes.push(Note { channel: ch, pitch: 60, start: k * 24, length: 6, velocity: 0.9, ..Default::default() });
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
fn the_same_kick_project_renders_bit_identical_wavs_and_hits_differ() {
    use beatloom_core::render::{render_project, wav_bytes, BitDepth};
    let lib = SampleLibrary::default();
    let p = kick_project();
    let a = render_project(&p, None, &lib, SR);
    assert!(wav_bytes(&a, SR, BitDepth::TwentyFour) == wav_bytes(&render_project(&p, None, &lib, SR), SR, BitDepth::TwentyFour));
    assert!(render_project(&Project::from_json(&p.to_json()).unwrap(), None, &lib, SR) == a, "save / load keeps the render");
    // The same note at two times: the clicks differ (stereo frames, first 2 ms of beats 1 and 2).
    let beat = (SR as f64 * 0.5) as usize * 2;
    assert!(a[..176].iter().any(|v| v.abs() > 0.05));
    assert_ne!(a[..176], a[beat..beat + 176], "a fresh click per hit");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/kick_bit_identity.json");
    let fp = fingerprint(&a);
    if std::env::var_os("BEATLOOM_BLESS_BITS").is_some() || !path.exists() {
        std::fs::write(&path, format!("\"{fp}\"\n")).unwrap();
    }
    assert_eq!(serde_json::from_str::<String>(&std::fs::read_to_string(&path).unwrap()).unwrap(), fp);
}

// ---------------------------------------------------------------------------------------------
// K3 — the factory kicks.

fn preset(id: &str) -> SynthPatch {
    beatloom_core::polysynth::presets::find(&format!("factory:{id}"), &[]).unwrap_or_else(|| panic!("factory:{id}")).patch.clone()
}

#[test]
fn kick_808_plays_f1_and_punch_c2_and_909_a1_within_10_cents() {
    for (id, hz, decay) in [("kick-808", 43.6535, 1.5), ("kick-punch", 65.4064, 0.18), ("kick-909", 55.0, 0.35)] {
        let p = preset(id);
        // The post-sweep portion until the drum has decayed by ~40 dB.
        let x = voice(&p, 60, 0.1 + decay * 0.66, SR);
        let f = peak_freq(&x[SR as usize / 10..], hz, 60.0, SR);
        assert!(cents(f, hz).abs() <= 10.0, "{id}: {f:.3} Hz ({:+.1} ct)", cents(f, hz));
        eprintln!("{id}: {f:.3} Hz ({:+.2} ct)", cents(f, hz));
    }
    // Key track on: the root C4 plays F1, C#4 plays F#1.
    let f = peak_freq(&voice(&preset("kick-808"), 61, 1.1, SR)[4410..], freq(30.0), 60.0, SR);
    assert!(cents(f, freq(30.0)).abs() <= 10.0, "C#4 → F#1: {f:.2} Hz");
}

#[test]
fn factory_kicks_match_their_recipes() {
    let k = |id: &str| (preset(id).kick[0], preset(id).amp_env.decay, preset(id).kick_hold);
    let r = |tune, start, time, click, drive| KickSpec { tune, key_track: true, pitch_start_oct: start, pitch_time_ms: time, click, drive };
    assert_eq!(k("kick-808"), (r(29, 2.5, 60.0, 0.2, 0.25), 1.5, false));
    assert_eq!(k("kick-punch"), (r(36, 3.0, 25.0, 0.35, 0.4), 0.18, false));
    assert_eq!(k("kick-909"), (r(33, 2.0, 40.0, 0.6, 0.55), 0.35, false));
    let bass = preset("808-bass");
    assert!(bass.kick_hold && bass.amp_env.sustain > 0.5 && bass.self_choke());
    // The 808 decays below −60 dBFS around its 1.5 s.
    let x = voice(&preset("kick-808"), 60, 2.5, SR);
    let win = SR as usize / 100;
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let t = (0..x.len() / win).rposition(|k| peak(&x[k * win..(k + 1) * win]) > 1e-3).map(|k| (k + 1) as f64 / 100.0).unwrap();
    assert!((1.2..=1.8).contains(&t), "Kick 808 at −60 dBFS after {t:.2} s");
}

#[test]
fn the_808_bass_holds_a_bassline_note_and_releases_on_note_off() {
    let p = preset("808-bass");
    let x = voice_full(&p, 60, 1.0, 2.0, Some(1.0), SR, 3);
    let s = SR as usize;
    let rms = |r: &[f32]| (r.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / r.len() as f64).sqrt();
    assert!(rms(&x[s / 2..s]) > 0.25, "held");
    assert!(x[(1.4 * SR as f64) as usize..].iter().all(|v| v.abs() < 1e-3), "released");
    let f = peak_freq(&x[s / 4..s], freq(29.0), 60.0, SR);
    assert!(cents(f, freq(29.0)).abs() <= 10.0, "808 Bass at {f:.2} Hz");
}

#[test]
fn a_project_with_the_factory_kicks_renders_bit_identically() {
    use beatloom_core::render::render_project;
    let lib = SampleLibrary::default();
    let mut p = Project::empty();
    p.bpm = 128.0;
    for (i, id) in ["kick-808", "kick-punch", "kick-909", "808-bass"].into_iter().enumerate() {
        let pr = beatloom_core::polysynth::presets::find(&format!("factory:{id}"), &[]).unwrap().clone();
        let ch = p.add_user_channel(|cid| Channel::poly_synth(cid, pr.name.clone(), pr.patch.clone(), Some(pr.id.clone())));
        for k in 0..4u32 {
            p.patterns[0].notes.push(Note { channel: ch, pitch: 60 + (k % 2) as u8 * 3, start: k * 24 + i as u32 * 6, length: 12, velocity: 0.8, ..Default::default() });
        }
    }
    let a = render_project(&p, None, &lib, SR);
    assert!(a.iter().any(|v| v.abs() > 0.1) && a.iter().all(|v| v.is_finite()));
    assert!(render_project(&p, None, &lib, SR) == a);
    assert!(render_project(&Project::from_json(&p.to_json()).unwrap(), None, &lib, SR) == a);
}
