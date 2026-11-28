//! Offline sample-rate conversion (never used in a realtime callback).
//!
//! Blackman-windowed sinc, 32 zero crossings, with the kernel tabulated at 1024 phases per input
//! sample and linearly interpolated. Positions are exact rationals (`k · in / out`), so the output
//! is deterministic. [`Resampler`] is streaming: memory is bounded by the kernel width plus one
//! input chunk, whatever the file length.

use std::path::Path;

const ZERO_CROSSINGS: f64 = 32.0;
const PHASES: usize = 1024;
/// Chunk size (frames) for file conversion.
pub const CHUNK_FRAMES: usize = 65_536;

/// Streaming interleaved resampler.
pub struct Resampler {
    in_sr: u64,
    out_sr: u64,
    channels: usize,
    /// Kernel half-width in input samples.
    support: f64,
    /// Kernel `h(x)` for x = i / PHASES, i in 0..table.len().
    table: Vec<f32>,
    /// Buffered input frames (interleaved), first one is absolute frame `buf_start`.
    buf: Vec<f32>,
    buf_start: u64,
    /// Total input frames received.
    received: u64,
    /// Next output frame index.
    k: u64,
    finished: bool,
}

impl Resampler {
    pub fn new(in_sr: u32, out_sr: u32, channels: usize) -> Self {
        let (in_sr, out_sr) = (in_sr.max(1) as u64, out_sr.max(1) as u64);
        // Cutoff relative to the input Nyquist: below the output Nyquist when downsampling.
        let fc = if out_sr < in_sr { 0.97 * out_sr as f64 / in_sr as f64 } else { 1.0 };
        let support = ZERO_CROSSINGS / fc;
        let n = (support * PHASES as f64).ceil() as usize + 2;
        let table = (0..n)
            .map(|i| {
                let x = i as f64 / PHASES as f64;
                if x >= support {
                    return 0.0;
                }
                let s = if x == 0.0 { 1.0 } else { (std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * fc * x) };
                // Blackman window over [-support, support].
                let w = 0.42 + 0.5 * (std::f64::consts::PI * x / support).cos() + 0.08 * (2.0 * std::f64::consts::PI * x / support).cos();
                (fc * s * w) as f32
            })
            .collect();
        Resampler { in_sr, out_sr, channels: channels.max(1), support, table, buf: Vec::new(), buf_start: 0, received: 0, k: 0, finished: false }
    }

    #[inline]
    fn kernel(&self, x: f64) -> f32 {
        let p = x.abs() * PHASES as f64;
        let i = p as usize;
        if i + 1 >= self.table.len() {
            return 0.0;
        }
        let f = (p - i as f64) as f32;
        self.table[i] + (self.table[i + 1] - self.table[i]) * f
    }

    /// Feed interleaved input; appends every output frame that is now computable to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.buf.extend_from_slice(input);
        self.received += (input.len() / self.channels) as u64;
        self.produce(out);
    }

    /// Flush the tail (input is zero-padded past its end). Total output length is
    /// `round(input_frames · out / in)`.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.finished = true;
        self.produce(out);
    }

    fn produce(&mut self, out: &mut Vec<f32>) {
        let ch = self.channels;
        let s = self.support.ceil() as i64;
        let total_out = (self.received * self.out_sr + self.in_sr / 2) / self.in_sr;
        let buffered = (self.buf.len() / ch) as u64;
        loop {
            if self.finished && self.k >= total_out {
                break;
            }
            let num = self.k * self.in_sr;
            let i0 = (num / self.out_sr) as i64;
            let frac = (num % self.out_sr) as f64 / self.out_sr as f64;
            let hi = i0 + s;
            if !self.finished && hi >= self.received as i64 {
                break; // need more input
            }
            let lo = i0 - s + 1;
            let base = out.len();
            out.resize(base + ch, 0.0);
            for j in lo.max(self.buf_start as i64)..=hi {
                let rel = (j as u64 - self.buf_start) as usize;
                if (rel as u64) >= buffered {
                    break;
                }
                let w = self.kernel((i0 - j) as f64 + frac);
                for c in 0..ch {
                    out[base + c] += self.buf[rel * ch + c] * w;
                }
            }
            self.k += 1;
        }
        // Drop input no longer needed by any future output frame.
        let next_lo = ((self.k * self.in_sr / self.out_sr) as i64 - s + 1).max(0) as u64;
        if next_lo > self.buf_start {
            let drop = ((next_lo - self.buf_start) as usize).min(self.buf.len() / ch);
            self.buf.drain(..drop * ch);
            self.buf_start += drop as u64;
        }
    }
}

/// Resample an interleaved buffer in one go.
pub fn resample_buffer(input: &[f32], channels: usize, in_sr: u32, out_sr: u32) -> Vec<f32> {
    if in_sr == out_sr {
        return input.to_vec();
    }
    let mut r = Resampler::new(in_sr, out_sr, channels);
    let mut out = Vec::with_capacity((input.len() as u64 * out_sr as u64 / in_sr.max(1) as u64) as usize + 16);
    r.process(input, &mut out);
    r.finish(&mut out);
    out
}

/// Convert a WAV file to `out_sr` as 32-bit float, streaming in [`CHUNK_FRAMES`] chunks.
/// Returns the number of output frames.
pub fn resample_wav_file(src: &Path, dst: &Path, out_sr: u32) -> Result<u64, String> {
    let mut reader = hound::WavReader::open(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let out_spec = hound::WavSpec { channels: spec.channels, sample_rate: out_sr, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut writer = hound::WavWriter::create(dst, out_spec).map_err(|e| format!("cannot write {}: {e}", dst.display()))?;
    let mut rs = Resampler::new(spec.sample_rate, out_sr, ch);
    let mut chunk = Vec::with_capacity(CHUNK_FRAMES * ch);
    let mut out = Vec::new();
    let mut frames = 0u64;
    let mut write = |out: &mut Vec<f32>, w: &mut hound::WavWriter<_>| -> Result<(), String> {
        for v in out.iter() {
            w.write_sample(*v).map_err(|e| e.to_string())?;
        }
        frames += (out.len() / ch) as u64;
        out.clear();
        Ok(())
    };
    let scale = if spec.sample_format == hound::SampleFormat::Int { 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32 } else { 1.0 };
    let mut done = false;
    while !done {
        chunk.clear();
        match spec.sample_format {
            hound::SampleFormat::Float => {
                for s in reader.samples::<f32>().take(CHUNK_FRAMES * ch) {
                    chunk.push(s.map_err(|e| e.to_string())?);
                }
            }
            hound::SampleFormat::Int => {
                for s in reader.samples::<i32>().take(CHUNK_FRAMES * ch) {
                    chunk.push(s.map_err(|e| e.to_string())? as f32 * scale);
                }
            }
        }
        done = chunk.len() < CHUNK_FRAMES * ch;
        rs.process(&chunk, &mut out);
        write(&mut out, &mut writer)?;
    }
    rs.finish(&mut out);
    write(&mut out, &mut writer)?;
    writer.finalize().map_err(|e| e.to_string())?;
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, sr: u32, secs: f64) -> Vec<f32> {
        (0..(sr as f64 * secs) as usize).map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / sr as f64).sin() as f32 * 0.5).collect()
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count()
    }

    #[test]
    fn keeps_pitch_and_length_48k_to_44k1() {
        let x = sine(440.0, 48_000, 2.0);
        let y = resample_buffer(&x, 1, 48_000, 44_100);
        assert_eq!(y.len(), 88_200);
        let f = crossings(&y) as f64 / 2.0 / 2.0;
        assert!((f - 440.0).abs() < 4.4, "{f} Hz");
        // Amplitude preserved in the steady state.
        let peak = y[2000..86000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.01, "peak {peak}");
    }

    #[test]
    fn streaming_equals_one_shot() {
        let x = sine(1000.0, 44_100, 0.5);
        let whole = resample_buffer(&x, 1, 44_100, 48_000);
        let mut r = Resampler::new(44_100, 48_000, 1);
        let mut out = Vec::new();
        for c in x.chunks(777) {
            r.process(c, &mut out);
        }
        r.finish(&mut out);
        assert_eq!(out, whole);
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let l = sine(300.0, 48_000, 0.5);
        let x: Vec<f32> = l.iter().flat_map(|v| [*v, 0.0]).collect();
        let y = resample_buffer(&x, 2, 48_000, 44_100);
        assert!(y.iter().skip(1).step_by(2).all(|v| v.abs() < 1e-6));
        assert!(y.iter().step_by(2).any(|v| v.abs() > 0.4));
    }
}
