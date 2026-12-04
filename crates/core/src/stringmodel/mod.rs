//! String-model channels: the console guitar synth (`tests/reference/guitar_synth.rs`, the
//! oracle) as a channel kind. A 12-partial additive string with Fletcher inharmonicity,
//! per-partial decay, pluck noise, body resonance and micro-vibrato; see [`dsp`] for the
//! verbatim port and its documented quirks.
//!
//! This module holds the patch model (sound parameters, voice count, the fretboard tuning), the
//! parameter registry the editor renders from, and the on-disk field.
//!
//! **File format.** On disk a string-model channel is a `"poly-synth"` channel whose patch is
//! `{"engine": "string-model", …}`. An app from before this phase reads that as a poly-synth
//! patch it cannot parse (no oscillators), keeps it verbatim, marks the channel missing, plays
//! INIT, and still loads the project — the existing unknown-value policy. A brand-new
//! `"type"` tag would have made those apps reject the whole project.

pub mod dsp;

use serde::{Deserialize, Serialize};

use crate::fx::{ParamKind, ParamSpec};

/// The `engine` marker inside a poly-synth patch that makes it a string-model patch.
pub const ENGINE: &str = "string-model";

/// Most voices one string-model channel can sound at once.
pub const MAX_POLYPHONY: u8 = 16;
/// Smallest decay rate: the console allows 0 (never decays); here 0 clamps to this so every
/// voice ends (≈ 230 s at the floor) and the voice pool cannot fill with immortal notes.
pub const DECAY_MIN: f64 = 0.1;
pub const DECAY_MAX: f64 = 20.0;
/// The console's default decay rate.
pub const DECAY_DEFAULT: f64 = 3.0;

/// Fretboard tunings (open-string MIDI notes, lowest string first).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tuning {
    #[default]
    Standard,
    DropD,
    HalfStepDown,
    Bass4,
    Bass5,
}

impl Tuning {
    pub const ALL: [Tuning; 5] = [Tuning::Standard, Tuning::DropD, Tuning::HalfStepDown, Tuning::Bass4, Tuning::Bass5];
    pub const LABELS: &'static [&'static str] = &["Standard", "Drop D", "Half-step down", "Bass 4", "Bass 5"];

    /// Open strings, lowest first (string N … string 1 in guitar numbering).
    pub fn open_midi(self) -> &'static [u8] {
        match self {
            Tuning::Standard => &[40, 45, 50, 55, 59, 64],
            Tuning::DropD => &[38, 45, 50, 55, 59, 64],
            Tuning::HalfStepDown => &[39, 44, 49, 54, 58, 63],
            Tuning::Bass4 => &[28, 33, 38, 43],
            Tuning::Bass5 => &[23, 28, 33, 38, 43],
        }
    }

    pub fn label(self) -> &'static str {
        Tuning::LABELS[self as usize]
    }

    fn from_index(v: f32) -> Tuning {
        Tuning::ALL[(v.round().clamp(0.0, 4.0)) as usize]
    }

    /// Whether this is a bass tuning (thicker gauges on the neck).
    pub fn is_bass(self) -> bool {
        matches!(self, Tuning::Bass4 | Tuning::Bass5)
    }
}

/// A complete string-model sound. Every default is the console's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StringPatch {
    /// Decay rate (1/s): partial n decays as `exp(−decay·mult_n·t)`. Console default 3.0.
    pub decay: f64,
    /// Note-off release (s), linear from the current level.
    pub release_s: f64,
    /// Pluck-noise amplitude (console 0.25). The normalizer keeps the console's `+0.25`.
    pub noise: f64,
    /// Body-resonance level (console 0.04).
    pub body: f64,
    /// Vibrato depth as a frequency ratio (console 0.002 = ±0.2 %).
    pub vibrato: f64,
    /// Scale on the inharmonicity branch `B` (console 1 = 0.00015 below 100 Hz, else 0.00045).
    pub inharmonicity: f64,
    /// 1..=16.
    pub polyphony: u8,
    /// The fretboard's tuning for this channel.
    pub tuning: Tuning,
}

impl Default for StringPatch {
    fn default() -> Self {
        StringPatch { decay: DECAY_DEFAULT, release_s: 0.25, noise: 0.25, body: 0.04, vibrato: 0.002, inharmonicity: 1.0, polyphony: 6, tuning: Tuning::Standard }
    }
}

/// f64 field ranges (min, max, default); the registry shows them as f32.
const RANGES: [(f64, f64, f64); 6] = [
    (DECAY_MIN, DECAY_MAX, DECAY_DEFAULT), // decay
    (0.001, 10.0, 0.25),                   // release_s
    (0.0, 1.0, 0.25),                      // noise
    (0.0, 0.2, 0.04),                      // body
    (0.0, 0.01, 0.002),                    // vibrato
    (0.0, 4.0, 1.0),                       // inharmonicity
];

fn clamp_f64(v: f64, (lo, hi, d): (f64, f64, f64)) -> f64 {
    if v.is_finite() { v.clamp(lo, hi) } else { d }
}

impl StringPatch {
    fn fields_mut(&mut self) -> [&mut f64; 6] {
        [&mut self.decay, &mut self.release_s, &mut self.noise, &mut self.body, &mut self.vibrato, &mut self.inharmonicity]
    }

    /// Clamp every value into range (non-finite → default). Works in f64, so in-range values —
    /// the console's defaults above all — survive bit-exactly.
    pub fn sanitize(&mut self) {
        for (f, r) in self.fields_mut().into_iter().zip(RANGES) {
            *f = clamp_f64(*f, r);
        }
        self.polyphony = self.polyphony.clamp(1, MAX_POLYPHONY);
    }

    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    pub fn voices(&self) -> u8 {
        self.polyphony.clamp(1, MAX_POLYPHONY)
    }

    /// The per-note DSP parameters.
    pub fn params(&self) -> dsp::SmParams {
        dsp::SmParams { decay: self.decay, noise: self.noise, body: self.body, vibrato: self.vibrato, inharm_scale: self.inharmonicity }
    }
}

/// A string-model channel's patch as stored in the project: the parsed patch, or — when this
/// build cannot read it (a future field type, an unknown tuning) — the JSON kept verbatim, so
/// the project still loads and saves it back unchanged; the channel is then marked missing and
/// plays the default patch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StringField {
    pub patch: Option<StringPatch>,
    pub raw: Option<serde_json::Value>,
}

impl StringField {
    pub fn new(patch: StringPatch) -> Self {
        StringField { patch: Some(patch), raw: None }
    }
    /// The patch that plays: the stored one, or the default when it was unreadable.
    pub fn effective(&self) -> StringPatch {
        self.patch.clone().unwrap_or_default()
    }

    /// The on-disk JSON (with the `engine` marker first).
    pub fn to_json(&self) -> serde_json::Value {
        match (&self.patch, &self.raw) {
            (Some(p), _) => {
                let mut m = serde_json::Map::new();
                m.insert("engine".into(), ENGINE.into());
                if let Ok(serde_json::Value::Object(o)) = serde_json::to_value(p) {
                    m.extend(o);
                }
                serde_json::Value::Object(m)
            }
            (None, Some(v)) => v.clone(),
            (None, None) => serde_json::json!({ "engine": ENGINE }),
        }
    }

    /// Parse a poly-synth patch value; `None` when it is not a string-model patch.
    pub fn from_json(v: &serde_json::Value) -> Option<StringField> {
        if v.get("engine").and_then(|e| e.as_str()) != Some(ENGINE) {
            return None;
        }
        let mut body = v.clone();
        if let Some(o) = body.as_object_mut() {
            o.remove("engine");
        }
        Some(match StringPatch::deserialize(&body) {
            Ok(p) => StringField::new(p.sanitized()),
            Err(_) => StringField { patch: None, raw: Some(v.clone()) },
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Parameter registry: the editor renders every control from this table (no per-param UI code).

/// One editable string-model parameter.
pub struct StringParam {
    pub key: &'static str,
    pub spec: ParamSpec,
    /// Value step (1 = whole numbers; 0 = continuous).
    pub step: f32,
    pub get: fn(&StringPatch) -> f32,
    pub set: fn(&mut StringPatch, f32),
}

impl StringParam {
    /// Clamp into range and onto the step grid; non-finite → default.
    pub fn clamp(&self, v: f32) -> f32 {
        let v = self.spec.clamp(v);
        if self.step > 0.0 { (v / self.step).round() * self.step } else { v }
    }
    pub fn apply(&self, patch: &mut StringPatch, v: f32) {
        (self.set)(patch, self.clamp(v));
    }
    pub fn is_choice(&self) -> bool {
        matches!(self.spec.kind, ParamKind::Choice(_))
    }
}

/// f32 control value → f64 field, snapping to the exact f64 default when the control sits on
/// it (so "reset to default" restores the console's value bit-exactly).
fn to_f64(v: f32, idx: usize) -> f64 {
    let d = RANGES[idx].2;
    if v == d as f32 { d } else { v as f64 }
}

const POLY_LABEL: &str = "Voices";

static PARAMS: [StringParam; 8] = [
    StringParam { key: "string.decay", spec: ParamSpec::lin("Decay", DECAY_MIN as f32, DECAY_MAX as f32, DECAY_DEFAULT as f32, "/s"), step: 0.0, get: |p| p.decay as f32, set: |p, v| p.decay = to_f64(v, 0) },
    StringParam { key: "string.release", spec: ParamSpec::log("Release", 1.0, 10_000.0, 250.0, "ms"), step: 0.0, get: |p| (p.release_s * 1000.0) as f32, set: |p, v| p.release_s = if v == 250.0 { 0.25 } else { v as f64 / 1000.0 } },
    StringParam { key: "string.noise", spec: ParamSpec::lin("Pick noise", 0.0, 1.0, 0.25, ""), step: 0.0, get: |p| p.noise as f32, set: |p, v| p.noise = to_f64(v, 2) },
    StringParam { key: "string.body", spec: ParamSpec::lin("Body", 0.0, 0.2, 0.04, ""), step: 0.0, get: |p| p.body as f32, set: |p, v| p.body = to_f64(v, 3) },
    StringParam { key: "string.vibrato", spec: ParamSpec::lin("Vibrato", 0.0, 0.01, 0.002, ""), step: 0.0, get: |p| p.vibrato as f32, set: |p, v| p.vibrato = to_f64(v, 4) },
    StringParam { key: "string.inharmonicity", spec: ParamSpec::lin("Inharmonicity", 0.0, 4.0, 1.0, "×"), step: 0.0, get: |p| p.inharmonicity as f32, set: |p, v| p.inharmonicity = to_f64(v, 5) },
    StringParam { key: "string.polyphony", spec: ParamSpec::lin(POLY_LABEL, 1.0, 16.0, 6.0, ""), step: 1.0, get: |p| p.polyphony as f32, set: |p, v| p.polyphony = v as u8 },
    StringParam { key: "string.tuning", spec: ParamSpec::choice("Tuning", Tuning::LABELS, 0), step: 1.0, get: |p| p.tuning as u8 as f32, set: |p, v| p.tuning = Tuning::from_index(v) },
];

/// Every string-model parameter, in editor order.
pub fn registry() -> impl Iterator<Item = &'static StringParam> {
    PARAMS.iter()
}

pub fn param(key: &str) -> Option<&'static StringParam> {
    registry().find(|p| p.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_consoles_and_survive_sanitize_bit_exactly() {
        let p = StringPatch::default();
        assert_eq!(p.params(), dsp::SmParams::oracle(3.0));
        assert_eq!(p.clone().sanitized(), p);
        assert_eq!(p.polyphony, 6);
    }

    #[test]
    fn decay_zero_clamps_to_the_minimum_and_nan_to_default() {
        let mut p = StringPatch { decay: 0.0, body: f64::NAN, polyphony: 0, ..StringPatch::default() };
        p.sanitize();
        assert_eq!((p.decay, p.body, p.polyphony), (DECAY_MIN, 0.04, 1));
    }

    #[test]
    fn registry_round_trips_and_snaps_defaults_exactly() {
        let keys: Vec<_> = registry().map(|p| p.key).collect();
        let mut k = keys.clone();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), keys.len());
        for p in registry() {
            for v in [p.spec.min, p.spec.default, p.spec.max] {
                let mut patch = StringPatch::default();
                p.apply(&mut patch, v);
                assert!(((p.get)(&patch) - p.clamp(v)).abs() <= 1e-3 * p.spec.max.abs().max(1.0), "{}: {v}", p.key);
            }
            // Moving off and back onto the default restores the console's exact value.
            let mut patch = StringPatch::default();
            p.apply(&mut patch, p.spec.max);
            p.apply(&mut patch, p.spec.default);
            assert_eq!(patch, StringPatch::default(), "{}", p.key);
        }
    }

    #[test]
    fn json_carries_the_engine_marker_and_round_trips() {
        let p = StringPatch { decay: 4.5, tuning: Tuning::DropD, ..StringPatch::default() };
        let v = StringField::new(p.clone()).to_json();
        assert_eq!(v["engine"], ENGINE);
        assert_eq!(v["tuning"], "drop_d");
        assert_eq!(StringField::from_json(&v).unwrap().patch, Some(p));
        // Not a string-model patch → None; an unreadable one → kept raw.
        assert!(StringField::from_json(&serde_json::json!({"osc": []})).is_none());
        let bad = serde_json::json!({"engine": ENGINE, "tuning": "open_g"});
        let f = StringField::from_json(&bad).unwrap();
        assert_eq!((f.patch.is_none(), f.raw.as_ref()), (true, Some(&bad)));
        assert_eq!(f.to_json(), bad, "saved back verbatim");
    }

    #[test]
    fn tunings_are_as_specified() {
        assert_eq!(Tuning::Standard.open_midi(), &[40, 45, 50, 55, 59, 64]);
        assert_eq!(Tuning::DropD.open_midi(), &[38, 45, 50, 55, 59, 64]);
        let std = Tuning::Standard.open_midi();
        assert!(Tuning::HalfStepDown.open_midi().iter().zip(std).all(|(a, b)| a + 1 == *b));
        assert_eq!(Tuning::Bass4.open_midi(), &[28, 33, 38, 43]);
        assert_eq!(Tuning::Bass5.open_midi(), &[23, 28, 33, 38, 43]);
    }
}
