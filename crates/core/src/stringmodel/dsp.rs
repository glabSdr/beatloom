//! The string-model voice: a streaming port of the console synth's `synthesize_note`
//! (`tests/reference/guitar_synth.rs`, the oracle). The console renders a whole note at once in
//! closed form in `t`; this voice evaluates the *same* formula one sample at a time, so its
//! output equals the oracle's (with `volume = 1`, a matched seed) — the golden tests in
//! `crates/core/tests/string_model.rs` hold it to 1e-6 per sample and in practice it is
//! bit-identical.
//!
//! Ported verbatim, quirks included (do not "fix" them; any improvement goes behind a parameter
//! that defaults to the original):
//! * 12 partials, amplitude / decay-multiplier tables as in the console; `f_n = n·f0·√(1+B·n²)`
//!   with `B = 0.00015` below 100 Hz, else `0.00045` (× the inharmonicity scale, default 1);
//!   partials at or above Nyquist are skipped.
//! * Per-partial envelopes `exp(−decay·mult·t)`; a 3 ms quadratic attack.
//! * Pluck noise: 15 ms of LCG noise (`x' = 1664525·x + 1013904223`), amplitude 0.25,
//!   envelope `(1 − t/0.015)²`.
//! * Body resonance: a fixed 90 Hz sine, level 0.04, `exp(−decay·0.5·t)`, ×0.3 at and above 200 Hz.
//! * "Vibrato": a *separate* 0.05-amplitude sine at `f·(1 + depth(t))·t` — a detune layer, not
//!   true FM — whose depth fades in after 80 ms (0.2 % at 5 Hz).
//! * Normalization by the sum of the partial amplitudes **+ 0.25**, then a clamp to ±1.
//!
//! Dropped at the door: the console's `volume` (channel gain owns loudness) and `duration`
//! (note-off owns length). The ONE addition: a click-free note-off — the engine's gate envelope
//! (`VoiceState::env`, attack 0 / sustain 1) releases linearly from its current value over the
//! patch's release time. Velocity scales the voice linearly.
//!
//! Parameters are snapshotted at note-on (an edit changes the next note, never a sounding one,
//! so a decay edit cannot step a closed-form envelope). The pitch is fixed at note-on too: the
//! closed form `sin(2π·f·t)` cannot follow a glide without chirping, so glide, bends and the
//! channel LFO's pitch do not apply to this kind (the console has none either).
//!
//! Audio-thread rules: plain `Copy` state inside the engine's preallocated voice pool; no
//! allocation, locks or I/O.

use std::f64::consts::PI;

use crate::envelope::Adsr;
use crate::instrument::{Instrument, NoteCtx, VoiceState};

use super::StringPatch;

/// (harmonic number, relative amplitude, decay multiplier) — verbatim from the console.
pub const HARMONICS: [(f64, f64, f64); 12] = [
    (1.0, 1.000, 1.0),
    (2.0, 0.500, 1.3),
    (3.0, 0.350, 1.6),
    (4.0, 0.200, 2.0),
    (5.0, 0.180, 2.4),
    (6.0, 0.120, 2.8),
    (7.0, 0.090, 3.2),
    (8.0, 0.060, 3.6),
    (9.0, 0.045, 4.0),
    (10.0, 0.030, 4.5),
    (11.0, 0.020, 5.0),
    (12.0, 0.012, 5.5),
];

/// Attack (s), quadratic.
pub const ATTACK_SECS: f64 = 0.003;
/// Pluck-noise window (s).
pub const NOISE_SECS: f64 = 0.015;
/// Body resonance frequency (Hz) and the fundamental below which it is at full level.
pub const BODY_HZ: f64 = 90.0;
pub const BODY_FULL_BELOW_HZ: f64 = 200.0;
/// Vibrato onset (s), fade-in rate (1/s), rate (Hz) and its layer's amplitude.
pub const VIBRATO_ONSET: f64 = 0.08;
pub const VIBRATO_FADE: f64 = 4.0;
pub const VIBRATO_HZ: f64 = 5.0;
pub const VIBRATO_LAYER: f64 = 0.05;
/// The inharmonicity branch: `B` below / at-and-above [`INHARM_SPLIT_HZ`].
pub const INHARM_LOW: f64 = 0.00015;
pub const INHARM_HIGH: f64 = 0.00045;
pub const INHARM_SPLIT_HZ: f64 = 100.0;
/// The `+0.25` in the console's normalizer (budgeted for the pluck noise).
pub const NORM_NOISE: f64 = 0.25;
/// A voice ends once its envelope bound is below this (−100 dB).
pub const END_FLOOR: f64 = 1e-5;

/// The console's noise seed for a frequency: `(freq·1000) as u32 ^ 0xDEADBEEF`. Tests inject it
/// to match the oracle; the engine seeds from (note-on frame, note, channel) instead.
pub fn oracle_seed(freq: f64) -> u32 {
    (freq * 1000.0) as u32 ^ 0xDEAD_BEEF
}

/// The normalizer: sum of the partial amplitudes + 0.25 (computed exactly as the console does).
pub fn amp_sum() -> f64 {
    HARMONICS.iter().map(|h| h.1).sum::<f64>() + NORM_NOISE
}

/// `B` for a fundamental (the console's 100 Hz branch) times `scale`.
pub fn inharmonicity(freq: f64, scale: f64) -> f64 {
    let b = if freq < INHARM_SPLIT_HZ { INHARM_LOW } else { INHARM_HIGH };
    // ×1.0 is exact, so the default stays bit-identical to the console.
    b * scale
}

/// The per-note sound parameters (a snapshot of the patch at note-on).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmParams {
    pub decay: f64,
    pub noise: f64,
    pub body: f64,
    pub vibrato: f64,
    pub inharm_scale: f64,
}

impl SmParams {
    /// The console's values for `decay`.
    pub fn oracle(decay: f64) -> Self {
        SmParams { decay, noise: 0.25, body: 0.04, vibrato: 0.002, inharm_scale: 1.0 }
    }
}

/// One sounding string (plain data, lives in `VoiceState`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SmVoice {
    /// Samples since note-on.
    pub i: u64,
    pub sr: f64,
    pub freq: f64,
    /// Partial frequencies; 0 marks a partial skipped at Nyquist.
    pub pf: [f64; 12],
    pub decay: f64,
    pub noise_amp: f64,
    pub body: f64,
    pub vibrato: f64,
    pub amp_sum: f64,
    pub noise_state: u32,
    /// Sample index from which the whole voice is below [`END_FLOOR`].
    pub end: u64,
    pub vel: f32,
}

impl SmVoice {
    /// Start a note at `freq` Hz. `seed` is the LCG's initial state.
    pub fn start(&mut self, freq: f64, sr: f64, seed: u32, p: &SmParams) {
        let b = inharmonicity(freq, p.inharm_scale);
        let mut pf = [0.0; 12];
        for (k, &(n, _, _)) in HARMONICS.iter().enumerate() {
            let partial_freq = n * freq * (1.0 + b * n * n).sqrt();
            pf[k] = if partial_freq >= sr / 2.0 { 0.0 } else { partial_freq };
        }
        let amp_sum = amp_sum();
        // Every component is bounded by its level × exp(−decay·0.5·t) (the slowest decay, the
        // body's) once the 15 ms noise is over.
        let bound = (HARMONICS.iter().map(|h| h.1).sum::<f64>() + p.body.abs() + VIBRATO_LAYER) / amp_sum;
        let t_end = (bound / END_FLOOR).ln().max(0.0) / (0.5 * p.decay);
        let end = ((t_end.max(NOISE_SECS) * sr).ceil()).min(u64::MAX as f64 / 2.0) as u64;
        *self = SmVoice {
            i: 0,
            sr,
            freq,
            pf,
            decay: p.decay,
            noise_amp: p.noise,
            body: p.body,
            vibrato: p.vibrato,
            amp_sum,
            noise_state: seed,
            end,
            vel: self.vel,
        };
    }

    /// The next sample exactly as the console computes it (f64, `volume = 1`, clamped to ±1).
    #[inline]
    pub fn next_f64(&mut self) -> f64 {
        let t = self.i as f64 / self.sr;
        self.i += 1;
        let decay = self.decay;
        let freq = self.freq;

        let attack_time = ATTACK_SECS;
        let attack_env = if t < attack_time {
            let r = t / attack_time;
            r * r
        } else {
            1.0
        };

        let mut signal = 0.0;
        for (k, &(_, amp, decay_mult)) in HARMONICS.iter().enumerate() {
            let partial_freq = self.pf[k];
            if partial_freq == 0.0 {
                continue;
            }
            let partial_env = (-decay * decay_mult * t).exp();
            signal += amp * partial_env * (2.0 * PI * partial_freq * t).sin();
        }

        let pluck_noise = if t < NOISE_SECS {
            self.noise_state = self.noise_state.wrapping_mul(1664525).wrapping_add(1013904223);
            let raw_noise = (self.noise_state as f64 / u32::MAX as f64) * 2.0 - 1.0;
            let noise_env = (1.0 - t / NOISE_SECS) * (1.0 - t / NOISE_SECS);
            self.noise_amp * raw_noise * noise_env
        } else {
            0.0
        };

        let body_freq = BODY_HZ;
        let body_resonance = self.body * (-decay * 0.5 * t).exp() * (2.0 * PI * body_freq * t).sin() * (if freq < BODY_FULL_BELOW_HZ { 1.0 } else { 0.3 });

        let vibrato_onset = VIBRATO_ONSET;
        let vibrato_depth = if t > vibrato_onset {
            let blend = ((t - vibrato_onset) * VIBRATO_FADE).min(1.0);
            blend * self.vibrato * (2.0 * PI * VIBRATO_HZ * t).sin()
        } else {
            0.0
        };
        let vibrato_contribution = VIBRATO_LAYER * (-decay * t).exp() * (2.0 * PI * freq * (1.0 + vibrato_depth) * t).sin();

        let sample = attack_env * (signal + pluck_noise + body_resonance + vibrato_contribution) / self.amp_sum;
        sample.clamp(-1.0, 1.0)
    }

    /// Whether the string has rung out (below −100 dB).
    pub fn finished(&self) -> bool {
        self.i >= self.end
    }
}

/// The string-model instrument: an immutable, sanitized patch snapshot (one per compile).
#[derive(Clone, Debug, PartialEq)]
pub struct StringModel {
    pub patch: StringPatch,
}

impl StringModel {
    pub fn new(patch: StringPatch) -> Self {
        StringModel { patch: patch.sanitized() }
    }
}

/// Fundamental (Hz) of a note through the project pitch system (A440, 12-TET).
pub fn note_hz(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

impl Instrument for StringModel {
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx) {
        let sr = ctx.sample_rate.max(1.0);
        v.sr = sr;
        v.vel = ctx.velocity.clamp(0.0, 1.0);
        // The gate: open at 1.0 from the first sample; note-off releases linearly from the
        // current value over the patch's release (no click).
        v.env.start(&Adsr { attack: 0.0, decay: 0.0, sustain: 1.0, release: self.patch.release_s as f32 }, sr);
        let f = note_hz(ctx.pitch as f64 + ctx.transpose as f64);
        v.sm.vel = v.vel;
        v.sm.start(f, sr as f64, ctx.excite_seed, &self.patch.params());
    }

    #[inline]
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        if v.env.is_done() || v.sm.finished() {
            out[0] = 0.0;
            out[1] = 0.0;
            return false;
        }
        let g = v.env.next() as f64 * v.sm.vel as f64;
        let y = (v.sm.next_f64() * g) as f32;
        out[0] = y;
        out[1] = y;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amp_sum_and_branch_are_the_consoles() {
        assert!((amp_sum() - (2.607 + 0.25)).abs() < 1e-12);
        assert_eq!(inharmonicity(99.99, 1.0), 0.00015);
        assert_eq!(inharmonicity(100.0, 1.0), 0.00045);
        assert_eq!(oracle_seed(82.41), 82_410u32 ^ 0xDEAD_BEEF);
    }

    #[test]
    fn partials_above_nyquist_are_skipped() {
        let mut v = SmVoice::default();
        v.start(2000.0, 44_100.0, 1, &SmParams::oracle(3.0));
        // 11·2000·√(1+0.00045·121) ≈ 22 584 ≥ 22 050: partials 11 and 12 are dropped.
        assert!(v.pf[9] > 0.0);
        assert_eq!((v.pf[10], v.pf[11]), (0.0, 0.0));
    }

    #[test]
    fn the_voice_ends_once_rung_out() {
        let mut v = SmVoice::default();
        v.start(110.0, 44_100.0, 1, &SmParams::oracle(3.0));
        // Bound ≈ 1.0 → ln(1e5)/1.5 ≈ 7.7 s.
        let t = v.end as f64 / 44_100.0;
        assert!((7.0..8.0).contains(&t), "{t}");
    }
}
