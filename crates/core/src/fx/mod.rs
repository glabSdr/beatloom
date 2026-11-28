//! Per-track effect chains (REAPER "Track FX" workflow, built-in DSP only — see
//! `docs/reaper-fx-model.md`). A chain is ordered and pre-fader, with a bypass per effect and one
//! for the whole chain.
//!
//! Realtime rules: effects allocate in their constructor (buffers sized for [`MAX_SAMPLE_RATE`])
//! on the UI thread; `prepare` and `process` never allocate, lock or block. Parameters arrive
//! as immutable snapshots inside the compiled song (through the engine's lock-free SPSC queue)
//! and every continuous parameter ramps linearly to its new value over [`RAMP_SECS`]. Bypass
//! changes crossfade over the same ramp.

pub mod dsp;
pub mod effects;

use serde::{Deserialize, Serialize};

/// Highest sample rate effect buffers are sized for.
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Parameter and bypass ramp length.
pub const RAMP_SECS: f32 = 0.005;
/// Effects per chain.
pub const MAX_SLOTS: usize = 16;
/// Parameters per effect.
pub const MAX_PARAMS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamKind {
    /// Linear slider.
    Linear,
    /// Logarithmic slider (frequencies, times, ratios).
    Log,
    /// One of these labels (value = index). Never ramped.
    Choice(&'static [&'static str]),
}

/// One parameter as the UI and the serializer see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub kind: ParamKind,
}

impl ParamSpec {
    pub const fn lin(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        ParamSpec { name, min, max, default, unit, kind: ParamKind::Linear }
    }
    pub const fn log(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        ParamSpec { name, min, max, default, unit, kind: ParamKind::Log }
    }
    pub const fn choice(name: &'static str, labels: &'static [&'static str], default: usize) -> Self {
        ParamSpec { name, min: 0.0, max: (labels.len() - 1) as f32, default: default as f32, unit: "", kind: ParamKind::Choice(labels) }
    }

    /// Clamp into range (choices to whole indices); non-finite → default.
    pub fn clamp(&self, v: f32) -> f32 {
        if !v.is_finite() {
            return self.default;
        }
        let v = v.clamp(self.min, self.max);
        if matches!(self.kind, ParamKind::Choice(_)) { v.round() } else { v }
    }

    pub fn ramped(&self) -> bool {
        !matches!(self.kind, ParamKind::Choice(_))
    }
}

/// A built-in effect. Stereo, in place, one frame at a time, zero latency.
pub trait Effect: Send {
    fn id(&self) -> &'static str;
    fn params(&self) -> &'static [ParamSpec];
    /// Set the sample rate and clear all state. Must not allocate (buffers were sized in the
    /// constructor for [`MAX_SAMPLE_RATE`]).
    fn prepare(&mut self, sample_rate: u32);
    /// Process one stereo frame in place with the current (smoothed) parameter values.
    fn process(&mut self, io: &mut [f32; 2], params: &[f32]);
    /// Tempo for note-synced parameters.
    fn set_tempo(&mut self, _bpm: f64) {}
    /// A meter value for the UI (the compressor reports gain reduction in dB).
    fn meter(&self) -> Option<f32> {
        None
    }
}

/// Registry entry: the UI renders parameter controls from `params`, nothing per effect.
pub struct EffectDef {
    pub id: &'static str,
    pub name: &'static str,
    pub params: &'static [ParamSpec],
    /// Whether the effect has its own wet/dry `Mix` parameter.
    pub make: fn() -> Box<dyn Effect>,
}

/// All built-in effects, in library order.
pub fn registry() -> &'static [EffectDef] {
    effects::REGISTRY
}

pub fn lookup(id: &str) -> Option<&'static EffectDef> {
    registry().iter().find(|d| d.id == id)
}

/// Default parameter values of an effect.
pub fn defaults(def: &EffectDef) -> Vec<f32> {
    def.params.iter().map(|p| p.default).collect()
}

// ---------------------------------------------------------------------------------------------
// Project model.

fn yes() -> bool {
    true
}

/// One effect in a chain, as saved in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectInstance {
    pub effect_id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub params: Vec<f32>,
    /// The effect id is not known to this build: shown as "missing", never processed, but kept
    /// so the project round-trips unchanged.
    #[serde(skip)]
    pub missing: bool,
}

impl EffectInstance {
    pub fn new(def: &EffectDef) -> Self {
        EffectInstance { effect_id: def.id.to_string(), enabled: true, params: defaults(def), missing: false }
    }

    /// Clamp parameters into the registry's ranges (padding with defaults); flag unknown ids.
    pub fn sanitize(&mut self) {
        match lookup(&self.effect_id) {
            Some(def) => {
                self.missing = false;
                self.params.resize(def.params.len(), f32::NAN);
                for (v, spec) in self.params.iter_mut().zip(def.params) {
                    *v = spec.clamp(*v);
                }
            }
            None => self.missing = true,
        }
    }
}

/// A track's (or the master's) effect chain. `enabled` is the track-header power toggle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackFx {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub chain: Vec<EffectInstance>,
}

impl Default for TrackFx {
    fn default() -> Self {
        TrackFx { enabled: true, chain: Vec::new() }
    }
}

impl TrackFx {
    pub fn is_default(&self) -> bool {
        self.enabled && self.chain.is_empty()
    }
    pub fn sanitize(&mut self) {
        self.chain.truncate(MAX_SLOTS);
        for e in &mut self.chain {
            e.sanitize();
        }
    }
    /// Compiled form; `None` when there is nothing to process.
    pub fn compile(&self) -> Option<ChainRt> {
        let slots: Vec<SlotRt> = self
            .chain
            .iter()
            .filter(|e| !e.missing)
            .filter_map(|e| lookup(&e.effect_id).map(|def| SlotRt::new((def.make)(), &e.params, e.enabled)))
            .collect();
        if slots.is_empty() {
            return None;
        }
        Some(ChainRt::new(slots, self.enabled))
    }
}

// ---------------------------------------------------------------------------------------------
// Realtime chain.

/// A linear ramp from the current value to a target over a fixed number of samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ramp {
    pub cur: f32,
    pub target: f32,
    step: f32,
    left: u32,
}

impl Ramp {
    pub fn at(v: f32) -> Self {
        Ramp { cur: v, target: v, step: 0.0, left: 0 }
    }
    /// Head for `target` over `n` samples (n = 0: jump).
    pub fn set(&mut self, target: f32, n: u32) {
        self.target = target;
        if n == 0 || self.cur == target {
            self.cur = target;
            self.left = 0;
        } else {
            self.step = (target - self.cur) / n as f32;
            self.left = n;
        }
    }
    #[inline]
    pub fn tick(&mut self) {
        if self.left > 0 {
            self.left -= 1;
            self.cur = if self.left == 0 { self.target } else { self.cur + self.step };
        }
    }
    pub fn settled(&self) -> bool {
        self.left == 0
    }
}

/// One compiled slot: the effect instance plus its parameter targets and smoothing state.
pub struct SlotRt {
    pub effect: Box<dyn Effect>,
    pub params: [Ramp; MAX_PARAMS],
    /// Per-effect bypass crossfade: 1 = effect on, 0 = bypassed.
    pub mix: Ramp,
    n_params: usize,
    /// Smoothed values handed to `process`.
    values: [f32; MAX_PARAMS],
}

impl SlotRt {
    pub fn new(effect: Box<dyn Effect>, params: &[f32], enabled: bool) -> Self {
        let specs = effect.params();
        let n = specs.len().min(MAX_PARAMS);
        let mut p = [Ramp::default(); MAX_PARAMS];
        let mut values = [0.0; MAX_PARAMS];
        for i in 0..n {
            let v = specs[i].clamp(params.get(i).copied().unwrap_or(specs[i].default));
            p[i] = Ramp::at(v);
            values[i] = v;
        }
        SlotRt { effect, params: p, mix: Ramp::at(if enabled { 1.0 } else { 0.0 }), n_params: n, values }
    }

    /// Whether `process` must run (on, or fading).
    #[inline]
    fn live(&self) -> bool {
        self.mix.cur > 0.0 || self.mix.target > 0.0
    }
}

impl Clone for SlotRt {
    /// A fresh instance (state reset) with the same targets: used when songs are cloned.
    fn clone(&self) -> Self {
        let effect = lookup(self.effect.id()).map(|d| (d.make)()).unwrap_or_else(|| Box::new(effects::Passthrough));
        SlotRt { effect, params: self.params, mix: self.mix, n_params: self.n_params, values: self.values }
    }
}

impl std::fmt::Debug for SlotRt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SlotRt({}, mix {})", self.effect.id(), self.mix.target)
    }
}

/// A compiled chain.
#[derive(Clone, Debug)]
pub struct ChainRt {
    pub slots: Vec<SlotRt>,
    /// Chain bypass crossfade: 1 = chain applied, 0 = bypassed.
    pub mix: Ramp,
    ramp_len: u32,
}

/// NaN / ±Inf → 0, denormal-range values → 0.
#[inline]
pub fn sanitize_sample(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-30 { 0.0 } else { x }
}

impl ChainRt {
    pub fn new(slots: Vec<SlotRt>, enabled: bool) -> Self {
        ChainRt { slots, mix: Ramp::at(if enabled { 1.0 } else { 0.0 }), ramp_len: 0 }
    }

    /// Prepare every effect at `sr` (new chains; no allocation).
    pub fn prepare(&mut self, sr: u32, bpm: f64) {
        self.ramp_len = (RAMP_SECS * sr as f32).round() as u32;
        for s in &mut self.slots {
            s.effect.prepare(sr);
            s.effect.set_tempo(bpm);
        }
    }

    /// A chain that appears while playing fades in instead of starting abruptly.
    pub fn fade_in(&mut self) {
        let t = self.mix.target;
        self.mix = Ramp::at(0.0);
        self.mix.set(t, self.ramp_len);
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        for s in &mut self.slots {
            s.effect.set_tempo(bpm);
        }
    }

    /// Whether this chain does anything right now (on, or fading out).
    #[inline]
    pub fn live(&self) -> bool {
        self.mix.cur > 0.0 || self.mix.target > 0.0
    }

    /// Process one frame. A fully bypassed chain returns without touching `io` (bit-exact).
    #[inline]
    pub fn process(&mut self, io: &mut [f32; 2]) {
        if !self.live() {
            return;
        }
        let dry = [sanitize_sample(io[0]), sanitize_sample(io[1])];
        let mut x = dry;
        for s in &mut self.slots {
            if !s.live() {
                continue;
            }
            for i in 0..s.n_params {
                s.params[i].tick();
                s.values[i] = s.params[i].cur;
            }
            let d = x;
            s.effect.process(&mut x, &s.values[..s.n_params]);
            let m = s.mix.cur;
            if m < 1.0 {
                // Equal-gain crossfade: dry and wet of the same signal are correlated, so this
                // never exceeds the louder of the two (an equal-power law would add up to +3 dB).
                x = [d[0] + (x[0] - d[0]) * m, d[1] + (x[1] - d[1]) * m];
            }
            s.mix.tick();
        }
        x = [sanitize_sample(x[0]), sanitize_sample(x[1])];
        let m = self.mix.cur;
        if m < 1.0 {
            x = [dry[0] + (x[0] - dry[0]) * m, dry[1] + (x[1] - dry[1]) * m];
        }
        self.mix.tick();
        *io = x;
    }

    /// Adopt the running state of `old` (the chain this one replaces): matching effects (same id,
    /// same occurrence) swap instances, so delay lines, reverb tails and filter states survive
    /// a parameter edit; parameters and bypass then ramp from where they were to the new targets.
    /// Returns a bitmask of the slots that got a fresh (unprepared) instance. No allocation.
    pub fn adopt(&mut self, old: &mut ChainRt) -> u32 {
        let n = self.ramp_len.max(old.ramp_len);
        self.ramp_len = n;
        let target = self.mix.target;
        self.mix = old.mix;
        self.mix.set(target, n);
        let mut taken = 0u32;
        let mut fresh = 0u32;
        for i in 0..self.slots.len() {
            let id = self.slots[i].effect.id();
            let occurrence = self.slots[..i].iter().filter(|s| s.effect.id() == id).count();
            let found = (0..old.slots.len()).filter(|&j| taken & (1 << j) == 0 && old.slots[j].effect.id() == id).nth(occurrence);
            match found {
                Some(j) => {
                    taken |= 1 << j;
                    let o = &mut old.slots[j];
                    let s = &mut self.slots[i];
                    std::mem::swap(&mut s.effect, &mut o.effect);
                    for k in 0..s.n_params {
                        let t = s.params[k].target;
                        let ramp = if s.effect.params()[k].ramped() { n } else { 0 };
                        s.params[k] = o.params[k];
                        s.params[k].set(t, ramp);
                        s.values[k] = s.params[k].cur;
                    }
                    let mt = s.mix.target;
                    s.mix = o.mix;
                    s.mix.set(mt, n);
                }
                None => {
                    fresh |= 1 << i;
                    // A newly inserted effect fades in.
                    let s = &mut self.slots[i];
                    let mt = s.mix.target;
                    s.mix = Ramp::at(0.0);
                    s.mix.set(mt, n);
                }
            }
        }
        fresh
    }

    /// Prepare only the slots flagged in `mask` (fresh instances after [`Self::adopt`]).
    pub fn prepare_slots(&mut self, mask: u32, sr: u32, bpm: f64) {
        self.ramp_len = (RAMP_SECS * sr as f32).round() as u32;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                s.effect.prepare(sr);
            }
            s.effect.set_tempo(bpm);
        }
    }

    /// Meter value of slot `i`, if the effect has one.
    pub fn meter(&self, i: usize) -> Option<f32> {
        self.slots.get(i).and_then(|s| s.effect.meter())
    }
}

#[cfg(test)]
mod tests;
