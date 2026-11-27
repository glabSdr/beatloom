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

/// Scales for piano-roll highlighting (FL Piano roll › View › Helpers / Snap to scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Major,
    Minor,
    HarmonicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl Scale {
    pub const ALL: [Scale; 10] = [
        Scale::Major,
        Scale::Minor,
        Scale::HarmonicMinor,
        Scale::Dorian,
        Scale::Phrygian,
        Scale::Lydian,
        Scale::Mixolydian,
        Scale::MajorPentatonic,
        Scale::MinorPentatonic,
        Scale::Blues,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scale::Major => "Major",
            Scale::Minor => "Minor",
            Scale::HarmonicMinor => "Harmonic minor",
            Scale::Dorian => "Dorian",
            Scale::Phrygian => "Phrygian",
            Scale::Lydian => "Lydian",
            Scale::Mixolydian => "Mixolydian",
            Scale::MajorPentatonic => "Major pentatonic",
            Scale::MinorPentatonic => "Minor pentatonic",
            Scale::Blues => "Blues",
        }
    }

    /// Semitone steps above the root.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Scale::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Scale::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Scale::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Scale::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Scale::MajorPentatonic => &[0, 2, 4, 7, 9],
            Scale::MinorPentatonic => &[0, 3, 5, 7, 10],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    /// Is `pitch` in this scale with root pitch class `root` (0 = C … 11 = B)?
    pub fn contains(self, pitch: u8, root: u8) -> bool {
        let pc = (pitch as i32 - root as i32).rem_euclid(12) as u8;
        self.intervals().contains(&pc)
    }
}

/// Chord shapes for the piano-roll stamp tool (FL Piano roll › Tools › Stamp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    Major,
    Minor,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
    Maj7,
    Min7,
    Dom7,
}

impl Chord {
    pub const ALL: [Chord; 9] = [Chord::Major, Chord::Minor, Chord::Diminished, Chord::Augmented, Chord::Sus2, Chord::Sus4, Chord::Maj7, Chord::Min7, Chord::Dom7];

    pub fn label(self) -> &'static str {
        match self {
            Chord::Major => "Major",
            Chord::Minor => "Minor",
            Chord::Diminished => "Diminished",
            Chord::Augmented => "Augmented",
            Chord::Sus2 => "Sus2",
            Chord::Sus4 => "Sus4",
            Chord::Maj7 => "Maj7",
            Chord::Min7 => "Min7",
            Chord::Dom7 => "7",
        }
    }

    pub fn intervals(self) -> &'static [u8] {
        match self {
            Chord::Major => &[0, 4, 7],
            Chord::Minor => &[0, 3, 7],
            Chord::Diminished => &[0, 3, 6],
            Chord::Augmented => &[0, 4, 8],
            Chord::Sus2 => &[0, 2, 7],
            Chord::Sus4 => &[0, 5, 7],
            Chord::Maj7 => &[0, 4, 7, 11],
            Chord::Min7 => &[0, 3, 7, 10],
            Chord::Dom7 => &[0, 4, 7, 10],
        }
    }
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

    /// gap-38: scale membership for highlighting and chord shapes for the stamp tool.
    #[test]
    fn scales_and_chords() {
        // C major: C D E F G A B.
        let c_major: Vec<u8> = (60..72).filter(|&p| Scale::Major.contains(p, 0)).collect();
        assert_eq!(c_major, vec![60, 62, 64, 65, 67, 69, 71]);
        // A minor = same notes as C major; root A (9).
        assert!((60..72).all(|p| Scale::Minor.contains(p, 9) == Scale::Major.contains(p, 0)));
        assert!(Scale::MinorPentatonic.contains(63, 0) && !Scale::MinorPentatonic.contains(62, 0));
        assert_eq!(Scale::ALL.len(), Scale::ALL.iter().map(|s| s.label()).collect::<std::collections::HashSet<_>>().len());
        assert_eq!(Chord::Major.intervals(), &[0, 4, 7]);
        assert_eq!(Chord::Min7.intervals(), &[0, 3, 7, 10]);
        assert!(Chord::ALL.iter().all(|c| c.intervals()[0] == 0));
    }

    #[test]
    fn bpm_extremes_clamped() {
        assert_eq!(clamp_bpm(5.0), 20.0);
        assert_eq!(clamp_bpm(5000.0), 999.0);
        assert_eq!(clamp_bpm(f64::NAN), 120.0);
    }
}
