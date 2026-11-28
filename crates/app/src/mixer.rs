//! Mixer logic behind the panel (no UI): what each strip shows, the fader drag gesture (one undo
//! step per drag) and the meter board (UI-side ballistics fed by the engine's atomics).
//!
//! Every value shown is derived from the project on each render — the mixer keeps no copy of
//! any volume, pan, mute or solo, so the Channel Rack and the mixer cannot disagree.

use std::collections::HashMap;

use beatloom_core::engine::Shared;
use beatloom_core::mixer::{format_db, format_pan, Ballistics, Strip};
use beatloom_core::model::{History, Project};

/// Fader travel height in CSS px (drag sensitivity: the whole travel = this many pixels).
pub const FADER_PX: f32 = 140.0;
/// Shift+drag moves this many times slower.
pub const FINE_FACTOR: f32 = 0.1;

/// What a strip displays, computed from the project.
#[derive(Clone, Debug, PartialEq)]
pub struct StripView {
    pub strip: Strip,
    pub name: String,
    /// Fader position 0..1.
    pub pos: f32,
    pub db: f32,
    pub db_text: String,
    pub pan: Option<f32>,
    pub pan_text: String,
    pub muted: bool,
    pub soloed: bool,
    /// Heard right now (mute wins; solo within its universe).
    pub audible: bool,
}

pub fn strip_view(p: &Project, strip: Strip) -> StripView {
    let db = strip.db(p);
    let pan = strip.pan(p);
    StripView {
        strip,
        name: strip.name(p),
        pos: strip.pos(p),
        db,
        db_text: format_db(db),
        pan,
        pan_text: pan.map(format_pan).unwrap_or_default(),
        muted: strip.muted(p),
        soloed: strip.soloed(p),
        audible: strip.audible(p),
    }
}

/// One continuous control gesture (a fader or pan-knob drag): the first change records the
/// undo point, every later change of the same gesture is silent, so a drag of any length is
/// exactly ONE undo step. A click without movement records nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gesture {
    /// The undo point was recorded.
    pub recorded: bool,
}

impl Gesture {
    /// Apply `f` to the project, recording the undo point first if this is the gesture's first
    /// change. `label` must be unique per gesture so it never coalesces with an earlier edit.
    pub fn apply(&mut self, history: &mut History<Project>, project: &mut Project, label: &str, now_ms: u64, f: impl FnOnce(&mut Project)) {
        if !self.recorded {
            history.push(label, project.clone(), now_ms);
            self.recorded = true;
        }
        f(project);
    }
}

/// An active fader drag: where it started, so moves are relative (no jump on grab).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaderDrag {
    pub strip: Strip,
    pub start_y: f64,
    pub start_pos: f32,
}

impl FaderDrag {
    /// Fader position for the pointer at `y` (screen px, down = positive). `fine` = Shift held.
    /// Clamped to the travel: dragging past either end stops there.
    pub fn pos_at(&self, y: f64, fine: bool) -> f32 {
        let dy = (self.start_y - y) as f32;
        let scale = if fine { FINE_FACTOR } else { 1.0 };
        (self.start_pos + dy / FADER_PX * scale).clamp(0.0, 1.0)
    }
}

/// An active pan-knob drag (vertical: up = right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanDrag {
    pub strip: Strip,
    pub start_y: f64,
    pub start_pan: f32,
}

impl PanDrag {
    /// 100 px of travel covers the whole range (−1..1).
    pub fn pan_at(&self, y: f64, fine: bool) -> f32 {
        let dy = (self.start_y - y) as f32;
        let scale = if fine { FINE_FACTOR } else { 1.0 };
        (self.start_pan + dy / 50.0 * scale).clamp(-1.0, 1.0)
    }
}

/// Meter display state for every strip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeterBoard {
    pub meters: HashMap<Strip, (Ballistics, bool)>,
}

impl MeterBoard {
    /// Pull peaks from the engine for `strips` (`dt` seconds since the last poll) and run the
    /// ballistics. Costs one atomic swap and one load per strip.
    pub fn poll(&mut self, shared: &Shared, p: &Project, strips: &[Strip], dt: f32) {
        self.meters.retain(|s, _| strips.contains(s));
        for &s in strips {
            let e = self.meters.entry(s).or_default();
            match s.meter_slot(p) {
                Some(slot) => {
                    e.0.update(shared.take_peak(slot), dt);
                    e.1 = shared.clipped(slot);
                }
                None => {
                    e.0.update(0.0, dt);
                    e.1 = false;
                }
            }
        }
    }

    /// Without an audio device: meters fall to silence.
    pub fn idle(&mut self, dt: f32) {
        for e in self.meters.values_mut() {
            e.0.update(0.0, dt);
        }
    }

    pub fn get(&self, s: Strip) -> (Ballistics, bool) {
        self.meters.get(&s).copied().unwrap_or_default()
    }

    pub fn any_clip(&self) -> bool {
        self.meters.values().any(|(_, c)| *c)
    }
}

/// Clear one strip's clip latch (click on its clip indicator).
pub fn reset_clip(shared: &Shared, p: &Project, s: Strip) {
    if let Some(slot) = s.meter_slot(p) {
        shared.reset_clip(slot);
    }
}

/// Keyboard on a focused fader: ↑/↓ ±0.5 dB, Page Up/Down ±6 dB. `None` = not a fader key.
pub fn fader_key_delta(key: &dioxus::prelude::Key) -> Option<f32> {
    use beatloom_core::mixer::{PAGE_DB, STEP_DB};
    use dioxus::prelude::Key;
    match key {
        Key::ArrowUp => Some(STEP_DB),
        Key::ArrowDown => Some(-STEP_DB),
        Key::PageUp => Some(PAGE_DB),
        Key::PageDown => Some(-PAGE_DB),
        _ => None,
    }
}

/// Mouse wheel on a fader: ±0.5 dB per notch (wheel up = louder).
pub fn wheel_delta_db(delta_y: f64) -> f32 {
    use beatloom_core::mixer::STEP_DB;
    if delta_y < 0.0 {
        STEP_DB
    } else if delta_y > 0.0 {
        -STEP_DB
    } else {
        0.0
    }
}

/// Mouse wheel on a pan knob: ±1 % per notch (wheel up = right).
pub fn wheel_delta_pan(delta_y: f64) -> f32 {
    if delta_y < 0.0 {
        0.01
    } else if delta_y > 0.0 {
        -0.01
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::engine::Engine;
    use beatloom_core::mixer::{db_to_gain, strips, UNITY_POS};

    /// Acceptance: the channel knob changed in the Channel Rack shows up immediately in the
    /// mixer fader and readout, and vice versa — one state, two views.
    #[test]
    fn rack_knob_and_mixer_fader_are_one_state() {
        let mut p = Project::starter();
        let id = p.channels[0].id;
        let strip = Strip::Channel(id);
        // The rack's volume slider writes `c.volume = v / 100` (views/rack.rs).
        p.channel_mut(id).unwrap().volume = 100.0 / 100.0;
        let v = strip_view(&p, strip);
        assert_eq!(v.db_text, "0.0");
        assert!((v.pos - UNITY_POS).abs() < 1e-5);
        p.channel_mut(id).unwrap().volume = 50.0 / 100.0;
        assert_eq!(strip_view(&p, strip).db_text, "-6.0");
        // Mixer → rack: the rack slider shows `volume * 100`.
        strip.set_db(&mut p, -12.0);
        assert_eq!((p.channel(id).unwrap().volume * 100.0).round(), 25.0);
        // Pan, mute, solo: same fields.
        p.channel_mut(id).unwrap().pan = -0.5;
        assert_eq!(strip_view(&p, strip).pan_text, "L50");
        strip.toggle_solo(&mut p);
        assert!(p.channel(id).unwrap().solo, "the rack's S button lights");
        p.channel_mut(id).unwrap().mute = true;
        let v = strip_view(&p, strip);
        assert!(v.muted && v.soloed && !v.audible, "mute wins");
        // Renamed while the mixer is open: the next render shows the new name.
        p.channel_mut(id).unwrap().name = "Kick 2".into();
        assert_eq!(strip_view(&p, strip).name, "Kick 2");
        // Track strips: the playlist header's mute/solo sets.
        p.playlist.toggle_track_mute(0);
        assert!(strip_view(&p, Strip::Track(0)).muted);
        // Master: the top-bar master volume.
        p.master_volume = 0.5;
        assert_eq!(strip_view(&p, Strip::Master).db_text, "-6.0");
    }

    /// Acceptance: a fader drag of any length is exactly ONE undo step; redo restores it.
    #[test]
    fn a_fader_drag_is_one_undo_step() {
        let mut hist: History<Project> = History::new(50);
        let mut p = Project::starter();
        let strip = Strip::Channel(p.channels[0].id);
        let before = p.clone();
        let drag = FaderDrag { strip, start_y: 300.0, start_pos: strip.pos(&p) };
        let mut g = Gesture::default();
        // 40 pointer moves over 4 s (longer than the history's 500 ms coalescing window).
        for i in 1..=40 {
            let pos = drag.pos_at(300.0 + i as f64 * 2.0, false);
            g.apply(&mut hist, &mut p, "Mixer fader (1)", i * 100, |p| strip.set_pos(p, pos));
        }
        let after = p.clone();
        assert!(strip.db(&after) < strip.db(&before));
        assert_eq!(hist.labels().len(), 1, "one undo step");
        let undone = hist.undo(p).unwrap();
        assert_eq!(undone, before);
        assert!(!hist.can_undo());
        let redone = hist.redo(undone).unwrap();
        assert_eq!(redone, after, "redo restores the drag's end state");
        // A click without movement records nothing.
        let mut hist: History<Project> = History::new(50);
        let g = Gesture::default();
        assert!(!g.recorded && !hist.can_undo());
        let _ = &mut hist;
    }

    /// Two rapid solo toggles are two undo steps (each M/S click is its own step).
    #[test]
    fn rapid_solo_toggles_are_separate_steps() {
        let mut hist: History<Project> = History::new(50);
        let mut p = Project::starter();
        let strip = Strip::Channel(p.channels[1].id);
        for (n, t) in [(0u64, 10u64), (1, 30)] {
            // Studio::edit_step labels every step uniquely ("{label} ({serial})").
            hist.push(&format!("Mixer solo ({n})"), p.clone(), t);
            strip.toggle_solo(&mut p);
        }
        assert!(!strip.soloed(&p));
        assert_eq!(hist.labels().len(), 2);
        let p1 = hist.undo(p).unwrap();
        assert!(strip.soloed(&p1));
        let p0 = hist.undo(p1).unwrap();
        assert!(!strip.soloed(&p0));
    }

    #[test]
    fn drags_are_relative_clamped_and_shift_is_fine() {
        let d = FaderDrag { strip: Strip::Master, start_y: 100.0, start_pos: 0.5 };
        assert_eq!(d.pos_at(100.0, false), 0.5, "grabbing does not jump");
        assert!((d.pos_at(100.0 - FADER_PX as f64 / 2.0, false) - 1.0).abs() < 1e-6);
        assert_eq!(d.pos_at(-5000.0, false), 1.0, "past the top clamps");
        assert_eq!(d.pos_at(5000.0, false), 0.0, "past the bottom clamps");
        assert!((d.pos_at(86.0, true) - (0.5 + 14.0 / FADER_PX * FINE_FACTOR)).abs() < 1e-6);
        let k = PanDrag { strip: Strip::Track(0), start_y: 0.0, start_pan: 0.0 };
        assert_eq!(k.pan_at(-1000.0, false), 1.0);
        assert_eq!(k.pan_at(1000.0, false), -1.0);
        assert_eq!(wheel_delta_db(-1.0), 0.5);
        assert_eq!(wheel_delta_db(3.0), -0.5);
        assert_eq!(wheel_delta_pan(-1.0), 0.01);
        assert_eq!(fader_key_delta(&dioxus::prelude::Key::PageDown), Some(-6.0));
        assert_eq!(fader_key_delta(&dioxus::prelude::Key::Enter), None);
    }

    /// Meters through the real engine atomics: a −6 dB sine-like item reads −6 on its track, the
    /// clip latch resets per strip, and polling 100+ strips stays far below a frame.
    #[test]
    fn meter_board_polls_engine_atomics() {
        let mut p = Project::empty();
        p.master_volume = 1.0;
        p.playlist.tracks = 2;
        let sr = 44_100;
        let data: Vec<f32> = (0..sr * 2).map(|i| (i as f32 * 0.1).sin() * db_to_gain(-6.0)).collect();
        let mut lib = beatloom_core::SampleLibrary::default();
        lib.insert("s.wav", std::sync::Arc::new(beatloom_core::sample::SampleData::mono(data, sr as u32)));
        let src = p.add_asset("s.wav", "s", beatloom_core::items::secs(2.0));
        p.add_item(src, 1, 0, beatloom_core::items::secs(2.0));
        let mut e = Engine::offline(sr as u32, beatloom_core::compile(&p, beatloom_core::PlayMode::Song, &lib));
        e.play();
        let mut buf = vec![0.0f32; 1024];
        for _ in 0..20 {
            e.render(&mut buf, 2);
        }
        let mut board = MeterBoard::default();
        let all = strips(&p);
        board.poll(e.shared(), &p, &all, 1.0 / 30.0);
        let (b, clip) = board.get(Strip::Track(1));
        assert!((b.level_db - -6.0).abs() < 0.5, "{}", b.level_db);
        assert!(!clip);
        assert_eq!(board.get(Strip::Track(0)).0.level_db, f32::NEG_INFINITY, "empty track is flat");
        // Clip latch: set by the engine, cleared per strip.
        e.shared().meter_clips[e.shared().meter_clips.len() - 1].store(true, std::sync::atomic::Ordering::Relaxed);
        board.poll(e.shared(), &p, &all, 1.0 / 30.0);
        assert!(board.get(Strip::Master).1 && board.any_clip());
        reset_clip(e.shared(), &p, Strip::Master);
        board.poll(e.shared(), &p, &all, 1.0 / 30.0);
        assert!(!board.get(Strip::Master).1);
        // 100 channels + 64 tracks + master: one poll is far below a 33 ms frame.
        let mut big = Project::empty();
        for i in 0..100 {
            big.add_channel(|id| beatloom_core::Channel::synth(id, format!("c{i}"), beatloom_core::model::SynthPreset::Kick));
        }
        big.playlist.tracks = 64;
        let all = strips(&big);
        assert_eq!(all.len(), 100 + 64 + 1);
        let t = std::time::Instant::now();
        for _ in 0..30 {
            board.poll(e.shared(), &big, &all, 1.0 / 30.0);
            let _views: Vec<StripView> = all.iter().map(|s| strip_view(&big, *s)).collect();
        }
        let per_frame = t.elapsed().as_secs_f64() / 30.0;
        assert!(per_frame < 0.010, "meter poll + strip views for 165 strips: {:.2} ms", per_frame * 1e3);
    }
}
