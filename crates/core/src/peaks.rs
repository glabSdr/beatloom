//! Waveform peaks: (min, max) of the mono mix per block of source frames, built incrementally
//! so long files (and live recordings) are processed in bounded chunks.

use crate::sample::SampleData;

/// Source frames per peak pair.
pub const PEAK_BLOCK: usize = 256;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peaks {
    pub sample_rate: u32,
    /// (min, max) per [`PEAK_BLOCK`] frames.
    pub pairs: Vec<(f32, f32)>,
}

impl Peaks {
    /// Peaks of a decoded sample (processed in 64 k-frame chunks).
    pub fn of(s: &SampleData) -> Peaks {
        let mut b = PeakBuilder::new(s.channels, s.sample_rate);
        for c in s.data.chunks(65_536 * s.channels.max(1)) {
            b.push(c);
        }
        b.finish()
    }

    /// (min, max) over the source time range `[t0, t1)` in seconds; `None` outside the data.
    pub fn range(&self, t0: f64, t1: f64) -> Option<(f32, f32)> {
        let per = self.sample_rate.max(1) as f64 / PEAK_BLOCK as f64;
        let a = (t0 * per).floor().max(0.0) as usize;
        let b = ((t1 * per).ceil() as usize).max(a + 1).min(self.pairs.len());
        if a >= b {
            return None;
        }
        Some(self.pairs[a..b].iter().fold((f32::MAX, f32::MIN), |(lo, hi), (mn, mx)| (lo.min(*mn), hi.max(*mx))))
    }

    pub fn duration_secs(&self) -> f64 {
        (self.pairs.len() * PEAK_BLOCK) as f64 / self.sample_rate.max(1) as f64
    }
}

/// Incremental peak computation (feed interleaved blocks of any size).
pub struct PeakBuilder {
    channels: usize,
    out: Peaks,
    count: usize,
    lo: f32,
    hi: f32,
}

impl PeakBuilder {
    pub fn new(channels: usize, sample_rate: u32) -> Self {
        PeakBuilder { channels: channels.max(1), out: Peaks { sample_rate, pairs: Vec::new() }, count: 0, lo: f32::MAX, hi: f32::MIN }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        for f in interleaved.chunks_exact(self.channels) {
            let m = f.iter().sum::<f32>() / self.channels as f32;
            let m = if m.is_finite() { m } else { 0.0 };
            self.lo = self.lo.min(m);
            self.hi = self.hi.max(m);
            self.count += 1;
            if self.count == PEAK_BLOCK {
                self.out.pairs.push((self.lo, self.hi));
                self.count = 0;
                self.lo = f32::MAX;
                self.hi = f32::MIN;
            }
        }
    }

    pub fn finish(mut self) -> Peaks {
        if self.count > 0 {
            self.out.pairs.push((self.lo, self.hi));
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_track_min_max_per_block() {
        let mut d = vec![0.0f32; 1000];
        d[300] = 0.9;
        d[600] = -0.5;
        let p = Peaks::of(&SampleData::mono(d, 1000));
        assert_eq!(p.pairs.len(), 4);
        assert_eq!(p.pairs[1], (0.0, 0.9));
        assert_eq!(p.pairs[2], (-0.5, 0.0));
        assert_eq!(p.range(0.0, 1.0), Some((-0.5, 0.9)));
        assert_eq!(p.range(5.0, 6.0), None);
    }
}
