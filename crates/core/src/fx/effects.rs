//! The built-in effect library. All zero-latency, stereo, per-frame.

use super::dsp::{db, ftz, to_db, Biquad, DelayLine, MonoDelay, OnePole, Shape};
use super::{Effect, EffectDef, ParamSpec, MAX_SAMPLE_RATE};

pub static REGISTRY: &[EffectDef] = &[
    EffectDef { id: "gain_pan", name: "Gain / Pan", params: GAIN_PAN, make: || Box::new(GainPan) },
    EffectDef { id: "eq3", name: "EQ (3-band)", params: EQ3, make: || Box::new(Eq3::default()) },
    EffectDef { id: "filter", name: "Filter", params: FILTER, make: || Box::new(Filter::default()) },
    EffectDef { id: "overdrive", name: "Overdrive", params: OVERDRIVE, make: || Box::new(Overdrive::default()) },
    EffectDef { id: "distortion", name: "Distortion", params: DISTORTION, make: || Box::new(Distortion::default()) },
    EffectDef { id: "compressor", name: "Compressor", params: COMPRESSOR, make: || Box::new(Compressor::default()) },
    EffectDef { id: "chorus", name: "Chorus", params: CHORUS, make: || Box::new(Chorus::new()) },
    EffectDef { id: "delay", name: "Delay", params: DELAY, make: || Box::new(Delay::new()) },
    EffectDef { id: "reverb", name: "Reverb", params: REVERB, make: || Box::new(Reverb::new()) },
];

/// Identity effect: stands in for effects that cannot be re-created, and for tests.
pub struct Passthrough;

impl Effect for Passthrough {
    fn id(&self) -> &'static str {
        "passthrough"
    }
    fn params(&self) -> &'static [ParamSpec] {
        &[]
    }
    fn prepare(&mut self, _sr: u32) {}
    fn process(&mut self, _io: &mut [f32; 2], _p: &[f32]) {}
}

/// Wet/dry: `x + (wet − x) · mix` (exact dry at 0, exact wet at 1).
#[inline]
fn blend(dry: [f32; 2], wet: [f32; 2], mix: f32) -> [f32; 2] {
    if mix >= 1.0 {
        wet
    } else {
        [dry[0] + (wet[0] - dry[0]) * mix, dry[1] + (wet[1] - dry[1]) * mix]
    }
}

// ---------------------------------------------------------------------------------------------

const GAIN_PAN: &[ParamSpec] = &[ParamSpec::lin("Gain", -60.0, 24.0, 0.0, "dB"), ParamSpec::lin("Pan", -1.0, 1.0, 0.0, "")];

pub struct GainPan;

impl Effect for GainPan {
    fn id(&self) -> &'static str {
        "gain_pan"
    }
    fn params(&self) -> &'static [ParamSpec] {
        GAIN_PAN
    }
    fn prepare(&mut self, _sr: u32) {}
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let g = if p[0] == 0.0 { 1.0 } else { db(p[0]) };
        let pan = p[1];
        // Balance law (same as the channel pan): centre = unity on both sides.
        io[0] *= g * (1.0 - pan).min(1.0);
        io[1] *= g * (1.0 + pan).min(1.0);
    }
}

// ---------------------------------------------------------------------------------------------

const EQ3: &[ParamSpec] = &[
    ParamSpec::log("Low freq", 20.0, 1000.0, 100.0, "Hz"),
    ParamSpec::lin("Low gain", -18.0, 18.0, 0.0, "dB"),
    ParamSpec::log("Mid freq", 100.0, 10_000.0, 1000.0, "Hz"),
    ParamSpec::log("Mid Q", 0.3, 10.0, 1.0, ""),
    ParamSpec::lin("Mid gain", -18.0, 18.0, 0.0, "dB"),
    ParamSpec::log("High freq", 1000.0, 20_000.0, 8000.0, "Hz"),
    ParamSpec::lin("High gain", -18.0, 18.0, 0.0, "dB"),
];

#[derive(Default)]
pub struct Eq3 {
    sr: f32,
    bands: [Biquad; 3],
}

impl Effect for Eq3 {
    fn id(&self) -> &'static str {
        "eq3"
    }
    fn params(&self) -> &'static [ParamSpec] {
        EQ3
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.bands = Default::default();
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let sr = self.sr;
        self.bands[0].design(Shape::LowShelf, sr, p[0], 0.707, p[1]);
        self.bands[1].design(Shape::Peak, sr, p[2], p[3], p[4]);
        self.bands[2].design(Shape::HighShelf, sr, p[5], 0.707, p[6]);
        for (b, gain) in self.bands.iter_mut().zip([p[1], p[4], p[6]]) {
            // A band at 0 dB is an exact pass-through: skip it.
            if gain != 0.0 {
                b.process(io);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------

const FILTER: &[ParamSpec] = &[
    ParamSpec::choice("Type", &["Low-pass", "High-pass"], 0),
    ParamSpec::log("Cutoff", 20.0, 20_000.0, 1000.0, "Hz"),
    ParamSpec::lin("Resonance", 0.0, 1.0, 0.0, ""),
];

#[derive(Default)]
pub struct Filter {
    sr: f32,
    bq: Biquad,
}

impl Effect for Filter {
    fn id(&self) -> &'static str {
        "filter"
    }
    fn params(&self) -> &'static [ParamSpec] {
        FILTER
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.bq = Biquad::default();
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let shape = if p[0] < 0.5 { Shape::LowPass } else { Shape::HighPass };
        // 12 dB/oct; resonance 0 = Butterworth (Q 0.707), 1 = Q 10.
        self.bq.design(shape, self.sr, p[1], std::f32::consts::FRAC_1_SQRT_2 + p[2] * 9.3, 0.0);
        self.bq.process(io);
    }
}

// ---------------------------------------------------------------------------------------------

const OVERDRIVE: &[ParamSpec] = &[
    ParamSpec::lin("Drive", 0.0, 1.0, 0.3, ""),
    ParamSpec::lin("Tone", 0.0, 1.0, 1.0, ""),
    ParamSpec::lin("Mix", 0.0, 1.0, 1.0, ""),
];

/// Tone control: 1 = untouched; lower values darken (one-pole low-pass 400 Hz … 20 kHz).
fn tone(lp: &mut OnePole, io: &mut [f32; 2], tone: f32, sr: f32) {
    if tone < 0.999 {
        lp.process(io, 400.0 * 50f32.powf(tone), sr);
    }
}

#[derive(Default)]
pub struct Overdrive {
    sr: f32,
    lp: OnePole,
}

impl Effect for Overdrive {
    fn id(&self) -> &'static str {
        "overdrive"
    }
    fn params(&self) -> &'static [ParamSpec] {
        OVERDRIVE
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.lp.reset();
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let dry = *io;
        // Soft clip y = tanh(k·x) / tanh(k): unity gain at small k (drive 0 is transparent),
        // ±1 maps to ±1 at every drive.
        let k = 1e-3 + p[0] as f64 * 12.0;
        let norm = k.tanh();
        let mut y = [((k * io[0] as f64).tanh() / norm) as f32, ((k * io[1] as f64).tanh() / norm) as f32];
        tone(&mut self.lp, &mut y, p[1], self.sr);
        *io = blend(dry, y, p[2]);
    }
}

// ---------------------------------------------------------------------------------------------

const DISTORTION: &[ParamSpec] = &[
    ParamSpec::lin("Drive", 0.0, 1.0, 0.5, ""),
    ParamSpec::lin("Tone", 0.0, 1.0, 1.0, ""),
    ParamSpec::lin("Mix", 0.0, 1.0, 1.0, ""),
];

#[derive(Default)]
pub struct Distortion {
    sr: f32,
    lp: OnePole,
}

impl Effect for Distortion {
    fn id(&self) -> &'static str {
        "distortion"
    }
    fn params(&self) -> &'static [ParamSpec] {
        DISTORTION
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.lp.reset();
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let dry = *io;
        // Hard clip after 0 … 36 dB of gain.
        let g = db(p[0] * 36.0);
        let mut y = [(io[0] * g).clamp(-1.0, 1.0), (io[1] * g).clamp(-1.0, 1.0)];
        tone(&mut self.lp, &mut y, p[1], self.sr);
        *io = blend(dry, y, p[2]);
    }
}

// ---------------------------------------------------------------------------------------------

const COMPRESSOR: &[ParamSpec] = &[
    ParamSpec::lin("Threshold", -60.0, 0.0, -18.0, "dB"),
    ParamSpec::log("Ratio", 1.0, 20.0, 4.0, ":1"),
    ParamSpec::log("Attack", 0.1, 100.0, 10.0, "ms"),
    ParamSpec::log("Release", 10.0, 1000.0, 100.0, "ms"),
    ParamSpec::lin("Makeup", 0.0, 24.0, 0.0, "dB"),
];

/// Feed-forward peak compressor, stereo-linked, hard knee, no lookahead.
#[derive(Default)]
pub struct Compressor {
    sr: f32,
    env: f32,
    gr: f32,
    coef_key: (f32, f32),
    att: f32,
    rel: f32,
}

impl Effect for Compressor {
    fn id(&self) -> &'static str {
        "compressor"
    }
    fn params(&self) -> &'static [ParamSpec] {
        COMPRESSOR
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.env = 0.0;
        self.gr = 0.0;
        self.coef_key = (f32::NAN, f32::NAN);
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        if self.coef_key != (p[2], p[3]) {
            self.coef_key = (p[2], p[3]);
            self.att = (-1.0 / (p[2] * 0.001 * self.sr)).exp();
            self.rel = (-1.0 / (p[3] * 0.001 * self.sr)).exp();
        }
        let lvl = io[0].abs().max(io[1].abs());
        let c = if lvl > self.env { self.att } else { self.rel };
        self.env = ftz(lvl + (self.env - lvl) * c);
        let over = to_db(self.env) - p[0];
        self.gr = if over > 0.0 { over * (1.0 - 1.0 / p[1].max(1.0)) } else { 0.0 };
        let g = db(p[4] - self.gr);
        io[0] *= g;
        io[1] *= g;
    }
    fn meter(&self) -> Option<f32> {
        Some(self.gr)
    }
}

// ---------------------------------------------------------------------------------------------

const CHORUS: &[ParamSpec] = &[
    ParamSpec::log("Rate", 0.05, 5.0, 0.8, "Hz"),
    ParamSpec::lin("Depth", 0.0, 1.0, 0.5, ""),
    ParamSpec::lin("Mix", 0.0, 1.0, 0.5, ""),
];

pub struct Chorus {
    sr: f32,
    line: DelayLine,
    phase: f32,
}

impl Chorus {
    pub fn new() -> Self {
        Chorus { sr: 44_100.0, line: DelayLine::with_capacity((0.03 * MAX_SAMPLE_RATE as f32) as usize + 4), phase: 0.0 }
    }
}

impl Default for Chorus {
    fn default() -> Self {
        Chorus::new()
    }
}

impl Effect for Chorus {
    fn id(&self) -> &'static str {
        "chorus"
    }
    fn params(&self) -> &'static [ParamSpec] {
        CHORUS
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.line.clear((0.03 * sr as f32) as usize + 4);
        self.phase = 0.0;
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let dry = *io;
        self.line.write(dry);
        // 12 ms base delay, swept by up to 8 ms; the right channel's LFO runs 90° ahead.
        let base = 0.012 * self.sr;
        let sweep = 0.008 * self.sr * p[1];
        let ml = 0.5 + 0.5 * crate::synth::sin01(self.phase);
        let mr = 0.5 + 0.5 * crate::synth::sin01(self.phase + 0.25);
        let wet = [self.line.tap_frac(base + sweep * ml)[0], self.line.tap_frac(base + sweep * mr)[1]];
        self.phase += p[0] / self.sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        *io = blend(dry, wet, p[2]);
    }
}

// ---------------------------------------------------------------------------------------------

/// Note values for the synced delay, with their length in beats (quarter notes).
pub const NOTE_VALUES: &[(&str, f64)] = &[
    ("1/32", 0.125),
    ("1/16T", 1.0 / 6.0),
    ("1/16", 0.25),
    ("1/16D", 0.375),
    ("1/8T", 1.0 / 3.0),
    ("1/8", 0.5),
    ("3/16 (1/8D)", 0.75),
    ("1/4T", 2.0 / 3.0),
    ("1/4", 1.0),
    ("1/4D", 1.5),
    ("1/2T", 4.0 / 3.0),
    ("1/2", 2.0),
    ("1/2D", 3.0),
    ("1/1", 4.0),
];
const NOTE_LABELS: &[&str] = &["1/32", "1/16T", "1/16", "1/16D", "1/8T", "1/8", "3/16 (1/8D)", "1/4T", "1/4", "1/4D", "1/2T", "1/2", "1/2D", "1/1"];
/// Longest delay.
pub const MAX_DELAY_SECS: f32 = 2.0;

const DELAY: &[ParamSpec] = &[
    ParamSpec::choice("Sync", &["Time (ms)", "Note"], 0),
    ParamSpec::log("Time", 1.0, 2000.0, 250.0, "ms"),
    ParamSpec::choice("Note", NOTE_LABELS, 8),
    ParamSpec::lin("Feedback", 0.0, 0.99, 0.35, ""),
    ParamSpec::lin("Mix", 0.0, 1.0, 0.35, ""),
];

pub struct Delay {
    sr: f32,
    bpm: f64,
    line: DelayLine,
}

impl Delay {
    pub fn new() -> Self {
        Delay { sr: 44_100.0, bpm: 120.0, line: DelayLine::with_capacity((MAX_DELAY_SECS * MAX_SAMPLE_RATE as f32) as usize + 4) }
    }

    /// Delay time in seconds for these parameters.
    pub fn time_secs(p: &[f32], bpm: f64) -> f32 {
        let t = if p[0] < 0.5 {
            p[1] * 0.001
        } else {
            let beats = NOTE_VALUES.get(p[2] as usize).map_or(1.0, |n| n.1);
            (beats * 60.0 / crate::time::clamp_bpm(bpm)) as f32
        };
        t.clamp(0.0, MAX_DELAY_SECS)
    }
}

impl Default for Delay {
    fn default() -> Self {
        Delay::new()
    }
}

impl Effect for Delay {
    fn id(&self) -> &'static str {
        "delay"
    }
    fn params(&self) -> &'static [ParamSpec] {
        DELAY
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        self.line.clear((MAX_DELAY_SECS * sr as f32) as usize + 4);
    }
    fn set_tempo(&mut self, bpm: f64) {
        self.bpm = bpm;
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let dry = *io;
        let d = (Delay::time_secs(p, self.bpm) * self.sr).max(1.0);
        let wet = self.line.tap_frac(d);
        let fb = p[3].clamp(0.0, 0.99);
        self.line.write([dry[0] + wet[0] * fb, dry[1] + wet[1] * fb]);
        *io = blend(dry, wet, p[4]);
    }
}

// ---------------------------------------------------------------------------------------------

const REVERB: &[ParamSpec] = &[
    ParamSpec::lin("Size", 0.0, 1.0, 0.5, ""),
    ParamSpec::log("Decay", 0.2, 20.0, 2.0, "s"),
    ParamSpec::lin("Mix", 0.0, 1.0, 0.25, ""),
];

/// Base line lengths (ms) of the 8-line feedback delay network, mutually prime-ish.
const FDN_MS: [f32; 8] = [31.3, 37.9, 41.3, 45.7, 49.9, 53.3, 59.7, 67.1];
/// Size 0 … 1 scales the lines by 0.4 … 1.6.
fn fdn_scale(size: f32) -> f32 {
    0.4 + 1.2 * size
}

/// 8-line FDN with a Householder feedback matrix (lossless, energy-preserving), so the
/// per-line gains `10^(−3·len/(sr·decay))` give exactly the requested RT60.
pub struct Reverb {
    sr: f32,
    lines: [MonoDelay; 8],
    gains: [f32; 8],
    key: (f32, f32),
}

impl Reverb {
    pub fn new() -> Self {
        let cap = (FDN_MS[7] * 0.001 * fdn_scale(1.0) * MAX_SAMPLE_RATE as f32) as usize + 8;
        Reverb { sr: 44_100.0, lines: std::array::from_fn(|_| MonoDelay::with_capacity(cap)), gains: [0.0; 8], key: (f32::NAN, f32::NAN) }
    }

    fn configure(&mut self, size: f32, decay: f32, clear: bool) {
        self.key = (size, decay);
        for (i, line) in self.lines.iter_mut().enumerate() {
            let len = ((FDN_MS[i] * 0.001 * fdn_scale(size) * self.sr) as usize).max(8);
            if clear {
                line.clear(len);
            } else if line.len != len {
                line.set_len(len);
            }
            self.gains[i] = 10f32.powf(-3.0 * line.len as f32 / (self.sr * decay.max(0.05)));
        }
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Reverb::new()
    }
}

impl Effect for Reverb {
    fn id(&self) -> &'static str {
        "reverb"
    }
    fn params(&self) -> &'static [ParamSpec] {
        REVERB
    }
    fn prepare(&mut self, sr: u32) {
        self.sr = sr as f32;
        let (s, d) = (REVERB[0].default, REVERB[1].default);
        self.configure(s, d, true);
        self.key = (f32::NAN, f32::NAN);
    }
    fn process(&mut self, io: &mut [f32; 2], p: &[f32]) {
        let (size, decay) = (p[0], p[1]);
        if self.key != (size, decay) {
            self.configure(size, decay, false);
        }
        let dry = *io;
        let s: [f32; 8] = std::array::from_fn(|i| self.lines[i].read() * self.gains[i]);
        let sum: f32 = s.iter().sum::<f32>() * (2.0 / 8.0);
        let input = (dry[0] + dry[1]) * 0.5 * 0.35;
        let mut wl = 0.0;
        let mut wr = 0.0;
        for (i, (line, si)) in self.lines.iter_mut().zip(s).enumerate() {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            line.write(input * sign + si - sum);
            if i % 2 == 0 { wl += si } else { wr += si }
        }
        let wet = [wl * 0.5, wr * 0.5];
        *io = blend(dry, wet, p[2]);
    }
}
