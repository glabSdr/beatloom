//! DSP building blocks for the built-in effects. Pure arithmetic, deterministic.

/// dB → linear gain.
#[inline]
pub fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// Linear gain → dB (−inf as −200).
#[inline]
pub fn to_db(x: f32) -> f32 {
    if x > 1e-10 { 20.0 * x.log10() } else { -200.0 }
}

/// Flush tiny values (denormal territory) to zero; used on every feedback state.
#[inline]
pub fn ftz(x: f32) -> f32 {
    if x.abs() < 1e-20 { 0.0 } else { x }
}

#[inline]
pub fn ftz64(x: f64) -> f64 {
    if x.abs() < 1e-30 { 0.0 } else { x }
}

/// Biquad filter shapes (RBJ Audio EQ Cookbook).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    LowPass,
    HighPass,
    Peak,
    LowShelf,
    HighShelf,
}

/// Stereo biquad, transposed direct form II, f64 state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [[f64; 2]; 2],
    /// Last design parameters (skip recomputing coefficients when unchanged).
    key: (u8, f32, f32, f32),
}

impl Biquad {
    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }

    /// Set coefficients for `shape` at `freq` Hz, quality `q`, `gain_db` (shelves / peak).
    pub fn design(&mut self, shape: Shape, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let key = (shape as u8, freq, q, gain_db);
        if key == self.key {
            return;
        }
        self.key = key;
        let sr = sr as f64;
        let f = (freq as f64).clamp(10.0, 0.49 * sr);
        let w = 2.0 * std::f64::consts::PI * f / sr;
        let (sw, cw) = w.sin_cos();
        let q = (q as f64).max(0.05);
        let alpha = sw / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => ((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            Shape::HighPass => ((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            Shape::Peak => (1.0 + alpha * a, -2.0 * cw, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cw, 1.0 - alpha / a),
            Shape::LowShelf | Shape::HighShelf => {
                // Shelf slope S = 1: alpha = sin(w)/2 · sqrt((A + 1/A)(1/S − 1) + 2) = sin(w)/2 · √2.
                let alpha = sw / 2.0 * std::f64::consts::SQRT_2;
                let sa = 2.0 * a.sqrt() * alpha;
                if shape == Shape::LowShelf {
                    (
                        a * ((a + 1.0) - (a - 1.0) * cw + sa),
                        2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                        a * ((a + 1.0) - (a - 1.0) * cw - sa),
                        (a + 1.0) + (a - 1.0) * cw + sa,
                        -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                        (a + 1.0) + (a - 1.0) * cw - sa,
                    )
                } else {
                    (
                        a * ((a + 1.0) + (a - 1.0) * cw + sa),
                        -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                        a * ((a + 1.0) + (a - 1.0) * cw - sa),
                        (a + 1.0) - (a - 1.0) * cw + sa,
                        2.0 * ((a - 1.0) - (a + 1.0) * cw),
                        (a + 1.0) - (a - 1.0) * cw - sa,
                    )
                }
            }
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    /// One mono sample through the first channel's state (poly-synth voice filter).
    #[inline]
    pub fn process_mono(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let z = &mut self.z[0];
        let y = self.b0 * x + z[0];
        z[0] = ftz64(self.b1 * x - self.a1 * y + z[1]);
        z[1] = ftz64(self.b2 * x - self.a2 * y);
        y as f32
    }

    #[inline]
    pub fn process(&mut self, io: &mut [f32; 2]) {
        for (c, v) in io.iter_mut().enumerate() {
            let x = *v as f64;
            let z = &mut self.z[c];
            let y = self.b0 * x + z[0];
            z[0] = ftz64(self.b1 * x - self.a1 * y + z[1]);
            z[1] = ftz64(self.b2 * x - self.a2 * y);
            *v = y as f32;
        }
    }
}

/// One-pole low-pass (tone controls), stereo.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    z: [f32; 2],
}

impl OnePole {
    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
    /// `cutoff` in Hz.
    #[inline]
    pub fn process(&mut self, io: &mut [f32; 2], cutoff: f32, sr: f32) {
        let a = 1.0 - (-2.0 * std::f32::consts::PI * cutoff.min(0.45 * sr) / sr).exp();
        for (c, v) in io.iter_mut().enumerate() {
            self.z[c] = ftz(self.z[c] + a * (*v - self.z[c]));
            *v = self.z[c];
        }
    }
}

/// Fixed-capacity stereo delay line (allocated once, sized for the maximum delay at
/// [`super::MAX_SAMPLE_RATE`]).
#[derive(Clone, Debug)]
pub struct DelayLine {
    buf: Vec<[f32; 2]>,
    pos: usize,
    /// Frames in use at the current sample rate (`<= buf.len()`).
    len: usize,
}

impl DelayLine {
    pub fn with_capacity(frames: usize) -> Self {
        DelayLine { buf: vec![[0.0; 2]; frames.max(2)], pos: 0, len: frames.max(2) }
    }

    /// Use `frames` of the buffer and clear them (no allocation).
    pub fn clear(&mut self, frames: usize) {
        self.len = frames.clamp(2, self.buf.len());
        for f in &mut self.buf[..self.len] {
            *f = [0.0; 2];
        }
        self.pos = 0;
    }

    pub fn capacity(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn write(&mut self, v: [f32; 2]) {
        self.buf[self.pos] = [ftz(v[0]), ftz(v[1])];
        self.pos += 1;
        if self.pos == self.len {
            self.pos = 0;
        }
    }

    /// Frame written `d` writes ago (d ≥ 1), integer delay.
    #[inline]
    pub fn tap(&self, d: usize) -> [f32; 2] {
        let d = d.clamp(1, self.len - 1);
        self.buf[(self.pos + self.len - d) % self.len]
    }

    /// Fractional delay with linear interpolation (exact for integer `d`).
    #[inline]
    pub fn tap_frac(&self, d: f32) -> [f32; 2] {
        let d = d.clamp(1.0, (self.len - 2) as f32);
        let i = d.floor();
        let f = d - i;
        let a = self.tap(i as usize);
        if f == 0.0 {
            return a;
        }
        let b = self.tap(i as usize + 1);
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }
}

/// Mono fixed-capacity delay line for the reverb's network.
#[derive(Clone, Debug)]
pub struct MonoDelay {
    buf: Vec<f32>,
    pos: usize,
    pub len: usize,
}

impl MonoDelay {
    pub fn with_capacity(n: usize) -> Self {
        MonoDelay { buf: vec![0.0; n.max(2)], pos: 0, len: n.max(2) }
    }
    pub fn clear(&mut self, len: usize) {
        self.len = len.clamp(2, self.buf.len());
        for v in &mut self.buf[..self.len] {
            *v = 0.0;
        }
        self.pos = 0;
    }
    /// Change the length keeping the contents (no click, no silence; used while Size ramps).
    pub fn set_len(&mut self, len: usize) {
        self.len = len.clamp(2, self.buf.len());
        if self.pos >= self.len {
            self.pos = 0;
        }
    }
    /// Oldest sample (the delay line's output for a delay of `len`).
    #[inline]
    pub fn read(&self) -> f32 {
        self.buf[self.pos]
    }
    #[inline]
    pub fn write(&mut self, v: f32) {
        self.buf[self.pos] = ftz(v);
        self.pos += 1;
        if self.pos == self.len {
            self.pos = 0;
        }
    }
}
