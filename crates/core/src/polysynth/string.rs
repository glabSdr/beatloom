//! Karplus–Strong plucked string (Karplus & Strong 1983, with the Jaffe & Smith 1983
//! extensions), the sound of the `Pluck` oscillator wave. Hand-written; no allocation (the delay
//! line is a fixed array inside the voice).
//!
//! ```text
//!   burst ─► [delay D (fractional, linear interp.)] ─► [one-pole LP: brightness] ─► [DC blocker] ─► ×g ─┬─► out
//!              ▲                                                                                    │
//!              └────────────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! * **Excitation** (note-on): one period of white noise from a per-voice xorshift seeded by the
//!   engine from (note-on frame since Play, note, channel id), so repeated notes differ and the
//!   same project renders bit-identically. The burst is low-passed (pick hardness), combed
//!   (pick position β: `x[n] − x[n − round(β·P)]`, 0 = off), has its mean removed and is
//!   normalized to a peak of 1. Velocity scales the voice after the string (the string is
//!   linear, so this equals scaling the burst).
//! * **Tuning**: the loop's total phase delay at the fundamental must equal the period
//!   `P = sr / f`. The read delay is `D = P − τ_lp(ω₀) − τ_dc(ω₀) − (τ_interp(ω₀) − d)`, using
//!   the exact phase delays of the loop filters, so the pitch is right at every note (integer
//!   delays would be ~22 cents off at 2 kHz).
//! * **Decay** (the parameter, seconds): the time for the fundamental to fall 60 dB. Per period
//!   the loop must lose `10^(−3/(t·f))`; the loop gain is
//!   `g = 10^(−3/(t·f)) / (|H_lp(ω₀)|·|H_dc(ω₀)|·|H_interp(ω₀)|)`, capped at [`MAX_LOOP_GAIN`]
//!   so the loop can never grow. When the brightness filter alone loses more than that per
//!   period (very dark settings on high notes), the cap wins and the string decays faster than
//!   set. Partials above the fundamental decay faster (the brightness filter), as on a real string.
//! * **Guards**: an in-loop DC blocker ([`DC_HZ`]) stops the slow drift KS is known for; samples
//!   below 1e-30 are flushed to 0 (no denormals); a non-finite sample silences the string.
//! * **Range**: the delay line holds [`STRING_LEN`] samples, so the lowest string is
//!   `sr / (STRING_LEN − 4)` (10.8 Hz at 44.1 kHz, 23.5 Hz at 96 kHz); lower notes are
//!   clamped there (they play sharp). Above 0.45·sr the slot is muted, like the oscillators.

/// Delay-line length (samples, a power of two).
pub const STRING_LEN: usize = 4096;
const MASK: usize = STRING_LEN - 1;
/// In-loop DC blocker corner (Hz).
pub const DC_HZ: f64 = 5.0;
/// The loop gain never exceeds this (the string can only decay).
pub const MAX_LOOP_GAIN: f64 = 0.99999;
/// Flush-to-zero threshold inside the loop.
const TINY: f64 = 1e-30;

/// The string parameters (from the patch's `PluckSpec`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringParams {
    pub decay_s: f32,
    pub brightness_hz: f32,
    pub hardness_hz: f32,
    pub position: f32,
}

#[derive(Clone, Copy)]
pub struct KsString {
    buf: [f32; STRING_LEN],
    w: usize,
    /// Read delay in samples (≥ 1).
    delay: f64,
    /// Period (samples) at the last tuning.
    period: f64,
    a: f64,
    g: f64,
    r: f64,
    lp: f64,
    dc_x: f64,
    dc_y: f64,
    /// Muted (pitch above 0.45·sr).
    mute: bool,
}

impl Default for KsString {
    fn default() -> Self {
        KsString { buf: [0.0; STRING_LEN], w: 0, delay: 1.0, period: 1.0, a: 0.0, g: 0.0, r: 0.0, lp: 0.0, dc_x: 0.0, dc_y: 0.0, mute: true }
    }
}

impl std::fmt::Debug for KsString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KsString").field("delay", &self.delay).field("g", &self.g).field("a", &self.a).finish_non_exhaustive()
    }
}

/// Lowest playable string frequency at `sr`.
pub fn min_freq(sr: f64) -> f64 {
    sr / (STRING_LEN - 4) as f64
}

/// xorshift32 in −1..1 (state must be non-zero).
#[inline]
pub fn xorshift(state: &mut u32) -> f64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f64 / u32::MAX as f64) * 2.0 - 1.0
}

/// Excitation seed from the note-on position (frames since Play), note and channel id
/// (splitmix64 finalizer; never 0).
pub fn excite_seed(frame: u64, pitch: u8, channel_id: u32) -> u32 {
    let mut z = frame ^ ((pitch as u64) << 48) ^ ((channel_id as u64).rotate_left(24)) ^ 0x9E37_79B9_7F4A_7C15;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z as u32 ^ (z >> 32) as u32) | 1
}

/// One-pole low-pass pole for a −3 dB corner at `hz`.
fn pole(hz: f64, sr: f64) -> f64 {
    (-std::f64::consts::TAU * hz.clamp(1.0, 0.45 * sr) / sr).exp()
}

impl KsString {
    /// Retune for frequency `f` (Hz) at `sr`: read delay, loop filter and loop gain.
    pub fn tune(&mut self, f: f64, sr: f64, p: &StringParams) {
        self.mute = !(f.is_finite() && f < 0.45 * sr);
        if self.mute {
            return;
        }
        let f = f.max(min_freq(sr));
        let period = sr / f;
        let w = std::f64::consts::TAU * f / sr;
        let (s, c) = (w.sin(), w.cos());
        // Brightness: one-pole low-pass y = (1−a)x + a·y₁.
        let a = pole(p.brightness_hz as f64, sr);
        let h_lp = (1.0 - a) / (1.0 - a * c).hypot(a * s);
        let tau_lp = (a * s).atan2(1.0 - a * c) / w;
        // DC blocker y = x − x₁ + r·y₁ (phase lead: negative delay).
        let r = 1.0 - std::f64::consts::TAU * DC_HZ / sr;
        let h_dc = (1.0 - c).hypot(s) / (1.0 - r * c).hypot(r * s);
        let tau_dc = -(s.atan2(1.0 - c) - (r * s).atan2(1.0 - r * c)) / w;
        let mut delay = period - tau_lp - tau_dc;
        // Linear interpolation's phase delay differs slightly from its fraction d.
        let d = delay - delay.floor();
        let tau_i = (d * s).atan2(1.0 - d + d * c) / w;
        delay -= tau_i - d;
        let delay = delay.clamp(1.0, (STRING_LEN - 3) as f64);
        let d = delay - delay.floor();
        let h_i = (1.0 - d + d * c).hypot(d * s);
        let decay = (p.decay_s as f64).max(0.001);
        let target = 10f64.powf(-3.0 / (decay * f));
        self.g = (target / (h_lp * h_dc * h_i).max(1e-9)).min(MAX_LOOP_GAIN);
        self.a = a;
        self.r = r;
        self.delay = delay;
        self.period = period;
    }

    /// Note-on: silence the string and load one period of shaped noise (call after [`tune`]).
    pub fn excite(&mut self, seed: u32, sr: f64, p: &StringParams) {
        self.buf.fill(0.0);
        self.w = 0;
        self.lp = 0.0;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        let n = (self.period.round() as usize).clamp(2, STRING_LEN - 4);
        let base = STRING_LEN - n; // burst occupies buf[base..], oldest first
        let mut rng = seed | 1;
        // Pick hardness: low-passed white noise.
        let ah = pole(p.hardness_hz as f64, sr);
        let mut y = 0.0f64;
        for i in 0..n {
            y = (1.0 - ah) * xorshift(&mut rng) + ah * y;
            self.buf[base + i] = y as f32;
        }
        // Pick position: comb x[i] − x[i − M] (backwards, in place).
        let m = (p.position.clamp(0.0, 0.5) as f64 * self.period).round() as usize;
        if m >= 1 && m < n {
            for i in (m..n).rev() {
                self.buf[base + i] -= self.buf[base + i - m];
            }
        }
        // No DC in the burst; peak 1.
        let mean = self.buf[base..].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
        let mut peak = 0.0f64;
        for v in &mut self.buf[base..] {
            *v = (*v as f64 - mean) as f32;
            peak = peak.max(v.abs() as f64);
        }
        if peak > 1e-9 {
            let k = (1.0 / peak) as f32;
            for v in &mut self.buf[base..] {
                *v *= k;
            }
        }
    }

    /// One output sample.
    #[inline]
    pub fn next(&mut self) -> f64 {
        if self.mute {
            return 0.0;
        }
        let n0 = self.delay as usize;
        let d = self.delay - n0 as f64;
        let x0 = self.buf[self.w.wrapping_sub(n0) & MASK] as f64;
        let x1 = self.buf[self.w.wrapping_sub(n0 + 1) & MASK] as f64;
        let x = x0 + d * (x1 - x0);
        self.lp = (1.0 - self.a) * x + self.a * self.lp;
        let y = self.lp - self.dc_x + self.r * self.dc_y;
        self.dc_x = self.lp;
        self.dc_y = y;
        let mut s = self.g * y;
        if !s.is_finite() {
            *self = KsString::default();
            return 0.0;
        }
        if s.abs() < TINY {
            s = 0.0;
        }
        if self.lp.abs() < TINY {
            self.lp = 0.0;
        }
        if self.dc_y.abs() < TINY {
            self.dc_y = 0.0;
        }
        self.buf[self.w] = s as f32;
        self.w = (self.w + 1) & MASK;
        s
    }

    /// Read delay (samples), for tests.
    pub fn delay(&self) -> f64 {
        self.delay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: StringParams = StringParams { decay_s: 3.0, brightness_hz: 6000.0, hardness_hz: 8000.0, position: 0.12 };

    fn render(f: f64, sr: f64, p: &StringParams, seed: u32, n: usize) -> Vec<f64> {
        let mut s = KsString::default();
        s.tune(f, sr, p);
        s.excite(seed, sr, p);
        (0..n).map(|_| s.next()).collect()
    }

    #[test]
    fn same_seed_same_string_other_seed_other_burst() {
        let a = render(220.0, 48_000.0, &P, 11, 4800);
        assert_eq!(a, render(220.0, 48_000.0, &P, 11, 4800));
        assert_ne!(a, render(220.0, 48_000.0, &P, 12, 4800));
        assert_ne!(excite_seed(1000, 60, 3), excite_seed(1001, 60, 3));
        assert_ne!(excite_seed(1000, 60, 3), excite_seed(1000, 61, 3));
        assert_ne!(excite_seed(1000, 60, 3), excite_seed(1000, 60, 4));
    }

    #[test]
    fn burst_is_zero_mean_and_peak_normalized() {
        let mut s = KsString::default();
        s.tune(110.0, 44_100.0, &P);
        s.excite(5, 44_100.0, &P);
        let n = s.period.round() as usize;
        let b = &s.buf[STRING_LEN - n..];
        let mean: f64 = b.iter().map(|&v| v as f64).sum::<f64>() / n as f64;
        let peak = b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(mean.abs() < 1e-6, "{mean}");
        assert!((peak - 1.0).abs() < 1e-6, "{peak}");
    }

    #[test]
    fn extremes_are_clamped_or_muted_never_unstable() {
        for (f, sr) in [(1.0, 44_100.0), (16.35, 96_000.0), (7902.0, 44_100.0), (21_000.0, 44_100.0), (f64::NAN, 48_000.0)] {
            let x = render(f, sr, &StringParams { decay_s: 8.0, brightness_hz: 16_000.0, hardness_hz: 16_000.0, position: 0.0 }, 9, 20_000);
            assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.5), "{f} Hz at {sr}");
        }
        let mut s = KsString::default();
        s.tune(1.0, 44_100.0, &P);
        assert!(s.delay() <= (STRING_LEN - 3) as f64);
    }
}
