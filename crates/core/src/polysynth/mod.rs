//! Poly-synth: a programmable subtractive synthesizer (the Minimoog signal model) as its own
//! channel kind. Per voice:
//!
//! ```text
//! OSC1 + OSC2 + OSC3 + NOISE → mixer → VCF (12 dB/oct LP/HP, the FX filter core) → VCA → channel
//!                                      ↑ filter ENV, key track, LFO      ↑ amp ENV, velocity, LFO
//! ```
//!
//! The legacy procedural bank (`synth.rs`, `ChannelKind::Synth`) is a separate, untouched code
//! path. This module holds the patch model, the parameter registry the editor renders from, and
//! the preset bank; `dsp` holds the realtime voice.

pub mod dsp;
pub mod kick;
pub mod presets;
pub mod string;

use serde::{Deserialize, Serialize};

use crate::envelope::Adsr;
use crate::fx::{ParamKind, ParamSpec};

/// Most voices one poly-synth channel can sound at once.
pub const MAX_POLYPHONY: u8 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    /// Oscillator slots only: a Karplus–Strong plucked string tuned to the note
    /// ([`string`], parameters in [`SynthPatch::pluck`]). Not an LFO shape.
    Pluck,
    /// Oscillator slots only: a bass drum — pitch-swept sine with click and drive ([`kick`],
    /// parameters in [`SynthPatch::kick`]). Not an LFO shape.
    Kick,
}

impl Wave {
    /// Oscillator waves (editor order = index).
    pub const OSC: [Wave; 6] = [Wave::Sine, Wave::Triangle, Wave::Saw, Wave::Square, Wave::Pluck, Wave::Kick];
    pub const OSC_LABELS: &'static [&'static str] = &["Sine", "Triangle", "Saw", "Square", "Pluck", "Kick"];
    /// LFO shapes.
    pub const LFO: [Wave; 4] = [Wave::Sine, Wave::Triangle, Wave::Saw, Wave::Square];
    pub const LFO_LABELS: &'static [&'static str] = &["Sine", "Triangle", "Saw", "Square"];
    fn osc_from_index(i: f32) -> Wave {
        Wave::OSC[(i.round().clamp(0.0, 5.0)) as usize]
    }
    fn lfo_from_index(i: f32) -> Wave {
        Wave::LFO[(i.round().clamp(0.0, 3.0)) as usize]
    }
}

/// A `Pluck` slot's string (see [`string`] for the exact definitions).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluckSpec {
    /// Time for the fundamental to fall 60 dB, 0.03..=8 s.
    pub decay_s: f32,
    /// Loop low-pass corner, 500..=16 000 Hz (higher partials die faster when lower).
    pub brightness_hz: f32,
    /// Burst low-pass corner, 1000..=16 000 Hz (soft → hard pick).
    pub hardness_hz: f32,
    /// Pick position as a fraction of the string, 0..=0.5 (0 = off: no comb).
    pub position: f32,
}

impl Default for PluckSpec {
    fn default() -> Self {
        PluckSpec { decay_s: 3.0, brightness_hz: 6000.0, hardness_hz: 8000.0, position: 0.12 }
    }
}

impl PluckSpec {
    pub fn params(&self) -> string::StringParams {
        string::StringParams { decay_s: self.decay_s, brightness_hz: self.brightness_hz, hardness_hz: self.hardness_hz, position: self.position }
    }
}

fn pluck_is_default(p: &[PluckSpec; 3]) -> bool {
    p.iter().all(|s| *s == PluckSpec::default())
}

/// MIDI note of C0 (the lowest TUNE) and of B8 (the highest).
pub const KICK_TUNE_MIN: u8 = 12;
pub const KICK_TUNE_MAX: u8 = 119;
/// The played note at which a key-tracked kick sounds exactly at TUNE (the default step note).
pub const KICK_KEY_ROOT: u8 = crate::time::ROOT_PITCH;

/// A `Kick` slot's drum (see [`kick`] for the exact definitions).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KickSpec {
    /// Fundamental as a MIDI note, C0 (12) ..= B8 (119).
    pub tune: u8,
    /// On: the played note offsets TUNE ([`KICK_KEY_ROOT`] plays TUNE). Off: every hit is TUNE.
    pub key_track: bool,
    /// Where the pitch sweep starts, 0.5..=4 octaves above the fundamental.
    pub pitch_start_oct: f32,
    /// Sweep time, 1..=150 ms (see [`kick::LAND_CENTS`]).
    pub pitch_time_ms: f32,
    /// Click burst level, 0..=1.
    pub click: f32,
    /// Soft-clip amount, 0..=1 (0 = pure sine).
    pub drive: f32,
}

impl Default for KickSpec {
    fn default() -> Self {
        // F1 ≈ 43.65 Hz.
        KickSpec { tune: 29, key_track: true, pitch_start_oct: 2.5, pitch_time_ms: 60.0, click: 0.2, drive: 0.25 }
    }
}

impl KickSpec {
    pub fn params(&self) -> kick::KickParams {
        kick::KickParams { start_oct: self.pitch_start_oct, time_ms: self.pitch_time_ms, click: self.click }
    }
    /// Fundamental (Hz) at TUNE.
    pub fn tune_hz(&self) -> f64 {
        440.0 * ((self.tune as f64 - 69.0) / 12.0).exp2()
    }
}

fn kick_is_default(p: &[KickSpec; 3]) -> bool {
    p.iter().all(|s| *s == KickSpec::default())
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OscSpec {
    pub wave: Wave,
    /// −2..=2.
    #[serde(default)]
    pub octave: i8,
    /// −12..=12.
    #[serde(default)]
    pub semitone: i8,
    /// Fine tune in cents, −100..=100.
    #[serde(default)]
    pub fine: f32,
    /// 0..=1.
    #[serde(default)]
    pub level: f32,
}

impl OscSpec {
    pub const fn off() -> Self {
        OscSpec { wave: Wave::Saw, octave: 0, semitone: 0, fine: 0.0, level: 0.0 }
    }
    /// Pitch offset in semitones.
    pub fn offset(&self) -> f32 {
        self.octave as f32 * 12.0 + self.semitone as f32 + self.fine / 100.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    #[default]
    LowPass,
    HighPass,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilterSpec {
    pub kind: FilterKind,
    /// 20..=20 000 Hz.
    pub cutoff_hz: f32,
    /// Resonance 0..=1 (0 = Butterworth Q 0.707, 1 = Q 10; the FX filter's mapping).
    #[serde(default)]
    pub q: f32,
    /// Filter-envelope depth in octaves, −8..=8 (negative closes the filter).
    #[serde(default)]
    pub env_amount: f32,
    /// Key tracking 0..=1: at 1 the cutoff follows the note one octave per octave (around C4).
    #[serde(default)]
    pub key_track: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LfoTarget {
    /// ±100 cents at full depth (vibrato).
    #[default]
    Pitch,
    /// ±2 octaves of cutoff at full depth (wah).
    Cutoff,
    /// Gain dips to 1 − depth at the LFO's trough (tremolo).
    Amp,
}

impl LfoTarget {
    pub const ALL: [LfoTarget; 3] = [LfoTarget::Pitch, LfoTarget::Cutoff, LfoTarget::Amp];
    pub const LABELS: &'static [&'static str] = &["Pitch", "Cutoff", "Amp"];
}

/// LFO pitch swing at full depth (cents).
pub const LFO_PITCH_CENTS: f32 = 100.0;
/// LFO cutoff swing at full depth (octaves).
pub const LFO_CUTOFF_OCT: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LfoSpec {
    pub wave: Wave,
    /// 0.01..=20 Hz.
    pub rate_hz: f32,
    /// 0..=1 (0 = off).
    #[serde(default)]
    pub depth: f32,
    #[serde(default)]
    pub target: LfoTarget,
}

/// A complete poly-synth sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SynthPatch {
    pub osc: [OscSpec; 3],
    #[serde(default)]
    pub noise_level: f32,
    pub filter: FilterSpec,
    pub amp_env: Adsr,
    pub filter_env: Adsr,
    pub lfo: LfoSpec,
    /// Mono glide time (ms); 0 = none.
    #[serde(default)]
    pub glide_ms: f32,
    /// 1..=16.
    pub polyphony: u8,
    #[serde(default)]
    pub mono: bool,
    /// Mono only: a note played while another is held changes pitch without retriggering
    /// the envelopes.
    #[serde(default)]
    pub legato: bool,
    /// 0..=1: at 1 the amplitude follows velocity linearly, at 0 it ignores it.
    #[serde(default = "one")]
    pub velocity_sensitivity: f32,
    /// String parameters per oscillator slot (used when that slot's wave is `Pluck`). Omitted
    /// from the file while all three are at their defaults, so patches without strings are
    /// saved exactly as before this field existed.
    #[serde(default, skip_serializing_if = "pluck_is_default")]
    pub pluck: [PluckSpec; 3],
    /// Drum parameters per oscillator slot (used when that slot's wave is `Kick`); omitted from
    /// the file while at their defaults, like `pluck`.
    #[serde(default, skip_serializing_if = "kick_is_default")]
    pub kick: [KickSpec; 3],
    /// Patches with a `Kick` slot: a new note cuts this channel's ringing voices (drum-machine
    /// behaviour). Off = polyphonic tails.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub kick_choke: bool,
    /// Patches with a `Kick` slot: off (the default) = one-shot, the amp envelope always runs
    /// its full decay to silence (sustain counts as 0, note length is ignored); on = the note
    /// length holds the tone at the amp sustain and note-off starts the release (an 808 bass).
    #[serde(default, skip_serializing_if = "is_false")]
    pub kick_hold: bool,
}

fn one() -> f32 {
    1.0
}

impl Default for SynthPatch {
    fn default() -> Self {
        SynthPatch::init()
    }
}

impl SynthPatch {
    /// The INIT patch (pinned; tests rely on it): OSC1 sine at full level, the others silent;
    /// low-pass open at 20 kHz; amp ADSR 1 ms / 1 ms / 1.0 / 250 ms (decay sits at the 1 ms
    /// minimum of the time controls; at sustain 1.0 it has no effect); no LFO; 8 voices.
    pub fn init() -> Self {
        SynthPatch {
            osc: [OscSpec { wave: Wave::Sine, octave: 0, semitone: 0, fine: 0.0, level: 1.0 }, OscSpec::off(), OscSpec::off()],
            noise_level: 0.0,
            filter: FilterSpec { kind: FilterKind::LowPass, cutoff_hz: 20_000.0, q: 0.0, env_amount: 0.0, key_track: 0.0 },
            amp_env: Adsr { attack: 0.001, decay: 0.001, sustain: 1.0, release: 0.25 },
            filter_env: Adsr { attack: 0.001, decay: 0.3, sustain: 0.0, release: 0.25 },
            lfo: LfoSpec { wave: Wave::Sine, rate_hz: 5.0, depth: 0.0, target: LfoTarget::Pitch },
            glide_ms: 0.0,
            polyphony: 8,
            mono: false,
            legato: false,
            velocity_sensitivity: 1.0,
            pluck: [PluckSpec::default(); 3],
            kick: [KickSpec::default(); 3],
            kick_choke: true,
            kick_hold: false,
        }
    }

    /// Clamp every value into its registry range (non-finite → default).
    pub fn sanitize(&mut self) {
        for p in registry() {
            let v = (p.get)(self);
            let c = p.clamp(v);
            // Drum fields are written only when they change, so in-range values survive a load
            // bit-exactly (their percent accessors would otherwise round them by an ulp).
            if !matches!(p.when, When::Kick(_)) || c != v {
                (p.set)(self, c);
            }
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    /// Whether any oscillator slot is a `Kick`.
    pub fn has_kick(&self) -> bool {
        self.osc.iter().any(|o| o.wave == Wave::Kick)
    }

    /// One-shot drum voice: a kick patch without HOLD ignores note-off and sustain.
    pub fn one_shot(&self) -> bool {
        self.has_kick() && !self.kick_hold
    }

    /// Cut this channel's sounding voices on a new note (kick patches with SELF-CHOKE on).
    pub fn self_choke(&self) -> bool {
        self.has_kick() && self.kick_choke
    }

    /// Voices this patch may use (mono = 1).
    pub fn voices(&self) -> u8 {
        if self.mono { 1 } else { self.polyphony.clamp(1, MAX_POLYPHONY) }
    }
}

/// A poly-synth channel's inline patch as stored in the project. A patch this build cannot
/// read (an unknown wave name, a future field type) is kept verbatim in `raw`, so the project
/// still loads and saves it back unchanged; the channel is then marked missing and plays INIT.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatchField {
    pub patch: Option<SynthPatch>,
    pub raw: Option<serde_json::Value>,
}

impl PatchField {
    pub fn new(patch: SynthPatch) -> Self {
        PatchField { patch: Some(patch), raw: None }
    }
    pub fn is_empty(&self) -> bool {
        self.patch.is_none() && self.raw.is_none()
    }
    /// The patch that plays: the stored one, or INIT when there is none / it was unreadable.
    pub fn effective(&self) -> SynthPatch {
        self.patch.clone().unwrap_or_else(SynthPatch::init)
    }
}

impl Serialize for PatchField {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match (&self.patch, &self.raw) {
            (Some(p), _) => p.serialize(s),
            (None, Some(v)) => v.serialize(s),
            (None, None) => s.serialize_none(),
        }
    }
}

impl<'de> Deserialize<'de> for PatchField {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        if v.is_null() {
            return Ok(PatchField::default());
        }
        Ok(match SynthPatch::deserialize(&v) {
            Ok(p) => PatchField::new(p.sanitized()),
            Err(_) => PatchField { patch: None, raw: Some(v) },
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Parameter registry: the editor renders every control from this table (no per-param UI code).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Osc1,
    Osc2,
    Osc3,
    Noise,
    Filter,
    FilterEnv,
    AmpEnv,
    Lfo,
    Voice,
}

impl Section {
    pub const ALL: [Section; 9] = [Section::Osc1, Section::Osc2, Section::Osc3, Section::Noise, Section::Filter, Section::FilterEnv, Section::AmpEnv, Section::Lfo, Section::Voice];
    pub fn label(self) -> &'static str {
        match self {
            Section::Osc1 => "Osc 1",
            Section::Osc2 => "Osc 2",
            Section::Osc3 => "Osc 3",
            Section::Noise => "Noise",
            Section::Filter => "Filter",
            Section::FilterEnv => "Filter env",
            Section::AmpEnv => "Amp env",
            Section::Lfo => "LFO",
            Section::Voice => "Voice",
        }
    }
}

/// When the editor shows a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// Only while oscillator slot `n` is a `Pluck` string.
    Pluck(usize),
    /// Only while oscillator slot `n` is a `Kick`.
    Kick(usize),
    /// Only while any oscillator slot is a `Kick`.
    AnyKick,
}

/// One editable patch parameter.
pub struct PatchParam {
    pub when: When,
    pub section: Section,
    /// Stable key (tests, accessibility labels).
    pub key: &'static str,
    pub spec: ParamSpec,
    /// Value step (1 = whole numbers; 0 = continuous).
    pub step: f32,
    pub get: fn(&SynthPatch) -> f32,
    pub set: fn(&mut SynthPatch, f32),
}

impl PatchParam {
    /// Clamp into range and onto the step grid; non-finite → default.
    pub fn clamp(&self, v: f32) -> f32 {
        let v = self.spec.clamp(v);
        if self.step > 0.0 { (v / self.step).round() * self.step } else { v }
    }
    pub fn apply(&self, patch: &mut SynthPatch, v: f32) {
        (self.set)(patch, self.clamp(v));
    }
    /// Whether the editor shows this parameter for `patch` (hidden ones keep their values).
    pub fn visible(&self, patch: &SynthPatch) -> bool {
        match self.when {
            When::Always => true,
            When::Pluck(n) => patch.osc[n].wave == Wave::Pluck,
            When::Kick(n) => patch.osc[n].wave == Wave::Kick,
            When::AnyKick => patch.has_kick(),
        }
    }
}

const ONOFF: &[&str] = &["Off", "On"];
const FILTER_KINDS: &[&str] = &["Low-pass", "High-pass"];

macro_rules! osc_params {
    ($sec:expr, $i:literal, $p:literal) => {
        [
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".wave"), spec: ParamSpec::choice("Wave", Wave::OSC_LABELS, 2), step: 1.0, get: |p| p.osc[$i].wave as u8 as f32, set: |p, v| p.osc[$i].wave = Wave::osc_from_index(v) },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".octave"), spec: ParamSpec::lin("Octave", -2.0, 2.0, 0.0, "oct"), step: 1.0, get: |p| p.osc[$i].octave as f32, set: |p, v| p.osc[$i].octave = v as i8 },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".semitone"), spec: ParamSpec::lin("Semitone", -12.0, 12.0, 0.0, "st"), step: 1.0, get: |p| p.osc[$i].semitone as f32, set: |p, v| p.osc[$i].semitone = v as i8 },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".fine"), spec: ParamSpec::lin("Fine", -100.0, 100.0, 0.0, "ct"), step: 0.0, get: |p| p.osc[$i].fine, set: |p, v| p.osc[$i].fine = v },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".level"), spec: ParamSpec::lin("Level", 0.0, 1.0, 0.0, ""), step: 0.0, get: |p| p.osc[$i].level, set: |p, v| p.osc[$i].level = v },
        ]
    };
}

macro_rules! pluck_params {
    ($sec:expr, $i:literal, $p:literal) => {
        [
            PatchParam { when: When::Pluck($i), section: $sec, key: concat!($p, ".pluck.decay"), spec: ParamSpec::log("Decay", 30.0, 8000.0, 3000.0, "ms"), step: 0.0, get: |p| p.pluck[$i].decay_s * 1000.0, set: |p, v| p.pluck[$i].decay_s = v / 1000.0 },
            PatchParam { when: When::Pluck($i), section: $sec, key: concat!($p, ".pluck.brightness"), spec: ParamSpec::log("Brightness", 500.0, 16_000.0, 6000.0, "Hz"), step: 0.0, get: |p| p.pluck[$i].brightness_hz, set: |p, v| p.pluck[$i].brightness_hz = v },
            PatchParam { when: When::Pluck($i), section: $sec, key: concat!($p, ".pluck.hardness"), spec: ParamSpec::log("Pick hardness", 1000.0, 16_000.0, 8000.0, "Hz"), step: 0.0, get: |p| p.pluck[$i].hardness_hz, set: |p, v| p.pluck[$i].hardness_hz = v },
            PatchParam { when: When::Pluck($i), section: $sec, key: concat!($p, ".pluck.position"), spec: ParamSpec::lin("Pick position", 0.0, 0.5, 0.12, ""), step: 0.0, get: |p| p.pluck[$i].position, set: |p, v| p.pluck[$i].position = v },
        ]
    };
}

/// TUNE choices: index 0 = C0 (MIDI 12) … 107 = B8 (MIDI 119).
const NOTE_NAMES: &[&str] = &[
    "C0", "C#0", "D0", "D#0", "E0", "F0", "F#0", "G0", "G#0", "A0", "A#0", "B0", "C1", "C#1", "D1", "D#1", "E1", "F1", "F#1", "G1", "G#1", "A1", "A#1", "B1", "C2", "C#2", "D2", "D#2", "E2", "F2", "F#2", "G2", "G#2", "A2", "A#2", "B2", "C3", "C#3", "D3", "D#3", "E3", "F3", "F#3", "G3", "G#3", "A3", "A#3", "B3", "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4", "G#4", "A4", "A#4", "B4", "C5", "C#5", "D5", "D#5", "E5", "F5", "F#5", "G5", "G#5", "A5", "A#5", "B5", "C6", "C#6", "D6", "D#6", "E6", "F6", "F#6", "G6", "G#6", "A6", "A#6", "B6", "C7", "C#7", "D7", "D#7", "E7", "F7", "F#7", "G7", "G#7", "A7", "A#7", "B7", "C8", "C#8", "D8", "D#8", "E8", "F8", "F#8", "G8", "G#8", "A8", "A#8", "B8",
];

macro_rules! kick_params {
    ($sec:expr, $i:literal, $p:literal) => {
        [
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.tune"), spec: ParamSpec::choice("Tune", NOTE_NAMES, 17), step: 1.0, get: |p| p.kick[$i].tune as f32 - KICK_TUNE_MIN as f32, set: |p, v| p.kick[$i].tune = KICK_TUNE_MIN + v as u8 },
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.key_track"), spec: ParamSpec::choice("Key track", ONOFF, 1), step: 1.0, get: |p| p.kick[$i].key_track as u8 as f32, set: |p, v| p.kick[$i].key_track = v >= 0.5 },
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.pitch_start"), spec: ParamSpec::lin("Pitch start", 0.5, 4.0, 2.5, "oct"), step: 0.0, get: |p| p.kick[$i].pitch_start_oct, set: |p, v| p.kick[$i].pitch_start_oct = v },
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.pitch_time"), spec: ParamSpec::log("Pitch time", 1.0, 150.0, 60.0, "ms"), step: 0.0, get: |p| p.kick[$i].pitch_time_ms, set: |p, v| p.kick[$i].pitch_time_ms = v },
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.click"), spec: ParamSpec::lin("Click", 0.0, 100.0, 20.0, "%"), step: 0.0, get: |p| p.kick[$i].click * 100.0, set: |p, v| p.kick[$i].click = v / 100.0 },
            PatchParam { when: When::Kick($i), section: $sec, key: concat!($p, ".kick.drive"), spec: ParamSpec::lin("Drive", 0.0, 100.0, 25.0, "%"), step: 0.0, get: |p| p.kick[$i].drive * 100.0, set: |p, v| p.kick[$i].drive = v / 100.0 },
        ]
    };
}

macro_rules! env_params {
    ($sec:expr, $f:ident, $p:literal) => {
        [
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".attack"), spec: ParamSpec::log("Attack", 1.0, 10_000.0, 1.0, "ms"), step: 0.0, get: |p| p.$f.attack * 1000.0, set: |p, v| p.$f.attack = v / 1000.0 },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".decay"), spec: ParamSpec::log("Decay", 1.0, 10_000.0, 300.0, "ms"), step: 0.0, get: |p| p.$f.decay * 1000.0, set: |p, v| p.$f.decay = v / 1000.0 },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".sustain"), spec: ParamSpec::lin("Sustain", 0.0, 1.0, 1.0, ""), step: 0.0, get: |p| p.$f.sustain, set: |p, v| p.$f.sustain = v },
            PatchParam { when: When::Always, section: $sec, key: concat!($p, ".release"), spec: ParamSpec::log("Release", 1.0, 10_000.0, 250.0, "ms"), step: 0.0, get: |p| p.$f.release * 1000.0, set: |p, v| p.$f.release = v / 1000.0 },
        ]
    };
}

static OSC1: [PatchParam; 5] = osc_params!(Section::Osc1, 0, "osc1");
static OSC2: [PatchParam; 5] = osc_params!(Section::Osc2, 1, "osc2");
static OSC3: [PatchParam; 5] = osc_params!(Section::Osc3, 2, "osc3");
static PLUCK1: [PatchParam; 4] = pluck_params!(Section::Osc1, 0, "osc1");
static PLUCK2: [PatchParam; 4] = pluck_params!(Section::Osc2, 1, "osc2");
static PLUCK3: [PatchParam; 4] = pluck_params!(Section::Osc3, 2, "osc3");
static KICK1: [PatchParam; 6] = kick_params!(Section::Osc1, 0, "osc1");
static KICK2: [PatchParam; 6] = kick_params!(Section::Osc2, 1, "osc2");
static KICK3: [PatchParam; 6] = kick_params!(Section::Osc3, 2, "osc3");
static KICK_VOICE: [PatchParam; 2] = [
    PatchParam { when: When::AnyKick, section: Section::Voice, key: "voice.kick_choke", spec: ParamSpec::choice("Self-choke", ONOFF, 1), step: 1.0, get: |p| p.kick_choke as u8 as f32, set: |p, v| p.kick_choke = v >= 0.5 },
    PatchParam { when: When::AnyKick, section: Section::Voice, key: "voice.kick_hold", spec: ParamSpec::choice("Hold", ONOFF, 0), step: 1.0, get: |p| p.kick_hold as u8 as f32, set: |p, v| p.kick_hold = v >= 0.5 },
];
static AMP_ENV: [PatchParam; 4] = env_params!(Section::AmpEnv, amp_env, "amp_env");
static FILTER_ENV: [PatchParam; 4] = env_params!(Section::FilterEnv, filter_env, "filter_env");
static OTHER: [PatchParam; 15] = [
    PatchParam { when: When::Always, section: Section::Noise, key: "noise.level", spec: ParamSpec::lin("Level", 0.0, 1.0, 0.0, ""), step: 0.0, get: |p| p.noise_level, set: |p, v| p.noise_level = v },
    PatchParam { when: When::Always, section: Section::Filter, key: "filter.kind", spec: ParamSpec::choice("Type", FILTER_KINDS, 0), step: 1.0, get: |p| p.filter.kind as u8 as f32, set: |p, v| p.filter.kind = if v >= 0.5 { FilterKind::HighPass } else { FilterKind::LowPass } },
    PatchParam { when: When::Always, section: Section::Filter, key: "filter.cutoff", spec: ParamSpec::log("Cutoff", 20.0, 20_000.0, 20_000.0, "Hz"), step: 0.0, get: |p| p.filter.cutoff_hz, set: |p, v| p.filter.cutoff_hz = v },
    PatchParam { when: When::Always, section: Section::Filter, key: "filter.q", spec: ParamSpec::lin("Resonance", 0.0, 1.0, 0.0, ""), step: 0.0, get: |p| p.filter.q, set: |p, v| p.filter.q = v },
    PatchParam { when: When::Always, section: Section::Filter, key: "filter.env_amount", spec: ParamSpec::lin("Env amount", -8.0, 8.0, 0.0, "oct"), step: 0.0, get: |p| p.filter.env_amount, set: |p, v| p.filter.env_amount = v },
    PatchParam { when: When::Always, section: Section::Filter, key: "filter.key_track", spec: ParamSpec::lin("Key track", 0.0, 100.0, 0.0, "%"), step: 0.0, get: |p| p.filter.key_track * 100.0, set: |p, v| p.filter.key_track = v / 100.0 },
    PatchParam { when: When::Always, section: Section::Lfo, key: "lfo.wave", spec: ParamSpec::choice("Wave", Wave::LFO_LABELS, 0), step: 1.0, get: |p| p.lfo.wave as u8 as f32, set: |p, v| p.lfo.wave = Wave::lfo_from_index(v) },
    PatchParam { when: When::Always, section: Section::Lfo, key: "lfo.rate", spec: ParamSpec::log("Rate", 0.01, 20.0, 5.0, "Hz"), step: 0.0, get: |p| p.lfo.rate_hz, set: |p, v| p.lfo.rate_hz = v },
    PatchParam { when: When::Always, section: Section::Lfo, key: "lfo.depth", spec: ParamSpec::lin("Depth", 0.0, 1.0, 0.0, ""), step: 0.0, get: |p| p.lfo.depth, set: |p, v| p.lfo.depth = v },
    PatchParam { when: When::Always, section: Section::Lfo, key: "lfo.target", spec: ParamSpec::choice("Target", LfoTarget::LABELS, 0), step: 1.0, get: |p| p.lfo.target as u8 as f32, set: |p, v| p.lfo.target = LfoTarget::ALL[(v.round().clamp(0.0, 2.0)) as usize] },
    PatchParam { when: When::Always, section: Section::Voice, key: "voice.polyphony", spec: ParamSpec::lin("Voices", 1.0, 16.0, 8.0, ""), step: 1.0, get: |p| p.polyphony as f32, set: |p, v| p.polyphony = v as u8 },
    PatchParam { when: When::Always, section: Section::Voice, key: "voice.mono", spec: ParamSpec::choice("Mono", ONOFF, 0), step: 1.0, get: |p| p.mono as u8 as f32, set: |p, v| p.mono = v >= 0.5 },
    PatchParam { when: When::Always, section: Section::Voice, key: "voice.legato", spec: ParamSpec::choice("Legato", ONOFF, 0), step: 1.0, get: |p| p.legato as u8 as f32, set: |p, v| p.legato = v >= 0.5 },
    PatchParam { when: When::Always, section: Section::Voice, key: "voice.glide", spec: ParamSpec::lin("Glide", 0.0, 2000.0, 0.0, "ms"), step: 0.0, get: |p| p.glide_ms, set: |p, v| p.glide_ms = v },
    PatchParam { when: When::Always, section: Section::Voice, key: "voice.velocity", spec: ParamSpec::lin("Velocity", 0.0, 100.0, 100.0, "%"), step: 0.0, get: |p| p.velocity_sensitivity * 100.0, set: |p, v| p.velocity_sensitivity = v / 100.0 },
];

/// Every patch parameter, in editor order.
pub fn registry() -> impl Iterator<Item = &'static PatchParam> {
    OSC1.iter()
        .chain(&PLUCK1)
        .chain(&KICK1)
        .chain(&OSC2)
        .chain(&PLUCK2)
        .chain(&KICK2)
        .chain(&OSC3)
        .chain(&PLUCK3)
        .chain(&KICK3)
        .chain(OTHER.iter().filter(|p| p.section == Section::Noise))
        .chain(OTHER.iter().filter(|p| p.section == Section::Filter))
        .chain(&FILTER_ENV)
        .chain(&AMP_ENV)
        .chain(OTHER.iter().filter(|p| !matches!(p.section, Section::Noise | Section::Filter)))
        .chain(&KICK_VOICE)
}

/// The parameters of one editor section.
pub fn section_params(s: Section) -> impl Iterator<Item = &'static PatchParam> {
    registry().filter(move |p| p.section == s)
}

/// The parameters of one editor section that `patch` shows (string controls only for `Pluck`
/// slots, drum controls only for `Kick` slots).
pub fn visible_params(s: Section, patch: &SynthPatch) -> impl Iterator<Item = &'static PatchParam> + '_ {
    section_params(s).filter(move |p| p.visible(patch))
}

pub fn param(key: &str) -> Option<&'static PatchParam> {
    registry().find(|p| p.key == key)
}

/// Whether a parameter is a list of labels (rendered as a select).
pub fn is_choice(p: &PatchParam) -> bool {
    matches!(p.spec.kind, ParamKind::Choice(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_patch_is_pinned() {
        let p = SynthPatch::init();
        assert_eq!(p.osc[0].wave, Wave::Sine);
        assert_eq!(p.osc[0].level, 1.0);
        assert_eq!((p.osc[1].level, p.osc[2].level, p.noise_level), (0.0, 0.0, 0.0));
        assert_eq!((p.filter.kind, p.filter.cutoff_hz), (FilterKind::LowPass, 20_000.0));
        assert_eq!(p.amp_env, Adsr { attack: 0.001, decay: 0.001, sustain: 1.0, release: 0.25 });
        assert_eq!(p.lfo.depth, 0.0);
        assert_eq!(p.polyphony, 8);
        assert_eq!(p.clone().sanitized(), p, "INIT is inside every range");
    }

    #[test]
    fn registry_covers_every_section_with_unique_keys() {
        let keys: Vec<&str> = registry().map(|p| p.key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "unique keys");
        for s in Section::ALL {
            assert!(section_params(s).count() > 0, "{s:?} has controls");
        }
        // Every parameter round-trips through its accessors at its default and both ends.
        for p in registry() {
            for v in [p.spec.min, p.spec.default, p.spec.max] {
                let mut patch = SynthPatch::init();
                p.apply(&mut patch, v);
                assert!(((p.get)(&patch) - p.clamp(v)).abs() <= 1e-3 * p.spec.max.abs().max(1.0), "{}: {v}", p.key);
            }
        }
    }

    #[test]
    fn sanitize_clamps_everything() {
        let mut p = SynthPatch::init();
        p.osc[1].octave = 9;
        p.osc[2].fine = f32::NAN;
        p.filter.cutoff_hz = 1e9;
        p.filter.q = -3.0;
        p.polyphony = 200;
        p.amp_env.release = -1.0;
        p.lfo.rate_hz = 0.0;
        p.sanitize();
        assert_eq!(p.osc[1].octave, 2);
        assert_eq!(p.osc[2].fine, 0.0);
        assert_eq!(p.filter.cutoff_hz, 20_000.0);
        assert_eq!(p.filter.q, 0.0);
        assert_eq!(p.polyphony, 16);
        assert_eq!(p.amp_env.release, 0.001, "release clamps to 1 ms (no click)");
        assert_eq!(p.lfo.rate_hz, 0.01);
    }
}
