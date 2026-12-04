//! The `Instrument` trait, per-voice state, and the sampler instrument.
//!
//! Everything here runs on the audio thread: no allocation, no locks.

use std::sync::Arc;

use crate::envelope::{Adsr, EnvState};
use crate::model::{DeclickMode, LoopMode, SampleOpts, StretchMode, SynthParams};
use crate::sample::SampleData;
use crate::synth::SynthInstrument;
use crate::time::ROOT_PITCH;

/// Parameters for starting a note.
#[derive(Clone, Copy, Debug)]
pub struct NoteCtx {
    pub pitch: u8,
    pub velocity: f32,
    pub sample_rate: f32,
    /// Channel pitch shift, semitones.
    pub transpose: f32,
    pub adsr: Adsr,
    /// Deterministic noise seed.
    pub seed: u32,
    /// Plucked-string excitation seed, from (note-on frame since Play, note, channel id); only
    /// the poly-synth's `Pluck` slots read it.
    pub excite_seed: u32,
}

/// Plain-data voice state shared by all instruments (fixed size, `Copy`).
#[derive(Clone, Copy, Debug, Default)]
pub struct VoiceState {
    pub env: EnvState,
    pub sr: f32,
    pub vel: f32,
    /// Sampler read position (frames) and increment.
    pub pos: f64,
    /// Sampler stop position (end of the sample or of the played slice).
    pub end: f64,
    /// Stretch mode: granular playback state (grain anchors, grain age, half-grain length, source speed).
    pub granular: bool,
    pub gs: [f64; 2],
    pub ga: f64,
    pub gh: f64,
    pub speed: f64,
    pub rate: f64,
    /// Oscillator phases 0..1.
    pub phase: [f32; 4],
    pub freq: f32,
    pub freq_end: f32,
    pub pitch_coef: f32,
    pub amp: f32,
    pub amp_coef: f32,
    pub amp2: f32,
    pub amp2_coef: f32,
    pub filt: [f32; 4],
    /// Pitch offset in semitones set by the engine every frame (glide, slides, LFO).
    pub pitch_mod: f32,
    pub rng: u32,
    pub t: u32,
    pub params: SynthParams,
    /// Poly-synth voice state (unused by the other instruments).
    pub ps: crate::polysynth::dsp::PolyVoice,
    /// String-model voice state (unused by the other instruments).
    pub sm: crate::stringmodel::dsp::SmVoice,
}

/// A sound source. Implementations must be real-time safe.
pub trait Instrument: Send + Sync {
    /// Initialise `v` for a new note.
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx);
    /// Render one stereo frame into `out`. Returns `false` once the voice is finished.
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool;
    /// Mono legato: a new note on a sounding voice changes its pitch without retriggering.
    /// Only instruments with a legato mode implement it.
    fn legato(&self, _v: &mut VoiceState, _pitch: u8, _transpose: f32) {}
}

/// Equal-tempered ratio for a semitone offset.
#[inline]
pub fn semitone_ratio(semis: f64) -> f64 {
    (semis / 12.0).exp2()
}

/// Length of the declick fades, in seconds of output time.
pub const DECLICK_SECS: f32 = 0.002;

/// Plays an in-memory sample, pitch-shifted by resampling (linear interpolation).
#[derive(Clone, Debug)]
pub struct Sampler {
    pub sample: Arc<SampleData>,
    pub declick: DeclickMode,
    pub opts: SampleOpts,
    /// Channel root key (slice map: root plays slice 0).
    pub root: u8,
    /// Time factor: source seconds per output second (tempo sync "fit to beats"); 1 = native.
    pub speed: f64,
    /// Fixed gain (normalize); 1 = unchanged.
    pub gain: f32,
}

/// Grain length for [`StretchMode::Stretch`] (two grains overlap by half).
pub const GRAIN_SECS: f32 = 0.06;

impl Sampler {
    /// A sampler with default options (forward, whole sample).
    pub fn new(sample: Arc<SampleData>, declick: DeclickMode) -> Self {
        Sampler { sample, declick, opts: SampleOpts::default(), root: ROOT_PITCH, speed: 1.0, gain: 1.0 }
    }

    /// Interpolated stereo frame at fractional playback position `p` (silence outside).
    #[inline]
    fn read(&self, p: f64, frames: usize) -> (f32, f32) {
        if p < 0.0 {
            return (0.0, 0.0);
        }
        let i = p as usize;
        let f = (p - i as f64) as f32;
        let (l0, r0) = self.frame_at(i, frames);
        let (l1, r1) = self.frame_at(i + 1, frames);
        (l0 + (l1 - l0) * f, r0 + (r1 - r0) * f)
    }

    /// Stretch mode: two Hann-windowed grains, 50 % overlap (the windows sum to 1). The source
    /// position moves at `speed`; each grain reads from where the source was when it began, at the
    /// pitch rate. Loops wrap the source position (forward).
    fn next_granular(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        let frames = self.sample.frames();
        if v.pos >= v.end || v.pos as usize >= frames || v.env.is_done() {
            return false;
        }
        let pr = if v.pitch_mod != 0.0 { v.rate * semitone_ratio(v.pitch_mod as f64) } else { v.rate };
        let (a, h) = (v.ga, v.gh);
        let w_cur = (0.5 - 0.5 * (std::f64::consts::PI * a / h).cos()) as f32;
        let (cl, cr) = self.read(v.gs[0] + a * pr, frames);
        let (pl, prr) = self.read(v.gs[1] + (a + h) * pr, frames);
        let mut g = v.env.next() * v.vel * self.gain;
        if self.declick != DeclickMode::None {
            let fade = (DECLICK_SECS * v.sr).max(1.0) as f64;
            g *= (((v.end - v.pos) / v.speed.max(1e-9)) / fade).clamp(0.0, 1.0) as f32;
            if self.declick == DeclickMode::Generic {
                g *= ((v.t as f64 + 1.0) / fade).min(1.0) as f32;
            }
        }
        out[0] = (w_cur * cl + (1.0 - w_cur) * pl) * g;
        out[1] = (w_cur * cr + (1.0 - w_cur) * prr) * g;
        v.t = v.t.saturating_add(1);
        v.ga += 1.0;
        if v.ga >= h {
            v.ga -= h;
            v.gs[1] = v.gs[0];
            v.gs[0] = v.pos;
        }
        v.pos += v.speed;
        let o = &self.opts;
        if o.loops() {
            let (ls, le) = (o.loop_start as f64 * frames as f64, o.loop_end as f64 * frames as f64);
            if le - ls >= 1.0 && v.pos >= le {
                v.pos = ls + (v.pos - le) % (le - ls);
            }
        }
        true
    }

    /// Wrap or bounce the read position at the loop points (positive rate = forward).
    #[inline]
    fn apply_loop(&self, v: &mut VoiceState, prev: f64, frames: usize) {
        let o = &self.opts;
        if !o.loops() || o.slice_mapped() {
            return;
        }
        let (ls, le) = (o.loop_start as f64 * frames as f64, o.loop_end as f64 * frames as f64);
        let span = le - ls;
        if span < 1.0 {
            return;
        }
        match o.loop_mode {
            LoopMode::Forward if v.rate > 0.0 && prev < le && v.pos >= le => {
                v.pos = ls + (v.pos - le) % span;
            }
            LoopMode::PingPong if v.rate > 0.0 && prev < le && v.pos >= le => {
                v.pos = (le - (v.pos - le)).max(ls);
                v.rate = -v.rate;
            }
            LoopMode::PingPong if v.rate < 0.0 && v.pos <= ls => {
                v.pos = (ls + (ls - v.pos)).min(le);
                v.rate = -v.rate;
            }
            _ => {}
        }
    }

    /// Stereo frame at playback position `i` (frames from the start of playback).
    #[inline]
    fn frame_at(&self, i: usize, frames: usize) -> (f32, f32) {
        if i >= frames {
            (0.0, 0.0)
        } else if self.opts.reverse {
            self.sample.frame(frames - 1 - i)
        } else {
            self.sample.frame(i)
        }
    }
}

impl Instrument for Sampler {
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx) {
        let frames = self.sample.frames() as f64;
        let file_rate = self.sample.sample_rate as f64 / ctx.sample_rate.max(1.0) as f64;
        if self.opts.slice_mapped() {
            // Slice map: the key picks the slice; only the channel pitch knob transposes it.
            let knob = ctx.transpose as f64 - (ROOT_PITCH as f64 - self.root as f64);
            let n = ctx.pitch as i64 - self.root as i64;
            let sl = &self.opts.slices;
            let (a, b) = match usize::try_from(n).ok().filter(|&n| n < sl.len()) {
                Some(n) => (sl[n] as f64 * frames, sl.get(n + 1).map_or(frames, |e| *e as f64 * frames)),
                None => (0.0, 0.0), // no slice on this key: silent
            };
            let (a, b) = if self.opts.reverse { (frames - b, frames - a) } else { (a, b) };
            v.pos = a.floor();
            v.end = b.floor();
            v.rate = semitone_ratio(knob) * file_rate;
        } else {
            let semis = ctx.pitch as f64 - ROOT_PITCH as f64 + ctx.transpose as f64;
            v.pos = (self.opts.start.clamp(0.0, 1.0) as f64 * frames).floor();
            v.end = frames;
            let speed = if self.speed.is_finite() && self.speed > 0.0 { self.speed } else { 1.0 };
            if self.opts.stretch == StretchMode::Stretch {
                // Granular: source advances at `speed`, grains read at the pitch rate.
                v.granular = true;
                v.rate = semitone_ratio(semis) * file_rate;
                v.speed = speed * file_rate;
                v.gh = (GRAIN_SECS as f64 * ctx.sample_rate as f64 / 2.0).max(1.0);
                v.ga = 0.0;
                v.gs = [v.pos, v.pos - v.gh * v.rate];
            } else {
                v.rate = semitone_ratio(semis) * file_rate * speed;
            }
        }
        v.vel = ctx.velocity;
        v.sr = ctx.sample_rate;
        v.env.start(&ctx.adsr, ctx.sample_rate);
    }

    #[inline]
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        if v.granular {
            return self.next_granular(v, out);
        }
        let frames = self.sample.frames();
        let i = v.pos as usize;
        if i >= frames || v.pos >= v.end || v.env.is_done() {
            return false;
        }
        let frac = (v.pos - i as f64) as f32;
        let (l0, r0) = self.frame_at(i, frames);
        let (l1, r1) = self.frame_at(i + 1, frames);
        let mut g = v.env.next() * v.vel * self.gain;
        if self.declick != DeclickMode::None {
            // Fade window in output frames; positions measured in output frames too.
            let fade = (DECLICK_SECS * v.sr).max(1.0) as f64;
            let rate = v.rate.abs().max(1e-9);
            let remaining = (v.end - v.pos) / rate;
            g *= (remaining / fade).clamp(0.0, 1.0) as f32;
            if self.declick == DeclickMode::Generic {
                g *= ((v.t as f64 + 1.0) / fade).min(1.0) as f32;
            }
        }
        out[0] = (l0 + (l1 - l0) * frac) * g;
        out[1] = (r0 + (r1 - r0) * frac) * g;
        v.t = v.t.saturating_add(1);
        let prev = v.pos;
        v.pos += if v.pitch_mod != 0.0 { v.rate * semitone_ratio(v.pitch_mod as f64) } else { v.rate };
        self.apply_loop(v, prev, frames);
        true
    }
}

/// Instrument storage used by the engine (enum dispatch, no boxing).
#[derive(Clone, Debug)]
pub enum InstrumentSlot {
    Sampler(Sampler),
    Synth(SynthInstrument),
    /// Programmable subtractive synth (poly-synth channels).
    Poly(crate::polysynth::dsp::PolySynth),
    /// The console guitar synth (string-model channels).
    String(crate::stringmodel::dsp::StringModel),
    /// Missing sample or unloadable: produces nothing.
    Silent,
}

impl InstrumentSlot {
    pub fn is_silent(&self) -> bool {
        matches!(self, InstrumentSlot::Silent)
    }
}

impl Instrument for InstrumentSlot {
    #[inline]
    fn start(&self, v: &mut VoiceState, ctx: &NoteCtx) {
        match self {
            InstrumentSlot::Sampler(s) => s.start(v, ctx),
            InstrumentSlot::Synth(s) => s.start(v, ctx),
            InstrumentSlot::Poly(s) => s.start(v, ctx),
            InstrumentSlot::String(s) => s.start(v, ctx),
            InstrumentSlot::Silent => {}
        }
    }

    #[inline]
    fn next(&self, v: &mut VoiceState, out: &mut [f32; 2]) -> bool {
        match self {
            InstrumentSlot::Sampler(s) => s.next(v, out),
            InstrumentSlot::Synth(s) => s.next(v, out),
            InstrumentSlot::Poly(s) => s.next(v, out),
            InstrumentSlot::String(s) => s.next(v, out),
            InstrumentSlot::Silent => false,
        }
    }

    #[inline]
    fn legato(&self, v: &mut VoiceState, pitch: u8, transpose: f32) {
        if let InstrumentSlot::Poly(s) = self {
            s.legato(v, pitch, transpose);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(pitch: u8, transpose: f32, sr: f32) -> NoteCtx {
        NoteCtx { pitch, velocity: 1.0, sample_rate: sr, transpose, adsr: Adsr { attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.0 }, seed: 1, excite_seed: 1 }
    }

    fn run(s: &Sampler, c: NoteCtx) -> Vec<f32> {
        let mut v = VoiceState::default();
        s.start(&mut v, &c);
        let mut out = Vec::new();
        let mut f = [0.0; 2];
        while s.next(&mut v, &mut f) {
            out.push(f[0]);
            assert!(out.len() < 10_000_000);
        }
        out
    }

    #[test]
    fn octave_up_is_twice_as_fast() {
        let data: Vec<f32> = (0..44_100).map(|i| (i as f32 * 0.1).sin()).collect();
        let s = Sampler::new(Arc::new(SampleData::mono(data, 44_100)), DeclickMode::None);
        let base = run(&s, ctx(60, 0.0, 44_100.0));
        let up = run(&s, ctx(60, 12.0, 44_100.0));
        assert_eq!(base.len(), 44_100);
        assert!((up.len() as i64 - 22_050).abs() <= 1, "len {}", up.len());
        // Note pitch works the same way as channel transpose.
        assert_eq!(run(&s, ctx(72, 0.0, 44_100.0)).len(), up.len());
    }

    #[test]
    fn device_rate_differs_from_file_rate() {
        let s = Sampler::new(Arc::new(SampleData::mono(vec![0.5; 11_025], 22_050)), DeclickMode::None);
        // 0.5 s file at 48 kHz output → 24 000 frames.
        let out = run(&s, ctx(60, 0.0, 48_000.0));
        assert!((out.len() as i64 - 24_000).abs() <= 2);
    }

    /// gap-26: declicking fades the sample edges (FL Sampler Channel Settings › Declicking).
    #[test]
    fn declick_modes_fade_sample_edges() {
        let data = vec![0.5f32; 44_100];
        let run_mode = |mode: DeclickMode| run(&Sampler::new(Arc::new(SampleData::mono(data.clone(), 44_100)), mode), ctx(60, 0.0, 44_100.0));
        let none = run_mode(DeclickMode::None);
        let out_only = run_mode(DeclickMode::OutOnly);
        let generic = run_mode(DeclickMode::Generic);
        for v in [&none, &out_only, &generic] {
            assert_eq!(v.len(), 44_100, "declicking never changes the length");
        }
        let mid = 22_050;
        assert_eq!((none[0], none[mid], none[44_099]), (0.5, 0.5, 0.5), "None: hard edges");
        assert_eq!(out_only[0], 0.5, "Out only keeps the attack");
        assert!(out_only[44_099] < 0.01, "Out only fades the end: {}", out_only[44_099]);
        assert!(generic[0] < 0.01 && generic[44_099] < 0.01, "Generic fades both ends");
        assert_eq!((out_only[mid], generic[mid]), (0.5, 0.5), "body untouched");
        // The fade is short (≈ 2 ms) and monotonic.
        let fade = &out_only[44_100 - 200..];
        assert!(fade.windows(2).all(|w| w[1] <= w[0]));
        assert_eq!(out_only[44_100 - 200], 0.5, "fade starts within the last ~2 ms");
        // Default for sampler channels is Out only.
        assert_eq!(DeclickMode::default(), DeclickMode::OutOnly);
    }

    #[test]
    fn extreme_pitch_does_not_hang() {
        let s = Sampler::new(Arc::new(SampleData::mono(vec![0.1; 1000], 44_100)), DeclickMode::None);
        assert!(!run(&s, ctx(119, 48.0, 44_100.0)).is_empty());
        assert!(run(&s, ctx(12, -48.0, 44_100.0)).len() > 1000);
    }
}
