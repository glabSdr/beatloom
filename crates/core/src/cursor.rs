//! The edit cursor (REAPER's two-cursor model, see `docs/decisions.md`):
//!
//! * **Edit cursor** — a time in seconds, the single source of truth for where splits,
//!   pastes and recordings happen. Session state: never saved in the project.
//! * **Playhead** — exists only while playing. Play starts at the edit cursor; Stop returns
//!   the playhead to it (REAPER User Guide §12.15 "Play/Stop Cursor Options").
//!
//! Everything here is pure: snapping, keyboard steps, clamping and parsing typed positions.

use crate::time::{clamp_bpm, PPQ, TICKS_PER_BAR};

/// Seconds per tick at `bpm`.
pub fn secs_per_tick(bpm: f64) -> f64 {
    60.0 / (clamp_bpm(bpm) * PPQ as f64)
}

pub fn secs_to_ticks(secs: f64, bpm: f64) -> f64 {
    secs / secs_per_tick(bpm)
}

pub fn ticks_to_secs(ticks: f64, bpm: f64) -> f64 {
    ticks * secs_per_tick(bpm)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditCursor {
    /// Seconds from the project start.
    pub secs: f64,
}

impl Default for EditCursor {
    fn default() -> Self {
        EditCursor { secs: 0.0 }
    }
}

impl EditCursor {
    pub fn ticks(&self, bpm: f64) -> f64 {
        secs_to_ticks(self.secs, bpm)
    }

    /// Place at `secs` (a click), snapped to the nearest grid line of `snap_ticks`
    /// (`snap_ticks <= 1` = no snap: the exact time), clamped to `[0, end_secs]`.
    pub fn place(secs: f64, snap_ticks: u32, bpm: f64, end_secs: f64) -> EditCursor {
        let secs = if secs.is_finite() { secs } else { 0.0 };
        let t = if snap_ticks > 1 {
            let q = snap_ticks as f64;
            ticks_to_secs((secs_to_ticks(secs, bpm) / q).round() * q, bpm)
        } else {
            secs
        };
        EditCursor { secs: clamp_to(t, end_secs) }
    }

    /// Left / Right: to the previous / next grid line of `snap_ticks` (from a position between
    /// lines, the nearest line in that direction). Snap off moves by a 1/16.
    pub fn step(self, forward: bool, snap_ticks: u32, bpm: f64, end_secs: f64) -> EditCursor {
        let q = if snap_ticks > 1 { snap_ticks } else { crate::time::TICKS_PER_16TH } as f64;
        self.step_by(forward, q, bpm, end_secs)
    }

    /// Ctrl+Left / Ctrl+Right: previous / next bar line.
    pub fn bar_step(self, forward: bool, bpm: f64, end_secs: f64) -> EditCursor {
        self.step_by(forward, TICKS_PER_BAR as f64, bpm, end_secs)
    }

    fn step_by(self, forward: bool, q: f64, bpm: f64, end_secs: f64) -> EditCursor {
        let k = secs_to_ticks(self.secs, bpm) / q;
        // A position within a hair of a line counts as on it (float noise from seconds ↔ ticks).
        let on_line = (k - k.round()).abs() < 1e-6;
        let next = if forward {
            if on_line { k.round() + 1.0 } else { k.ceil() }
        } else if on_line {
            k.round() - 1.0
        } else {
            k.floor()
        };
        EditCursor { secs: clamp_to(ticks_to_secs(next * q, bpm), end_secs) }
    }

    /// Home.
    pub fn home() -> EditCursor {
        EditCursor { secs: 0.0 }
    }

    /// End: the project end.
    pub fn end(end_secs: f64) -> EditCursor {
        EditCursor { secs: end_secs.max(0.0) }
    }
}

fn clamp_to(t: f64, end_secs: f64) -> f64 {
    let end = if end_secs.is_finite() { end_secs.max(0.0) } else { 0.0 };
    if t.is_finite() { t.clamp(0.0, end) } else { 0.0 }
}

/// Parse a typed position (the transport readout): `"5"` (bar 5), `"5.3"` (bar 5 beat 3),
/// `"5.3.2"` / `"5:3:02"` (bar, beat, 1/16 step — the readout's own format), or seconds with an
/// `s` suffix: `"12.5s"`, `"12.5 s"`. All 1-based musical fields. Returns seconds (unclamped,
/// may be negative for `"0"`-style input); `None` for anything else.
pub fn parse_position(input: &str, bpm: f64) -> Option<f64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(num) = s.strip_suffix('s').or_else(|| s.strip_suffix('S')) {
        let v: f64 = num.trim().parse().ok()?;
        return v.is_finite().then_some(v);
    }
    let parts: Vec<&str> = s.split(['.', ':']).collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit() || c == '-')) {
        return None;
    }
    let nums: Vec<i64> = parts.iter().map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let bar = nums[0];
    let beat = nums.get(1).copied().unwrap_or(1);
    let step = nums.get(2).copied().unwrap_or(1);
    if !(1..=4).contains(&beat) || !(1..=4).contains(&step) {
        return None;
    }
    let ticks = (bar - 1) as f64 * TICKS_PER_BAR as f64 + (beat - 1) as f64 * PPQ as f64 + (step - 1) as f64 * crate::time::TICKS_PER_16TH as f64;
    Some(ticks_to_secs(ticks, bpm))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BPM: f64 = 120.0; // bar = 2 s, beat = 0.5 s, 1/16 = 0.125 s

    #[test]
    fn ruler_click_snaps_or_lands_exactly() {
        // Ruler label "5" = bar 5 = 8 s; "5.25" bars = a quarter bar in = 8.5 s.
        let click = 8.5 + 0.03; // a little off the grid
        assert_eq!(EditCursor::place(click, 24, BPM, 100.0).secs, 8.5, "snap 1/16");
        assert_eq!(EditCursor::place(click, 1, BPM, 100.0).secs, click, "snap off: exact");
        assert_eq!(EditCursor::place(-3.0, 24, BPM, 100.0).secs, 0.0, "clamped at 0");
        assert_eq!(EditCursor::place(500.0, 24, BPM, 100.0).secs, 100.0, "clamped at the end");
        assert_eq!(EditCursor::place(f64::NAN, 24, BPM, 100.0).secs, 0.0);
    }

    #[test]
    fn keyboard_steps_snap_bar_and_clamp() {
        let c = EditCursor { secs: 2.0 };
        assert_eq!(c.step(true, 24, BPM, 100.0).secs, 2.125, "Right: one 1/16");
        assert_eq!(c.step(false, 24, BPM, 100.0).secs, 1.875);
        assert_eq!(EditCursor { secs: 2.05 }.step(true, 24, BPM, 100.0).secs, 2.125, "from between lines: the next line");
        assert_eq!(EditCursor { secs: 2.05 }.step(false, 24, BPM, 100.0).secs, 2.0);
        assert_eq!(c.bar_step(true, BPM, 100.0).secs, 4.0, "Ctrl+Right: one bar");
        assert_eq!(EditCursor { secs: 3.0 }.bar_step(false, BPM, 100.0).secs, 2.0);
        assert_eq!(EditCursor { secs: 0.0 }.step(false, 24, BPM, 100.0).secs, 0.0, "clamp at start");
        assert_eq!(EditCursor { secs: 9.9 }.bar_step(true, BPM, 10.0).secs, 10.0, "clamp at end");
        assert_eq!(c.step(true, 384, BPM, 100.0).secs, 4.0, "snap = bar");
        assert_eq!(EditCursor::home().secs, 0.0);
        assert_eq!(EditCursor::end(42.0).secs, 42.0);
        // Many steps in a row stay exactly on the grid (no drift).
        let mut c = EditCursor::home();
        for _ in 0..1000 {
            c = c.step(true, 24, BPM, 1e6);
        }
        assert!((c.secs - 125.0).abs() < 1e-9);
    }

    #[test]
    fn typed_positions() {
        assert_eq!(parse_position("5.3", BPM), Some(9.0), "bar 5 beat 3");
        assert_eq!(parse_position("5", BPM), Some(8.0));
        assert_eq!(parse_position(" 1:1:01 ", BPM), Some(0.0), "the readout's own format");
        assert_eq!(parse_position("2.2.3", BPM), Some(2.0 + 0.5 + 0.25));
        assert_eq!(parse_position("12.5s", BPM), Some(12.5), "seconds need the s suffix");
        assert_eq!(parse_position("12.5 s", BPM), Some(12.5));
        for bad in ["abc", "", "5.7", "5.3.9", "1.2.3.4", "5..3", "s", "x s", "5,3"] {
            assert_eq!(parse_position(bad, BPM), None, "{bad:?}");
        }
        // Negative / huge are returned as typed; the caller clamps via `place`.
        assert_eq!(parse_position("-3", BPM), Some(-8.0));
        assert_eq!(EditCursor::place(parse_position("99999", BPM).unwrap(), 24, BPM, 60.0).secs, 60.0);
    }
}
