//! Browser → Playlist drag and drop as a pointer-event state machine (no HTML5 drag events:
//! they are unreliable across the desktop webviews, see `docs/decisions.md`).
//!
//! IDLE ──mousedown on an audio entry──► PENDING ──moved > 5 px──► DRAGGING ──release on a lane──► drop
//!   ▲          │ mouseup (a click: audition)            │ Escape / mouseup elsewhere / buttons released
//!   └──────────┴────────────────────────────────────────┘ (cancel: nothing changes)
//!
//! The dragged file is tracked by its path (its id), never by its index in the Browser list,
//! so re-filtering the list mid-drag does not affect it.

use std::path::{Path, PathBuf};

/// Pointer travel (px) that turns a press into a drag; less is a click.
pub const DRAG_THRESHOLD_PX: f64 = 5.0;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// Pressed on an entry; not yet a drag.
    Pending { path: PathBuf, x0: f64, y0: f64 },
    /// Dragging `path`. `audio` is false for files the project cannot import.
    Dragging { path: PathBuf, audio: bool },
}

/// Where a drop would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropTarget {
    /// 0-based track; equal to the track count for the "new track" row below the last lane.
    pub track: u32,
    /// Snapped start in ticks.
    pub tick: u32,
    pub new_track: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DndState {
    pub phase: Phase,
    /// Pointer position (client px), for the ghost chip.
    pub pointer: (f64, f64),
    /// Hovered drop target (None = outside every lane: drop disabled).
    pub target: Option<DropTarget>,
    /// Duration of the dragged file (seconds), once probed.
    pub duration: Option<f64>,
    /// The press became a drag: swallow the click event that may follow the release.
    suppress_click: bool,
}

impl DndState {
    /// Mousedown on a Browser file entry.
    pub fn press(&mut self, path: PathBuf, x: f64, y: f64) {
        *self = DndState { phase: Phase::Pending { path, x0: x, y0: y }, pointer: (x, y), ..DndState::default() };
    }

    /// Pointer moved (client px). `buttons_held` false means the button was released somewhere we
    /// did not see (outside the window): treat it as a cancel. Returns true when the phase changed.
    pub fn moved(&mut self, x: f64, y: f64, buttons_held: bool) -> bool {
        self.pointer = (x, y);
        if !buttons_held && self.phase != Phase::Idle {
            self.cancel();
            return true;
        }
        if let Phase::Pending { path, x0, y0 } = &self.phase {
            if (x - x0).hypot(y - y0) > DRAG_THRESHOLD_PX {
                let audio = beatloom_core::sample::is_supported(path);
                self.phase = Phase::Dragging { path: path.clone(), audio };
                self.suppress_click = true;
                return true;
            }
        }
        false
    }

    /// The playlist reports what is under the pointer (None = outside the lanes).
    pub fn hover(&mut self, target: Option<DropTarget>) {
        if matches!(self.phase, Phase::Dragging { .. }) {
            self.target = target;
        }
    }

    pub fn dragging(&self) -> Option<&Path> {
        match &self.phase {
            Phase::Dragging { path, .. } => Some(path),
            _ => None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// A drop would be accepted right now.
    pub fn can_drop(&self) -> bool {
        matches!(self.phase, Phase::Dragging { audio: true, .. }) && self.target.is_some()
    }

    /// Mouse released over the lanes: returns the drop to perform (if valid) and goes IDLE.
    pub fn release_on_lanes(&mut self) -> Option<(PathBuf, DropTarget)> {
        let out = match (&self.phase, self.target) {
            (Phase::Dragging { path, audio: true }, Some(t)) => Some((path.clone(), t)),
            _ => None,
        };
        self.end();
        out
    }

    /// Mouse released over another drop zone (the channel rack): the dragged audio file, if any.
    pub fn release_on_rack(&mut self) -> Option<PathBuf> {
        let out = match &self.phase {
            Phase::Dragging { path, audio: true } => Some(path.clone()),
            _ => None,
        };
        self.end();
        out
    }

    /// Escape, or release anywhere else: back to IDLE, nothing happens.
    pub fn cancel(&mut self) {
        self.end();
    }

    fn end(&mut self) {
        let suppress = self.suppress_click;
        *self = DndState { pointer: self.pointer, suppress_click: suppress, ..DndState::default() };
    }

    /// The Browser entry's click handler asks whether to audition. False right after a drag.
    pub fn take_click(&mut self) -> bool {
        !std::mem::take(&mut self.suppress_click)
    }
}

/// Track-lane geometry for hit-testing (coordinates relative to the lanes' top-left corner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneGeom {
    pub px_per_tick: f64,
    pub track_h: f64,
    pub tracks: u32,
    pub max_tracks: u32,
    /// Snap grid in ticks (1 = off).
    pub snap: u32,
}

/// (x, y) → drop target, snapped like an item move (nearest grid line; Alt = free).
/// The row just below the last lane means "new track" while tracks can still be added.
pub fn hit_test(x: f64, y: f64, g: &LaneGeom, alt: bool) -> Option<DropTarget> {
    if !(x.is_finite() && y.is_finite()) || x < 0.0 || y < 0.0 || g.px_per_tick <= 0.0 {
        return None;
    }
    let row = (y / g.track_h).floor() as u32;
    let new_track = row == g.tracks && g.tracks < g.max_tracks;
    if row >= g.tracks && !new_track {
        return None;
    }
    let ticks = x / g.px_per_tick;
    let tick = if alt { ticks.round() as u32 } else { crate::views::items::snap_near(ticks, g.snap) };
    Some(DropTarget { track: row, tick, new_track })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: f64 = 384.0;

    fn geom() -> LaneGeom {
        // 44 px per bar (zoom 1), 34 px lanes, 8 tracks, 1/16 snap.
        LaneGeom { px_per_tick: 44.0 / BAR, track_h: 34.0, tracks: 8, max_tracks: 64, snap: 24 }
    }

    fn wav() -> PathBuf {
        PathBuf::from("/samples/vocal ♪.wav")
    }

    #[test]
    fn press_then_small_move_stays_a_click() {
        let mut d = DndState::default();
        d.press(wav(), 100.0, 100.0);
        assert!(!d.moved(103.0, 103.0, true), "4.2 px: under the threshold");
        assert!(matches!(d.phase, Phase::Pending { .. }));
        d.cancel(); // mouseup anywhere
        assert_eq!(d.phase, Phase::Idle);
        assert!(d.take_click(), "a plain click still auditions");
        assert!(d.release_on_lanes().is_none(), "and creates no item");
    }

    #[test]
    fn crossing_the_threshold_starts_a_drag_and_swallows_the_click() {
        let mut d = DndState::default();
        d.press(wav(), 100.0, 100.0);
        assert!(d.moved(104.0, 104.0, true), "5.7 px: a drag");
        assert_eq!(d.dragging(), Some(wav().as_path()));
        assert!(!d.can_drop(), "not over a lane yet");
        d.cancel();
        assert!(!d.take_click(), "the click after a drag does not audition");
        assert!(d.take_click(), "only once");
    }

    #[test]
    fn drop_on_a_lane_yields_path_and_target_then_idle() {
        let mut d = DndState::default();
        d.press(wav(), 0.0, 0.0);
        d.moved(50.0, 0.0, true);
        let t = hit_test(4.25 * 44.0, 2.5 * 34.0, &geom(), false);
        d.hover(t);
        assert!(d.can_drop());
        let (p, t) = d.release_on_lanes().unwrap();
        assert_eq!(p, wav());
        assert_eq!((t.track, t.tick), (2, (4.25 * BAR) as u32), "Track 3, bar 5.25 (ruler label 5)");
        assert_eq!(d.phase, Phase::Idle);
    }

    #[test]
    fn outside_lanes_and_escape_do_nothing() {
        let mut d = DndState::default();
        d.press(wav(), 0.0, 0.0);
        d.moved(50.0, 0.0, true);
        d.hover(hit_test(-3.0, 10.0, &geom(), false));
        assert!(!d.can_drop());
        assert!(d.release_on_lanes().is_none(), "drop outside all lanes: nothing");
        d.press(wav(), 0.0, 0.0);
        d.moved(50.0, 0.0, true);
        d.hover(hit_test(10.0, 10.0, &geom(), false));
        d.cancel(); // Escape
        assert_eq!(d.phase, Phase::Idle);
        assert!(d.release_on_lanes().is_none());
        // Button released outside the window: the next move cancels.
        d.press(wav(), 0.0, 0.0);
        d.moved(50.0, 0.0, true);
        assert!(d.moved(60.0, 0.0, false));
        assert_eq!(d.phase, Phase::Idle);
    }

    #[test]
    fn non_audio_files_cannot_be_dropped() {
        let mut d = DndState::default();
        d.press(PathBuf::from("/samples/readme.txt"), 0.0, 0.0);
        d.moved(20.0, 0.0, true);
        d.hover(hit_test(10.0, 10.0, &geom(), false));
        assert!(d.dragging().is_some() && !d.can_drop(), "ghost shows invalid");
        assert!(d.release_on_lanes().is_none());
        d.press(PathBuf::from("/samples/readme.txt"), 0.0, 0.0);
        d.moved(20.0, 0.0, true);
        assert!(d.release_on_rack().is_none());
    }

    #[test]
    fn the_dragged_entry_is_tracked_by_path_not_list_index() {
        // The Browser list is re-filtered mid-drag (search box): nothing in the state refers to it.
        let mut d = DndState::default();
        d.press(wav(), 0.0, 0.0);
        d.moved(20.0, 0.0, true);
        let browser_list_after_filter: Vec<PathBuf> = vec![PathBuf::from("/samples/other.wav")];
        assert!(!browser_list_after_filter.contains(&wav()));
        d.hover(hit_test(10.0, 10.0, &geom(), false));
        assert_eq!(d.release_on_lanes().unwrap().0, wav());
    }

    #[test]
    fn hit_testing_lanes_snap_and_edges() {
        let g = geom();
        // Snap 1/16 = 24 ticks = 2.75 px: nearest grid line.
        assert_eq!(hit_test(2.0, 0.0, &g, false).unwrap().tick, 24);
        assert_eq!(hit_test(1.0, 0.0, &g, false).unwrap().tick, 0);
        assert_eq!(hit_test(2.0, 0.0, &g, true).unwrap().tick, 17, "Alt: free");
        // Last pixel row of the last lane is still that lane.
        let last = hit_test(10.0, 8.0 * 34.0 - 0.5, &g, false).unwrap();
        assert_eq!((last.track, last.new_track), (7, false));
        // The row below adds a track; further down is outside.
        let below = hit_test(10.0, 8.0 * 34.0 + 1.0, &g, false).unwrap();
        assert_eq!((below.track, below.new_track), (8, true));
        assert!(hit_test(10.0, 9.0 * 34.0 + 1.0, &g, false).is_none());
        // No new-track row once the track limit is reached.
        assert!(hit_test(10.0, 8.0 * 34.0 + 1.0, &LaneGeom { max_tracks: 8, ..g }, false).is_none());
        assert!(hit_test(f64::NAN, 1.0, &g, false).is_none());
    }

    #[test]
    fn rapid_successive_drags_are_independent() {
        let mut d = DndState::default();
        for i in 0..20 {
            let p = PathBuf::from(format!("/s/{i}.wav"));
            d.press(p.clone(), 0.0, 0.0);
            d.moved(30.0, 0.0, true);
            d.hover(hit_test(10.0, 10.0, &geom(), false));
            assert_eq!(d.release_on_lanes().unwrap().0, p);
        }
    }
}
