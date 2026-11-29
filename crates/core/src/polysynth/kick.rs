//! Bass drum: the sound of the `Kick` oscillator wave — the 808/909 architecture, hand-written.
//!
//! ```text
//!   f(t) = f_end + (f_start − f_end)·e^(−t/τ)      (exponential sweep in Hz)
//!   φ[n+1] = φ[n] + f[n]/sr                        (phase ACCUMULATION, per sample)
//!   sin(2π·φ) + click ─► drive (asymmetric tanh) ─► DC blocker ─► (filter, amp env, VCA)
//! ```
//!
//! * **Pitch**: `f_end` is the fundamental (TUNE, offset by the played note when key track is
//!   on, plus the slot's octave / semitone / fine and the pitch modulators); `f_start` is
//!   PITCH START octaves above it. The phase is integrated sample by sample — evaluating
//!   `sin(2π·f(t)·t)` with a moving `f` is the classic chirp bug (wrong pitch during the sweep,
//!   steps wherever `f` is updated). The sweep frequency is capped at 0.45·sr (a pure sine
//!   there does not alias); a fundamental above that mutes the slot.
//! * **PITCH TIME** `T` is the time the pitch takes to land within [`LAND_CENTS`] of the
//!   fundamental: `τ = T / ln((2^oct − 1) / (2^(LAND_CENTS/1200) − 1))`. The envelope is
//!   `e^(−t/τ)`, kept as a per-sample multiplier (exact, no `exp` per sample).
//! * **Click**: a seeded noise burst of [`CLICK_SECS`] with a linear fade, through a one-pole
//!   low-pass at [`CLICK_HZ`], scaled by CLICK. The per-voice xorshift is seeded by the engine
//!   from (note-on frame since Play, note, channel id): repeated hits differ, renders do not.
//! * **Drive**: `y = tanh(k·x) / tanh(k) + e·x²` with `k = 1 + 11·drive`, `e = 0.4·drive`.
//!   The tanh soft clip adds odd harmonics (3f, 5f, …); the small square term makes it
//!   asymmetric and adds the even ones (2f) — a biased tanh alone only shifts DC once it
//!   saturates. DRIVE 0 bypasses the shaper (a pure sine). The shaper's DC is removed by a
//!   [`DC_HZ`] blocker; samples below 1e-30 are flushed (no denormals), a non-finite sample
//!   resets the slot.

/// The sweep lands within this many cents of the fundamental at PITCH TIME.
pub const LAND_CENTS: f64 = 5.0;
/// Click burst length (s) and low-pass corner (Hz).
pub const CLICK_SECS: f64 = 0.003;
pub const CLICK_HZ: f64 = 6000.0;
/// DC blocker corner after the shaper (Hz).
pub const DC_HZ: f64 = 5.0;
const TINY: f64 = 1e-30;

/// A kick slot's settings (from the patch's `KickSpec`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KickParams {
    /// Octaves above the fundamental where the sweep starts (0.5..=4).
    pub start_oct: f32,
    /// Sweep time (ms, 1..=150).
    pub time_ms: f32,
    /// 0..=1.
    pub click: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KickOsc {
    phase: f64,
    /// e^(−t/τ) and its per-sample multiplier.
    sweep: f64,
    sweep_mul: f64,
    start_ratio: f64,
    click_left: u32,
    click_len: u32,
    click_amt: f64,
    click_a: f64,
    click_lp: f64,
    rng: u32,
    dc_x: f64,
    dc_y: f64,
    dc_r: f64,
}

/// τ (s) for a sweep of `start_oct` octaves that lands within [`LAND_CENTS`] in `time_ms`.
pub fn sweep_tau(start_oct: f32, time_ms: f32) -> f64 {
    let excess = (start_oct.clamp(0.5, 4.0) as f64).exp2() - 1.0;
    let land = (LAND_CENTS / 1200.0).exp2() - 1.0;
    (time_ms.clamp(1.0, 150.0) as f64 / 1000.0) / (excess / land).ln()
}

/// Asymmetric soft clip (`drive` 0..=1; 0 = identity).
#[inline]
pub fn shape(x: f64, drive: f64) -> f64 {
    if drive <= 0.0 {
        return x;
    }
    let k = 1.0 + 11.0 * drive;
    (k * x).tanh() / k.tanh() + 0.4 * drive * x * x
}

impl KickOsc {
    /// Note-on: phase 0, sweep at its start, click burst loaded.
    pub fn start(&mut self, seed: u32, sr: f64, p: &KickParams) {
        let sr = sr.max(1.0);
        self.phase = 0.0;
        self.sweep = 1.0;
        self.sweep_mul = (-1.0 / (sweep_tau(p.start_oct, p.time_ms) * sr)).exp();
        self.start_ratio = (p.start_oct.clamp(0.5, 4.0) as f64).exp2() - 1.0;
        self.click_len = (CLICK_SECS * sr).round().max(1.0) as u32;
        self.click_left = self.click_len;
        self.click_amt = p.click.clamp(0.0, 1.0) as f64;
        self.click_a = (-std::f64::consts::TAU * CLICK_HZ.min(0.45 * sr) / sr).exp();
        self.click_lp = 0.0;
        self.rng = seed | 1;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.dc_r = (-std::f64::consts::TAU * DC_HZ / sr).exp();
    }

    /// Start the DC blocker as if the shaper's DC for a full-scale sine (`0.2·drive`, the mean
    /// of the square term) had always been there, so the blocker has no start-up transient for
    /// the amp envelope to turn into a net offset.
    pub fn prime(&mut self, drive: f64) {
        self.dc_x = 0.2 * drive.max(0.0);
    }

    /// Instantaneous frequency (Hz) for fundamental `f_end` at the current sweep position.
    #[inline]
    pub fn freq(&self, f_end: f64) -> f64 {
        f_end * (1.0 + self.start_ratio * self.sweep)
    }

    /// One sample for fundamental `f_end` (Hz) and drive 0..=1.
    #[inline]
    pub fn next(&mut self, f_end: f64, drive: f64, sr: f64) -> f64 {
        let nyq = 0.45 * sr;
        if f_end >= nyq {
            // Muted (the fundamental would alias): silent, click and DC blocker included.
            return 0.0;
        }
        let f = self.freq(f_end).min(nyq);
        let mut x = super::dsp::sin_tau(self.phase);
        self.phase += f / sr;
        self.phase -= self.phase.floor();
        self.sweep *= self.sweep_mul;
        if self.sweep < TINY {
            self.sweep = 0.0;
        }
        if self.click_left > 0 {
            let n = super::string::xorshift(&mut self.rng);
            let fade = self.click_left as f64 / self.click_len as f64;
            self.click_lp = n * (1.0 - self.click_a) + self.click_lp * self.click_a;
            x += self.click_lp * fade * self.click_amt;
            self.click_left -= 1;
        }
        if drive <= 0.0 {
            return x;
        }
        let y = shape(x, drive);
        // DC blocker: y[n] = x[n] − x[n−1] + r·y[n−1].
        let out = y - self.dc_x + self.dc_r * self.dc_y;
        self.dc_x = y;
        self.dc_y = if out.abs() < TINY { 0.0 } else { out };
        if !out.is_finite() {
            self.dc_x = 0.0;
            self.dc_y = 0.0;
            return 0.0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_lands_within_land_cents_at_pitch_time() {
        let (sr, f_end) = (48_000.0, 50.0);
        let p = KickParams { start_oct: 2.5, time_ms: 60.0, click: 0.0 };
        let mut k = KickOsc::default();
        k.start(1, sr, &p);
        assert!((k.freq(f_end) / f_end - 2f64.powf(2.5)).abs() < 1e-12, "starts PITCH START above");
        for _ in 0..(0.060 * sr) as usize {
            k.next(f_end, 0.0, sr);
        }
        let c = 1200.0 * (k.freq(f_end) / f_end).log2();
        assert!((c - LAND_CENTS).abs() < 0.05, "{c} cents at PITCH TIME");
    }

    #[test]
    fn drive_zero_is_the_identity_and_drive_is_bounded() {
        for i in -100..=100 {
            let x = i as f64 / 100.0;
            assert_eq!(shape(x, 0.0), x);
            for d in [0.25, 0.5, 1.0] {
                assert!(shape(x, d).abs() <= 2.5, "{x} {d}");
            }
        }
        assert_eq!(shape(0.0, 0.7), 0.0, "silence in, silence out");
        assert!(shape(1.0, 1.0) <= 1.41 && shape(-1.0, 1.0) >= -1.0, "full scale stays near ±1");
    }
}
