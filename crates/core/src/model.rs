//! Project data model. Serialised as a single JSON document.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::envelope::Adsr;
use crate::time::{clamp_bpm, PITCH_MAX, PITCH_MIN, ROOT_PITCH, TICKS_PER_BAR};

pub type ChannelId = u32;
pub type PatternId = u32;

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_PATTERN_STEPS: u32 = 512;
pub const DEFAULT_POLYPHONY: u8 = 8;
pub const MAX_POLYPHONY: u8 = 64;
pub const MAX_CHOKE_GROUP: u8 = 16;
pub const ALLOWED_STEP_RES: [u32; 3] = [8, 16, 32];
/// Channel volume ceiling (200 %, as in FL Studio's channel level knob).
pub const MAX_CHANNEL_VOLUME: f32 = 2.0;

/// Procedural synth presets (no sample files).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynthPreset {
    Kick,
    Snare,
    Clap,
    #[serde(alias = "hihat", alias = "hat", alias = "closed_hihat")]
    ClosedHat,
    #[serde(alias = "open_hihat")]
    OpenHat,
    Tom,
    Bass,
    #[serde(alias = "pluck")]
    Keys,
    #[serde(alias = "strings")]
    Pad,
}

impl SynthPreset {
    pub const ALL: [SynthPreset; 9] = [
        SynthPreset::Kick,
        SynthPreset::Snare,
        SynthPreset::Clap,
        SynthPreset::ClosedHat,
        SynthPreset::OpenHat,
        SynthPreset::Tom,
        SynthPreset::Bass,
        SynthPreset::Keys,
        SynthPreset::Pad,
    ];

    /// Canonical JSON id.
    pub fn id(self) -> &'static str {
        match self {
            SynthPreset::Kick => "kick",
            SynthPreset::Snare => "snare",
            SynthPreset::Clap => "clap",
            SynthPreset::ClosedHat => "closed_hat",
            SynthPreset::OpenHat => "open_hat",
            SynthPreset::Tom => "tom",
            SynthPreset::Bass => "bass",
            SynthPreset::Keys => "keys",
            SynthPreset::Pad => "pad",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SynthPreset::Kick => "Kick",
            SynthPreset::Snare => "Snare",
            SynthPreset::Clap => "Clap",
            SynthPreset::ClosedHat => "Closed Hat",
            SynthPreset::OpenHat => "Open Hat",
            SynthPreset::Tom => "Tom",
            SynthPreset::Bass => "Bass",
            SynthPreset::Keys => "Pluck / Keys",
            SynthPreset::Pad => "Pad / Strings",
        }
    }

    /// Accepts canonical ids and aliases ("pluck", "strings", "hihat", …).
    pub fn from_id(s: &str) -> Option<SynthPreset> {
        serde_json::from_value(serde_json::Value::String(s.trim().to_ascii_lowercase())).ok()
    }

    /// Drums decay on their own and ignore note length.
    pub fn is_drum(self) -> bool {
        !matches!(self, SynthPreset::Bass | SynthPreset::Keys | SynthPreset::Pad)
    }

    pub fn default_adsr(self) -> Adsr {
        match self {
            SynthPreset::Bass => Adsr { attack: 0.003, decay: 0.2, sustain: 0.7, release: 0.08 },
            SynthPreset::Keys => Adsr { attack: 0.002, decay: 0.0, sustain: 1.0, release: 0.25 },
            SynthPreset::Pad => Adsr { attack: 0.35, decay: 0.3, sustain: 0.8, release: 0.8 },
            _ => Adsr::default(),
        }
    }
}

/// Sampler edge fades against clicks (FL Studio "Sampler Channel Settings" › Declicking).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeclickMode {
    /// Hard sample edges.
    None,
    /// Fade out the last ~2 ms only; keeps the attack intact (default).
    #[default]
    OutOnly,
    /// Fade in the first ~2 ms and fade out the last ~2 ms.
    Generic,
}

impl DeclickMode {
    pub const ALL: [DeclickMode; 3] = [DeclickMode::None, DeclickMode::OutOnly, DeclickMode::Generic];

    pub fn id(self) -> &'static str {
        match self {
            DeclickMode::None => "none",
            DeclickMode::OutOnly => "out_only",
            DeclickMode::Generic => "generic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DeclickMode::None => "None",
            DeclickMode::OutOnly => "Out only",
            DeclickMode::Generic => "Generic (in + out)",
        }
    }
}

/// Per-channel low-pass filter with its own envelope (FL "Instrument" tab › Filter section).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterOpts {
    pub enabled: bool,
    /// Normalised cutoff 0..1 → 20 Hz · 1000^cutoff (20 Hz … 20 kHz).
    pub cutoff: f32,
    /// 0..1; near 1 the filter rings strongly.
    pub resonance: f32,
    /// Envelope depth -1..1, in units of 6 octaves.
    pub env_amount: f32,
    pub env: Adsr,
}

impl Default for FilterOpts {
    fn default() -> Self {
        FilterOpts { enabled: false, cutoff: 1.0, resonance: 0.0, env_amount: 0.0, env: Adsr { attack: 0.0, decay: 0.3, sustain: 0.0, release: 0.3 } }
    }
}

impl FilterOpts {
    /// Cutoff in Hz for an envelope level 0..1 (before clamping to the sample rate).
    pub fn cutoff_hz(&self, env_level: f32) -> f32 {
        20.0 * 1000f32.powf(self.cutoff) * (self.env_amount * 6.0 * env_level).exp2()
    }

    fn sanitize(&mut self) {
        let fin = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.cutoff = fin(self.cutoff, 0.0, 1.0, 1.0);
        self.resonance = fin(self.resonance, 0.0, 1.0, 0.0);
        self.env_amount = fin(self.env_amount, -1.0, 1.0, 0.0);
        self.env = self.env.sanitized();
    }
}

/// Arpeggio order (FL "Miscellaneous Channel Settings" › Arpeggiator › direction).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpDirection {
    #[default]
    Up,
    Down,
    UpDown,
    /// Deterministic pseudo-random order.
    Random,
}

/// Channel arpeggiator: held notes become a sequence (applied when the song is compiled).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArpOpts {
    pub enabled: bool,
    pub direction: ArpDirection,
    /// Step length in ticks (24 = 1/16).
    pub time: u32,
    /// Note length as a fraction of a step (0.05–1).
    pub gate: f32,
    /// Octaves spanned (1–4).
    pub range: u8,
    /// Times each note repeats (1–4).
    pub repeat: u8,
}

impl Default for ArpOpts {
    fn default() -> Self {
        ArpOpts { enabled: false, direction: ArpDirection::Up, time: 24, gate: 1.0, range: 1, repeat: 1 }
    }
}

impl ArpOpts {
    fn sanitize(&mut self) {
        self.time = self.time.clamp(3, TICKS_PER_BAR);
        self.gate = if self.gate.is_finite() { self.gate.clamp(0.05, 1.0) } else { 1.0 };
        self.range = self.range.clamp(1, 4);
        self.repeat = self.repeat.clamp(1, 4);
    }
}

/// LFO waveform (FL "Instrument" tab › LFO Section).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Square,
}

/// Per-channel LFO with a depth per target. The phase restarts on every note.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LfoOpts {
    pub enabled: bool,
    pub shape: LfoShape,
    /// Rate in Hz (0.01–40).
    pub rate_hz: f32,
    /// Tremolo depth 0..1 (1 = swings to silence).
    pub volume: f32,
    /// Auto-pan depth 0..1 (1 = hard left ↔ hard right).
    pub pan: f32,
    /// Filter cutoff depth 0..1 (1 = ±4 octaves; needs the filter on).
    pub cutoff: f32,
    /// Vibrato depth in semitones (0–12).
    pub pitch: f32,
}

impl Default for LfoOpts {
    fn default() -> Self {
        LfoOpts { enabled: false, shape: LfoShape::Sine, rate_hz: 4.0, volume: 0.0, pan: 0.0, cutoff: 0.0, pitch: 0.0 }
    }
}

impl LfoOpts {
    fn sanitize(&mut self) {
        let fin = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.rate_hz = fin(self.rate_hz, 0.01, 40.0, 4.0);
        self.volume = fin(self.volume, 0.0, 1.0, 0.0);
        self.pan = fin(self.pan, 0.0, 1.0, 0.0);
        self.cutoff = fin(self.cutoff, 0.0, 1.0, 0.0);
        self.pitch = fin(self.pitch, 0.0, 12.0, 0.0);
    }
}

/// Sample loop behaviour while a note is held (FL Studio "Sampler Channel Settings" › Playback).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    /// Play once to the end.
    #[default]
    Off,
    /// Jump from the loop end back to the loop start ("Use loop points").
    Forward,
    /// Bounce between the loop points ("Ping pong loop").
    PingPong,
}

/// How the sampler changes pitch and length (FL "Time stretching / Pitch shifting" › Mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchMode {
    /// Pitch and speed move together (classic resampling).
    #[default]
    Resample,
    /// Pitch and length are independent (granular overlap-add).
    Stretch,
}

/// Sampler playback options (FL Studio "Sampler Channel Settings"). Ignored by synth channels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SampleOpts {
    /// Play the sample backwards (Precomputed Processes › Reverse).
    pub reverse: bool,
    /// Start offset as a fraction 0..1 of the sample, along the playback direction (Playback › Start Offset).
    pub start: f32,
    pub loop_mode: LoopMode,
    /// Loop points as fractions 0..1 of the sample, along the playback direction.
    pub loop_start: f32,
    pub loop_end: f32,
    /// Slice start points as sorted fractions of the sample (first is 0); empty = not sliced.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<f32>,
    /// Slice map: note `root + n` plays slice `n` at native speed (FL "Slice map").
    pub slice_map: bool,
    pub stretch: StretchMode,
    /// Fit the sample to this many beats at the project tempo (0 = native length).
    pub stretch_beats: f32,
    /// Raise the sample so its peak reaches full scale (Tools › Normalize).
    pub normalize: bool,
}

impl Default for SampleOpts {
    fn default() -> Self {
        SampleOpts { reverse: false, start: 0.0, loop_mode: LoopMode::Off, loop_start: 0.0, loop_end: 1.0, slices: Vec::new(), slice_map: false, stretch: StretchMode::Resample, stretch_beats: 0.0, normalize: false }
    }
}

impl SampleOpts {
    fn sanitize(&mut self) {
        let fin = |v: f32, d: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { d };
        self.start = fin(self.start, 0.0).min(0.999);
        self.loop_start = fin(self.loop_start, 0.0);
        self.loop_end = fin(self.loop_end, 1.0);
        if self.loop_end <= self.loop_start {
            self.loop_start = 0.0;
            self.loop_end = 1.0;
        }
        self.slices.retain(|s| s.is_finite() && (0.0..1.0).contains(s));
        self.slices.sort_by(f32::total_cmp);
        self.slices.dedup();
        if !self.slices.is_empty() && self.slices[0] != 0.0 {
            self.slices.insert(0, 0.0);
        }
        self.slices.truncate(128);
        self.stretch_beats = if self.stretch_beats.is_finite() { self.stretch_beats.clamp(0.0, 256.0) } else { 0.0 };
    }

    /// True when notes pick slices instead of pitches.
    pub fn slice_mapped(&self) -> bool {
        self.slice_map && !self.slices.is_empty()
    }

    /// True when held notes should loop (a loop needs a release to end).
    pub fn loops(&self) -> bool {
        self.loop_mode != LoopMode::Off
    }
}

/// The small fixed parameter set every synth preset exposes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SynthParams {
    /// Semitones, -24..=24.
    pub tune: f32,
    /// 0..=1, preset-specific length.
    pub decay: f32,
    /// 0..=1, brightness / character.
    pub tone: f32,
}

impl Default for SynthParams {
    fn default() -> Self {
        SynthParams { tune: 0.0, decay: 0.5, tone: 0.5 }
    }
}

impl SynthParams {
    pub fn sanitized(self) -> Self {
        let c = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        SynthParams { tune: c(self.tune, -24.0, 24.0, 0.0), decay: c(self.decay, 0.0, 1.0, 0.5), tone: c(self.tone, 0.0, 1.0, 0.5) }
    }
}

/// How a layer channel passes notes to its children (FL "Layer Settings").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerMode {
    /// Every child plays every note.
    #[default]
    All,
    /// Children take turns (round robin).
    Sequential,
    /// A pseudo-random child per note (deterministic).
    Random,
}

// The poly-synth variant carries its whole patch inline (a few hundred bytes since the kick
// slots). A project has tens of channels and the audio thread never sees this type, so boxing
// it would only add indirection to every patch edit.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "ChannelKindWire", into = "ChannelKindWire")]
pub enum ChannelKind {
    Sampler { path: String },
    Synth { preset: SynthPreset, params: SynthParams },
    /// Programmable subtractive synth (`core::polysynth`). The patch is stored inline, so the
    /// project is portable; `preset` names the preset it came from (`factory:…` / `user:…`).
    PolySynth {
        patch: crate::polysynth::PatchField,
        preset: Option<String>,
    },
    /// The console guitar synth (`core::stringmodel`): a 12-partial additive string. On disk
    /// it is a `"poly-synth"` channel whose patch carries `"engine": "string-model"`, so apps
    /// from before it load the project and mark the channel missing (see `stringmodel`).
    StringModel { patch: crate::stringmodel::StringField },
    /// Makes no sound; passes its steps and notes to the child channels.
    Layer {
        children: Vec<ChannelId>,
        mode: LayerMode,
    },
}

/// The on-disk channel kinds: exactly the format from before string-model channels existed
/// (a string-model channel travels as a poly-synth patch with an `engine` marker).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[doc(hidden)]
pub enum ChannelKindWire {
    Sampler { path: String },
    Synth { preset: SynthPreset, #[serde(default)] params: SynthParams },
    #[serde(rename = "poly-synth")]
    PolySynth {
        #[serde(default, skip_serializing_if = "crate::polysynth::PatchField::is_empty")]
        patch: crate::polysynth::PatchField,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preset: Option<String>,
    },
    Layer {
        #[serde(default)]
        children: Vec<ChannelId>,
        #[serde(default)]
        mode: LayerMode,
    },
}

impl From<ChannelKindWire> for ChannelKind {
    fn from(w: ChannelKindWire) -> Self {
        match w {
            ChannelKindWire::Sampler { path } => ChannelKind::Sampler { path },
            ChannelKindWire::Synth { preset, params } => ChannelKind::Synth { preset, params },
            ChannelKindWire::PolySynth { patch, preset } => {
                // A poly-synth patch this build could not read may be a string-model patch.
                match patch.raw.as_ref().and_then(crate::stringmodel::StringField::from_json) {
                    Some(f) => ChannelKind::StringModel { patch: f },
                    None => ChannelKind::PolySynth { patch, preset },
                }
            }
            ChannelKindWire::Layer { children, mode } => ChannelKind::Layer { children, mode },
        }
    }
}

impl From<ChannelKind> for ChannelKindWire {
    fn from(k: ChannelKind) -> Self {
        match k {
            ChannelKind::Sampler { path } => ChannelKindWire::Sampler { path },
            ChannelKind::Synth { preset, params } => ChannelKindWire::Synth { preset, params },
            ChannelKind::PolySynth { patch, preset } => ChannelKindWire::PolySynth { patch, preset },
            ChannelKind::StringModel { patch } => ChannelKindWire::PolySynth { patch: crate::polysynth::PatchField { patch: None, raw: Some(patch.to_json()) }, preset: None },
            ChannelKind::Layer { children, mode } => ChannelKindWire::Layer { children, mode },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub kind: ChannelKind,
    /// Linear gain 0..=2.0 (200 %).
    #[serde(default = "one")]
    pub volume: f32,
    /// -1 (left) ..= 1 (right).
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub adsr: Adsr,
    /// Pitch shift in semitones (resampling), -48..=48.
    #[serde(default)]
    pub pitch: f32,
    /// 0 = none, 1..=16.
    #[serde(default)]
    pub choke_group: u8,
    #[serde(default = "default_poly")]
    pub polyphony: u8,
    /// Display filter group in the channel rack ("" = Unsorted).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Share of the global swing this channel follows, 0..1 (Misc › Time › Swing mix).
    #[serde(default = "one", skip_serializing_if = "is_one_f32")]
    pub swing_mix: f32,
    /// One note at a time (Misc › Polyphony › Mono).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
    /// Glide from the previous note's pitch (Misc › Polyphony › Porta).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub porta: bool,
    /// Glide time in seconds (Misc › Polyphony › SLIDE).
    #[serde(default = "default_slide", skip_serializing_if = "is_default_slide")]
    pub slide_time: f32,
    /// Sampler edge fades (ignored by synth channels).
    #[serde(default)]
    pub declick: DeclickMode,
    /// Sampler playback options (ignored by synth channels).
    #[serde(default, skip_serializing_if = "is_default_opts")]
    pub sample: SampleOpts,
    /// Low-pass filter with envelope (any channel kind).
    #[serde(default, skip_serializing_if = "is_default_filter")]
    pub filter: FilterOpts,
    /// LFO (any channel kind).
    #[serde(default, skip_serializing_if = "is_default_lfo")]
    pub lfo: LfoOpts,
    /// Arpeggiator for this channel's piano-roll notes.
    #[serde(default, skip_serializing_if = "is_default_arp")]
    pub arp: ArpOpts,
    /// Root key: the note that plays the sample (or synth) at its native pitch. MIDI, C4 = 60.
    #[serde(default = "default_root")]
    pub root_note: u8,
    /// Set when the sample file could not be loaded. Never persisted.
    #[serde(skip)]
    pub missing: bool,
}

fn one() -> f32 {
    1.0
}
fn default_poly() -> u8 {
    DEFAULT_POLYPHONY
}
fn is_default_arp(a: &ArpOpts) -> bool {
    *a == ArpOpts::default()
}
fn is_default_lfo(l: &LfoOpts) -> bool {
    *l == LfoOpts::default()
}
fn is_default_filter(f: &FilterOpts) -> bool {
    *f == FilterOpts::default()
}
fn is_default_opts(o: &SampleOpts) -> bool {
    *o == SampleOpts::default()
}
fn is_one_f32(v: &f32) -> bool {
    *v == 1.0
}
fn default_slide() -> f32 {
    0.1
}
fn is_default_slide(v: &f32) -> bool {
    *v == 0.1
}
fn default_root() -> u8 {
    ROOT_PITCH
}

impl Channel {
    pub fn synth(id: ChannelId, name: impl Into<String>, preset: SynthPreset) -> Self {
        Channel {
            id,
            name: name.into(),
            kind: ChannelKind::Synth { preset, params: SynthParams::default() },
            volume: 0.7,
            pan: 0.0,
            mute: false,
            solo: false,
            adsr: preset.default_adsr(),
            pitch: 0.0,
            choke_group: 0,
            polyphony: DEFAULT_POLYPHONY,
            group: String::new(),
            swing_mix: 1.0,
            mono: false,
            porta: false,
            slide_time: 0.1,
            declick: DeclickMode::OutOnly,
            sample: SampleOpts::default(),
            filter: FilterOpts::default(),
            lfo: LfoOpts::default(),
            arp: ArpOpts::default(),
            root_note: ROOT_PITCH,
            missing: false,
        }
    }

    pub fn sampler(id: ChannelId, name: impl Into<String>, path: impl Into<String>) -> Self {
        Channel {
            id,
            name: name.into(),
            kind: ChannelKind::Sampler { path: path.into() },
            volume: 0.7,
            pan: 0.0,
            mute: false,
            solo: false,
            adsr: Adsr::default(),
            pitch: 0.0,
            choke_group: 0,
            polyphony: DEFAULT_POLYPHONY,
            group: String::new(),
            swing_mix: 1.0,
            mono: false,
            porta: false,
            slide_time: 0.1,
            declick: DeclickMode::OutOnly,
            sample: SampleOpts::default(),
            filter: FilterOpts::default(),
            lfo: LfoOpts::default(),
            arp: ArpOpts::default(),
            root_note: ROOT_PITCH,
            missing: false,
        }
    }

    /// A poly-synth channel playing `patch` (copied in: channels never share a patch).
    pub fn poly_synth(id: ChannelId, name: impl Into<String>, patch: crate::polysynth::SynthPatch, preset: Option<String>) -> Self {
        Channel { kind: ChannelKind::PolySynth { patch: crate::polysynth::PatchField::new(patch), preset }, adsr: Adsr::default(), ..Channel::sampler(id, name, "") }
    }

    /// A string-model (guitar) channel playing `patch`.
    pub fn string_model(id: ChannelId, name: impl Into<String>, patch: crate::stringmodel::StringPatch) -> Self {
        Channel { kind: ChannelKind::StringModel { patch: crate::stringmodel::StringField::new(patch) }, adsr: Adsr::default(), ..Channel::sampler(id, name, "") }
    }

    /// The string-model patch of this channel (`None` for other kinds or an unreadable patch).
    pub fn string_patch(&self) -> Option<&crate::stringmodel::StringPatch> {
        match &self.kind {
            ChannelKind::StringModel { patch } => patch.patch.as_ref(),
            _ => None,
        }
    }

    pub fn string_patch_mut(&mut self) -> Option<&mut crate::stringmodel::StringPatch> {
        match &mut self.kind {
            ChannelKind::StringModel { patch } => patch.patch.as_mut(),
            _ => None,
        }
    }

    pub fn is_string_model(&self) -> bool {
        matches!(self.kind, ChannelKind::StringModel { .. })
    }

    /// The poly-synth patch of this channel (`None` for other kinds).
    pub fn synth_patch(&self) -> Option<&crate::polysynth::SynthPatch> {
        match &self.kind {
            ChannelKind::PolySynth { patch, .. } => patch.patch.as_ref(),
            _ => None,
        }
    }

    pub fn synth_patch_mut(&mut self) -> Option<&mut crate::polysynth::SynthPatch> {
        match &mut self.kind {
            ChannelKind::PolySynth { patch, .. } => patch.patch.as_mut(),
            _ => None,
        }
    }

    /// A layer channel that forwards its notes to `children`.
    pub fn layer(id: ChannelId, name: impl Into<String>, children: Vec<ChannelId>, mode: LayerMode) -> Self {
        Channel { kind: ChannelKind::Layer { children, mode }, ..Channel::sampler(id, name, "") }
    }

    pub fn layer_children(&self) -> Option<&[ChannelId]> {
        match &self.kind {
            ChannelKind::Layer { children, .. } => Some(children),
            _ => None,
        }
    }

    pub fn sample_path(&self) -> Option<&str> {
        match &self.kind {
            ChannelKind::Sampler { path } => Some(path),
            _ => None,
        }
    }

    fn sanitize(&mut self) {
        let fin = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.volume = fin(self.volume, 0.0, MAX_CHANNEL_VOLUME, 0.8);
        self.pan = fin(self.pan, -1.0, 1.0, 0.0);
        self.pitch = fin(self.pitch, -48.0, 48.0, 0.0);
        self.adsr = self.adsr.sanitized();
        self.choke_group = self.choke_group.min(MAX_CHOKE_GROUP);
        self.polyphony = self.polyphony.clamp(1, MAX_POLYPHONY);
        self.root_note = self.root_note.clamp(PITCH_MIN, PITCH_MAX);
        self.sample.sanitize();
        self.filter.sanitize();
        self.lfo.sanitize();
        self.arp.sanitize();
        self.swing_mix = if self.swing_mix.is_finite() { self.swing_mix.clamp(0.0, 1.0) } else { 1.0 };
        self.slide_time = if self.slide_time.is_finite() { self.slide_time.clamp(0.0, 5.0) } else { 0.1 };
        if let ChannelKind::Synth { params, .. } = &mut self.kind {
            *params = params.sanitized();
        }
    }
}

/// Most retriggers a single step can make (graph editor "Rep").
pub const MAX_STEP_REP: u8 = 4;
/// Neutral release velocity (leaves the channel's envelope release unchanged).
pub const NEUTRAL_RELEASE: f32 = 0.5;

/// One step-sequencer cell. Besides on/off and velocity it carries the per-step
/// graph-editor values (FL Studio "Channel Rack" › Graph Editor). Neutral values are
/// not written to the project file, so old files load and save unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub on: bool,
    #[serde(default = "one")]
    pub velocity: f32,
    /// -1 (left) ..= 1 (right), on top of the channel pan.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f32,
    /// Release velocity 0..=1; 0.5 is neutral, higher = longer envelope release.
    #[serde(default = "neutral_release", skip_serializing_if = "is_neutral_release")]
    pub release: f32,
    /// Fine pitch in cents, -100..=100.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fine_pitch: f32,
    /// Start delay 0..=1, where 1 = 99 % of a 16th note.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shift: f32,
    /// Retriggers within the step, 1..=MAX_STEP_REP.
    #[serde(default = "one_u8", skip_serializing_if = "is_one_u8")]
    pub rep: u8,
}

impl Default for Step {
    fn default() -> Self {
        Step { on: false, velocity: 0.8, pan: 0.0, release: NEUTRAL_RELEASE, fine_pitch: 0.0, shift: 0.0, rep: 1 }
    }
}

impl Step {
    fn sanitize(&mut self) {
        let fin = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.velocity = fin(self.velocity, 0.0, 1.0, 0.8);
        self.pan = fin(self.pan, -1.0, 1.0, 0.0);
        self.release = fin(self.release, 0.0, 1.0, NEUTRAL_RELEASE);
        self.fine_pitch = fin(self.fine_pitch, -100.0, 100.0, 0.0);
        self.shift = fin(self.shift, 0.0, 1.0, 0.0);
        self.rep = self.rep.clamp(1, MAX_STEP_REP);
    }
}

/// A step parameter editable in the graph-editor lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphParam {
    Velocity,
    Pan,
    Release,
    FinePitch,
    Shift,
    Rep,
}

impl GraphParam {
    pub const ALL: [GraphParam; 6] = [GraphParam::Velocity, GraphParam::Pan, GraphParam::Release, GraphParam::FinePitch, GraphParam::Shift, GraphParam::Rep];

    pub fn label(self) -> &'static str {
        match self {
            GraphParam::Velocity => "Velocity",
            GraphParam::Pan => "Pan",
            GraphParam::Release => "Release",
            GraphParam::FinePitch => "Fine pitch",
            GraphParam::Shift => "Shift",
            GraphParam::Rep => "Rep",
        }
    }

    /// Drawn from the centre line (negative and positive values).
    pub fn bipolar(self) -> bool {
        matches!(self, GraphParam::Pan | GraphParam::FinePitch)
    }

    /// Human-readable value of `step` for this parameter.
    pub fn format(self, s: &Step) -> String {
        match self {
            GraphParam::Velocity => format!("{:.0}%", s.velocity * 100.0),
            GraphParam::Pan => format!("{:+.0}", s.pan * 100.0),
            GraphParam::Release => format!("{:.0}%", s.release * 100.0),
            GraphParam::FinePitch => format!("{:+.0} ct", s.fine_pitch),
            GraphParam::Shift => format!("{:.0}%", s.shift * 100.0),
            GraphParam::Rep => format!("×{}", s.rep),
        }
    }
}

impl Step {
    /// Parameter value normalised to 0..=1 (bar height in the graph editor).
    pub fn graph(&self, p: GraphParam) -> f32 {
        match p {
            GraphParam::Velocity => self.velocity,
            GraphParam::Pan => (self.pan + 1.0) / 2.0,
            GraphParam::Release => self.release,
            GraphParam::FinePitch => (self.fine_pitch + 100.0) / 200.0,
            GraphParam::Shift => self.shift,
            GraphParam::Rep => (self.rep.max(1) - 1) as f32 / (MAX_STEP_REP - 1) as f32,
        }
    }

    /// Set a parameter from a normalised 0..=1 value (clamped).
    pub fn set_graph(&mut self, p: GraphParam, norm: f32) {
        let n = if norm.is_finite() { norm.clamp(0.0, 1.0) } else { 0.5 };
        match p {
            GraphParam::Velocity => self.velocity = n,
            GraphParam::Pan => self.pan = n * 2.0 - 1.0,
            GraphParam::Release => self.release = n,
            GraphParam::FinePitch => self.fine_pitch = n * 200.0 - 100.0,
            GraphParam::Shift => self.shift = n,
            GraphParam::Rep => self.rep = 1 + (n * (MAX_STEP_REP - 1) as f32).round() as u8,
        }
    }
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn neutral_release() -> f32 {
    NEUTRAL_RELEASE
}
fn is_neutral_release(v: &f32) -> bool {
    *v == NEUTRAL_RELEASE
}
fn one_u8() -> u8 {
    1
}
fn is_one_u8(v: &u8) -> bool {
    *v == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub channel: ChannelId,
    /// MIDI pitch, C4 = 60; editable range 12..=119.
    pub pitch: u8,
    /// Ticks from pattern start.
    pub start: u32,
    /// Ticks, >= 1.
    pub length: u32,
    /// 0..=1.
    pub velocity: f32,
    /// -1 (left) ..= 1 (right), on top of the channel pan (Piano roll › Note Properties: PAN).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f32,
    /// Release velocity 0..=1, 0.5 neutral (Note Properties: REL); scales the envelope release.
    #[serde(default = "neutral_release", skip_serializing_if = "is_neutral_release")]
    pub release: f32,
    /// Kept in the pattern but not played (Piano roll › Mute).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// Slide note: bends the channel's sounding notes to this pitch over its length instead of
    /// starting a new note (Piano roll › "How slide notes work").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide: bool,
    /// Porta note: glides from the previous note's pitch even when channel porta is off
    /// (Piano roll › "How portamento notes work").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub porta: bool,
    /// Colour group 0..=MAX_NOTE_COLOR (Piano roll › Color Groups).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub color: u8,
}

/// Highest note colour group (16 groups: 0–15).
pub const MAX_NOTE_COLOR: u8 = 15;

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

impl Default for Note {
    fn default() -> Self {
        Note { channel: 0, pitch: ROOT_PITCH, start: 0, length: TICKS_PER_BAR / 16, velocity: 0.8, pan: 0.0, release: NEUTRAL_RELEASE, muted: false, slide: false, porta: false, color: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: PatternId,
    pub name: String,
    /// 8, 16 or 32.
    #[serde(default = "default_res")]
    pub steps_per_bar: u32,
    #[serde(default = "default_res")]
    pub length_steps: u32,
    /// Step-sequencer data per channel.
    #[serde(default)]
    pub steps: BTreeMap<ChannelId, Vec<Step>>,
    /// Piano-roll notes.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Piano-roll time markers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Event-editor controller lanes (pitch bend, cutoff) for this pattern's channels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ctrl: Vec<CtrlPoint>,
    /// Clip colour as a hue 0..360 (Picker panel recolor); `None` = derived from the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u16>,
}

/// Controller lane parameters in the piano-roll event editor (FL Piano roll › Event Editor).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CtrlParam {
    /// Channel pitch bend, value 0..1 → ±[`PITCH_BEND_RANGE`] semitones (0.5 = centre).
    Pitch,
    /// Channel filter cutoff (normalised, as `FilterOpts::cutoff`; needs the filter on).
    Cutoff,
}

/// Pitch-lane range in semitones (like a pitch wheel).
pub const PITCH_BEND_RANGE: f32 = 2.0;

impl CtrlParam {
    pub fn label(self) -> &'static str {
        match self {
            CtrlParam::Pitch => "Pitch",
            CtrlParam::Cutoff => "Cutoff",
        }
    }
    /// Parameter value for a lane value 0..1.
    pub fn map(self, v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        match self {
            CtrlParam::Pitch => (v * 2.0 - 1.0) * PITCH_BEND_RANGE,
            CtrlParam::Cutoff => v,
        }
    }
}

/// One controller-lane point inside a pattern (pattern-relative tick, value 0..1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtrlPoint {
    pub channel: ChannelId,
    pub param: CtrlParam,
    pub tick: u32,
    pub value: f32,
}

/// A named time marker (piano roll or playlist), at an absolute tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub tick: u32,
    pub name: String,
}

/// Insert a marker, keeping the list sorted by tick.
pub fn add_marker(markers: &mut Vec<Marker>, tick: u32, name: &str) {
    let i = markers.partition_point(|m| m.tick <= tick);
    markers.insert(i, Marker { tick, name: name.trim().to_string() });
}

/// FL "Add one every": markers named `"{prefix} 1"`, `"{prefix} 2"`, … every `every` ticks in `0..len`.
pub fn add_markers_every(markers: &mut Vec<Marker>, every: u32, len: u32, prefix: &str) {
    for (k, t) in (0..len).step_by(every.max(1) as usize).enumerate() {
        add_marker(markers, t, &format!("{prefix} {}", k + 1));
    }
}

/// Remove the marker nearest `tick` if it is within `tolerance` ticks. Returns whether one was removed.
pub fn remove_marker_near(markers: &mut Vec<Marker>, tick: u32, tolerance: u32) -> bool {
    let best = markers.iter().enumerate().map(|(i, m)| (i, m.tick.abs_diff(tick))).min_by_key(|(_, d)| *d);
    match best {
        Some((i, d)) if d <= tolerance => {
            markers.remove(i);
            true
        }
        _ => false,
    }
}

fn default_res() -> u32 {
    16
}

impl Pattern {
    pub fn new(id: PatternId, name: impl Into<String>) -> Self {
        Pattern { id, name: name.into(), steps_per_bar: 16, length_steps: 16, steps: BTreeMap::new(), notes: Vec::new(), markers: Vec::new(), ctrl: Vec::new(), color: None }
    }

    /// Hue (0..360) of this pattern's clips in the playlist.
    pub fn clip_hue(&self) -> u32 {
        self.color.map_or((self.id.wrapping_mul(67) + 30) % 360, |h| h as u32 % 360)
    }

    pub fn step_ticks(&self) -> u32 {
        TICKS_PER_BAR / self.steps_per_bar.max(1)
    }

    /// Length in ticks, extended to whole bars if notes run past the step length.
    pub fn length_ticks(&self) -> u32 {
        let steps = self.length_steps.max(1) * self.step_ticks();
        let notes_end = self.notes.iter().map(|n| n.start.saturating_add(n.length)).max().unwrap_or(0);
        if notes_end <= steps {
            steps
        } else {
            notes_end.div_ceil(TICKS_PER_BAR) * TICKS_PER_BAR
        }
    }

    /// Whole bars this pattern occupies on the playlist (>= 1).
    pub fn bars(&self) -> u32 {
        self.length_ticks().div_ceil(TICKS_PER_BAR).max(1)
    }

    pub fn step(&self, ch: ChannelId, i: u32) -> Step {
        self.steps.get(&ch).and_then(|v| v.get(i as usize)).copied().unwrap_or_default()
    }

    pub fn set_step(&mut self, ch: ChannelId, i: u32, step: Step) {
        if i >= self.length_steps {
            return;
        }
        let v = self.steps.entry(ch).or_default();
        if v.len() < self.length_steps as usize {
            v.resize(self.length_steps as usize, Step::default());
        }
        v[i as usize] = step;
    }

    pub fn has_content_for(&self, ch: ChannelId) -> bool {
        self.steps.get(&ch).map(|v| v.iter().any(|s| s.on)).unwrap_or(false) || self.notes.iter().any(|n| n.channel == ch)
    }

    /// Change resolution keeping musical positions and total bars.
    pub fn set_steps_per_bar(&mut self, res: u32) {
        if !ALLOWED_STEP_RES.contains(&res) || res == self.steps_per_bar {
            return;
        }
        let old_ticks = self.step_ticks();
        let bars = (self.length_steps * old_ticks).div_ceil(TICKS_PER_BAR).max(1);
        self.steps_per_bar = res;
        let new_ticks = self.step_ticks();
        self.length_steps = (bars * res).min(MAX_PATTERN_STEPS);
        for v in self.steps.values_mut() {
            let mut nv = vec![Step::default(); self.length_steps as usize];
            for (i, s) in v.iter().enumerate() {
                let t = i as u32 * old_ticks;
                if s.on && t % new_ticks == 0 {
                    if let Some(slot) = nv.get_mut((t / new_ticks) as usize) {
                        *slot = *s;
                    }
                }
            }
            *v = nv;
        }
    }

    /// Indices of channel `ch`'s notes overlapping ticks `t0..t1` within pitches `lo..=hi` (lasso).
    pub fn notes_in_rect(&self, ch: ChannelId, t0: u32, t1: u32, lo: u8, hi: u8) -> Vec<usize> {
        let (t0, t1) = (t0.min(t1), t0.max(t1));
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        self.notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.channel == ch && n.start < t1 && n.start + n.length > t0 && (lo..=hi).contains(&n.pitch))
            .map(|(i, _)| i)
            .collect()
    }

    /// Copy notes (by index) with starts made relative to the earliest one (clipboard).
    pub fn copy_notes(&self, idx: &[usize]) -> Vec<Note> {
        let picked: Vec<Note> = idx.iter().filter_map(|&i| self.notes.get(i).copied()).collect();
        let base = picked.iter().map(|n| n.start).min().unwrap_or(0);
        picked.into_iter().map(|n| Note { start: n.start - base, ..n }).collect()
    }

    /// Paste clipboard notes onto channel `ch` starting at `at`. Returns the new indices.
    pub fn paste_notes(&mut self, clip: &[Note], at: u32, ch: ChannelId) -> Vec<usize> {
        let first = self.notes.len();
        self.notes.extend(clip.iter().map(|n| Note { channel: ch, start: n.start.saturating_add(at), ..*n }));
        (first..self.notes.len()).collect()
    }

    /// Duplicate notes right after themselves (FL Ctrl+B): the copy is shifted by the
    /// selection's span rounded up to `grid` ticks. Returns the new indices.
    pub fn duplicate_notes(&mut self, idx: &[usize], grid: u32) -> Vec<usize> {
        let picked: Vec<Note> = idx.iter().filter_map(|&i| self.notes.get(i).copied()).collect();
        let (Some(a), Some(b)) = (picked.iter().map(|n| n.start).min(), picked.iter().map(|n| n.start + n.length).max()) else { return Vec::new() };
        let span = (b - a).div_ceil(grid.max(1)) * grid.max(1);
        let first = self.notes.len();
        self.notes.extend(picked.into_iter().map(|n| Note { start: n.start + span, ..n }));
        (first..self.notes.len()).collect()
    }

    /// Move notes by `dt` ticks and `dp` semitones (clamped to tick 0 and the pitch range).
    pub fn move_notes(&mut self, idx: &[usize], dt: i64, dp: i32) {
        for &i in idx {
            if let Some(n) = self.notes.get_mut(i) {
                n.start = (n.start as i64 + dt).max(0) as u32;
                n.pitch = (n.pitch as i32 + dp).clamp(PITCH_MIN as i32, PITCH_MAX as i32) as u8;
            }
        }
    }

    /// Delete notes by index (any order, duplicates ignored).
    pub fn delete_notes(&mut self, idx: &[usize]) {
        let mut v: Vec<usize> = idx.to_vec();
        v.sort_unstable();
        v.dedup();
        for &i in v.iter().rev() {
            if i < self.notes.len() {
                self.notes.remove(i);
            }
        }
    }

    /// Stamp a chord (root `pitch`) onto channel `ch`. Notes above the top of the range are
    /// skipped. Returns the new note indices.
    pub fn stamp(&mut self, ch: ChannelId, pitch: u8, start: u32, length: u32, chord: crate::time::Chord, velocity: f32) -> Vec<usize> {
        let first = self.notes.len();
        for &iv in chord.intervals() {
            let p = pitch as u32 + iv as u32;
            if p <= PITCH_MAX as u32 {
                self.notes.push(Note { channel: ch, pitch: p as u8, start, length: length.max(1), velocity, ..Note::default() });
            }
        }
        (first..self.notes.len()).collect()
    }

    /// Indices of channel `ch`'s notes in colour group `color` (select by colour).
    pub fn notes_with_color(&self, ch: ChannelId, color: u8) -> Vec<usize> {
        self.notes.iter().enumerate().filter(|(_, n)| n.channel == ch && n.color == color).map(|(i, _)| i).collect()
    }

    /// Put the given notes into colour group `color` (clamped).
    pub fn set_color(&mut self, idx: &[usize], color: u8) {
        for &i in idx {
            if let Some(n) = self.notes.get_mut(i) {
                n.color = color.min(MAX_NOTE_COLOR);
            }
        }
    }

    /// Flip the mute state of the given notes.
    pub fn toggle_mute(&mut self, idx: &[usize]) {
        for &i in idx {
            if let Some(n) = self.notes.get_mut(i) {
                n.muted = !n.muted;
            }
        }
    }

    /// Selected notes grouped into chords (same channel and start), each group's indices.
    fn chords(&self, idx: &[usize]) -> Vec<Vec<usize>> {
        let mut groups: BTreeMap<(ChannelId, u32), Vec<usize>> = BTreeMap::new();
        for &i in idx {
            if let Some(n) = self.notes.get(i) {
                groups.entry((n.channel, n.start)).or_default().push(i);
            }
        }
        groups.into_values().collect()
    }

    /// Tools › Chop: split each selected note into `grid`-tick pieces. Returns the new indices.
    pub fn chop_notes(&mut self, idx: &[usize], grid: u32) -> Vec<usize> {
        let g = grid.max(1);
        let picked: Vec<Note> = idx.iter().filter_map(|&i| self.notes.get(i).copied()).collect();
        self.delete_notes(idx);
        let first = self.notes.len();
        for n in picked {
            let mut t = 0;
            while t < n.length {
                self.notes.push(Note { start: n.start + t, length: g.min(n.length - t), ..n });
                t += g;
            }
        }
        (first..self.notes.len()).collect()
    }

    /// Tools › Strum: delay successive notes of each selected chord by `ticks` (lowest first when
    /// `upward`, else highest first); each note keeps its end.
    pub fn strum_notes(&mut self, idx: &[usize], ticks: u32, upward: bool) {
        for mut group in self.chords(idx) {
            group.sort_by_key(|&i| self.notes[i].pitch);
            if !upward {
                group.reverse();
            }
            for (k, &i) in group.iter().enumerate() {
                let d = ticks * k as u32;
                let n = &mut self.notes[i];
                n.start += d;
                n.length = n.length.saturating_sub(d).max(1);
            }
        }
    }

    /// Tools › Arpeggiate: turn each selected chord into consecutive `step`-tick notes cycling
    /// through its pitches (up or down) across the chord's length. Returns the new indices.
    pub fn arpeggiate_notes(&mut self, idx: &[usize], step: u32, upward: bool) -> Vec<usize> {
        let step = step.max(1);
        let mut new_notes = Vec::new();
        for group in self.chords(idx) {
            let chord: Vec<Note> = group.iter().map(|&i| self.notes[i]).collect();
            let mut pitches: Vec<u8> = chord.iter().map(|n| n.pitch).collect();
            pitches.sort_unstable();
            pitches.dedup();
            if !upward {
                pitches.reverse();
            }
            let span = chord.iter().map(|n| n.length).max().unwrap_or(step);
            let vel = chord.iter().map(|n| n.velocity).fold(0.0f32, f32::max);
            let mut t = 0;
            let mut k = 0;
            while t < span {
                new_notes.push(Note { pitch: pitches[k % pitches.len()], start: chord[0].start + t, length: step.min(span - t), velocity: vel, ..chord[0] });
                t += step;
                k += 1;
            }
        }
        self.delete_notes(idx);
        let first = self.notes.len();
        self.notes.extend(new_notes);
        (first..self.notes.len()).collect()
    }

    /// Event editor: the note of channel `ch` under `tick` (or the nearest one starting before it).
    pub fn note_at_tick(&self, ch: ChannelId, tick: u32) -> Option<usize> {
        let mine = || self.notes.iter().enumerate().filter(|(_, n)| n.channel == ch);
        mine()
            .find(|(_, n)| n.start <= tick && tick < n.start + n.length)
            .or_else(|| mine().filter(|(_, n)| n.start <= tick).max_by_key(|(_, n)| n.start))
            .map(|(i, _)| i)
    }

    /// Notes of every channel except `ch`: drawn as "ghost notes" in the piano roll (FL Ghost channels).
    pub fn ghost_notes(&self, ch: ChannelId) -> impl Iterator<Item = &Note> {
        self.notes.iter().filter(move |n| n.channel != ch)
    }

    /// Quantize channel `ch`'s notes to `grid` ticks (FL Piano roll › Tools: Quick quantize /
    /// Quantize start times / Quantize strength). Each start moves `strength` (0..1) of the way
    /// to the nearest grid line; unless `starts_only`, lengths are quantized the same way
    /// (never below one grid step).
    pub fn quantize(&mut self, ch: ChannelId, grid: u32, strength: f32, starts_only: bool) {
        if grid == 0 {
            return;
        }
        let k = if strength.is_finite() { strength.clamp(0.0, 1.0) as f64 } else { 1.0 };
        let towards = |v: u32, target: u32| (v as f64 + (target as f64 - v as f64) * k).round().max(0.0) as u32;
        let nearest = |v: u32| ((v as f64 / grid as f64).round() as u32) * grid;
        for n in self.notes.iter_mut().filter(|n| n.channel == ch) {
            n.start = towards(n.start, nearest(n.start));
            if !starts_only {
                n.length = towards(n.length, nearest(n.length).max(grid)).max(1);
            }
        }
    }

    /// FL "Fill each N steps": turn on every `n`-th step of channel `ch` (from the first),
    /// turn the others off. Steps that stay on keep their values.
    pub fn fill_each(&mut self, ch: ChannelId, n: u32) {
        let n = n.max(1);
        for i in 0..self.length_steps {
            let st = self.step(ch, i);
            let on = i % n == 0;
            if st.on != on {
                self.set_step(ch, i, Step { on, ..st });
            }
        }
    }

    /// FL-style "Auto" length: fit the pattern to its content, rounded up to whole bars (>= 1).
    pub fn auto_length(&mut self) {
        let st = self.step_ticks();
        let steps_end = self
            .steps
            .values()
            .filter_map(|v| v.iter().rposition(|s| s.on))
            .map(|i| (i as u32 + 1) * st)
            .max()
            .unwrap_or(0);
        let notes_end = self.notes.iter().map(|n| n.start.saturating_add(n.length)).max().unwrap_or(0);
        let bars = steps_end.max(notes_end).div_ceil(TICKS_PER_BAR).max(1);
        self.set_length_steps(bars * self.steps_per_bar);
    }

    pub fn set_length_steps(&mut self, len: u32) {
        self.length_steps = len.clamp(1, MAX_PATTERN_STEPS);
        for v in self.steps.values_mut() {
            v.truncate(self.length_steps as usize);
        }
    }

    fn sanitize(&mut self) {
        if !ALLOWED_STEP_RES.contains(&self.steps_per_bar) {
            self.steps_per_bar = 16;
        }
        self.length_steps = self.length_steps.clamp(1, MAX_PATTERN_STEPS);
        for v in self.steps.values_mut() {
            v.truncate(self.length_steps as usize);
            for s in v.iter_mut() {
                s.sanitize();
            }
        }
        self.notes.retain(|n| n.length > 0 && n.velocity.is_finite());
        for n in &mut self.notes {
            n.pitch = n.pitch.clamp(PITCH_MIN, PITCH_MAX);
            n.velocity = n.velocity.clamp(0.0, 1.0);
            n.pan = if n.pan.is_finite() { n.pan.clamp(-1.0, 1.0) } else { 0.0 };
            n.release = if n.release.is_finite() { n.release.clamp(0.0, 1.0) } else { NEUTRAL_RELEASE };
            n.color = n.color.min(MAX_NOTE_COLOR);
            n.start = n.start.min(MAX_PATTERN_STEPS * TICKS_PER_BAR);
            n.length = n.length.min(64 * TICKS_PER_BAR);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub pattern: PatternId,
    pub track: u32,
    pub start_bar: u32,
    /// Ticks after `start_bar` (sub-bar placement; kept below one bar by `sanitize`).
    #[serde(default)]
    pub offset: u32,
    /// Times the pattern plays back-to-back (>= 1). Ignored when `length` is set.
    #[serde(default = "one_u32")]
    pub repeat: u32,
    /// Custom clip length in ticks (resized clip); the pattern loops inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    /// Slip: ticks into the (looping) pattern content where the clip starts playing.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub slip: u32,
}

impl Default for Clip {
    fn default() -> Self {
        Clip { pattern: 0, track: 0, start_bar: 0, offset: 0, repeat: 1, length: None, slip: 0 }
    }
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn one_u32() -> u32 {
    1
}

impl Clip {
    /// Absolute start position in ticks.
    pub fn start_tick(&self) -> u32 {
        self.start_bar.saturating_mul(TICKS_PER_BAR).saturating_add(self.offset)
    }

    pub fn set_start_tick(&mut self, tick: u32) {
        self.start_bar = tick / TICKS_PER_BAR;
        self.offset = tick % TICKS_PER_BAR;
    }

    /// Length in ticks for a pattern that is `pattern_bars` long.
    pub fn len_ticks(&self, pattern_bars: u32) -> u32 {
        self.length.unwrap_or(pattern_bars.max(1) * self.repeat.max(1) * TICKS_PER_BAR).max(1)
    }
}

/// What an automation clip controls (FL "Automation Clips - Playlist").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "param", content = "channel", rename_all = "snake_case")]
pub enum AutoTarget {
    /// Channel volume; value 0..1 maps to 0–200 %.
    Volume(ChannelId),
    /// Channel pan; value 0..1 maps to left..right.
    Pan(ChannelId),
    /// Channel filter cutoff (normalised, as `FilterOpts::cutoff`; needs the filter enabled).
    Cutoff(ChannelId),
    /// Main volume; value 0..1 maps to 0–150 %.
    MasterVolume,
}

impl AutoTarget {
    pub fn channel(self) -> Option<ChannelId> {
        match self {
            AutoTarget::Volume(c) | AutoTarget::Pan(c) | AutoTarget::Cutoff(c) => Some(c),
            AutoTarget::MasterVolume => None,
        }
    }

    pub fn param_label(self) -> &'static str {
        match self {
            AutoTarget::Volume(_) => "Volume",
            AutoTarget::Pan(_) => "Pan",
            AutoTarget::Cutoff(_) => "Cutoff",
            AutoTarget::MasterVolume => "Main volume",
        }
    }

    /// Parameter value for a normalised automation value 0..1.
    pub fn map(self, v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        match self {
            AutoTarget::Volume(_) => v * MAX_CHANNEL_VOLUME,
            AutoTarget::Pan(_) => v * 2.0 - 1.0,
            AutoTarget::Cutoff(_) => v,
            AutoTarget::MasterVolume => v * 1.5,
        }
    }

    /// Normalised value 0..1 of the parameter's current (static) setting in `p`.
    pub fn current(self, p: &Project) -> f32 {
        let ch = self.channel().and_then(|id| p.channel(id));
        match (self, ch) {
            (AutoTarget::Volume(_), Some(c)) => c.volume / MAX_CHANNEL_VOLUME,
            (AutoTarget::Pan(_), Some(c)) => (c.pan + 1.0) / 2.0,
            (AutoTarget::Cutoff(_), Some(c)) => c.filter.cutoff,
            (AutoTarget::MasterVolume, _) => p.master_volume / 1.5,
            _ => 0.5,
        }
    }
}

/// One breakpoint of an automation clip: `tick` is relative to the clip start, `value` 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoPoint {
    pub tick: u32,
    pub value: f32,
}

/// An automation clip on the playlist: linear ramps between points; the value holds after the clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationClip {
    pub target: AutoTarget,
    pub track: u32,
    pub start: u32,
    pub length: u32,
    pub points: Vec<AutoPoint>,
}

impl AutomationClip {
    /// Value 0..1 at clip-relative tick `t` (first/last point beyond the ends).
    pub fn value_at(&self, t: f64) -> f32 {
        let pts = &self.points;
        match pts.iter().position(|p| p.tick as f64 > t) {
            None => pts.last().map_or(0.5, |p| p.value),
            Some(0) => pts[0].value,
            Some(i) => {
                let (a, b) = (pts[i - 1], pts[i]);
                let span = (b.tick - a.tick).max(1) as f64;
                a.value + (b.value - a.value) * ((t - a.tick as f64) / span) as f32
            }
        }
    }
}

/// Legacy (gap 50) channel-based audio clip. Read from old files only: `sanitize` migrates
/// each one into an [`crate::items::AudioItem`] and the field is never written again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioClip {
    pub channel: ChannelId,
    pub track: u32,
    /// Absolute start in ticks.
    pub start: u32,
    /// Length in ticks (>= 1); the sound is released at the clip end.
    pub length: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopRegion {
    pub start_bar: u32,
    /// Exclusive.
    pub end_bar: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub loop_region: Option<LoopRegion>,
    #[serde(default = "default_tracks")]
    pub tracks: u32,
    /// Legacy audio clips (migrated to `items` on load; never serialised).
    #[serde(default, skip_serializing)]
    pub audio_clips: Vec<AudioClip>,
    /// Audio items (REAPER-style clips) on the same tracks as pattern clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<crate::items::AudioItem>,
    /// Automation clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<AutomationClip>,
    /// Timeline markers (absolute ticks).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Muted playlist tracks (0-based).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub muted_tracks: std::collections::BTreeSet<u32>,
    /// Soloed playlist tracks; when any is soloed, only those play.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub solo_tracks: std::collections::BTreeSet<u32>,
    /// Per-track effect chains (track index → chain), pre-fader.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fx: std::collections::BTreeMap<u32, crate::fx::TrackFx>,
    /// Track faders (volume / pan, post chain). Tracks absent from the map sit at unity, centre,
    /// so projects saved before the mixer load unchanged.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mix: std::collections::BTreeMap<u32, crate::mixer::TrackMix>,
}

impl Playlist {
    /// FL "Song loop" on a marker: loop from marker `i` to the next marker (or one bar after it
    /// when it is the last), in whole bars. Returns false if there is no such marker.
    pub fn loop_from_marker(&mut self, i: usize) -> bool {
        let Some(m) = self.markers.get(i) else { return false };
        let start_bar = m.tick / TICKS_PER_BAR;
        let end_bar = self.markers.get(i + 1).map_or(start_bar + 1, |n| n.tick.div_ceil(TICKS_PER_BAR)).max(start_bar + 1);
        self.loop_region = Some(LoopRegion { start_bar, end_bar });
        true
    }

    /// First marker strictly after `tick` (jump forward).
    pub fn marker_after(&self, tick: u32) -> Option<&Marker> {
        self.markers.iter().find(|m| m.tick > tick)
    }

    /// Last marker strictly before `tick` (jump back).
    pub fn marker_before(&self, tick: u32) -> Option<&Marker> {
        self.markers.iter().rev().find(|m| m.tick < tick)
    }

    /// True when nothing is arranged (no pattern clips and no audio items).
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty() && self.audio_clips.is_empty() && self.items.is_empty()
    }

    pub fn track_muted(&self, t: u32) -> bool {
        self.muted_tracks.contains(&t)
    }
    pub fn track_soloed(&self, t: u32) -> bool {
        self.solo_tracks.contains(&t)
    }
    pub fn toggle_track_mute(&mut self, t: u32) {
        if !self.muted_tracks.remove(&t) {
            self.muted_tracks.insert(t);
        }
    }
    pub fn toggle_track_solo(&mut self, t: u32) {
        if !self.solo_tracks.remove(&t) {
            self.solo_tracks.insert(t);
        }
    }
    /// Whether clips on track `t` are heard: not muted, and soloed if anything is.
    /// Track fader state (unity, centre when never touched).
    pub fn track_mix(&self, t: u32) -> crate::mixer::TrackMix {
        self.mix.get(&t).copied().unwrap_or_default()
    }

    /// Change a track's fader state; unity entries are dropped so the file stays minimal.
    pub fn update_track_mix(&mut self, t: u32, f: impl FnOnce(&mut crate::mixer::TrackMix)) {
        let mut m = self.track_mix(t);
        f(&mut m);
        m.sanitize();
        if m.is_default() {
            self.mix.remove(&t);
        } else {
            self.mix.insert(t, m);
        }
    }

    pub fn track_audible(&self, t: u32) -> bool {
        !self.track_muted(t) && (self.solo_tracks.is_empty() || self.track_soloed(t))
    }
}

fn default_tracks() -> u32 {
    8
}

impl Default for Playlist {
    fn default() -> Self {
        Playlist { clips: Vec::new(), loop_region: None, tracks: default_tracks(), audio_clips: Vec::new(), items: Vec::new(), automation: Vec::new(), markers: Vec::new(), muted_tracks: Default::default(), solo_tracks: Default::default(), fx: Default::default(), mix: Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "fmt_version")]
    pub format_version: u32,
    #[serde(default)]
    pub name: String,
    pub bpm: f64,
    /// 0..=1 (UI shows 0–100 %).
    #[serde(default)]
    pub swing: f32,
    #[serde(default = "one")]
    pub master_volume: f32,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    #[serde(default)]
    pub playlist: Playlist,
    #[serde(default)]
    pub browser_folder: Option<String>,
    /// Project sample rate: recordings are stored at this rate.
    #[serde(default = "default_project_rate")]
    pub sample_rate: u32,
    /// Audio files referenced by audio items (relative to the project folder).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<crate::items::Asset>,
    /// Master-bus effect chain (after every track, before the main volume).
    #[serde(default, skip_serializing_if = "crate::fx::TrackFx::is_default")]
    pub master_fx: crate::fx::TrackFx,
}

fn default_project_rate() -> u32 {
    44_100
}

fn fmt_version() -> u32 {
    FORMAT_VERSION
}

/// Which channels the rack shows (FL "Channel Filter Groups").
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum GroupFilter {
    #[default]
    All,
    /// Channels with no group.
    Unsorted,
    Group(String),
}

#[derive(Debug)]
pub enum ProjectError {
    Io(String),
    Parse(String),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "could not read/write project: {e}"),
            ProjectError::Parse(e) => write!(f, "invalid project file: {e}"),
        }
    }
}
impl std::error::Error for ProjectError {}

impl Default for Project {
    fn default() -> Self {
        Project::empty()
    }
}

impl Project {
    /// Truly empty project: no channels, one empty pattern.
    pub fn empty() -> Self {
        Project {
            format_version: FORMAT_VERSION,
            name: "Untitled".into(),
            bpm: 120.0,
            swing: 0.0,
            master_volume: 0.8,
            channels: Vec::new(),
            patterns: vec![Pattern::new(1, "Pattern 1")],
            playlist: Playlist::default(),
            browser_folder: None,
            sample_rate: default_project_rate(),
            assets: Vec::new(),
            master_fx: Default::default(),
        }
    }

    /// Starter project shown on first launch: four synth channels and a simple beat.
    pub fn starter() -> Self {
        let mut p = Project::empty();
        p.bpm = 124.0;
        let kick = p.add_channel(|id| Channel::synth(id, "Kick", SynthPreset::Kick));
        let clap = p.add_channel(|id| Channel::synth(id, "Clap", SynthPreset::Clap));
        let hat = p.add_channel(|id| Channel::synth(id, "Closed Hat", SynthPreset::ClosedHat));
        let bass = p.add_channel(|id| Channel::synth(id, "Bass", SynthPreset::Bass));
        p.add_channel(|id| Channel::synth(id, "Keys", SynthPreset::Keys));
        let pat = &mut p.patterns[0];
        for i in [0, 4, 8, 12] {
            pat.set_step(kick, i, Step { on: true, velocity: 1.0, ..Step::default() });
        }
        for i in [4, 12] {
            pat.set_step(clap, i, Step { on: true, velocity: 0.9, ..Step::default() });
        }
        for i in [2, 6, 10, 14] {
            pat.set_step(hat, i, Step { on: true, velocity: 0.7, ..Step::default() });
        }
        for (i, pitch) in [(0u32, 36u8), (6, 36), (10, 39), (14, 41)] {
            pat.notes.push(Note { channel: bass, pitch, start: i * 24, length: 36, velocity: 0.9, ..Note::default() });
        }
        p.playlist.clips.push(Clip { pattern: pat.id, track: 0, start_bar: 0, offset: 0, repeat: 4, ..Clip::default() });
        p
    }

    pub fn next_channel_id(&self) -> ChannelId {
        self.channels.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }

    pub fn next_pattern_id(&self) -> PatternId {
        self.patterns.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }

    pub fn add_channel(&mut self, make: impl FnOnce(ChannelId) -> Channel) -> ChannelId {
        let id = self.next_channel_id();
        let mut c = make(id);
        c.id = id;
        self.channels.push(c);
        id
    }

    /// A channel the user adds (rack menu, browser): it arrives at the mixer's defaults —
    /// 0 dB, pan centre, not muted or soloed. (The `Channel` constructors keep their own level,
    /// which the starter song and the golden renders rely on.)
    pub fn add_user_channel(&mut self, make: impl FnOnce(ChannelId) -> Channel) -> ChannelId {
        let id = self.add_channel(make);
        if let Some(c) = self.channel_mut(id) {
            c.volume = 1.0;
            c.pan = 0.0;
            c.mute = false;
            c.solo = false;
        }
        id
    }

    pub fn remove_channel(&mut self, id: ChannelId) {
        self.channels.retain(|c| c.id != id);
        self.playlist.audio_clips.retain(|a| a.channel != id);
        self.playlist.automation.retain(|a| a.target.channel() != Some(id));
        for c in &mut self.channels {
            if let ChannelKind::Layer { children, .. } = &mut c.kind {
                children.retain(|x| *x != id);
            }
        }
        for p in &mut self.patterns {
            p.steps.remove(&id);
            p.notes.retain(|n| n.channel != id);
            p.ctrl.retain(|c| c.channel != id);
        }
    }

    /// Load a sample into channel `target` (any kind becomes a sampler), or into a new
    /// sampler channel when `target` is `None` or no longer exists. Returns the channel id.
    /// Used by the browser's assign buttons, double-click and drag-and-drop onto the rack.
    pub fn assign_sample(&mut self, target: Option<ChannelId>, path: &str, name: &str) -> ChannelId {
        if let Some(c) = target.and_then(|id| self.channel_mut(id)) {
            c.kind = ChannelKind::Sampler { path: path.to_string() };
            c.missing = false;
            if c.name.starts_with("Sampler") {
                c.name = name.to_string();
            }
            return c.id;
        }
        let n = self.unique_channel_name(name);
        self.add_user_channel(|id| Channel::sampler(id, n, path))
    }

    /// Named channel groups, sorted, without duplicates.
    pub fn channel_groups(&self) -> Vec<String> {
        let mut g: Vec<String> = self.channels.iter().map(|c| c.group.trim().to_string()).filter(|g| !g.is_empty()).collect();
        g.sort();
        g.dedup();
        g
    }

    /// Channels shown by a rack display filter, in rack order.
    pub fn filtered_channels(&self, f: &GroupFilter) -> Vec<&Channel> {
        self.channels
            .iter()
            .filter(|c| match f {
                GroupFilter::All => true,
                GroupFilter::Unsorted => c.group.trim().is_empty(),
                GroupFilter::Group(g) => c.group.trim() == g,
            })
            .collect()
    }

    pub fn channel(&self, id: ChannelId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    pub fn channel_mut(&mut self, id: ChannelId) -> Option<&mut Channel> {
        self.channels.iter_mut().find(|c| c.id == id)
    }

    pub fn pattern(&self, id: PatternId) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn pattern_mut(&mut self, id: PatternId) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|p| p.id == id)
    }

    pub fn unique_pattern_name(&self, base: &str) -> String {
        unique_name(base, |n| self.patterns.iter().any(|p| p.name == n))
    }

    pub fn unique_channel_name(&self, base: &str) -> String {
        unique_name(base, |n| self.channels.iter().any(|c| c.name == n))
    }

    pub fn add_pattern(&mut self) -> PatternId {
        let id = self.next_pattern_id();
        let name = self.unique_pattern_name(&format!("Pattern {id}"));
        self.patterns.push(Pattern::new(id, name));
        id
    }

    /// Deep copy of a pattern under a new id and name.
    pub fn clone_pattern(&mut self, src: PatternId) -> Option<PatternId> {
        let mut p = self.pattern(src)?.clone();
        p.id = self.next_pattern_id();
        p.name = self.unique_pattern_name(&format!("{} copy", p.name));
        let id = p.id;
        self.patterns.push(p);
        Some(id)
    }

    /// "Chop" a sliced sampler channel into `pattern`: one note per slice at the slice's original
    /// position in time (at the project tempo), pitched `root + n`, and slice map switched on.
    /// Replaces that channel's steps and notes in the pattern. Returns the number of notes.
    pub fn chop_slices_to_pattern(&mut self, pattern: PatternId, channel: ChannelId, sample_secs: f64) -> Option<usize> {
        let ticks_per_sec = self.bpm / 60.0 * crate::time::PPQ as f64;
        let ch = self.channel_mut(channel)?;
        if ch.sample.slices.is_empty() {
            return None;
        }
        ch.sample.slice_map = true;
        let (root, slices) = (ch.root_note, ch.sample.slices.clone());
        let to_tick = |f: f32| (f as f64 * sample_secs * ticks_per_sec).round() as u32;
        let pat = self.pattern_mut(pattern)?;
        pat.steps.remove(&channel);
        pat.notes.retain(|n| n.channel != channel);
        for (i, s) in slices.iter().enumerate() {
            let end = slices.get(i + 1).copied().unwrap_or(1.0);
            let (start, stop) = (to_tick(*s), to_tick(end));
            let pitch = (root as usize + i).min(PITCH_MAX as usize) as u8;
            pat.notes.push(Note { channel, pitch, start, length: (stop - start).max(1), velocity: 1.0, ..Note::default() });
        }
        Some(slices.len())
    }

    /// "Create automation clip": a flat clip at the parameter's current value. Returns its index.
    pub fn add_automation_clip(&mut self, target: AutoTarget, track: u32, start: u32, length: u32) -> usize {
        let v = target.current(self);
        let length = length.max(1);
        self.playlist.tracks = self.playlist.tracks.max(track + 1).min(64);
        self.playlist.automation.push(AutomationClip { target, track, start, length, points: vec![AutoPoint { tick: 0, value: v }, AutoPoint { tick: length, value: v }] });
        self.playlist.automation.len() - 1
    }

    /// Record a control move as automation at absolute `tick` (FL "Recording automation").
    /// Writes into the clip for `target` that starts at or before `tick` (growing it to cover the
    /// point), or creates one from the bar of `tick` to the song end on a new track. Points within
    /// 6 ticks of the new one are replaced, so drags stay light.
    pub fn record_automation(&mut self, target: AutoTarget, tick: u32, value: f32) {
        let existing = self.playlist.automation.iter().enumerate().filter(|(_, a)| a.target == target && a.start <= tick).max_by_key(|(_, a)| a.start).map(|(i, _)| i);
        let i = match existing {
            Some(i) => i,
            None => {
                let start = tick / TICKS_PER_BAR * TICKS_PER_BAR;
                let end = self.song_bars() * TICKS_PER_BAR;
                let length = if end > start { end - start } else { 4 * TICKS_PER_BAR };
                let track = self.playlist.tracks.min(63);
                self.playlist.tracks = (track + 1).min(64);
                self.playlist.automation.push(AutomationClip { target, track, start, length, points: Vec::new() });
                self.playlist.automation.len() - 1
            }
        };
        let a = &mut self.playlist.automation[i];
        let rel = tick - a.start;
        a.length = a.length.max(rel + 1);
        a.points.retain(|p| p.tick.abs_diff(rel) > 6);
        let at = a.points.partition_point(|p| p.tick < rel);
        a.points.insert(at, AutoPoint { tick: rel, value: value.clamp(0.0, 1.0) });
    }

    /// Place a sample file on the playlist as an audio item playing the whole file
    /// (`length` in ticks). Registers the file as an asset. Returns the item id.
    pub fn add_audio_clip(&mut self, path: &str, name: &str, track: u32, start: u32, length: u32) -> crate::items::ItemId {
        use crate::items::ticks_to_flicks;
        let len = ticks_to_flicks(length as f64, self.bpm).max(1);
        let src = self.add_asset(path, name, 0);
        self.add_item(src, track, ticks_to_flicks(start as f64, self.bpm), len)
    }

    /// Slice clip `idx` at absolute tick `at` (FL Playlist "Slicing Clips"): the clip ends at
    /// `at` and a new clip continues from there with the matching slip. Returns the new index.
    pub fn playlist_slice_clip(&mut self, idx: usize, at: u32) -> Option<usize> {
        let c = *self.playlist.clips.get(idx)?;
        let len = c.len_ticks(self.pattern(c.pattern)?.bars());
        let rel = at.checked_sub(c.start_tick()).filter(|r| *r > 0 && *r < len)?;
        let mut right = Clip { length: Some(len - rel), slip: c.slip + rel, ..c };
        right.set_start_tick(at);
        self.playlist.clips[idx].length = Some(rel);
        self.playlist.clips.push(right);
        Some(self.playlist.clips.len() - 1)
    }

    /// Chop clip `idx` into pieces `every` ticks long (FL "Chop (Clips)"). Returns the piece count.
    pub fn playlist_chop_clip(&mut self, idx: usize, every: u32) -> usize {
        let Some(c) = self.playlist.clips.get(idx).copied() else { return 0 };
        let Some(len) = self.pattern(c.pattern).map(|p| c.len_ticks(p.bars())) else { return 0 };
        let every = every.max(1);
        let mut cur = idx;
        let mut pieces = 1;
        let mut at = c.start_tick() + every;
        while at < c.start_tick() + len {
            match self.playlist_slice_clip(cur, at) {
                Some(next) => {
                    cur = next;
                    pieces += 1;
                }
                None => break,
            }
            at += every;
        }
        pieces
    }

    /// Remove playlist clip `idx`. Returns false when there is no such clip.
    pub fn remove_clip(&mut self, idx: usize) -> bool {
        if idx < self.playlist.clips.len() {
            self.playlist.clips.remove(idx);
            true
        } else {
            false
        }
    }

    /// Patterns no playlist clip uses (Picker panel "Select unused").
    pub fn unused_patterns(&self) -> Vec<PatternId> {
        self.patterns.iter().map(|p| p.id).filter(|id| !self.playlist.clips.iter().any(|c| c.pattern == *id)).collect()
    }

    /// Removes the pattern and its clips. Keeps at least one pattern.
    pub fn remove_pattern(&mut self, id: PatternId) {
        if self.patterns.len() <= 1 {
            if let Some(p) = self.patterns.first_mut() {
                p.steps.clear();
                p.notes.clear();
            }
            return;
        }
        self.patterns.retain(|p| p.id != id);
        self.playlist.clips.retain(|c| c.pattern != id);
    }

    /// Bars the playlist arrangement spans (0 if empty).
    pub fn song_bars(&self) -> u32 {
        self.playlist
            .clips
            .iter()
            .filter_map(|c| self.pattern(c.pattern).map(|p| (c.start_tick() + c.len_ticks(p.bars())).div_ceil(TICKS_PER_BAR)))
            .chain(self.playlist.items.iter().map(|i| (crate::items::flicks_to_ticks(i.end_time(), self.bpm).ceil() as u32).div_ceil(TICKS_PER_BAR)))
            .chain(self.playlist.automation.iter().map(|a| (a.start + a.length).div_ceil(TICKS_PER_BAR)))
            .max()
            .unwrap_or(0)
    }

    /// Clamp every value into its legal range and drop dangling references.
    pub fn sanitize(&mut self) {
        self.bpm = clamp_bpm(self.bpm);
        self.swing = if self.swing.is_finite() { self.swing.clamp(0.0, 1.0) } else { 0.0 };
        self.master_volume = if self.master_volume.is_finite() { self.master_volume.clamp(0.0, 1.5) } else { 0.9 };
        for c in &mut self.channels {
            c.sanitize();
        }
        // De-duplicate ids.
        let mut seen = std::collections::HashSet::new();
        self.channels.retain(|c| seen.insert(c.id));
        let mut seen = std::collections::HashSet::new();
        self.patterns.retain(|p| seen.insert(p.id));
        if self.patterns.is_empty() {
            self.patterns.push(Pattern::new(1, "Pattern 1"));
        }
        let ids: std::collections::HashSet<_> = self.channels.iter().map(|c| c.id).collect();
        // Layer children must exist and must not be layers themselves (no nesting, no cycles).
        let layers: std::collections::HashSet<_> = self.channels.iter().filter(|c| c.layer_children().is_some()).map(|c| c.id).collect();
        for c in &mut self.channels {
            if let ChannelKind::Layer { children, .. } = &mut c.kind {
                children.retain(|x| ids.contains(x) && !layers.contains(x));
                let mut seen = std::collections::HashSet::new();
                children.retain(|x| seen.insert(*x));
            }
        }
        for p in &mut self.patterns {
            p.sanitize();
            p.steps.retain(|k, _| ids.contains(k));
            p.notes.retain(|n| ids.contains(&n.channel));
            p.ctrl.retain(|c| ids.contains(&c.channel) && c.value.is_finite());
            for c in &mut p.ctrl {
                c.value = c.value.clamp(0.0, 1.0);
            }
            p.ctrl.sort_by_key(|c| c.tick);
        }
        self.playlist.audio_clips.retain(|a| ids.contains(&a.channel));
        self.playlist.automation.retain(|a| a.target.channel().is_none_or(|c| ids.contains(&c)) && !a.points.is_empty());
        for a in &mut self.playlist.automation {
            a.length = a.length.clamp(1, 1000 * TICKS_PER_BAR);
            for p in &mut a.points {
                p.value = if p.value.is_finite() { p.value.clamp(0.0, 1.0) } else { 0.5 };
                p.tick = p.tick.min(a.length);
            }
            a.points.sort_by_key(|p| p.tick);
        }
        for a in &mut self.playlist.audio_clips {
            a.length = a.length.clamp(1, 1000 * TICKS_PER_BAR);
            a.start = a.start.min(10_000 * TICKS_PER_BAR);
        }
        let pids: std::collections::HashSet<_> = self.patterns.iter().map(|p| p.id).collect();
        self.playlist.clips.retain(|c| pids.contains(&c.pattern));
        for c in &mut self.playlist.clips {
            c.repeat = c.repeat.clamp(1, 1000);
            c.length = c.length.filter(|l| *l > 0).map(|l| l.min(1000 * TICKS_PER_BAR));
            let t = c.start_tick();
            c.set_start_tick(t);
            c.start_bar = c.start_bar.min(10_000);
        }
        self.playlist.tracks = self.playlist.tracks.clamp(1, 64);
        if let Some(r) = self.playlist.loop_region {
            if r.end_bar <= r.start_bar {
                self.playlist.loop_region = None;
            }
        }
        if !crate::render::EXPORT_RATES.contains(&self.sample_rate) {
            self.sample_rate = default_project_rate();
        }
        self.sanitize_items();
        for fx in self.playlist.fx.values_mut() {
            fx.sanitize();
        }
        self.playlist.fx.retain(|t, fx| *t < 64 && !fx.is_default());
        for m in self.playlist.mix.values_mut() {
            m.sanitize();
        }
        self.playlist.mix.retain(|t, m| *t < 64 && !m.is_default());
        self.master_fx.sanitize();
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serialises")
    }

    pub fn from_json(s: &str) -> Result<Project, ProjectError> {
        let mut p: Project = serde_json::from_str(s).map_err(|e| ProjectError::Parse(e.to_string()))?;
        p.sanitize();
        // Poly-synth patches: inline patches play as saved; preset references resolve against the
        // factory bank here (the app re-resolves with the user's presets after loading).
        crate::polysynth::presets::resolve_project(&mut p, &[]);
        Ok(p)
    }

    pub fn save(&self, path: &Path) -> Result<(), ProjectError> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, self.to_json()).map_err(|e| ProjectError::Io(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| ProjectError::Io(e.to_string()))
    }

    /// Parse a project file. Sample availability is resolved separately by
    /// [`crate::library::SampleLibrary::resolve_project`].
    pub fn load(path: &Path) -> Result<Project, ProjectError> {
        let s = std::fs::read_to_string(path).map_err(|e| ProjectError::Io(e.to_string()))?;
        Project::from_json(&s)
    }
}

/// Edits closer together than this (with the same label) form one undo step.
pub const HISTORY_COALESCE_MS: u64 = 500;

/// Undo / redo history of snapshots (FL "Edit Menu" › Undo; Browser › History).
/// `push` records the state *before* an edit.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: Vec<(String, T)>,
    redo: Vec<(String, T)>,
    cap: usize,
    last: Option<(String, u64)>,
}

impl<T> History<T> {
    pub fn new(cap: usize) -> Self {
        History { undo: Vec::new(), redo: Vec::new(), cap: cap.max(1), last: None }
    }

    /// Record `before` (the state prior to an edit labelled `label`, at time `now_ms`).
    /// Same-label edits within [`HISTORY_COALESCE_MS`] of the previous one are merged.
    pub fn push(&mut self, label: &str, before: T, now_ms: u64) {
        let coalesce = matches!(&self.last, Some((l, t)) if l == label && now_ms.saturating_sub(*t) < HISTORY_COALESCE_MS) && !self.undo.is_empty();
        self.last = Some((label.to_string(), now_ms));
        self.redo.clear();
        if coalesce {
            return;
        }
        self.undo.push((label.to_string(), before));
        if self.undo.len() > self.cap {
            self.undo.remove(0);
        }
    }

    /// Step back: returns the previous state; `current` becomes redoable.
    pub fn undo(&mut self, current: T) -> Option<T> {
        let (label, prev) = self.undo.pop()?;
        self.redo.push((label, current));
        self.last = None;
        Some(prev)
    }

    /// Step forward again after an undo.
    pub fn redo(&mut self, current: T) -> Option<T> {
        let (label, next) = self.redo.pop()?;
        self.undo.push((label, current));
        self.last = None;
        Some(next)
    }

    /// Undo `steps` history points at once (jump to an entry in the history list).
    pub fn jump_back(&mut self, steps: usize, current: T) -> Option<T> {
        let steps = steps.min(self.undo.len());
        if steps == 0 {
            return None;
        }
        let mut state = current;
        for _ in 0..steps {
            state = self.undo(state).expect("checked length");
        }
        Some(state)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Labels of the undo points, oldest first.
    pub fn labels(&self) -> Vec<&str> {
        self.undo.iter().map(|(l, _)| l.as_str()).collect()
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last = None;
    }
}

pub fn unique_name(base: &str, exists: impl Fn(&str) -> bool) -> String {
    let base = if base.trim().is_empty() { "Untitled" } else { base.trim() };
    if !exists(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base} {i}")).find(|n| !exists(n)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip() {
        let mut p = Project::starter();
        p.channels[0].missing = true;
        let s = p.to_json();
        let q = Project::from_json(&s).unwrap();
        assert!(!q.channels[0].missing, "missing flag is not persisted");
        let mut p2 = p.clone();
        p2.channels[0].missing = false;
        assert_eq!(p2, q);
    }

    #[test]
    fn preset_aliases() {
        assert_eq!(SynthPreset::from_id("pluck"), Some(SynthPreset::Keys));
        assert_eq!(SynthPreset::from_id("Strings"), Some(SynthPreset::Pad));
        assert_eq!(SynthPreset::from_id("closed_hat"), Some(SynthPreset::ClosedHat));
        assert_eq!(SynthPreset::from_id("theremin"), None);
    }

    #[test]
    fn sanitize_fixes_garbage() {
        let json = r#"{"bpm": 5000, "swing": 7, "channels":[
            {"id":1,"name":"a","kind":{"type":"synth","preset":"kick"},"volume":99,"pan":-5,"polyphony":0}],
            "patterns":[{"id":1,"name":"P","steps_per_bar":7,"length_steps":100000,
              "notes":[{"channel":1,"pitch":127,"start":0,"length":0,"velocity":1},
                       {"channel":9,"pitch":60,"start":0,"length":24,"velocity":1}]}],
            "playlist":{"clips":[{"pattern":42,"track":0,"start_bar":0}]}}"#;
        let p = Project::from_json(json).unwrap();
        assert_eq!(p.bpm, 999.0);
        assert_eq!(p.swing, 1.0);
        assert_eq!(p.channels[0].volume, MAX_CHANNEL_VOLUME);
        assert_eq!(p.channels[0].polyphony, 1);
        assert_eq!(p.patterns[0].steps_per_bar, 16);
        assert_eq!(p.patterns[0].length_steps, MAX_PATTERN_STEPS);
        assert!(p.patterns[0].notes.is_empty(), "zero-length and dangling notes dropped");
        assert!(p.playlist.clips.is_empty());
    }

    #[test]
    fn pattern_lengths_and_resolution_change() {
        let mut p = Pattern::new(1, "x");
        assert_eq!(p.bars(), 1);
        p.set_step(1, 4, Step { on: true, velocity: 1.0, ..Step::default() });
        p.set_step(1, 5, Step { on: true, velocity: 1.0, ..Step::default() });
        p.set_steps_per_bar(8);
        assert_eq!(p.length_steps, 8);
        assert!(p.step(1, 2).on, "step 4 @16 → step 2 @8");
        assert_eq!(p.steps[&1].iter().filter(|s| s.on).count(), 1, "off-grid step dropped");
        p.notes.push(Note { channel: 1, pitch: 60, start: 380, length: 100, velocity: 1.0, ..Note::default() });
        assert_eq!(p.bars(), 2);
    }

    #[test]
    fn clone_and_song_bars() {
        let mut p = Project::starter();
        assert_eq!(p.song_bars(), 4);
        let c = p.clone_pattern(1).unwrap();
        assert_ne!(c, 1);
        assert_eq!(p.pattern(c).unwrap().name, "Pattern 1 copy");
        p.playlist.clips.push(Clip { pattern: c, track: 1, start_bar: 10, offset: 0, repeat: 2, ..Clip::default() });
        assert_eq!(p.song_bars(), 12);
        p.remove_pattern(c);
        assert_eq!(p.song_bars(), 4);
    }

    /// gap-12: auto length fits the pattern to its content in whole bars.
    #[test]
    fn auto_length_fits_content() {
        let mut p = Pattern::new(1, "x");
        p.set_length_steps(64);
        p.auto_length();
        assert_eq!(p.length_steps, 16, "empty pattern → one bar");
        p.set_length_steps(64);
        p.set_step(1, 20, Step { on: true, velocity: 1.0, ..Step::default() });
        p.auto_length();
        assert_eq!(p.length_steps, 32, "step 21 → two bars");
        assert!(p.step(1, 20).on, "content kept");
        p.notes.push(Note { channel: 1, pitch: 60, start: 1000, length: 100, velocity: 1.0, ..Note::default() });
        p.auto_length();
        assert_eq!(p.length_steps, 48, "note ending at tick 1100 → three bars");
        p.set_steps_per_bar(8);
        p.notes.clear();
        p.auto_length();
        assert_eq!(p.length_steps, 16, "8-step resolution: step content in bar 2 → 2 bars");
    }

    /// gap-17: dropping/assigning a browser sample onto the rack.
    #[test]
    fn assign_sample_to_channel_or_new() {
        let mut p = Project::starter();
        let kick = p.channels[0].id;
        // Drop onto an existing (synth) channel → it becomes a sampler, keeps its name.
        assert_eq!(p.assign_sample(Some(kick), "/s/909 kick.wav", "909 kick"), kick);
        assert_eq!(p.channel(kick).unwrap().sample_path(), Some("/s/909 kick.wav"));
        assert_eq!(p.channel(kick).unwrap().name, "Kick");
        // An empty "Sampler…" channel takes the file's name; the missing flag is cleared.
        let e = p.add_channel(|id| Channel::sampler(id, "Sampler 2", ""));
        p.channel_mut(e).unwrap().missing = true;
        p.assign_sample(Some(e), "/s/snare.wav", "snare");
        let c = p.channel(e).unwrap();
        assert_eq!((c.name.as_str(), c.missing), ("snare", false));
        // Drop on empty rack space (no target) or onto a deleted channel → new channel, unique name.
        let n = p.channels.len();
        let a = p.assign_sample(None, "/s/snare.wav", "snare");
        let b = p.assign_sample(Some(9999), "/s/snare.wav", "snare");
        assert_eq!(p.channels.len(), n + 2);
        assert_eq!(p.channel(a).unwrap().name, "snare 2");
        assert_eq!(p.channel(b).unwrap().name, "snare 3");
        assert_eq!(p.channel(b).unwrap().sample_path(), Some("/s/snare.wav"));
    }

    /// gap-48: clip start in ticks; offsets are normalised into whole bars; old files load.
    #[test]
    fn clip_start_tick_and_normalisation() {
        let mut c = Clip { pattern: 1, track: 0, start_bar: 0, offset: 0, repeat: 1, ..Clip::default() };
        c.set_start_tick(384 * 3 + 24);
        assert_eq!((c.start_bar, c.offset, c.start_tick()), (3, 24, 1176));
        let j = r#"{"bpm":120,"patterns":[{"id":1,"name":"P"}],
            "playlist":{"clips":[{"pattern":1,"track":0,"start_bar":2},{"pattern":1,"track":0,"start_bar":0,"offset":500}]}}"#;
        let p = Project::from_json(j).unwrap();
        assert_eq!(p.playlist.clips[0].offset, 0, "old files: no offset");
        assert_eq!((p.playlist.clips[1].start_bar, p.playlist.clips[1].offset), (1, 116), "offset ≥ 1 bar is folded into start_bar");
    }

    /// gap-2: old step JSON loads with neutral graph values; garbage is clamped.
    #[test]
    fn step_graph_params_defaults_and_sanitize() {
        let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"synth","preset":"kick"}}],
            "patterns":[{"id":1,"name":"P","steps":{"1":[{"on":true,"velocity":1.0},
              {"on":true,"velocity":1,"pan":-9,"release":7,"fine_pitch":500,"shift":-2,"rep":99}]}}]}"#;
        let p = Project::from_json(j).unwrap();
        assert_eq!(p.patterns[0].step(1, 0), Step { on: true, velocity: 1.0, ..Step::default() });
        let s = p.patterns[0].step(1, 1);
        assert_eq!((s.pan, s.release, s.fine_pitch, s.shift, s.rep), (-1.0, 1.0, 100.0, 0.0, MAX_STEP_REP));
        let d = Step::default();
        assert_eq!((d.pan, d.release, d.fine_pitch, d.shift, d.rep), (0.0, 0.5, 0.0, 0.0, 1));
    }

    /// gap-2: the graph-editor lane maps a 0..1 bar height onto each step parameter.
    #[test]
    fn graph_param_normalised_mapping() {
        let mut st = Step::default();
        for (param, norm, check) in [
            (GraphParam::Velocity, 0.25, 0.25),
            (GraphParam::Pan, 0.0, -1.0),
            (GraphParam::Pan, 0.5, 0.0),
            (GraphParam::Release, 1.0, 1.0),
            (GraphParam::FinePitch, 0.0, -100.0),
            (GraphParam::FinePitch, 0.75, 50.0),
            (GraphParam::Shift, 0.5, 0.5),
        ] {
            st.set_graph(param, norm);
            let raw = match param {
                GraphParam::Velocity => st.velocity,
                GraphParam::Pan => st.pan,
                GraphParam::Release => st.release,
                GraphParam::FinePitch => st.fine_pitch,
                GraphParam::Shift => st.shift,
                GraphParam::Rep => st.rep as f32,
            };
            assert!((raw - check).abs() < 1e-6, "{param:?} {norm} → {raw}");
            assert!((st.graph(param) - norm).abs() < 1e-6, "{param:?} round trip");
        }
        // Rep is discrete 1..=MAX_STEP_REP.
        for (norm, rep) in [(0.0, 1), (0.4, 2), (0.7, 3), (1.0, MAX_STEP_REP), (7.0, MAX_STEP_REP)] {
            st.set_graph(GraphParam::Rep, norm);
            assert_eq!(st.rep, rep, "rep at {norm}");
        }
        assert_eq!(GraphParam::Pan.label(), "Pan");
        assert!(GraphParam::Pan.bipolar() && GraphParam::FinePitch.bipolar() && !GraphParam::Velocity.bipolar());
    }

    /// gap-30: notes without pan/release load neutral; values are clamped.
    #[test]
    fn note_properties_defaults_and_sanitize() {
        let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"synth","preset":"bass"}}],
            "patterns":[{"id":1,"name":"P","notes":[{"channel":1,"pitch":40,"start":0,"length":24,"velocity":1},
              {"channel":1,"pitch":40,"start":0,"length":24,"velocity":1,"pan":-5,"release":3}]}]}"#;
        let p = Project::from_json(j).unwrap();
        let (a, b) = (p.patterns[0].notes[0], p.patterns[0].notes[1]);
        assert_eq!((a.pan, a.release), (0.0, NEUTRAL_RELEASE));
        assert_eq!((b.pan, b.release), (-1.0, 1.0));
        // Neutral values are not written, so old files round-trip unchanged.
        assert!(!p.to_json().contains("\"release\": 0.5"));
    }

    /// gap-13: "Fill each N steps" (FL Channel Rack › channel menu).
    #[test]
    fn fill_each_n_steps() {
        let mut p = Pattern::new(1, "x");
        p.set_length_steps(16);
        p.set_step(7, 3, Step { on: true, velocity: 0.4, ..Step::default() });
        p.fill_each(7, 4);
        let on: Vec<u32> = (0..16).filter(|&i| p.step(7, i).on).collect();
        assert_eq!(on, vec![0, 4, 8, 12], "every 4th step on, others cleared");
        p.fill_each(7, 2);
        assert_eq!((0..16).filter(|&i| p.step(7, i).on).count(), 8);
        p.set_step(7, 8, Step { on: true, velocity: 0.3, pan: 0.5, ..Step::default() });
        p.fill_each(7, 8);
        assert_eq!(p.step(7, 8).velocity, 0.3, "existing step values are kept");
        p.set_length_steps(12);
        p.fill_each(7, 8);
        assert_eq!((0..12).filter(|&i| p.step(7, i).on).collect::<Vec<_>>(), vec![0, 8], "respects odd lengths");
    }

    /// gap-34: ghost notes are the other channels' notes in the same pattern.
    #[test]
    fn ghost_notes_are_other_channels() {
        let mut p = Pattern::new(1, "x");
        p.notes.push(Note { channel: 1, pitch: 60, ..Note::default() });
        p.notes.push(Note { channel: 2, pitch: 64, ..Note::default() });
        p.notes.push(Note { channel: 3, pitch: 67, ..Note::default() });
        let g: Vec<(ChannelId, u8)> = p.ghost_notes(1).map(|n| (n.channel, n.pitch)).collect();
        assert_eq!(g, vec![(2, 64), (3, 67)]);
        assert_eq!(p.ghost_notes(9).count(), 3);
    }

    /// gap-36: quantize notes of one channel to a grid (FL Piano roll › Tools › Quantize).
    #[test]
    fn quantize_notes() {
        let mk = || {
            let mut p = Pattern::new(1, "x");
            p.notes.push(Note { channel: 1, start: 30, length: 20, ..Note::default() });
            p.notes.push(Note { channel: 1, start: 50, length: 40, ..Note::default() });
            p.notes.push(Note { channel: 2, start: 31, length: 5, ..Note::default() });
            p
        };
        // Quick quantize: starts and lengths to the grid (1/16 = 24 ticks).
        let mut p = mk();
        p.quantize(1, 24, 1.0, false);
        let got: Vec<(u32, u32)> = p.notes.iter().map(|n| (n.start, n.length)).collect();
        assert_eq!(got, vec![(24, 24), (48, 48), (31, 5)], "nearest grid line; other channels untouched");
        // Start times only.
        let mut p = mk();
        p.quantize(1, 24, 1.0, true);
        assert_eq!((p.notes[0].start, p.notes[0].length), (24, 20));
        // Strength 50 %: half-way towards the grid.
        let mut p = mk();
        p.quantize(1, 24, 0.5, true);
        assert_eq!(p.notes[0].start, 27);
        assert_eq!(p.notes[1].start, 49);
        // Grid 0 is a no-op.
        let mut p = mk();
        p.quantize(1, 0, 1.0, false);
        assert_eq!(p.notes, mk().notes);
    }

    /// gap-61: undo / redo / history jump (FL Edit menu › Undo; Browser › History).
    #[test]
    fn history_undo_redo_jump_and_coalesce() {
        let mut h: History<u32> = History::new(3);
        assert!(!h.can_undo() && h.undo(0).is_none());
        // Edits: 0 → 1 → 2 → 3 (each push records the state *before* the edit).
        h.push("a", 0, 0);
        h.push("b", 1, 1_000);
        h.push("c", 2, 2_000);
        assert_eq!(h.labels(), vec!["a", "b", "c"]);
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), Some(1));
        assert!(h.can_redo());
        assert_eq!(h.redo(1), Some(2));
        // A new edit clears the redo stack.
        h.push("d", 2, 3_000);
        assert!(!h.can_redo());
        assert_eq!(h.labels(), vec!["a", "b", "d"]);
        // Jump back two history points at once (current state 5).
        assert_eq!(h.jump_back(2, 5), Some(1));
        assert_eq!(h.labels(), vec!["a"]);
        assert_eq!(h.redo(1), Some(2));
        assert_eq!(h.redo(2), Some(5), "redo returns to where the jump started");
        // Capacity: the oldest entries are dropped.
        let mut c: History<u32> = History::new(3);
        for (i, l) in ["a", "b", "c", "d"].iter().enumerate() {
            c.push(l, i as u32, i as u64 * 1_000);
        }
        assert_eq!(c.labels(), vec!["b", "c", "d"]);
        // Rapid edits with the same label coalesce (slider drags): one undo step.
        let mut h: History<u32> = History::new(10);
        h.push("vol", 10, 0);
        h.push("vol", 11, 100);
        h.push("vol", 12, 300);
        h.push("vol", 13, 2_000); // later than the window → new step
        assert_eq!(h.labels().len(), 2);
        assert_eq!(h.undo(14), Some(13));
        assert_eq!(h.undo(13), Some(10), "the coalesced step goes back to before the drag");
        h.clear();
        assert!(!h.can_undo() && !h.can_redo());
    }

    /// gap-35: multi-select (lasso), copy/paste, duplicate, group move and delete.
    #[test]
    fn note_selection_clipboard_duplicate() {
        let mut p = Pattern::new(1, "x");
        let n = |start, pitch| Note { channel: 1, pitch, start, length: 24, ..Note::default() };
        p.notes = vec![n(0, 60), n(24, 64), n(96, 67), Note { channel: 2, ..n(0, 60) }];
        // Lasso: ticks 0..50, pitches 60..=64 on channel 1.
        let sel = p.notes_in_rect(1, 0, 50, 60, 64);
        assert_eq!(sel, vec![0, 1]);
        // Copy is relative to the earliest start; paste at tick 192.
        let clip = p.copy_notes(&sel);
        assert_eq!(clip.iter().map(|n| n.start).collect::<Vec<_>>(), vec![0, 24]);
        let pasted = p.paste_notes(&clip, 192, 1);
        assert_eq!(pasted, vec![4, 5]);
        assert_eq!((p.notes[4].start, p.notes[5].start, p.notes[5].pitch), (192, 216, 64));
        // Duplicate (Ctrl+B) places a copy right after the selection, span rounded up to the grid.
        let dup = p.duplicate_notes(&[0, 1], 24);
        assert_eq!(dup.iter().map(|&i| p.notes[i].start).collect::<Vec<_>>(), vec![48, 72]);
        // Group move: +24 ticks, +2 semitones, clamped at 0 / pitch range.
        p.move_notes(&[0, 1], 24, 2);
        assert_eq!((p.notes[0].start, p.notes[0].pitch, p.notes[1].start), (24, 62, 48));
        p.move_notes(&[0], -1000, 200);
        assert_eq!((p.notes[0].start, p.notes[0].pitch), (0, PITCH_MAX));
        // Delete several at once (indices in any order).
        let before = p.notes.len();
        p.delete_notes(&[5, 0]);
        assert_eq!(p.notes.len(), before - 2);
        assert!(p.copy_notes(&[]).is_empty() && p.paste_notes(&[], 0, 1).is_empty());
    }

    /// gap-51: "Create automation clip" starts flat at the parameter's current value.
    #[test]
    fn create_automation_clip_at_current_value() {
        let mut p = Project::starter();
        let kick = p.channels[0].id;
        p.channel_mut(kick).unwrap().volume = 1.0;
        let i = p.add_automation_clip(AutoTarget::Volume(kick), 3, 384, 768);
        let a = &p.playlist.automation[i];
        assert_eq!((a.track, a.start, a.length), (3, 384, 768));
        assert_eq!(a.points, vec![AutoPoint { tick: 0, value: 0.5 }, AutoPoint { tick: 768, value: 0.5 }]);
        assert_eq!(a.value_at(400.0), 0.5);
        assert!(p.playlist.tracks >= 4, "track count grows to fit");
        assert_eq!(AutoTarget::MasterVolume.current(&p), 0.8 / 1.5);
    }

    /// gap-14: channel display filter groups (FL Channel Rack › Channel Filter Groups).
    #[test]
    fn channel_filter_groups() {
        let mut p = Project::starter(); // Kick, Clap, Closed Hat, Bass, Keys
        let ids: Vec<ChannelId> = p.channels.iter().map(|c| c.id).collect();
        for (i, g) in [(0, "Drums"), (1, "Drums"), (2, "Drums"), (3, "Synths")] {
            p.channel_mut(ids[i]).unwrap().group = g.into();
        }
        assert_eq!(p.channel_groups(), vec!["Drums".to_string(), "Synths".to_string()]);
        let names = |f: GroupFilter| p.filtered_channels(&f).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(GroupFilter::All).len(), 5);
        assert_eq!(names(GroupFilter::Group("Drums".into())), vec!["Kick", "Clap", "Closed Hat"]);
        assert_eq!(names(GroupFilter::Unsorted), vec!["Keys"]);
        // Saved with the project; empty group not written.
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(q.channels[0].group, "Drums");
        assert!(!Project::starter().to_json().contains("\"group\""));
    }

    /// gap-38: stamp a chord into the pattern.
    #[test]
    fn stamp_chord() {
        let mut p = Pattern::new(1, "x");
        let idx = p.stamp(4, 60, 96, 48, crate::time::Chord::Minor, 0.7);
        assert_eq!(idx, vec![0, 1, 2]);
        let got: Vec<(u8, u32, u32)> = p.notes.iter().map(|n| (n.pitch, n.start, n.length)).collect();
        assert_eq!(got, vec![(60, 96, 48), (63, 96, 48), (67, 96, 48)]);
        assert!(p.notes.iter().all(|n| n.channel == 4 && n.velocity == 0.7));
        // Notes above the top of the range are dropped, not clamped onto one key.
        let mut p = Pattern::new(1, "x");
        assert_eq!(p.stamp(1, 117, 0, 24, crate::time::Chord::Major, 1.0).len(), 1);
    }

    /// gap-41: note colour groups (FL Piano roll › Color Groups): 16 colours, select by colour.
    #[test]
    fn note_color_groups() {
        let mut p = Pattern::new(1, "x");
        p.notes = vec![Note { channel: 1, ..Note::default() }, Note { channel: 1, color: 3, ..Note::default() }, Note { channel: 2, color: 3, ..Note::default() }];
        assert_eq!(p.notes_with_color(1, 3), vec![1]);
        p.set_color(&[0], 99);
        assert_eq!(p.notes[0].color, MAX_NOTE_COLOR, "clamped to 0–15");
        let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"synth","preset":"keys"}}],"patterns":[{"id":1,"name":"P","notes":[{"channel":1,"pitch":60,"start":0,"length":24,"velocity":1,"color":40}]}]}"#;
        let q = Project::from_json(j).unwrap();
        assert_eq!(q.patterns[0].notes[0].color, MAX_NOTE_COLOR);
        assert!(!Project::starter().to_json().contains("\"color\""), "colour 0 not written");
    }

    /// gap-42: piano roll time markers (FL Piano roll menu › Time Markers).
    #[test]
    fn pattern_time_markers() {
        let mut p = Pattern::new(1, "x");
        p.set_length_steps(48); // 3 bars
        add_marker(&mut p.markers, 200, "Fill");
        add_marker(&mut p.markers, 10, "Intro");
        assert_eq!(p.markers.iter().map(|m| (m.tick, m.name.as_str())).collect::<Vec<_>>(), vec![(10, "Intro"), (200, "Fill")], "kept sorted");
        // "Add one every": a marker per bar across the pattern.
        let len = p.length_ticks();
        add_markers_every(&mut p.markers, 384, len, "Bar");
        assert_eq!(p.markers.iter().filter(|m| m.name.starts_with("Bar")).map(|m| m.tick).collect::<Vec<_>>(), vec![0, 384, 768]);
        assert_eq!(p.markers.iter().find(|m| m.tick == 768).unwrap().name, "Bar 3");
        // Delete the marker nearest a click (within a tolerance).
        assert!(remove_marker_near(&mut p.markers, 205, 12));
        assert!(!remove_marker_near(&mut p.markers, 600, 12));
        assert!(p.markers.iter().all(|m| m.name != "Fill"));
        let mut proj = Project::empty();
        proj.patterns[0] = p.clone();
        assert_eq!(Project::from_json(&proj.to_json()).unwrap().patterns[0].markers, p.markers);
    }

    /// gap-52: playlist time markers, loop between markers, jump targets.
    #[test]
    fn playlist_markers_and_loop() {
        let mut p = Project::starter();
        add_marker(&mut p.playlist.markers, 384 * 8, "Chorus");
        add_marker(&mut p.playlist.markers, 384 * 4, "Verse");
        add_marker(&mut p.playlist.markers, 384 * 12 + 96, "Outro");
        assert_eq!(p.playlist.markers[0].name, "Verse");
        // "Song loop" from a marker: until the next marker (whole bars).
        assert!(p.playlist.loop_from_marker(0));
        assert_eq!(p.playlist.loop_region, Some(LoopRegion { start_bar: 4, end_bar: 8 }));
        // The last marker loops to the end of the song (at least one bar).
        assert!(p.playlist.loop_from_marker(2));
        assert_eq!(p.playlist.loop_region, Some(LoopRegion { start_bar: 12, end_bar: 13 }));
        assert!(!p.playlist.loop_from_marker(9));
        // Jump targets: next / previous marker from a playhead position.
        assert_eq!(p.playlist.marker_after(384 * 5).map(|m| m.name.as_str()), Some("Chorus"));
        assert_eq!(p.playlist.marker_before(384 * 5).map(|m| m.name.as_str()), Some("Verse"));
        assert_eq!(Project::from_json(&p.to_json()).unwrap().playlist.markers, p.playlist.markers);
    }

    /// gap-53: Picker panel helpers — unused patterns and pattern colours.
    #[test]
    fn picker_unused_patterns_and_colors() {
        let mut p = Project::starter(); // Pattern 1 is used by a clip
        let a = p.add_pattern();
        let b = p.add_pattern();
        p.playlist.clips.push(Clip { pattern: b, start_bar: 8, ..Clip::default() });
        assert_eq!(p.unused_patterns(), vec![a]);
        p.pattern_mut(b).unwrap().color = Some(200);
        assert_eq!(p.pattern(b).unwrap().clip_hue(), 200);
        assert_eq!(p.pattern(1).unwrap().clip_hue(), (1u32.wrapping_mul(67) + 30) % 360, "default hue from the id");
        assert_eq!(Project::from_json(&p.to_json()).unwrap().pattern(b).unwrap().color, Some(200));
    }

    /// B6 (debt D5): removing a playlist clip — used by right-click, Shift-click and the Delete button.
    #[test]
    fn remove_clip_by_index() {
        let mut p = Project::starter();
        p.playlist.clips.push(Clip { pattern: 1, start_bar: 8, ..Clip::default() });
        assert!(p.remove_clip(0));
        assert_eq!(p.playlist.clips.len(), 1);
        assert_eq!(p.playlist.clips[0].start_bar, 8);
        assert!(!p.remove_clip(5), "out of range is a no-op");
    }

    /// gap-37: piano roll Tools — Chop, Strum, Arpeggiate (destructive edits on the selection).
    #[test]
    fn chop_strum_arpeggiate_tools() {
        let n = |pitch, start, length| Note { channel: 1, pitch, start, length, velocity: 0.8, ..Note::default() };
        // Chop a 1/4 note into 1/16s.
        let mut p = Pattern::new(1, "x");
        p.notes = vec![n(60, 0, 96)];
        let new = p.chop_notes(&[0], 24);
        assert_eq!(new.len(), 4);
        assert_eq!(p.notes.iter().map(|x| (x.start, x.length)).collect::<Vec<_>>(), vec![(0, 24), (24, 24), (48, 24), (72, 24)]);
        // Strum a C-E-G chord upward by 6 ticks per note (lengths shortened to keep the end).
        let mut p = Pattern::new(1, "x");
        p.notes = vec![n(67, 0, 96), n(60, 0, 96), n(64, 0, 96)];
        p.strum_notes(&[0, 1, 2], 6, true);
        let mut got: Vec<(u8, u32, u32)> = p.notes.iter().map(|x| (x.pitch, x.start, x.length)).collect();
        got.sort();
        assert_eq!(got, vec![(60, 0, 96), (64, 6, 90), (67, 12, 84)]);
        let mut p2 = Pattern::new(1, "x");
        p2.notes = vec![n(60, 0, 96), n(64, 0, 96), n(67, 0, 96)];
        p2.strum_notes(&[0, 1, 2], 6, false);
        assert_eq!(p2.notes.iter().find(|x| x.pitch == 67).unwrap().start, 0, "downward strum starts at the top");
        // Arpeggiate a chord into 1/16 steps across its length, upward.
        let mut p = Pattern::new(1, "x");
        p.notes = vec![n(60, 0, 96), n(64, 0, 96), n(67, 0, 96), n(72, 192, 24)];
        let new = p.arpeggiate_notes(&[0, 1, 2], 24, true);
        assert_eq!(new.len(), 4);
        let mut got: Vec<(u32, u8, u32)> = p.notes.iter().map(|x| (x.start, x.pitch, x.length)).collect();
        got.sort();
        assert_eq!(got, vec![(0, 60, 24), (24, 64, 24), (48, 67, 24), (72, 60, 24), (192, 72, 24)], "unselected notes untouched");
    }

    /// gap-75: recording automation from control moves (FL Mouse & Controller Recording).
    #[test]
    fn record_automation_into_clips() {
        let mut p = Project::starter(); // 4-bar song
        let kick = p.channels[0].id;
        // First move creates a clip for the target, spanning from the bar to the song end.
        p.record_automation(AutoTarget::Volume(kick), 400, 0.25);
        assert_eq!(p.playlist.automation.len(), 1);
        let a = &p.playlist.automation[0];
        assert_eq!((a.start, a.length), (384, 3 * 384), "starts at the bar, runs to the song end");
        assert_eq!(a.points, vec![AutoPoint { tick: 16, value: 0.25 }]);
        // Later moves add points; moves within 6 ticks overwrite instead of piling up.
        p.record_automation(AutoTarget::Volume(kick), 500, 0.5);
        p.record_automation(AutoTarget::Volume(kick), 503, 0.6);
        p.record_automation(AutoTarget::Volume(kick), 450, 0.4);
        let pts: Vec<(u32, f32)> = p.playlist.automation[0].points.iter().map(|q| (q.tick, q.value)).collect();
        assert_eq!(pts, vec![(16, 0.25), (66, 0.4), (119, 0.6)], "sorted; the move at 503 replaced the point at 500");
        // A different target gets its own clip; past the clip end the clip grows.
        p.record_automation(AutoTarget::MasterVolume, 0, 1.0);
        assert_eq!(p.playlist.automation.len(), 2);
        p.record_automation(AutoTarget::Volume(kick), 384 * 6, 0.9);
        assert_eq!(p.playlist.automation[0].length, 384 * 5 + 1, "extended to cover the new point");
        assert!(p.playlist.automation[0].track >= 1, "recorded clips go on their own track");
    }

    #[test]
    fn unique_names() {
        let n = unique_name("A", |n| n == "A" || n == "A 2");
        assert_eq!(n, "A 3");
    }
}
