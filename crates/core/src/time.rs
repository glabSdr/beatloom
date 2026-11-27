//! Musical time: ticks, bars, swing, sample conversion. 4/4 only (see docs/assumptions.md).

/// Ticks per quarter note.
pub const PPQ: u32 = 96;
pub const BEATS_PER_BAR: u32 = 4;
pub const TICKS_PER_BAR: u32 = PPQ * BEATS_PER_BAR;
pub const TICKS_PER_16TH: u32 = PPQ / 4;
pub const BPM_MIN: f64 = 20.0;
pub const BPM_MAX: f64 = 999.0;
/// Lowest / highest pitch editable in the piano roll (C0 / B8, with C4 = 60).
pub const PITCH_MIN: u8 = 12;
pub const PITCH_MAX: u8 = 119;
/// Root pitch of every instrument (C4).
pub const ROOT_PITCH: u8 = 60;

pub fn clamp_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() {
        bpm.clamp(BPM_MIN, BPM_MAX)
    } else {
        120.0
    }
}

/// Audio samples per tick.
pub fn samples_per_tick(bpm: f64, sample_rate: f64) -> f64 {
    sample_rate * 60.0 / (clamp_bpm(bpm) * PPQ as f64)
}

pub fn ticks_to_seconds(ticks: f64, bpm: f64) -> f64 {
    ticks * 60.0 / (clamp_bpm(bpm) * PPQ as f64)
}

/// Swing: delay every off-beat 16th by `swing * half a 16th`.
pub fn swing_offset(tick: u32, swing: f32) -> f64 {
    let s = if swing.is_finite() { swing.clamp(0.0, 1.0) } else { 0.0 };
    if s > 0.0 && tick % (2 * TICKS_PER_16TH) == TICKS_PER_16TH {
        s as f64 * (TICKS_PER_16TH as f64 / 2.0)
    } else {
        0.0
    }
}

/// Snap a tick position down to a grid of `grid` ticks (`0` or `1` = no snap).
pub fn snap_tick(tick: u32, grid: u32) -> u32 {
    let g = grid.max(1);
    tick / g * g
}

/// 1-based (bar, beat, sixteenth) for display.
pub fn bar_beat(tick: f64) -> (u32, u32, u32) {
    let t = tick.max(0.0) as u64;
    let bar = t / TICKS_PER_BAR as u64;
    let beat = (t % TICKS_PER_BAR as u64) / PPQ as u64;
    let six = (t % PPQ as u64) / TICKS_PER_16TH as u64;
    (bar as u32 + 1, beat as u32 + 1, six as u32 + 1)
}

/// Note name, e.g. 60 → "C4".
pub fn note_name(pitch: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[(pitch % 12) as usize], pitch as i32 / 12 - 1)
}

pub fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(TICKS_PER_BAR, 384);
        let spt = samples_per_tick(120.0, 48_000.0);
        assert!((spt * PPQ as f64 - 24_000.0).abs() < 1e-9);
        assert_eq!(bar_beat(0.0), (1, 1, 1));
        assert_eq!(bar_beat(384.0 + 96.0 + 24.0), (2, 2, 2));
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(PITCH_MIN), "C0");
        assert_eq!(note_name(PITCH_MAX), "B8");
    }

    #[test]
    fn swing_only_offbeats() {
        assert_eq!(swing_offset(0, 1.0), 0.0);
        assert_eq!(swing_offset(24, 1.0), 12.0);
        assert_eq!(swing_offset(24, 0.5), 6.0);
        assert_eq!(swing_offset(48, 1.0), 0.0);
        assert_eq!(swing_offset(24, f32::NAN), 0.0);
    }

    /// gap-48: snapping a tick position down to a grid (1 = no snap).
    #[test]
    fn snap_to_grid() {
        assert_eq!(snap_tick(500, TICKS_PER_BAR), 384);
        assert_eq!(snap_tick(500, PPQ), 480);
        assert_eq!(snap_tick(500, TICKS_PER_16TH), 480);
        assert_eq!(snap_tick(503, TICKS_PER_16TH), 480);
        assert_eq!(snap_tick(503, 1), 503);
        assert_eq!(snap_tick(503, 0), 503, "0 behaves like no snap");
    }

    #[test]
    fn bpm_extremes_clamped() {
        assert_eq!(clamp_bpm(5.0), 20.0);
        assert_eq!(clamp_bpm(5000.0), 999.0);
        assert_eq!(clamp_bpm(f64::NAN), 120.0);
    }
}
