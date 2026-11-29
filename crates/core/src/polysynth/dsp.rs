//! Poly-synth realtime voice. Runs on the audio thread: no allocation, locks or I/O; all state
//! is plain `Copy` data inside the engine's preallocated voice pool.
//!
//! * Oscillators: phase restarts at 0 on every note-on (deterministic). Sine is a pure-arithmetic
//!   polynomial (identical on every platform); triangle is exact (no step discontinuities); saw
//!   and square get a four-point **polyBLEP** correction (integrated cubic B-spline residual) at
//!   every discontinuity so partials above Nyquist do not fold back. An oscillator whose pitch reaches 0.45·sr is muted instead of
//!   aliasing.
//! * Envelopes ([`ExpEnv`]): defined exactly below.
//! * Filter: the FX phase's 12 dB/oct RBJ biquad (`fx::dsp::Biquad`), redesigned every
//!   [`CONTROL_INTERVAL`] samples from cutoff × key track × filter env × LFO.
//! * Continuous patch parameters (levels, detune, cutoff, resonance, env amount, key track,
//!   LFO depth) ramp linearly over `fx::RAMP_SECS` (5 ms) to new targets when a patch edit
//!   arrives during a note (the engine swaps in the recompiled instrument; the voice keeps its
//!   state and ramps).
//! * `Pluck` slots are Karplus–Strong strings ([`super::string`]): excited on the voice's first
//!   sample (so a glide's start pitch is known), retuned every [`CONTROL_INTERVAL`] samples (the
//!   delay follows glide, legato and the LFO), then mixed like an oscillator.
//! * `Kick` slots are bass drums ([`super::kick`]): a phase-accumulated exponential pitch
//!   sweep (TUNE + the slot's offsets; the played note only with key track on), a seeded click
//!   and drive. TUNE rides on the slot's detune ramp and drive has its own ramp, so edits
//!   during a hit are smoothed like every other continuous parameter. A patch with a kick slot
//!   and HOLD off is a one-shot: its amp envelope decays to silence (sustain counts as 0) and
//!   note-off is ignored.
//! * Guards: denormals are flushed by the biquad, a non-finite sample resets the filter and
//!   outputs silence, and the output is clamped to ±[`OUT_LIMIT`].

use crate::envelope::{Adsr, Stage};
use crate::fx::dsp::Biquad;
use crate::fx::Ramp;
use crate::instrument::{Instrument, NoteCtx, VoiceState};

use super::kick::KickOsc;
use super::string::KsString;
use super::{FilterKind, LfoTarget, SynthPatch, Wave, KICK_KEY_ROOT, LFO_CUTOFF_OCT, LFO_PITCH_CENTS};

/// Shortest attack, decay and release (s): faster settings are clamped here so no envelope
/// stage can produce a step (a click).
pub const ENV_MIN_SECS: f32 = 0.001;
/// Exponential stages (decay, release) reach −60 dB (×0.001) of their distance in their time.
pub const ENV_DB_RANGE: f64 = 60.0;
/// Below this level (−100 dB) a releasing voice ends.
pub const ENV_FLOOR: f64 = 1e-5;
/// Filter coefficients are recomputed every this many samples.
pub const CONTROL_INTERVAL: u32 = 8;
/// Per-voice output clamp.
pub const OUT_LIMIT: f32 = 8.0;

/// Deterministic sine of `2π·phase` (phase any real; pure arithmetic). Range-reduced to
/// [−π/2, π/2] and evaluated with an odd Taylor polynomial to x¹⁵ (error < 1e-12).
#[inline]
pub fn sin_tau(phase: f64) -> f64 {
    let p = phase - phase.floor(); // 0..1
    // Map to x ∈ [−0.25, 0.25] turns with sin(2πp) = ±sin(2πx).
    let (x, sign) = if p < 0.25 {
        (p, 1.0)
    } else if p < 0.75 {
        (0.5 - p, 1.0)
    } else {
        (p - 1.0, 1.0)
    };
    let x = x * std::f64::consts::TAU;
    let x2 = x * x;
    // sin x = x − x³/3! + x⁵/5! − … (Horner).
    let mut t = 1.0 / 1_307_674_368_000.0; // 1/15!
    t = 1.0 / 6_227_020_800.0 - x2 * t; // 1/13!
    t = 1.0 / 39_916_800.0 - x2 * t; // 1/11!
    t = 1.0 / 362_880.0 - x2 * t; // 1/9!
    t = 1.0 / 5_040.0 - x2 * t; // 1/7!
    t = 1.0 / 120.0 - x2 * t; // 1/5!
    t = 1.0 / 6.0 - x2 * t; // 1/3!
    t = 1.0 - x2 * t;
    sign * x * t
}

/// Two-sample polynomial band-limited step residual (polyBLEP) at phase `t` ∈ [0, 1) for a
/// unit upward step at t = 0, with phase increment `dt` (< 0.5).
#[inline]
pub fn poly_blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Integral of the cubic B-spline from −2 to `x` (a smooth unit step over x ∈ [−2, 2]).
#[inline]
fn bspline_step(x: f64) -> f64 {
    if x <= -2.0 {
        0.0
    } else if x <= -1.0 {
        let u = x + 2.0;
        u * u * u * u / 24.0
    } else if x <= 0.0 {
        1.0 / 24.0 + (4.0 * x - 2.0 * x * x * x - 0.75 * x * x * x * x + 2.75) / 6.0
    } else if x < 2.0 {
        1.0 - bspline_step(-x)
    } else {
        1.0
    }
}

/// Four-point polyBLEP: the step residual of the integrated cubic B-spline (support of two
/// samples on each side of the discontinuity), scaled like [`poly_blep`] (a step of 2). Its
/// smoothing kernel's spectrum is sinc⁴, so partials just above Nyquist — which fold to just
/// below it, where the two-point residual barely helps — are suppressed by a further
/// 15–25 dB. Needs `dt` < 0.25; higher pitches fall back to the two-point residual.
#[inline]
pub fn poly_blep4(t: f64, dt: f64) -> f64 {
    if dt >= 0.25 {
        return poly_blep(t, dt);
    }
    if t < 2.0 * dt {
        -2.0 * bspline_step(-t / dt)
    } else if t > 1.0 - 2.0 * dt {
        2.0 * bspline_step((t - 1.0) / dt)
    } else {
        0.0
    }
}

/// One oscillator sample at phase `t` ∈ [0, 1) with increment `dt` (cycles per sample).
#[inline]
pub fn osc_sample(wave: Wave, t: f64, dt: f64) -> f64 {
    match wave {
        Wave::Sine | Wave::Pluck | Wave::Kick => sin_tau(t),
        // Starts at 0 going up, like the sine: exact, continuous (only its slope breaks).
        Wave::Triangle => {
            let u = t + 0.25;
            let u = u - u.floor();
            1.0 - 4.0 * (u - 0.5).abs()
        }
        // Rising ramp −1 → 1 with the step at t = 0 (falling by 2) smoothed.
        Wave::Saw => (2.0 * t - 1.0) - poly_blep4(t, dt),
        // +1 for the first half, −1 for the second: rising step at 0, falling step at ½.
        Wave::Square => {
            let naive = if t < 0.5 { 1.0 } else { -1.0 };
            let t2 = t + 0.5;
            naive + poly_blep4(t, dt) - poly_blep4(t2 - t2.floor(), dt)
        }
    }
}

/// LFO value in −1..1 at phase `t` (all shapes start at 0 going up, except square).
#[inline]
fn lfo_sample(wave: Wave, t: f64) -> f64 {
    match wave {
        Wave::Sine | Wave::Pluck | Wave::Kick => sin_tau(t),
        Wave::Triangle => osc_sample(Wave::Triangle, t, 0.0),
        Wave::Saw => {
            let u = t + 0.5;
            2.0 * (u - u.floor()) - 1.0
        }
        Wave::Square => if t < 0.5 { 1.0 } else { -1.0 },
    }
}

/// Envelope with a **linear attack** and **exponential decay and release**, defined exactly:
///
/// * note-on: the level restarts at 0 (retrigger restarts from 0) and rises by
///   `1 / (attack · sr)` per sample, reaching 1.0 after `attack` seconds;
/// * decay: the distance to the sustain level is multiplied by `0.001^(1 / (decay · sr))` per
///   sample, i.e. it shrinks by 60 dB in `decay` seconds; within 1e-6 of sustain it locks there
///   (and with sustain 0 the voice ends);
/// * release: the level — **whatever it is at note-off**, including mid-attack — is multiplied
///   by `0.001^(1 / (release · sr))` per sample, so it is 60 dB below its note-off value
///   `release` seconds later; below [`ENV_FLOOR`] (−100 dB) the envelope ends;
/// * every time is clamped to at least [`ENV_MIN_SECS`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ExpEnv {
    pub stage: Stage,
    pub level: f64,
    attack_inc: f64,
    decay_mul: f64,
    sustain: f64,
    release_mul: f64,
}

/// Per-sample multiplier that shrinks a value by [`ENV_DB_RANGE`] dB in `secs`.
pub fn exp_mul(secs: f32, sr: f32) -> f64 {
    let n = (secs.max(ENV_MIN_SECS) as f64 * sr.max(1.0) as f64).max(1.0);
    10f64.powf(-ENV_DB_RANGE / 20.0 / n)
}

impl ExpEnv {
    pub fn start(&mut self, a: &Adsr, sr: f32) {
        self.level = 0.0;
        // A whole number of samples, so the level is exactly 1.0 after `attack` seconds.
        self.attack_inc = 1.0 / (a.attack.max(ENV_MIN_SECS) as f64 * sr.max(1.0) as f64).round().max(1.0);
        self.decay_mul = exp_mul(a.decay, sr);
        self.sustain = if a.sustain.is_finite() { a.sustain.clamp(0.0, 1.0) as f64 } else { 1.0 };
        self.release_mul = exp_mul(a.release, sr);
        self.stage = Stage::Attack;
    }

    /// Note-off: release from the current level (no jump).
    pub fn release(&mut self) {
        if matches!(self.stage, Stage::Attack | Stage::Decay | Stage::Sustain) {
            self.stage = Stage::Release;
        }
    }

    pub fn is_done(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// Per-sample attack increment (the attack ramp step).
    pub fn attack_step(&self) -> f64 {
        self.attack_inc
    }

    #[inline]
    pub fn next(&mut self) -> f64 {
        match self.stage {
            Stage::Idle => self.level = 0.0,
            Stage::Attack => {
                self.level += self.attack_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                let d = (self.level - self.sustain) * self.decay_mul;
                self.level = self.sustain + d;
                if d < 1e-6 {
                    self.level = self.sustain;
                    self.stage = if self.sustain <= ENV_FLOOR { Stage::Idle } else { Stage::Sustain };
                }
            }
            Stage::Sustain => self.level = self.sustain,
            Stage::Release => {
                self.level *= self.release_mul;
                if self.level < ENV_FLOOR {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// Ramped parameters (index into [`PolyVoice::ramps`]).
const R_LEVEL: usize = 0; // 0..3 osc levels, 3 noise
const R_NOISE: usize = 3;
const R_DETUNE: usize = 4; // 4..7 osc offsets (semitones)
const R_CUTOFF: usize = 7; // log2 Hz
const R_Q: usize = 8;
const R_ENV_AMT: usize = 9;
const R_KEYTRACK: usize = 10;
const R_LFO_DEPTH: usize = 11;
const R_DRIVE: usize = 12; // 12..15 kick drive per slot
const N_RAMPS: usize = 15;

/// A slot's pitch offset in semitones: a kick slot adds TUNE relative to [`KICK_KEY_ROOT`].
fn slot_offset(p: &SynthPatch, k: usize) -> f32 {
    let o = p.osc[k].offset();
    if p.osc[k].wave == Wave::Kick { o + p.kick[k].tune as f32 - KICK_KEY_ROOT as f32 } else { o }
}

fn targets(p: &SynthPatch) -> [f32; N_RAMPS] {
    [
        p.osc[0].level,
        p.osc[1].level,
        p.osc[2].level,
        p.noise_level,
        slot_offset(p, 0),
        slot_offset(p, 1),
        slot_offset(p, 2),
        p.filter.cutoff_hz.max(1.0).log2(),
        p.filter.q,
        p.filter.env_amount,
        p.filter.key_track,
        p.lfo.depth,
        p.kick[0].drive,
        p.kick[1].drive,
        p.kick[2].drive,
    ]
}

/// Per-voice poly-synth state (inside the engine's `VoiceState`).
#[derive(Clone, Copy, Debug, Default)]
pub struct PolyVoice {
    /// Played note (semitones, MIDI numbering, channel transpose included).
    pub note: f32,
    pub phase: [f64; 3],
    pub lfo_phase: f64,
    pub amp: ExpEnv,
    pub fenv: ExpEnv,
    pub filter: Biquad,
    pub ramps: [Ramp; N_RAMPS],
    pub ramp_len: u32,
    pub vel_gain: f32,
    pub rng: u32,
    pub countdown: u32,
    /// The voice has already seen its note-off.
    pub released: bool,
    /// `Pluck` slots' strings, their excitation seed, and whether the burst is still to load.
    pub strings: [KsString; 3],
    pub excite_seed: u32,
    pub excite_pending: bool,
    /// `Kick` slots' drums.
    pub kicks: [KickOsc; 3],
}

/// The poly-synth instrument: an immutable, sanitized patch snapshot (one per compile).
#[derive(Clone, Debug, PartialEq)]
pub struct PolySynth {
    pub patch: SynthPatch,
}

impl PolySynth {
    pub fn new(patch: SynthPatch) -> Self {
        PolySynth { patch: patch.sanitized() }
    }
}

/// Gate envelope the engine toggles (its release() marks note-off); never ticked here.
const GATE: Adsr = Adsr { attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.0 };

#[inline]
fn noise(state: &mut u32) -> f64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f64 / u32::MAX as f64) * 2.0 - 1.0
}

impl Instrument for PolySynth {
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx) {
        let p = &self.patch;
        let sr = ctx.sample_rate.max(1.0);
        v.sr = sr;
        v.vel = ctx.velocity;
        v.env.start(&GATE, sr);
        let ps = &mut v.ps;
        ps.note = ctx.pitch as f32 + ctx.transpose;
        ps.phase = [0.0; 3];
        ps.lfo_phase = 0.0;
        // One-shot kick: the amp envelope always decays to silence.
        let amp = if p.one_shot() { Adsr { sustain: 0.0, ..p.amp_env } } else { p.amp_env };
        ps.amp.start(&amp, sr);
        ps.fenv.start(&p.filter_env, sr);
        ps.filter = Biquad::default();
        let t = targets(p);
        for (r, t) in ps.ramps.iter_mut().zip(t) {
            *r = Ramp::at(t);
        }
        ps.ramp_len = (crate::fx::RAMP_SECS * sr).round() as u32;
        let s = p.velocity_sensitivity.clamp(0.0, 1.0);
        ps.vel_gain = 1.0 - s + s * ctx.velocity.clamp(0.0, 1.0);
        ps.rng = ctx.seed | 1;
        ps.countdown = 0;
        ps.released = false;
        ps.excite_seed = ctx.excite_seed;
        ps.excite_pending = true;
    }

    fn legato(&self, v: &mut VoiceState, pitch: u8, transpose: f32) {
        v.ps.note = pitch as f32 + transpose;
    }

    #[inline]
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        let p = &self.patch;
        let sr = v.sr as f64;
        let pitch_mod = v.pitch_mod;
        // Note-off from the engine (gate envelope left its open stages).
        let gate_open = matches!(v.env.stage, Stage::Attack | Stage::Decay | Stage::Sustain);
        let ps = &mut v.ps;
        if !gate_open && !ps.released && !p.one_shot() {
            ps.released = true;
            ps.amp.release();
            ps.fenv.release();
        }
        // Parameter smoothing towards the current patch.
        let t = targets(p);
        for (r, t) in ps.ramps.iter_mut().zip(t) {
            if r.target != t {
                r.set(t, ps.ramp_len);
            }
            r.tick();
        }
        let r = |k: usize| ps.ramps[k].cur;
        // LFO (restarts with each note: key sync).
        let lfo = if r(R_LFO_DEPTH) > 0.0 {
            let l = lfo_sample(p.lfo.wave, ps.lfo_phase) as f32 * r(R_LFO_DEPTH);
            ps.lfo_phase += p.lfo.rate_hz as f64 / sr;
            ps.lfo_phase -= ps.lfo_phase.floor();
            l
        } else {
            0.0
        };
        let (lfo_pitch, lfo_cut, lfo_amp) = match p.lfo.target {
            LfoTarget::Pitch => (lfo * LFO_PITCH_CENTS / 100.0, 0.0, 0.0),
            LfoTarget::Cutoff => (0.0, lfo * LFO_CUTOFF_OCT, 0.0),
            // Tremolo: 1 at the LFO's crest, 1 − depth at its trough.
            LfoTarget::Amp => (0.0, 0.0, r(R_LFO_DEPTH) * (0.5 - 0.5 * lfo / r(R_LFO_DEPTH).max(1e-9))),
        };
        let note = ps.note + pitch_mod + lfo_pitch;
        let base = 440.0 * (((note - 69.0) / 12.0) as f64).exp2();
        let nyq = 0.45 * sr;
        // Oscillators + noise → mixer.
        let control = ps.countdown == 0;
        let mut mix = 0.0f64;
        for k in 0..3 {
            let level = r(R_LEVEL + k);
            let f = base * ((r(R_DETUNE + k) / 12.0) as f64).exp2();
            if p.osc[k].wave == Wave::Pluck {
                let sp = p.pluck[k].params();
                if control {
                    ps.strings[k].tune(f, sr, &sp);
                }
                if ps.excite_pending {
                    // Each slot gets its own burst (layered strings are not phase-locked).
                    let seed = ps.excite_seed ^ (k as u32).wrapping_mul(0x9E37_79B9);
                    ps.strings[k].excite(seed, sr, &sp);
                }
                mix += ps.strings[k].next() * level as f64;
                continue;
            }
            if p.osc[k].wave == Wave::Kick {
                let ks = &p.kick[k];
                if ps.excite_pending {
                    let seed = ps.excite_seed ^ (k as u32).wrapping_mul(0x9E37_79B9);
                    ps.kicks[k].start(seed, sr, &ks.params());
                    ps.kicks[k].prime(r(R_DRIVE + k) as f64);
                }
                // Key track off: every hit is TUNE (the played note is replaced by the root;
                // bends and the LFO still apply).
                let f = if ks.key_track {
                    f
                } else {
                    let n = KICK_KEY_ROOT as f32 + (note - ps.note);
                    440.0 * (((n - 69.0) / 12.0) as f64).exp2() * ((r(R_DETUNE + k) / 12.0) as f64).exp2()
                };
                mix += ps.kicks[k].next(f, r(R_DRIVE + k) as f64, sr) * level as f64;
                continue;
            }
            let dt = f / sr;
            if level > 0.0 && f < nyq {
                mix += osc_sample(p.osc[k].wave, ps.phase[k], dt) * level as f64;
            }
            ps.phase[k] += dt;
            ps.phase[k] -= ps.phase[k].floor();
        }
        ps.excite_pending = false;
        if r(R_NOISE) > 0.0 {
            mix += noise(&mut ps.rng) * r(R_NOISE) as f64;
        }
        // VCF.
        let fe = ps.fenv.next();
        if ps.countdown == 0 {
            ps.countdown = CONTROL_INTERVAL;
            let oct = r(R_CUTOFF) + r(R_KEYTRACK) * (note - 60.0) / 12.0 + r(R_ENV_AMT) * fe as f32 + lfo_cut;
            let fc = oct.exp2().clamp(20.0, (20_000.0f32).min(0.45 * v.sr));
            let shape = if p.filter.kind == FilterKind::HighPass { crate::fx::dsp::Shape::HighPass } else { crate::fx::dsp::Shape::LowPass };
            ps.filter.design(shape, v.sr, fc, std::f32::consts::FRAC_1_SQRT_2 + r(R_Q).clamp(0.0, 1.0) * 9.3, 0.0);
        }
        ps.countdown -= 1;
        let mut y = ps.filter.process_mono(mix as f32);
        if !y.is_finite() {
            ps.filter.reset();
            y = 0.0;
        }
        // VCA.
        let a = ps.amp.next() as f32;
        let y = (y * a * ps.vel_gain * (1.0 - lfo_amp)).clamp(-OUT_LIMIT, OUT_LIMIT);
        out[0] = y;
        out[1] = y;
        !ps.amp.is_done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_is_accurate() {
        for i in 0..1000 {
            let p = i as f64 / 1000.0 * 3.0 - 1.0;
            let want = (p * std::f64::consts::TAU).sin();
            assert!((sin_tau(p) - want).abs() < 1e-11, "{p}");
        }
    }

    #[test]
    fn envelope_is_exactly_as_documented() {
        let sr = 1000.0;
        let mut e = ExpEnv::default();
        e.start(&Adsr { attack: 0.1, decay: 0.2, sustain: 0.5, release: 0.3 }, sr);
        // Linear attack: k/100 after k samples, 1.0 at 100.
        for k in 1..=100 {
            let v = e.next();
            assert!((v - k as f64 / 100.0).abs() < 1e-6, "attack {k}: {v}");
        }
        assert_eq!(e.stage, Stage::Decay);
        // Decay: distance to sustain is 60 dB smaller after 0.2 s.
        for _ in 0..200 {
            e.next();
        }
        assert!(((e.level - 0.5) / 0.5 - 0.001).abs() < 1e-6, "decay −60 dB: {}", e.level);
        while e.stage == Stage::Decay {
            e.next();
        }
        assert_eq!((e.stage, e.level), (Stage::Sustain, 0.5));
        e.release();
        for _ in 0..300 {
            e.next();
        }
        assert!((e.level / 0.5 - 0.001).abs() < 1e-6, "release −60 dB of the note-off level: {}", e.level);
        while !e.is_done() {
            e.next();
        }
    }

    #[test]
    fn four_point_residual_is_a_smooth_step() {
        assert!((bspline_step(0.0) - 0.5).abs() < 1e-12);
        assert!((bspline_step(-1.0) - 1.0 / 24.0).abs() < 1e-12);
        assert!((bspline_step(1.0) - 23.0 / 24.0).abs() < 1e-12);
        let mut prev = 0.0;
        for i in -200..=200 {
            let v = bspline_step(i as f64 / 100.0);
            assert!(v >= prev - 1e-12);
            prev = v;
        }
        // Continuous across the wrap: just before the step (+2·S(0⁻)) and just after (−2·S(0⁺) …).
        let dt = 0.05;
        assert!((poly_blep4(1.0 - 1e-12, dt) - 1.0).abs() < 1e-6);
        assert!((poly_blep4(0.0, dt) - -1.0).abs() < 1e-6);
        assert_eq!(poly_blep4(0.5, dt), 0.0);
    }

    #[test]
    fn polyblep_residual_is_continuous_and_zero_away_from_the_step() {
        let dt = 0.05;
        assert_eq!(poly_blep(0.5, dt), 0.0);
        assert!((poly_blep(0.0, dt) - -1.0).abs() < 1e-12);
        assert!((poly_blep(1.0 - 1e-12, dt) - 1.0).abs() < 1e-9);
        assert!(poly_blep(dt, dt).abs() < 1e-12 && poly_blep(1.0 - dt, dt).abs() < 1e-12);
    }
}
