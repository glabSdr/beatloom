//! Mixer: fader maths and the strip *view* onto existing project state.
//!
//! The mixer owns no volume of its own. A [`Strip`] names a channel, a playlist track or the
//! master, and every getter/setter here reads or writes the very fields the Channel Rack, the
//! playlist header and the top bar already use (`Channel::volume/pan/mute/solo`,
//! `Playlist::mix` / `muted_tracks` / `solo_tracks`, `Project::master_volume`). One state, two
//! views: they cannot disagree.
//!
//! Fader law (a scale, not a slider): position `p ∈ [0, 1]`; `p = 0` is silence (−∞ dB);
//! otherwise `dB = −60 + 66·p`, linear in dB, so 0 dB sits at 60/66 ≈ 91 % of the travel and
//! the top is +6 dB.

use serde::{Deserialize, Serialize};

use crate::model::{ChannelId, Project, MAX_CHANNEL_VOLUME};

/// Bottom of the fader scale (just above the silent stop).
pub const FADER_MIN_DB: f32 = -60.0;
/// dB covered by the travel: the top is `FADER_MIN_DB + FADER_RANGE_DB` = +6 dB.
pub const FADER_RANGE_DB: f32 = 66.0;
/// Fader position of 0 dB (≈ 0.909).
pub const UNITY_POS: f32 = -FADER_MIN_DB / FADER_RANGE_DB;
/// Fine steps: wheel and arrow keys.
pub const STEP_DB: f32 = 0.5;
/// Coarse steps: Page Up / Page Down.
pub const PAGE_DB: f32 = 6.0;
/// Highest track volume (linear; +6 dB, same as channels).
pub const MAX_TRACK_VOLUME: f32 = 2.0;
/// Highest master volume (linear; the project model's existing 150 % limit, ≈ +3.5 dB).
pub const MAX_MASTER_VOLUME: f32 = 1.5;
/// Meter scale floor (dBFS).
pub const METER_FLOOR_DB: f32 = -60.0;

/// Fader position → dB (`-inf` at 0).
pub fn pos_to_db(p: f32) -> f32 {
    let p = if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 };
    if p <= 0.0 { f32::NEG_INFINITY } else { FADER_MIN_DB + FADER_RANGE_DB * p }
}

/// dB → fader position (anything at or below the scale floor, and −∞, maps to 0).
pub fn db_to_pos(db: f32) -> f32 {
    if db.is_nan() || db <= FADER_MIN_DB {
        return 0.0;
    }
    ((db - FADER_MIN_DB) / FADER_RANGE_DB).clamp(0.0, 1.0)
}

/// dB → linear gain (`-inf` → 0).
pub fn db_to_gain(db: f32) -> f32 {
    if db == f32::NEG_INFINITY || db.is_nan() { 0.0 } else { 10f32.powf(db / 20.0) }
}

/// Linear gain → dB (0 → `-inf`).
pub fn gain_to_db(g: f32) -> f32 {
    if g.is_finite() && g > 0.0 { 20.0 * g.log10() } else { f32::NEG_INFINITY }
}

pub fn pos_to_gain(p: f32) -> f32 {
    db_to_gain(pos_to_db(p))
}

pub fn gain_to_pos(g: f32) -> f32 {
    db_to_pos(gain_to_db(g))
}

/// Readout text: "-6.0", "+2.5", "0.0", "-inf".
pub fn format_db(db: f32) -> String {
    if db == f32::NEG_INFINITY || db < FADER_MIN_DB - 20.0 {
        return "-inf".into();
    }
    let r = (db * 10.0).round() / 10.0;
    if r > 0.0 { format!("+{r:.1}") } else if r == 0.0 { "0.0".into() } else { format!("{r:.1}") }
}

/// Typed dB value: "-6", "-6.5 dB", "+3", "inf"/"-inf" (silence). Anything else → `None`
/// (the caller then leaves the fader unchanged).
pub fn parse_db(s: &str) -> Option<f32> {
    let t = s.trim().trim_end_matches(|c: char| c.eq_ignore_ascii_case(&'b') || c.eq_ignore_ascii_case(&'d') || c.is_whitespace());
    let t = t.trim();
    if t.eq_ignore_ascii_case("-inf") || t.eq_ignore_ascii_case("inf") || t == "-∞" {
        return Some(f32::NEG_INFINITY);
    }
    let v: f32 = t.strip_prefix('+').unwrap_or(t).parse().ok()?;
    v.is_finite().then_some(v)
}

/// Pan readout: "C", "L35", "R100".
pub fn format_pan(pan: f32) -> String {
    let v = (pan.clamp(-1.0, 1.0) * 100.0).round() as i32;
    match v {
        0 => "C".into(),
        v if v < 0 => format!("L{}", -v),
        v => format!("R{v}"),
    }
}

/// One mixer strip. Channels are addressed by id (stable across reordering and deletion).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strip {
    Channel(ChannelId),
    /// Playlist track (0-based).
    Track(u32),
    Master,
}

/// Track volume / pan (the new track fader). Absent from the project map = unity, centre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackMix {
    /// Linear gain 0..=2.0.
    #[serde(default = "one")]
    pub volume: f32,
    /// -1 (left) ..= 1 (right), same balance law as channels.
    #[serde(default)]
    pub pan: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for TrackMix {
    fn default() -> Self {
        TrackMix { volume: 1.0, pan: 0.0 }
    }
}

impl TrackMix {
    pub fn is_default(&self) -> bool {
        *self == TrackMix::default()
    }
    pub fn sanitize(&mut self) {
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, MAX_TRACK_VOLUME) } else { 1.0 };
        self.pan = if self.pan.is_finite() { self.pan.clamp(-1.0, 1.0) } else { 0.0 };
    }
}

impl Strip {
    /// Highest linear gain this strip's state allows.
    pub fn max_gain(self) -> f32 {
        match self {
            Strip::Channel(_) => MAX_CHANNEL_VOLUME,
            Strip::Track(_) => MAX_TRACK_VOLUME,
            Strip::Master => MAX_MASTER_VOLUME,
        }
    }

    /// Whether the strip still exists in `p`.
    pub fn exists(self, p: &Project) -> bool {
        match self {
            Strip::Channel(id) => p.channel(id).is_some(),
            Strip::Track(t) => t < p.playlist.tracks,
            Strip::Master => true,
        }
    }

    /// Linear gain (the existing state).
    pub fn gain(self, p: &Project) -> f32 {
        match self {
            Strip::Channel(id) => p.channel(id).map_or(0.0, |c| c.volume),
            Strip::Track(t) => p.playlist.track_mix(t).volume,
            Strip::Master => p.master_volume,
        }
    }

    pub fn set_gain(self, p: &mut Project, g: f32) {
        let g = if g.is_finite() { g.clamp(0.0, self.max_gain()) } else { return };
        match self {
            Strip::Channel(id) => {
                if let Some(c) = p.channel_mut(id) {
                    c.volume = g;
                }
            }
            Strip::Track(t) => p.playlist.update_track_mix(t, |m| m.volume = g),
            Strip::Master => p.master_volume = g,
        }
    }

    pub fn db(self, p: &Project) -> f32 {
        gain_to_db(self.gain(p))
    }

    pub fn set_db(self, p: &mut Project, db: f32) {
        self.set_gain(p, db_to_gain(db));
    }

    /// Fader position of the current gain.
    pub fn pos(self, p: &Project) -> f32 {
        gain_to_pos(self.gain(p))
    }

    /// Move the fader to `pos` (clamped to the travel and to the strip's own maximum).
    pub fn set_pos(self, p: &mut Project, pos: f32) {
        self.set_gain(p, pos_to_gain(pos));
    }

    /// Nudge by `delta` dB (wheel, arrow keys, Page Up/Down). From silence, an upward nudge
    /// lands on the scale floor.
    pub fn nudge_db(self, p: &mut Project, delta: f32) {
        let cur = self.db(p);
        let base = if cur.is_finite() { cur } else { FADER_MIN_DB - if delta > 0.0 { delta } else { 0.0 } };
        let next = base + delta;
        if next <= FADER_MIN_DB && delta < 0.0 {
            // Stepping down past the bottom of the scale reaches the silent stop.
            self.set_gain(p, if cur.is_finite() && cur > FADER_MIN_DB { db_to_gain(FADER_MIN_DB) } else { 0.0 });
        } else {
            self.set_db(p, next);
        }
    }

    /// Double-click: back to 0 dB.
    pub fn reset(self, p: &mut Project) {
        self.set_gain(p, 1.0);
    }

    /// Pan, `None` for the master (no pan state).
    pub fn pan(self, p: &Project) -> Option<f32> {
        match self {
            Strip::Channel(id) => p.channel(id).map(|c| c.pan),
            Strip::Track(t) => Some(p.playlist.track_mix(t).pan),
            Strip::Master => None,
        }
    }

    pub fn set_pan(self, p: &mut Project, pan: f32) {
        let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { return };
        match self {
            Strip::Channel(id) => {
                if let Some(c) = p.channel_mut(id) {
                    c.pan = pan;
                }
            }
            Strip::Track(t) => p.playlist.update_track_mix(t, |m| m.pan = pan),
            Strip::Master => {}
        }
    }

    /// Mute / solo (the master has neither).
    pub fn muted(self, p: &Project) -> bool {
        match self {
            Strip::Channel(id) => p.channel(id).is_some_and(|c| c.mute),
            Strip::Track(t) => p.playlist.track_muted(t),
            Strip::Master => false,
        }
    }
    pub fn soloed(self, p: &Project) -> bool {
        match self {
            Strip::Channel(id) => p.channel(id).is_some_and(|c| c.solo),
            Strip::Track(t) => p.playlist.track_soloed(t),
            Strip::Master => false,
        }
    }
    pub fn toggle_mute(self, p: &mut Project) {
        match self {
            Strip::Channel(id) => {
                if let Some(c) = p.channel_mut(id) {
                    c.mute = !c.mute;
                }
            }
            Strip::Track(t) => p.playlist.toggle_track_mute(t),
            Strip::Master => {}
        }
    }
    pub fn toggle_solo(self, p: &mut Project) {
        match self {
            Strip::Channel(id) => {
                if let Some(c) = p.channel_mut(id) {
                    c.solo = !c.solo;
                }
            }
            Strip::Track(t) => p.playlist.toggle_track_solo(t),
            Strip::Master => {}
        }
    }

    /// Whether the strip is heard: mute wins over solo; solo applies within its own universe
    /// (channels among channels, tracks among tracks). A channel-solo and a track-solo multiply:
    /// a note sounds only if both its channel and its track are audible.
    pub fn audible(self, p: &Project) -> bool {
        match self {
            Strip::Channel(id) => {
                let any_solo = p.channels.iter().any(|c| c.solo);
                p.channel(id).is_some_and(|c| !c.mute && (!any_solo || c.solo))
            }
            Strip::Track(t) => p.playlist.track_audible(t),
            Strip::Master => true,
        }
    }

    /// Display name.
    pub fn name(self, p: &Project) -> String {
        match self {
            Strip::Channel(id) => p.channel(id).map_or_else(String::new, |c| c.name.clone()),
            Strip::Track(t) => format!("Track {}", t + 1),
            Strip::Master => "Master".into(),
        }
    }

    /// Meter slot in [`crate::engine::Shared`] for this strip, given the project order.
    pub fn meter_slot(self, p: &Project) -> Option<crate::engine::MeterSlot> {
        use crate::engine::{MeterSlot, MAX_METER_CHANNELS, MAX_TRACKS};
        match self {
            Strip::Channel(id) => p.channels.iter().position(|c| c.id == id).filter(|i| *i < MAX_METER_CHANNELS).map(MeterSlot::Channel),
            Strip::Track(t) => ((t as usize) < MAX_TRACKS).then_some(MeterSlot::Track(t as usize)),
            Strip::Master => Some(MeterSlot::Master),
        }
    }
}

/// Every strip in mixer order: channels (rack order), tracks (playlist order), master last.
pub fn strips(p: &Project) -> Vec<Strip> {
    let mut v: Vec<Strip> = p.channels.iter().map(|c| Strip::Channel(c.id)).collect();
    v.extend((0..p.playlist.tracks).map(Strip::Track));
    v.push(Strip::Master);
    v
}

// ---------------------------------------------------------------------------------------------
// Meter ballistics (UI side; the audio thread only publishes raw block peaks).

/// Meter fall rate.
pub const METER_DECAY_DB_PER_SEC: f32 = 20.0;
/// How long the peak-hold tick stays before falling.
pub const PEAK_HOLD_SECS: f32 = 1.5;

/// One strip's displayed meter state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ballistics {
    /// Displayed level (dBFS, `-inf` when silent).
    pub level_db: f32,
    /// Peak-hold tick (dBFS) and how long it has been held.
    pub hold_db: f32,
    pub hold_age: f32,
}

impl Default for Ballistics {
    fn default() -> Self {
        Ballistics { level_db: f32::NEG_INFINITY, hold_db: f32::NEG_INFINITY, hold_age: 0.0 }
    }
}

impl Ballistics {
    /// Feed the peak (linear) published since the last poll, `dt` seconds later.
    /// Instant attack; the level falls at [`METER_DECAY_DB_PER_SEC`]; the hold tick waits
    /// [`PEAK_HOLD_SECS`] and then falls at the same rate.
    pub fn update(&mut self, peak: f32, dt: f32) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 1.0) } else { 0.0 };
        let input = gain_to_db(peak);
        let fallen = if self.level_db.is_finite() { self.level_db - METER_DECAY_DB_PER_SEC * dt } else { f32::NEG_INFINITY };
        self.level_db = input.max(fallen);
        if self.level_db < METER_FLOOR_DB - 6.0 {
            self.level_db = f32::NEG_INFINITY;
        }
        if input >= self.hold_db {
            self.hold_db = input;
            self.hold_age = 0.0;
        } else {
            self.hold_age += dt;
            if self.hold_age > PEAK_HOLD_SECS {
                self.hold_db -= METER_DECAY_DB_PER_SEC * dt;
                if self.hold_db < self.level_db {
                    self.hold_db = self.level_db;
                }
                if self.hold_db < METER_FLOOR_DB - 6.0 {
                    self.hold_db = f32::NEG_INFINITY;
                }
            }
        }
    }
}

/// Meter colour band of a level (dBFS): the only place signal green, accent amber and record
/// red meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterBand {
    Signal,
    Accent,
    Record,
}

pub fn meter_band(db: f32) -> MeterBand {
    if db > -6.0 {
        MeterBand::Record
    } else if db >= -18.0 {
        MeterBand::Accent
    } else {
        MeterBand::Signal
    }
}

/// Meter fill fraction 0..1 for a level on the −60..0 dBFS scale.
pub fn meter_fraction(db: f32) -> f32 {
    if !db.is_finite() {
        return if db > 0.0 { 1.0 } else { 0.0 };
    }
    ((db - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_law_is_linear_in_db_with_unity_near_91_percent() {
        assert_eq!(pos_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(pos_to_gain(0.0), 0.0);
        assert!((pos_to_db(1.0) - 6.0).abs() < 1e-5);
        assert!((pos_to_db(0.5) - -27.0).abs() < 1e-5);
        assert!((UNITY_POS - 0.909_09).abs() < 1e-4);
        assert!(pos_to_db(UNITY_POS).abs() < 1e-5);
        assert!((pos_to_gain(UNITY_POS) - 1.0).abs() < 1e-5);
        // Round trips p ↔ dB ↔ gain.
        for i in 1..=100 {
            let p = i as f32 / 100.0;
            assert!((db_to_pos(pos_to_db(p)) - p).abs() < 1e-5, "p {p}");
            assert!((gain_to_pos(pos_to_gain(p)) - p).abs() < 1e-4, "p {p}");
        }
        assert!((db_to_gain(-6.0) - 0.501_19).abs() < 1e-4);
        assert_eq!(gain_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(db_to_pos(-80.0), 0.0);
        assert_eq!(db_to_pos(20.0), 1.0, "clamps at the top");
        assert_eq!(db_to_pos(f32::NAN), 0.0);
        assert_eq!(pos_to_db(f32::NAN), f32::NEG_INFINITY);
        assert_eq!(pos_to_db(2.0), 6.0, "past the travel clamps");
    }

    #[test]
    fn readout_and_typed_entry() {
        assert_eq!(format_db(0.0), "0.0");
        assert_eq!(format_db(-0.04), "0.0");
        assert_eq!(format_db(-6.02), "-6.0");
        assert_eq!(format_db(2.5), "+2.5");
        assert_eq!(format_db(f32::NEG_INFINITY), "-inf");
        assert_eq!(parse_db("-6"), Some(-6.0));
        assert_eq!(parse_db(" -6.5 dB "), Some(-6.5));
        assert_eq!(parse_db("+3"), Some(3.0));
        assert_eq!(parse_db("-inf"), Some(f32::NEG_INFINITY));
        for bad in ["", "abc", "6x", "--3", "nan", "1e999"] {
            assert_eq!(parse_db(bad), None, "{bad:?}");
        }
        assert_eq!(format_pan(0.0), "C");
        assert_eq!(format_pan(-0.35), "L35");
        assert_eq!(format_pan(1.0), "R100");
    }

    #[test]
    fn strips_edit_the_existing_fields() {
        let mut p = Project::starter();
        let kick = p.channels[0].id;
        let s = Strip::Channel(kick);
        s.set_db(&mut p, -6.0);
        assert!((p.channels[0].volume - 0.501).abs() < 1e-3, "the rack's own volume field moved");
        p.channels[0].volume = 1.0; // the rack knob
        assert!(s.db(&p).abs() < 1e-6, "the mixer reads it back");
        s.set_pan(&mut p, -2.0);
        assert_eq!(p.channels[0].pan, -1.0, "pan clamps");
        s.toggle_mute(&mut p);
        assert!(p.channels[0].mute && s.muted(&p));
        // Track strip: unity is not stored.
        let t = Strip::Track(2);
        assert_eq!(t.gain(&p), 1.0);
        t.set_db(&mut p, -6.0);
        assert!(p.playlist.mix.contains_key(&2));
        t.reset(&mut p);
        assert!(p.playlist.mix.is_empty(), "unity track mix is not stored");
        // Master: the top-bar master volume, capped at its existing 150 %.
        Strip::Master.set_pos(&mut p, 1.0);
        assert_eq!(p.master_volume, MAX_MASTER_VOLUME);
        Strip::Master.reset(&mut p);
        assert_eq!(p.master_volume, 1.0);
        // Bounds: fader past its ends clamps; p = 0 is silence.
        s.set_pos(&mut p, 5.0);
        assert!((p.channels[0].volume - db_to_gain(6.0)).abs() < 1e-5);
        s.set_pos(&mut p, -1.0);
        assert_eq!(p.channels[0].volume, 0.0);
        assert_eq!(s.db(&p), f32::NEG_INFINITY);
    }

    #[test]
    fn track_faders_save_and_load_and_old_files_default_to_unity() {
        let mut p = Project::starter();
        p.playlist.tracks = 4;
        Strip::Track(3).set_db(&mut p, -4.5);
        Strip::Track(3).set_pan(&mut p, 0.25);
        let q = Project::from_json(&p.to_json()).unwrap();
        assert!((Strip::Track(3).db(&q) - -4.5).abs() < 1e-4);
        assert_eq!(Strip::Track(3).pan(&q), Some(0.25));
        // An old file has no "mix" key at all; garbage values are sanitised.
        let json = p.to_json();
        assert!(json.contains("\"mix\""));
        let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v["playlist"].as_object_mut().unwrap().remove("mix");
        let old = Project::from_json(&v.to_string()).unwrap();
        assert!(strips(&old).iter().filter(|s| matches!(s, Strip::Track(_))).all(|s| s.gain(&old) == 1.0 && s.pan(&old) == Some(0.0)));
        v["playlist"]["mix"] = serde_json::json!({"1": {"volume": 99.0, "pan": -5.0}, "2": {"volume": 1.0}});
        let bad = Project::from_json(&v.to_string()).unwrap();
        assert_eq!(bad.playlist.track_mix(1), TrackMix { volume: MAX_TRACK_VOLUME, pan: -1.0 });
        assert!(!bad.playlist.mix.contains_key(&2), "unity entries are dropped");
        assert!(!Project::starter().to_json().contains("\"mix\""), "untouched projects save no mixer fields");
    }

    #[test]
    fn new_channels_and_tracks_arrive_at_unity_centre_unmuted() {
        let mut p = Project::starter();
        let id = p.add_user_channel(|id| crate::model::Channel::synth(id, "New", crate::model::SynthPreset::Keys));
        let s = Strip::Channel(id);
        assert_eq!((s.gain(&p), s.pan(&p), s.muted(&p), s.soloed(&p)), (1.0, Some(0.0), false, false));
        let id = p.assign_sample(None, "/x/a.wav", "a");
        assert_eq!(Strip::Channel(id).gain(&p), 1.0, "a browser-created sampler too");
        p.playlist.tracks += 1;
        let t = Strip::Track(p.playlist.tracks - 1);
        assert_eq!((t.gain(&p), t.pan(&p), t.muted(&p), t.soloed(&p)), (1.0, Some(0.0), false, false));
    }

    #[test]
    fn strip_order_is_channels_tracks_master() {
        let mut p = Project::starter();
        p.playlist.tracks = 2;
        let s = strips(&p);
        assert_eq!(s.len(), p.channels.len() + 2 + 1);
        assert_eq!(s[0], Strip::Channel(p.channels[0].id));
        assert_eq!(s[p.channels.len()], Strip::Track(0));
        assert_eq!(*s.last().unwrap(), Strip::Master);
        let mut empty = Project::empty();
        empty.channels.clear();
        empty.playlist.tracks = 1;
        assert_eq!(strips(&empty), vec![Strip::Track(0), Strip::Master]);
    }

    #[test]
    fn nudges_wheel_keys_and_pages() {
        let mut p = Project::starter();
        let s = Strip::Channel(p.channels[0].id);
        s.reset(&mut p);
        s.nudge_db(&mut p, STEP_DB);
        assert!((s.db(&p) - 0.5).abs() < 1e-4);
        s.nudge_db(&mut p, -PAGE_DB);
        assert!((s.db(&p) - -5.5).abs() < 1e-4);
        // Down to the floor, then silence; back up from silence lands on the floor.
        s.set_db(&mut p, -59.8);
        s.nudge_db(&mut p, -STEP_DB);
        assert!((s.db(&p) - FADER_MIN_DB).abs() < 1e-3);
        s.nudge_db(&mut p, -STEP_DB);
        assert_eq!(s.db(&p), f32::NEG_INFINITY);
        s.nudge_db(&mut p, STEP_DB);
        assert!((s.db(&p) - FADER_MIN_DB).abs() < 1e-3);
        // Up past the top clamps at the strip's maximum.
        s.set_db(&mut p, 5.8);
        s.nudge_db(&mut p, PAGE_DB);
        assert_eq!(p.channels[0].volume, MAX_CHANNEL_VOLUME);
    }

    #[test]
    fn ballistics_attack_decay_and_hold() {
        let mut b = Ballistics::default();
        b.update(db_to_gain(-6.0), 1.0 / 30.0);
        assert!((b.level_db - -6.0).abs() < 1e-3, "instant attack");
        // 0.5 s of silence: −10 dB at 20 dB/s; the hold stays.
        for _ in 0..15 {
            b.update(0.0, 1.0 / 30.0);
        }
        assert!((b.level_db - -16.0).abs() < 0.05, "{}", b.level_db);
        assert!((b.hold_db - -6.0).abs() < 1e-3, "held");
        // After 1.5 s the hold falls too.
        for _ in 0..45 {
            b.update(0.0, 1.0 / 30.0);
        }
        assert!(b.hold_db < -6.5, "hold released: {}", b.hold_db);
        for _ in 0..200 {
            b.update(0.0, 1.0 / 30.0);
        }
        assert_eq!(b.level_db, f32::NEG_INFINITY);
        assert_eq!(b.hold_db, f32::NEG_INFINITY);
    }

    #[test]
    fn meter_bands_use_three_tokens_only() {
        assert_eq!(meter_band(-30.0), MeterBand::Signal);
        assert_eq!(meter_band(-18.0), MeterBand::Accent);
        assert_eq!(meter_band(-6.0), MeterBand::Accent);
        assert_eq!(meter_band(-5.9), MeterBand::Record);
        assert_eq!(meter_fraction(0.0), 1.0);
        assert_eq!(meter_fraction(-60.0), 0.0);
        assert_eq!(meter_fraction(f32::NEG_INFINITY), 0.0);
        assert!((meter_fraction(-30.0) - 0.5).abs() < 1e-6);
    }
}
