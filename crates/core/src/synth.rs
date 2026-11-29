//! Procedural synth bank. Every sound is computed; no sample files are involved.
//!
//! Each preset exposes the same three parameters (`tune`, `decay`, `tone`).

use crate::instrument::{semitone_ratio, Instrument, NoteCtx, VoiceState};
use crate::model::{SynthParams, SynthPreset};

/// Silence threshold for self-decaying voices (~ -80 dB).
const SILENT: f32 = 1e-4;

#[derive(Clone, Copy, Debug)]
pub struct SynthInstrument {
    pub preset: SynthPreset,
    pub params: SynthParams,
}

/// Deterministic sine of `2π·phase`, phase in [0, 1). Pure arithmetic → identical on every platform.
#[inline]
pub fn sin01(phase: f32) -> f32 {
    let x = phase - phase.floor(); // 0..1
    let x = 2.0 * x - 1.0; // -1..1, sin(2πp) = -sin(πx)
    let y = 4.0 * x * (1.0 - x.abs());
    -(0.225 * (y * y.abs() - y) + y)
}

#[inline]
fn noise(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// One-pole low-pass coefficient for cutoff `fc` (cheap, deterministic approximation).
#[inline]
fn lp_coef(fc: f32, sr: f32) -> f32 {
    let w = std::f32::consts::TAU * fc / sr;
    (w / (1.0 + w)).clamp(0.0, 1.0)
}

/// Per-sample multiplier giving a time constant of `tau` seconds.
fn decay_coef(tau: f32, sr: f32) -> f32 {
    (-1.0 / (tau.max(1e-4) * sr)).exp()
}

/// PolyBLEP saw, phase 0..1, increment `dt`.
#[inline]
fn saw(phase: f32, dt: f32) -> f32 {
    let mut v = 2.0 * phase - 1.0;
    if phase < dt {
        let t = phase / dt;
        v -= t + t - t * t - 1.0;
    } else if phase > 1.0 - dt {
        let t = (phase - 1.0) / dt;
        v -= t * t + t + t + 1.0;
    }
    v
}

#[inline]
fn advance(phase: &mut f32, dt: f32) {
    *phase += dt;
    if *phase >= 1.0 {
        *phase -= 1.0;
    }
}

fn midi_hz(pitch: f32) -> f32 {
    440.0 * semitone_ratio((pitch - 69.0) as f64) as f32
}

impl Instrument for SynthInstrument {
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx) {
        let p = self.params.sanitized();
        let sr = ctx.sample_rate.max(1.0);
        *v = VoiceState { sr, vel: ctx.velocity, params: p, rng: ctx.seed | 1, ..VoiceState::default() };
        let semis = ctx.pitch as f32 - 60.0 + ctx.transpose + p.tune;
        let ratio = semitone_ratio(semis as f64) as f32;
        v.env.start(&ctx.adsr, sr);
        match self.preset {
            SynthPreset::Kick | SynthPreset::Tom => {
                let (end, mult, tau) = if self.preset == SynthPreset::Kick { (48.0, 3.5, 0.12 + p.decay * 0.6) } else { (105.0, 1.7, 0.12 + p.decay * 0.5) };
                v.freq_end = end * ratio;
                v.freq = v.freq_end * mult;
                v.pitch_coef = decay_coef(0.035, sr);
                v.amp = 1.0;
                v.amp_coef = decay_coef(tau, sr);
                v.amp2 = p.tone; // click
                v.amp2_coef = decay_coef(0.002, sr);
            }
            SynthPreset::Snare => {
                v.freq = 185.0 * ratio;
                v.amp = 1.0 - 0.6 * p.tone; // body
                v.amp_coef = decay_coef(0.06, sr);
                v.amp2 = 0.4 + 0.6 * p.tone; // noise
                v.amp2_coef = decay_coef(0.06 + p.decay * 0.25, sr);
            }
            SynthPreset::Clap => {
                v.amp = 1.0;
                v.amp_coef = decay_coef(0.008, sr);
                v.amp2 = 0.0;
                v.amp2_coef = decay_coef(0.05 + p.decay * 0.3, sr);
                v.freq = (900.0 + 1600.0 * p.tone) * ratio; // band centre
            }
            SynthPreset::ClosedHat | SynthPreset::OpenHat => {
                let tau = if self.preset == SynthPreset::ClosedHat { 0.015 + p.decay * 0.06 } else { 0.12 + p.decay * 0.6 };
                v.amp = 1.0;
                v.amp_coef = decay_coef(tau, sr);
                v.freq = (4000.0 + 5000.0 * p.tone) * ratio.min(2.0);
            }
            SynthPreset::Bass => {
                v.freq = midi_hz(ctx.pitch as f32 - 24.0 + ctx.transpose + p.tune);
                v.amp = 1.0; // filter envelope
                v.amp_coef = decay_coef(0.05 + p.decay * 0.5, sr);
            }
            SynthPreset::Keys => {
                v.freq = midi_hz(ctx.pitch as f32 + ctx.transpose + p.tune);
                v.amp = 1.0;
                v.amp_coef = decay_coef(0.25 + p.decay * 1.5, sr);
                v.amp2 = 1.0 + 4.0 * p.tone; // FM index
                v.amp2_coef = decay_coef(0.08 + p.decay * 0.3, sr);
            }
            SynthPreset::Pad => {
                v.freq = midi_hz(ctx.pitch as f32 + ctx.transpose + p.tune);
                v.phase = [0.0, 0.31, 0.67, 0.13];
                v.amp = 1.0; // brightness envelope: filter opens fully, then fades
                v.amp_coef = decay_coef(0.3 + p.decay * 6.0, sr);
            }
        }
    }

    #[inline]
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        let sr = v.sr;
        // Engine pitch modulation (porta glide, slides, LFO) in semitones.
        let fm = if v.pitch_mod != 0.0 { semitone_ratio(v.pitch_mod as f64) as f32 } else { 1.0 };
        let env = v.env.next();
        if v.env.is_done() {
            return false;
        }
        let s = match self.preset {
            SynthPreset::Kick | SynthPreset::Tom => {
                v.freq = v.freq_end + (v.freq - v.freq_end) * v.pitch_coef;
                advance(&mut v.phase[0], v.freq * fm / sr);
                let click = noise(&mut v.rng) * v.amp2 * 0.5;
                v.amp2 *= v.amp2_coef;
                let s = (sin01(v.phase[0]) + click) * v.amp;
                v.amp *= v.amp_coef;
                if v.amp < SILENT {
                    return false;
                }
                s
            }
            SynthPreset::Snare => {
                advance(&mut v.phase[0], v.freq * fm / sr);
                let body = sin01(v.phase[0]) * v.amp;
                let n = noise(&mut v.rng);
                // one-pole high-pass on noise
                let lp = lp_coef(1500.0, sr);
                v.filt[0] += (n - v.filt[0]) * lp;
                let hp = n - v.filt[0];
                let s = body + hp * v.amp2;
                v.amp *= v.amp_coef;
                v.amp2 *= v.amp2_coef;
                if v.amp2 < SILENT && v.amp < SILENT {
                    return false;
                }
                s * 0.8
            }
            SynthPreset::Clap => {
                let ms = v.t as f32 * 1000.0 / sr;
                // three short bursts then a tail
                if ms < 30.0 && (v.t as f32) % (0.010 * sr) < 1.0 {
                    v.amp = 1.0;
                }
                if (ms - 20.0).abs() < 1000.0 / sr {
                    v.amp2 = 0.7;
                }
                let n = noise(&mut v.rng);
                let a = lp_coef(v.freq, sr);
                v.filt[0] += (n - v.filt[0]) * a; // low-pass
                v.filt[1] += (v.filt[0] - v.filt[1]) * lp_coef(v.freq * 0.5, sr);
                let band = v.filt[0] - v.filt[1];
                let g = if ms < 30.0 { v.amp } else { 0.0 } + v.amp2;
                v.amp *= v.amp_coef;
                v.amp2 *= v.amp2_coef;
                if ms > 30.0 && v.amp2 < SILENT {
                    return false;
                }
                band * g * 3.0
            }
            SynthPreset::ClosedHat | SynthPreset::OpenHat => {
                let n = noise(&mut v.rng);
                let a = lp_coef(v.freq, sr);
                v.filt[0] += (n - v.filt[0]) * a;
                v.filt[1] += ((n - v.filt[0]) - v.filt[1]) * lp_coef(v.freq * 0.6, sr);
                let hp = (n - v.filt[0]) - v.filt[1] * 0.5;
                let s = hp * v.amp;
                v.amp *= v.amp_coef;
                if v.amp < SILENT {
                    return false;
                }
                s * 0.6
            }
            SynthPreset::Bass => {
                let dt = v.freq * fm / sr;
                let osc = saw(v.phase[0], dt) * 0.7 + sin01(v.phase[1]) * 0.5;
                advance(&mut v.phase[0], dt);
                advance(&mut v.phase[1], dt * 0.5);
                let cutoff = 120.0 + (400.0 + 3000.0 * v.params.tone) * v.amp;
                let a = lp_coef(cutoff, sr);
                v.filt[0] += (osc - v.filt[0]) * a;
                v.filt[1] += (v.filt[0] - v.filt[1]) * a;
                v.amp *= v.amp_coef;
                v.filt[1] * 0.9
            }
            SynthPreset::Keys => {
                let dt = v.freq * fm / sr;
                let m = sin01(v.phase[1]) * v.amp2;
                let s = sin01(v.phase[0] + m * 0.159) * v.amp;
                advance(&mut v.phase[0], dt);
                advance(&mut v.phase[1], dt * 2.0);
                v.amp *= v.amp_coef;
                v.amp2 *= v.amp2_coef;
                if v.amp < SILENT {
                    return false;
                }
                s * 0.6
            }
            SynthPreset::Pad => {
                let dt = v.freq * fm / sr;
                let detune = [1.0, 1.004, 0.996, 0.5];
                let mut acc = 0.0;
                for (k, d) in detune.iter().enumerate() {
                    acc += saw(v.phase[k], dt * d);
                    advance(&mut v.phase[k], dt * d);
                }
                let a = lp_coef(300.0 + 4000.0 * v.params.tone * (0.35 + 0.65 * v.amp), sr);
                v.amp *= v.amp_coef;
                v.filt[0] += (acc * 0.25 - v.filt[0]) * a;
                v.filt[1] += (v.filt[0] - v.filt[1]) * a;
                v.filt[1] * 0.8
            }
        };
        v.t = v.t.saturating_add(1);
        let g = s * env * v.vel;
        out[0] = g;
        out[1] = g;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(preset: SynthPreset, max: usize, release_at: Option<usize>) -> Vec<f32> {
        let inst = SynthInstrument { preset, params: SynthParams::default() };
        let mut v = VoiceState::default();
        inst.start(&mut v, &NoteCtx { pitch: 60, velocity: 1.0, sample_rate: 44_100.0, transpose: 0.0, adsr: preset.default_adsr(), seed: 7, excite_seed: 1 });
        let mut out = Vec::new();
        let mut f = [0.0; 2];
        for i in 0..max {
            if Some(i) == release_at {
                v.env.release();
            }
            if !inst.next(&mut v, &mut f) {
                break;
            }
            out.push(f[0]);
        }
        out
    }

    #[test]
    fn sine_approximation_is_close() {
        for i in 0..1000 {
            let p = i as f32 / 1000.0;
            let e = (std::f32::consts::TAU * p).sin();
            assert!((sin01(p) - e).abs() < 0.002, "p={p}");
        }
    }

    #[test]
    fn every_preset_makes_finite_bounded_sound_and_ends() {
        for preset in SynthPreset::ALL {
            let out = render(preset, 44_100 * 8, Some(22_050));
            assert!(out.len() > 100, "{preset:?} too short");
            assert!(out.len() < 44_100 * 8, "{preset:?} never ends");
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(out.iter().all(|v| v.is_finite()), "{preset:?} NaN");
            assert!(peak > 0.05 && peak < 2.0, "{preset:?} peak {peak}");
        }
    }

    #[test]
    fn drums_are_one_shot_and_short() {
        let hat = render(SynthPreset::ClosedHat, 44_100 * 4, None);
        assert!(hat.len() < 44_100 / 2, "closed hat {}", hat.len());
        let open = render(SynthPreset::OpenHat, 44_100 * 8, None);
        assert!(open.len() > hat.len());
    }

    fn render_p(preset: SynthPreset, params: SynthParams, max: usize, release_at: Option<usize>) -> Vec<f32> {
        let inst = SynthInstrument { preset, params };
        let mut v = VoiceState::default();
        inst.start(&mut v, &NoteCtx { pitch: 60, velocity: 1.0, sample_rate: 44_100.0, transpose: 0.0, adsr: preset.default_adsr(), seed: 7, excite_seed: 1 });
        let mut out = Vec::new();
        let mut f = [0.0; 2];
        for i in 0..max {
            if Some(i) == release_at {
                v.env.release();
            }
            if !inst.next(&mut v, &mut f) {
                break;
            }
            out.push(f[0]);
        }
        out
    }

    fn with(tune: f32, decay: f32, tone: f32) -> SynthParams {
        SynthParams { tune, decay, tone }
    }

    /// Mean absolute first difference over mean absolute value: higher = brighter.
    fn brightness(x: &[f32]) -> f32 {
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        let a: f32 = x.iter().map(|v| v.abs()).sum();
        d / a.max(1e-9)
    }

    fn zero_crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0)).count()
    }

    /// B14: tune shifts pitch on every preset; on tonal presets +12 st doubles the frequency.
    #[test]
    fn tune_param_shifts_pitch_on_every_preset() {
        for preset in SynthPreset::ALL {
            let base = render_p(preset, with(0.0, 0.5, 0.5), 22_050, None);
            let up = render_p(preset, with(12.0, 0.5, 0.5), 22_050, None);
            assert_ne!(base, up, "{preset:?}: tune has no effect");
        }
        // The oscillator / band frequency set at note start doubles at +12 st on every preset.
        let freq = |preset: SynthPreset, tune: f32| {
            let mut v = VoiceState::default();
            let ctx = NoteCtx { pitch: 60, velocity: 1.0, sample_rate: 44_100.0, transpose: 0.0, adsr: preset.default_adsr(), seed: 7, excite_seed: 1 };
            SynthInstrument { preset, params: with(tune, 0.5, 0.5) }.start(&mut v, &ctx);
            v.freq
        };
        for preset in SynthPreset::ALL {
            let r = freq(preset, 12.0) / freq(preset, 0.0);
            assert!((r - 2.0).abs() < 1e-3, "{preset:?}: +12 st ratio {r}");
        }
        // And audibly for a tonal preset: zero-crossing rate doubles on the bass.
        let base = render_p(SynthPreset::Bass, with(0.0, 0.5, 0.5), 8_000, None);
        let up = render_p(SynthPreset::Bass, with(12.0, 0.5, 0.5), 8_000, None);
        let r = zero_crossings(&up[1000..]) as f32 / zero_crossings(&base[1000..]).max(1) as f32;
        assert!((r - 2.0).abs() < 0.25, "Bass: +12 st zero-crossing ratio {r}");
    }

    /// B14: decay changes the sound on every preset; drums ring longer with more decay.
    #[test]
    fn decay_param_changes_every_preset() {
        for preset in SynthPreset::ALL {
            let release = if preset.is_drum() { None } else { Some(44_100) };
            let short = render_p(preset, with(0.0, 0.1, 0.5), 44_100 * 6, release);
            let long = render_p(preset, with(0.0, 0.9, 0.5), 44_100 * 6, release);
            assert_ne!(short, long, "{preset:?}: decay has no effect");
            if preset.is_drum() {
                assert!(long.len() > short.len(), "{preset:?}: decay 0.9 ({}) not longer than 0.1 ({})", long.len(), short.len());
            }
        }
        // Pad: decay is the brightness fade time, so a long decay stays brighter late in the note.
        let short = render_p(SynthPreset::Pad, with(0.0, 0.1, 0.8), 44_100 * 4, None);
        let long = render_p(SynthPreset::Pad, with(0.0, 0.9, 0.8), 44_100 * 4, None);
        let late = 44_100 * 3..44_100 * 4;
        assert!(brightness(&long[late.clone()]) > brightness(&short[late]) * 1.1, "Pad: long decay should stay brighter");
    }

    /// B14: tone brightens every preset.
    #[test]
    fn tone_param_brightens_every_preset() {
        for preset in SynthPreset::ALL {
            let dark = render_p(preset, with(0.0, 0.5, 0.1), 22_050, None);
            let bright = render_p(preset, with(0.0, 0.5, 0.9), 22_050, None);
            assert_ne!(dark, bright, "{preset:?}: tone has no effect");
            let n = dark.len().min(bright.len()).min(8_000);
            let (bd, bb) = (brightness(&dark[..n]), brightness(&bright[..n]));
            assert!(bb > bd, "{preset:?}: tone 0.9 brightness {bb} <= tone 0.1 brightness {bd}");
        }
    }

    #[test]
    fn deterministic() {
        assert_eq!(render(SynthPreset::Snare, 20_000, None), render(SynthPreset::Snare, 20_000, None));
    }
}
