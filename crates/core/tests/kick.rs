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
