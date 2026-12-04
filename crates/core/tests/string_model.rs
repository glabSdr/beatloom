//! String-model phase acceptance tests (headless). The console synth is the oracle: its
//! `synthesize_note` is compiled here verbatim (a sed-generated slice of
//! `tests/reference/guitar_synth.rs`, checked to still be a substring of it), and the ported
//! engine must reproduce it within 1e-6 per sample (f64, before the f32 convert).

// The oracle (only its DSP: SAMPLE_RATE, PI and synthesize_note — the console's mp3 encoder,
// note table and CLI never cross into the build).
include!("oracle/synthesize_note.rs");

use beatloom_core::envelope::Adsr;
use beatloom_core::instrument::{Instrument, NoteCtx, VoiceState};
use beatloom_core::stringmodel::dsp::{note_hz, oracle_seed, SmParams, SmVoice, StringModel};
use beatloom_core::stringmodel::{StringPatch, Tuning};

const SR: u32 = 44_100;
const ORACLE_SRC: &str = include_str!("../../../tests/reference/guitar_synth.rs");
const ORACLE_FNV: u64 = 17_774_000_781_431_222_994;
const EXTRACT: &str = include_str!("oracle/synthesize_note.rs");

#[test]
fn oracle_extract_is_verbatim() {
    let slices: Vec<&str> = EXTRACT.split("// ---- slice ----\n").skip(1).collect();
    assert_eq!(slices.len(), 3);
    for s in slices {
        let s = s.trim_end_matches('\n');
        assert!(s.len() > 10 && ORACLE_SRC.contains(s), "slice is not verbatim in the oracle:\n{s}");
    }
    // The fixture itself is untouched: its FNV-1a hash was recorded when it was placed
    // (sha256 bf4e3aba…bd9a7, see docs/decisions.md); any edit fails here.
    let fnv = ORACLE_SRC.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    assert_eq!((ORACLE_SRC.len(), fnv), (24_141, ORACLE_FNV), "tests/reference/guitar_synth.rs was modified");
    assert!(ORACLE_SRC.starts_with("use mp3lame_encoder::{Builder, FlushNoGap, InterleavedPcm};"));
}

fn port(freq: f64, secs: f64, p: &SmParams, seed: u32) -> Vec<f64> {
    let mut v = SmVoice::default();
    v.start(freq, SR as f64, seed, p);
    (0..(secs * SR as f64) as usize).map(|_| v.next_f64()).collect()
}

/// Open strings E2 A2 D3 G3 B3 E4, and each string's fret 12 and fret 24.
fn golden_notes() -> Vec<u8> {
    Tuning::Standard.open_midi().iter().flat_map(|&m| [m, m + 12, m + 24]).collect()
}

fn max_diff(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

#[test]
fn ported_engine_matches_the_console_oracle_within_1e6() {
    let mut worst = 0.0f64;
    for midi in golden_notes() {
        let f = note_hz(midi as f64);
        let want = synthesize_note(f, 2.0, 1.0, 3.0);
        let got = port(f, 2.0, &SmParams::oracle(3.0), oracle_seed(f));
        let d = max_diff(&want, &got);
        assert!(d <= 1e-6, "MIDI {midi} ({f:.2} Hz): max |Δ| = {d:e}");
        assert!(want.iter().any(|x| x.abs() > 0.1), "the oracle made sound");
        worst = worst.max(d);
    }
    eprintln!("worst per-sample difference vs the console: {worst:e}");
}

#[test]
fn other_decays_and_the_console_note_table_frequencies_match_too() {
    // The console's own table values (not 12-TET) and other decay settings, incl. the 100 Hz
    // inharmonicity branch on both sides and a note with partials above Nyquist.
    for (f, decay) in [(41.20, 3.0), (82.41, 1.0), (99.99, 6.0), (100.0, 3.0), (1318.51, 10.0), (2093.0, 3.0), (329.63, 0.5)] {
        let want = synthesize_note(f, 2.0, 1.0, decay);
        let got = port(f, 2.0, &SmParams::oracle(decay), oracle_seed(f));
        let d = max_diff(&want, &got);
        assert!(d <= 1e-6, "{f} Hz decay {decay}: {d:e}");
    }
}

fn instrument(patch: StringPatch) -> StringModel {
    StringModel::new(patch)
}

/// Render one voice through the `Instrument` path (left channel, f32); note-off at `off` s.
fn voice(patch: &StringPatch, pitch: u8, velocity: f32, secs: f64, off: Option<f64>, sr: u32, seed: u32) -> Vec<f32> {
    let inst = instrument(patch.clone());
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

#[test]
fn the_instrument_path_is_the_oracle_converted_to_f32() {
    for midi in [40u8, 64, 88] {
        let f = note_hz(midi as f64);
        let want = synthesize_note(f, 1.0, 1.0, 3.0);
        let got = voice(&StringPatch::default(), midi, 1.0, 1.0, None, SR, oracle_seed(f));
        for (i, (w, g)) in want.iter().zip(&got).enumerate() {
            assert_eq!(*g, *w as f32, "MIDI {midi} sample {i}: gate 1, velocity 1 → exactly the oracle as f32");
        }
    }
}

#[test]
fn the_same_note_at_two_times_gets_different_noise_and_the_same_body() {
    let p = StringPatch::default();
    let seed_at = |frame: u64| beatloom_core::polysynth::string::excite_seed(frame, 45, 3);
    let (s1, s2) = (seed_at(0), seed_at(22_050));
    assert_ne!(s1, s2);
    let a = voice(&p, 45, 1.0, 0.1, None, SR, s1);
    let b = voice(&p, 45, 1.0, 0.1, None, SR, s2);
    let noise_end = (0.015 * SR as f64).ceil() as usize;
    assert!(a[..noise_end].iter().zip(&b[..noise_end]).any(|(x, y)| x != y), "the pluck noise differs");
    assert_eq!(a[noise_end + 1..], b[noise_end + 1..], "after 15 ms only the (identical) string sounds");
    // Same seed → bit-identical.
    assert_eq!(a, voice(&p, 45, 1.0, 0.1, None, SR, s1));
}

#[test]
fn the_noise_window_is_15_ms_at_48k_too() {
    let p = StringPatch::default();
    let a = voice(&p, 52, 1.0, 0.05, None, 48_000, 11);
    let b = voice(&p, 52, 1.0, 0.05, None, 48_000, 99);
    let last_diff = a.iter().zip(&b).rposition(|(x, y)| x != y).unwrap();
    assert_eq!(last_diff, 719, "15 ms at 48 kHz = samples 0..720");
}

#[test]
fn note_off_releases_from_the_current_level_without_a_click() {
    let p = StringPatch::default(); // release 250 ms
    let held = voice(&p, 40, 1.0, 1.0, None, SR, 5);
    let rel = voice(&p, 40, 1.0, 1.0, Some(0.5), SR, 5);
    let (off, end) = ((0.5 * SR as f64) as usize, (0.75 * SR as f64) as usize);
    assert_eq!(held[..off], rel[..off], "nothing changes before note-off");
    let peak_after = rel[end..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(20.0 * (peak_after.max(1e-30) as f64).log10() <= -60.0, "≤ −60 dBFS from 750 ms: {peak_after}");
    // y = g·x: |Δy| ≤ |Δx| + |x|·(gate step). The gate step is 1/(0.25 s · sr).
    let step = 1.0 / (0.25 * SR as f32);
    let x_peak = held[off..end].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let dx_max = held[off - 1..end].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let dy_max = rel[off - 1..end + 1].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(dy_max <= dx_max + x_peak * step + 1e-6, "no click: {dy_max} vs {dx_max} + {}", x_peak * step);
}

#[test]
fn velocity_scales_linearly_and_extremes_are_safe() {
    let p = StringPatch::default();
    let full = voice(&p, 50, 1.0, 0.3, None, SR, 9);
    let quarter = voice(&p, 50, 0.25, 0.3, None, SR, 9);
    for (a, b) in full.iter().zip(&quarter) {
        assert!((a * 0.25 - b).abs() <= 1e-7);
    }
    assert!(voice(&p, 50, 0.0, 0.3, None, SR, 9).iter().all(|x| *x == 0.0));
}

#[test]
fn b_param_extremes_and_decay_floor_stay_bounded() {
    for patch in [
        StringPatch { inharmonicity: 0.0, ..StringPatch::default() },
        StringPatch { inharmonicity: 4.0, ..StringPatch::default() },
        StringPatch { decay: 0.0, ..StringPatch::default() }, // clamps to the minimum
        StringPatch { decay: 20.0, noise: 1.0, body: 0.2, vibrato: 0.01, ..StringPatch::default() },
    ] {
        for midi in [28u8, 40, 64, 88] {
            let y = voice(&patch, midi, 1.0, 0.5, None, SR, 3);
            assert!(y.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{patch:?} {midi}");
            assert!(y.iter().any(|x| x.abs() > 0.01));
        }
    }
    // Fret 24 on the high E (E6) and the lowest bass string (B0).
    assert!(voice(&StringPatch::default(), 88, 1.0, 0.2, None, SR, 1).iter().any(|x| x.abs() > 0.05));
    assert!(voice(&StringPatch::default(), 23, 1.0, 0.2, None, SR, 1).iter().any(|x| x.abs() > 0.05));
}

#[test]
fn a_short_note_under_80_ms_never_engages_vibrato_and_ends_cleanly() {
    let with = voice(&StringPatch::default(), 45, 1.0, 0.2, Some(0.05), SR, 4);
    let without = voice(&StringPatch { vibrato: 0.0, ..StringPatch::default() }, 45, 1.0, 0.2, Some(0.05), SR, 4);
    let cut = (0.08 * SR as f64) as usize;
    assert_eq!(with[..cut], without[..cut], "vibrato starts at 80 ms");
    // Released at 50 ms with 250 ms release: silent by 300 ms.
    assert!(voice(&StringPatch::default(), 45, 1.0, 0.31, Some(0.05), SR, 4)[(0.3 * SR as f64) as usize..].iter().all(|x| *x == 0.0));
}

