//! The fretboard panel's model, headless: neck geometry, the note under a (string, fret), the
//! strum gesture, inserting a note into a pattern, where an audition is routed, and which
//! positions light up for the sounding notes. The app renders and wires it (`views::fretboard`).
//!
//! Conventions:
//! * **Rows** are display rows, high string on top (tab convention): row 0 is string 1 (the
//!   highest), the last row is the lowest string. `string = row + 1` in guitar numbering.
//! * **Frets** 0..=24; fret 0 is the open string. Fret `n` sits at `1 − 2^(−n/12)` of the scale
//!   length from the nut (equal temperament on a real neck: fret 12 at half the scale, fret 24
//!   at three quarters).
//! * A note is `open_midi + fret`; its pitch goes through the project pitch system (A440).

use crate::model::{ChannelId, Note, PatternId, Project};
use crate::stringmodel::Tuning;

/// Highest fret.
pub const FRETS: u8 = 24;
/// Frets with an inlay dot; 12 and 24 get two.
pub const INLAYS: [u8; 10] = [3, 5, 7, 9, 12, 15, 17, 19, 21, 24];

/// Whether fret `n`'s inlay is a double dot (the octave). The brief asks for 12; 24, the second
/// octave, is drawn double too, as on most 24-fret necks.
pub fn double_inlay(n: u8) -> bool {
    n == 12 || n == 24
}

/// Distance of fret `n` from the nut, as a fraction of the scale length: `1 − 2^(−n/12)`.
pub fn fret_x(n: u8) -> f64 {
    1.0 - (-(n as f64) / 12.0).exp2()
}

/// The fret played at `x` (fraction of the scale length from the nut): fret `n` covers
/// `(fret_x(n − 1), fret_x(n)]`; at or left of the nut is the open string. Beyond fret 24 → 24.
pub fn fret_at(x: f64) -> u8 {
    // NaN and anything at or left of the nut are the open string.
    if x.is_nan() || x <= 0.0 {
        return 0;
    }
    (1..=FRETS).find(|&n| x <= fret_x(n)).unwrap_or(FRETS)
}

/// Centre of the playing zone of fret `n` (between its wire and the previous one), for markers.
pub fn fret_centre(n: u8) -> f64 {
    if n == 0 { 0.0 } else { 0.5 * (fret_x(n - 1) + fret_x(n)) }
}

/// Open strings in display order (high string first).
pub fn rows(t: Tuning) -> Vec<u8> {
    t.open_midi().iter().rev().copied().collect()
}

/// The MIDI note at (`row`, `fret`), or `None` off the neck.
pub fn note_at(t: Tuning, row: usize, fret: u8) -> Option<u8> {
    let open = t.open_midi();
    if row >= open.len() || fret > FRETS {
        return None;
    }
    Some(open[open.len() - 1 - row] + fret)
}

/// Display row of guitar string number `string` (1 = highest).
pub fn row_of_string(string: usize) -> usize {
    string - 1
}

/// "A2", "C#4" … (MIDI 60 = C4; the project's note names).
pub fn note_name(midi: u8) -> String {
    crate::time::note_name(midi)
}

/// String thickness for drawing (px at 1×), from the open pitch: thicker for lower strings.
/// About 0.25 mm (high E) to 1.1 mm (bass B0) mapped onto 1..4 px.
pub fn gauge_px(open_midi: u8) -> f64 {
    let t = ((64.0 - open_midi as f64) / (64.0 - 23.0)).clamp(0.0, 1.0);
    1.0 + 3.0 * t
}

// ---------------------------------------------------------------------------------------------
// Strum.

/// One string to sound during a strum, `delay_secs` after the first one of the same move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrumHit {
    pub row: usize,
    pub fret: u8,
    pub delay_secs: f32,
}

/// A pointer drag across the strings. Positions are in row units (`y = 0.5` is row 0's string,
/// `1.5` row 1's, …) and fret-zone units for `x` (a scale fraction, see [`fret_at`]). Each row
/// sounds at most once per drag, when the pointer crosses its string. Between two pointer
/// events the crossings are interpolated in time, so the stagger between strings follows the
/// hand's speed: a fast flick spreads six strings over a few ms, a slow drag over many.
#[derive(Clone, Debug, Default)]
pub struct Strum {
    last: Option<(f64, f64, f64)>,
    fired: u32,
}

impl Strum {
    /// Start a drag at (`y`, `x`) at time `t` (s); the row under the pointer counts as played
    /// (the click itself sounds it).
    pub fn begin(&mut self, y: f64, x: f64, t: f64, rows: usize) {
        self.fired = 0;
        let r = y.floor();
        if r >= 0.0 && (r as usize) < rows {
            self.fired |= 1 << r as usize;
        }
        self.last = Some((y, x, t));
    }

    /// The pointer moved to (`y`, `x`) at `t`: the strings crossed since the last event that
    /// have not sounded yet, in crossing order, with delays relative to the first of them.
    pub fn moved(&mut self, y: f64, x: f64, t: f64, rows: usize) -> Vec<StrumHit> {
        let Some((y0, x0, t0)) = self.last.replace((y, x, t)) else { return Vec::new() };
        if y == y0 {
            return Vec::new();
        }
        let mut hits: Vec<(f64, StrumHit)> = Vec::new();
        let (lo, hi) = if y > y0 { (y0, y) } else { (y, y0) };
        for row in 0..rows.min(32) {
            let c = row as f64 + 0.5;
            if c < lo || c > hi || self.fired & (1 << row) != 0 {
                continue;
            }
            let f = (c - y0) / (y - y0);
            let tc = t0 + f * (t - t0);
            let xc = x0 + f * (x - x0);
            self.fired |= 1 << row;
            hits.push((tc, StrumHit { row, fret: fret_at(xc), delay_secs: 0.0 }));
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first = hits.first().map(|h| h.0).unwrap_or(0.0);
        hits.into_iter().map(|(tc, h)| StrumHit { delay_secs: (tc - first).max(0.0) as f32, ..h }).collect()
    }

    pub fn end(&mut self) {
        self.last = None;
        self.fired = 0;
    }

    pub fn active(&self) -> bool {
        self.last.is_some()
    }
}

// ---------------------------------------------------------------------------------------------
// Insert mode.

/// Insert mode: write `pitch` into `pattern` for `channel` at `cursor_tick` snapped down to
/// `snap` ticks, one snap step long. Returns the new note's index, or `None` when the pattern
/// does not exist (the app then reports it: Insert never creates a pattern, documented).
pub fn insert_note(project: &mut Project, pattern: PatternId, channel: ChannelId, cursor_tick: u32, snap: u32, pitch: u8, velocity: f32) -> Option<usize> {
    let pat = project.pattern_mut(pattern)?;
    let snap = snap.max(1);
    let start = cursor_tick / snap * snap;
    pat.notes.push(Note { channel, pitch: pitch.clamp(12, 119), start, length: snap, velocity: velocity.clamp(0.0, 1.0), ..Default::default() });
    Some(pat.notes.len() - 1)
}

// ---------------------------------------------------------------------------------------------
// Audition routing.

/// The playlist track an audition of `channel` plays on, so it goes through that track's FX
/// chain like the song does: in song mode, the track of the first clip (playlist order) whose
/// pattern has notes or steps for the channel; otherwise none (`compile::NO_TRACK`: master chain
/// only, exactly like pattern-mode playback).
pub fn audition_track(project: &Project, channel: ChannelId, song_mode: bool) -> u16 {
    if !song_mode {
        return crate::compile::NO_TRACK;
    }
    let uses = |pid: PatternId| {
        project.pattern(pid).is_some_and(|p| p.notes.iter().any(|n| n.channel == channel) || p.steps.get(&channel).is_some_and(|s| s.iter().any(|st| st.on)))
    };
    project
        .playlist
        .clips
        .iter()
        .filter(|c| uses(c.pattern))
        .min_by_key(|c| (c.start_bar, c.track))
        .map(|c| c.track.min(crate::engine::MAX_TRACKS as u32 - 1) as u16)
        .unwrap_or(crate::compile::NO_TRACK)
}

// ---------------------------------------------------------------------------------------------
// Sounding-note highlight.

/// Positions to light for the sounding pitches (`mask` bit p = MIDI p sounds). A pitch last
/// played from the fretboard lights where it was played (`played`, most recent last); any other
/// sounding pitch (from the song) lights at its lowest-fret position, preferring the lower
/// string on a tie — one position per pitch, never every duplicate.
pub fn highlights(t: Tuning, mask: u128, played: &[(usize, u8)]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    for pitch in 0..128u8 {
        if mask & (1u128 << pitch) == 0 {
            continue;
        }
        if let Some(&pos) = played.iter().rev().find(|&&(r, f)| note_at(t, r, f) == Some(pitch)) {
            out.push(pos);
            continue;
        }
        let n = t.open_midi().len();
        let best = (0..n).rev().filter_map(|r| note_at(t, r, 0).and_then(|open| pitch.checked_sub(open)).filter(|&f| f <= FRETS).map(|f| (f, r))).min_by_key(|&(f, r)| (f, std::cmp::Reverse(r)));
        if let Some((f, r)) = best {
            out.push((r, f));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fret_positions_follow_the_twelfth_root_law() {
        let xs: Vec<f64> = (0..=FRETS).map(fret_x).collect();
        assert_eq!(xs[0], 0.0);
        assert!(xs.windows(2).all(|w| w[1] > w[0]), "strictly monotonic");
        assert!((xs[12] - 0.5).abs() < 1e-12, "fret 12 at half the scale length");
        assert!((xs[24] - 0.75).abs() < 1e-12);
        // Spacing shrinks fret by fret by exactly 2^(−1/12).
        for n in 1..24 {
            let (a, b) = (xs[n] - xs[n - 1], xs[n + 1] - xs[n]);
            assert!((b / a - (-1.0f64 / 12.0).exp2()).abs() < 1e-12);
        }
    }

    #[test]
    fn hit_testing_maps_zones_to_frets() {
        assert_eq!(fret_at(-0.1), 0);
        assert_eq!(fret_at(0.0), 0);
        for n in 1..=FRETS {
            assert_eq!(fret_at(fret_centre(n)), n);
            assert_eq!(fret_at(fret_x(n)), n, "on the wire = that fret");
        }
        assert_eq!(fret_at(0.9), 24);
    }

    #[test]
    fn notes_names_and_rows() {
        let t = Tuning::Standard;
        assert_eq!(rows(t), vec![64, 59, 55, 50, 45, 40], "high string on top");
        assert_eq!(note_at(t, row_of_string(6), 5), Some(45), "E2 string, fret 5 = A2");
        assert_eq!(note_at(t, row_of_string(1), 24), Some(88));
        assert_eq!(note_at(t, 6, 0), None);
        assert_eq!(note_at(t, 0, 25), None);
        assert_eq!(note_at(Tuning::DropD, row_of_string(6), 0), Some(38));
        assert_eq!(note_at(Tuning::Bass4, row_of_string(4), 0), Some(28), "lowest bass string = E1");
        assert_eq!(note_name(45), "A2");
        assert_eq!(note_name(28), "E1");
        assert_eq!(note_name(61), "C#4");
        assert!(gauge_px(40) > gauge_px(64) && gauge_px(23) <= 4.0 && gauge_px(64) >= 1.0);
    }

    #[test]
    fn a_drag_across_six_rows_sounds_each_once_with_a_speed_driven_stagger() {
        let mut s = Strum::default();
        s.begin(0.2, 0.1, 0.0, 6);
        // One fast move from the top to the bottom in 20 ms: rows 1..5 crossed (0 was the click).
        let hits = s.moved(5.9, 0.1, 0.020, 6);
        assert_eq!(hits.iter().map(|h| h.row).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
        assert_eq!(hits[0].delay_secs, 0.0);
        assert!(hits.windows(2).all(|w| w[1].delay_secs > w[0].delay_secs));
        let step = hits[1].delay_secs - hits[0].delay_secs;
        assert!((step - 0.020 / 5.7).abs() < 1e-5, "stagger = time per row: {step}");
        // A slower drag spreads further; going back up sounds nothing again.
        assert!(s.moved(0.1, 0.1, 0.5, 6).is_empty(), "each row once per drag");
        s.end();
        s.begin(0.2, 0.1, 0.0, 6);
        let slow = s.moved(5.9, 0.1, 0.200, 6);
        assert!(slow[1].delay_secs > hits[1].delay_secs * 5.0);
    }

    #[test]
    fn strum_hits_take_the_fret_under_the_pointer() {
        let mut s = Strum::default();
        s.begin(0.5, fret_centre(3), 0.0, 6);
        let hits = s.moved(2.6, fret_centre(3), 0.01, 6);
        assert!(hits.iter().all(|h| h.fret == 3));
    }

    #[test]
    fn insert_snaps_to_the_grid_and_is_one_step_long() {
        let mut p = Project::empty();
        let ch = p.add_user_channel(|id| crate::model::Channel::string_model(id, "G", Default::default()));
        let i = insert_note(&mut p, 1, ch, 100, 24, 45, 0.7).unwrap();
        let n = p.pattern(1).unwrap().notes[i];
        assert_eq!((n.start, n.length, n.pitch, n.channel), (96, 24, 45, ch));
        assert!((n.velocity - 0.7).abs() < 1e-6);
        assert_eq!(insert_note(&mut p, 99, ch, 0, 24, 45, 0.7), None, "no pattern → nothing");
        // Snap 0 / 1 = no grid.
        let j = insert_note(&mut p, 1, ch, 101, 0, 40, 1.0).unwrap();
        assert_eq!((p.pattern(1).unwrap().notes[j].start, p.pattern(1).unwrap().notes[j].length), (101, 1));
    }

    #[test]
    fn highlights_prefer_the_played_position_else_the_lowest_fret() {
        let t = Tuning::Standard;
        // A2 (45): played on the low E at fret 5 → lit there, not on the open A string.
        let lit = highlights(t, 1u128 << 45, &[(5, 5)]);
        assert_eq!(lit, vec![(5, 5)]);
        // From the song: the open A string (row 4, fret 0).
        assert_eq!(highlights(t, 1u128 << 45, &[]), vec![(4, 0)]);
        // Off the neck: nothing.
        assert!(highlights(t, 1u128 << 20, &[]).is_empty());
        // Duplicate open pitches (two strings tuned alike) light one position.
        assert_eq!(highlights(t, (1u128 << 40) | (1u128 << 64), &[]).len(), 2);
    }
}
