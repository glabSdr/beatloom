//! Decoded audio sample data + file decoding (WAV via hound, MP3/OGG/FLAC via symphonia).

use std::fmt;
use std::fs::File;
use std::path::Path;

/// Decoded audio: interleaved f32, 1 or 2 channels.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleData {
    pub data: Vec<f32>,
    pub channels: usize,
    pub sample_rate: u32,
}

impl SampleData {
    pub fn mono(data: Vec<f32>, sample_rate: u32) -> Self {
        SampleData { data, channels: 1, sample_rate }
    }

    /// Slice points dividing a sample into `n` equal parts (fractions, first is 0).
    pub fn equal_slices(n: usize) -> Vec<f32> {
        let n = n.max(1);
        (0..n).map(|i| i as f32 / n as f32).collect()
    }

    /// Transient detection for slicing (FL "Slice stretch / Slice map" chops at transients).
    /// Energy is measured in 10 ms windows; a slice starts where the energy jumps by a factor
    /// that shrinks as `sensitivity` (0..1) grows. Slices are at least 50 ms apart.
    /// Returns sorted fractions of the sample length, always starting with 0.
    pub fn detect_slices(&self, sensitivity: f32) -> Vec<f32> {
        let frames = self.frames();
        let win = (self.sample_rate as usize / 100).max(1);
        let energy: Vec<f32> = (0..frames.div_ceil(win))
            .map(|k| {
                let (a, b) = (k * win, ((k + 1) * win).min(frames));
                (a..b).map(|i| { let (l, r) = self.frame(i); let m = 0.5 * (l + r); m * m }).sum::<f32>() / (b - a).max(1) as f32
            })
            .collect();
        let max_e = energy.iter().fold(0.0f32, |m, e| m.max(*e));
        let mut out = vec![0.0f32];
        if max_e <= 0.0 || frames == 0 {
            return out;
        }
        let s = if sensitivity.is_finite() { sensitivity.clamp(0.0, 1.0) } else { 0.5 };
        let ratio = 4.0 - 3.0 * s;
        let floor = max_e * 0.02 * (1.0 - s).max(0.05);
        let min_gap = 5; // windows = 50 ms
        let mut last = 0usize;
        for k in 1..energy.len() {
            if energy[k] > floor && energy[k] > ratio * energy[k - 1].max(1e-12) && k - last >= min_gap {
                out.push((k * win) as f32 / frames as f32);
                last = k;
            }
        }
        out
    }

    /// Largest absolute sample value (0 for silence).
    pub fn peak(&self) -> f32 {
        self.data.iter().fold(0.0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m })
    }

    pub fn frames(&self) -> usize {
        self.data.len() / self.channels.max(1)
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }

    /// Stereo frame at integer index (mono is duplicated). Out of range → silence.
    #[inline]
    pub fn frame(&self, i: usize) -> (f32, f32) {
        if self.channels == 2 {
            match (self.data.get(2 * i), self.data.get(2 * i + 1)) {
                (Some(&l), Some(&r)) => (l, r),
                _ => (0.0, 0.0),
            }
        } else {
            let v = self.data.get(i).copied().unwrap_or(0.0);
            (v, v)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for DecodeError {}

/// Extensions the browser shows / the decoder accepts.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["wav", "wave", "mp3", "ogg", "oga", "flac"];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Decode any supported file into memory.
pub fn decode_file(path: &Path) -> Result<SampleData, DecodeError> {
    if !path.exists() {
        return Err(DecodeError(format!("file not found: {}", path.display())));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let result = if ext == "wav" || ext == "wave" {
        decode_wav(path).or_else(|_| decode_symphonia(path, &ext))
    } else {
        decode_symphonia(path, &ext)
    }?;
    if result.frames() == 0 {
        return Err(DecodeError(format!("file contains no audio: {}", path.display())));
    }
    Ok(result)
}

fn decode_wav(path: &Path) -> Result<SampleData, DecodeError> {
    let err = |e: hound::Error| DecodeError(format!("{}: {e}", path.display()));
    let mut r = hound::WavReader::open(path).map_err(err)?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>().map_err(err)?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(8, 32) - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 * scale)).collect::<Result<_, _>>().map_err(err)?
        }
    };
    Ok(to_max_stereo(raw, ch, spec.sample_rate))
}

fn to_max_stereo(raw: Vec<f32>, ch: usize, sample_rate: u32) -> SampleData {
    if ch <= 2 {
        let frames = raw.len() / ch;
        let mut data = raw;
        data.truncate(frames * ch);
        return SampleData { data, channels: ch, sample_rate };
    }
    let data = raw.chunks_exact(ch).flat_map(|f| [f[0], f[1]]).collect();
    SampleData { data, channels: 2, sample_rate }
}

/// Duration in seconds from the file header only (no decoding): cheap enough for a drag ghost.
/// `None` when the container does not state it.
pub fn probe_duration(path: &Path) -> Option<f64> {
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    if !is_supported(path) {
        return None;
    }
    if let Ok(r) = hound::WavReader::open(path) {
        return Some(r.duration() as f64 / r.spec().sample_rate.max(1) as f64);
    }
    let file = File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default()).ok()?;
    let track = probed.format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL)?;
    let (frames, sr) = (track.codec_params.n_frames?, track.codec_params.sample_rate?);
    Some(frames as f64 / sr.max(1) as f64)
}

fn decode_symphonia(path: &Path, ext: &str) -> Result<SampleData, DecodeError> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error as SErr;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let e = |m: String| DecodeError(format!("{}: {m}", path.display()));
    let file = File::open(path).map_err(|x| e(x.to_string()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if !ext.is_empty() {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|x| e(format!("unsupported or corrupt file ({x})")))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| e("no audio track".into()))?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|x| e(format!("unsupported codec ({x})")))?;

    let mut out: Vec<f32> = Vec::new();
    let mut out_ch = 0usize;
    let mut sbuf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(ref x)) if x.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SErr::ResetRequired) => break,
            Err(x) => return Err(e(x.to_string())),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                sample_rate = spec.rate;
                let ch = spec.channels.count().max(1);
                let needed = buf.capacity() as u64;
                let sb = match &mut sbuf {
                    Some(sb) if sb.capacity() as u64 >= needed * ch as u64 => sb,
                    _ => sbuf.insert(SampleBuffer::<f32>::new(needed, spec)),
                };
                sb.copy_interleaved_ref(buf);
                let s = sb.samples();
                let take = ch.min(2);
                if out_ch == 0 {
                    out_ch = take;
                }
                for f in s.chunks_exact(ch) {
                    if out_ch == 2 {
                        out.push(f[0]);
                        out.push(if take == 2 { f[1] } else { f[0] });
                    } else {
                        out.push(f[0]);
                    }
                }
            }
            Err(SErr::DecodeError(_)) => continue,
            Err(SErr::IoError(_)) => break,
            Err(x) => return Err(e(x.to_string())),
        }
    }
    Ok(SampleData { data: out, channels: out_ch.max(1), sample_rate })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("beatloom-sample-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    fn write_wav(path: &Path, sr: u32, ch: u16, bits: u16, frames: usize) {
        let spec = hound::WavSpec { channels: ch, sample_rate: sr, bits_per_sample: bits, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        let amp = ((1i64 << (bits - 1)) - 1) as f64 * 0.5;
        for i in 0..frames {
            let v = (amp * (i as f64 * 0.05).sin()) as i32;
            for _ in 0..ch {
                w.write_sample(v).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    fn decodes_wav_16_and_24_bit_and_unicode_names() {
        let p = tmp("🥁 kick – ü.wav");
        write_wav(&p, 48_000, 2, 24, 1000);
        let s = decode_file(&p).unwrap();
        assert_eq!(s.channels, 2);
        assert_eq!(s.sample_rate, 48_000);
        assert_eq!(s.frames(), 1000);
        assert!(s.data.iter().all(|v| v.abs() <= 0.51));
        let p16 = tmp("mono16.wav");
        write_wav(&p16, 22_050, 1, 16, 11_025);
        let s = decode_file(&p16).unwrap();
        assert!((s.duration_secs() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn missing_and_garbage_files_error() {
        assert!(decode_file(Path::new("/definitely/not/here.wav")).is_err());
        let p = tmp("garbage.mp3");
        std::fs::write(&p, b"this is not audio at all").unwrap();
        assert!(decode_file(&p).is_err());
    }

    #[test]
    fn multichannel_downmixed_to_stereo() {
        let s = to_max_stereo(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3, 44_100);
        assert_eq!(s.channels, 2);
        assert_eq!(s.data, vec![1.0, 2.0, 4.0, 5.0]);
    }
}
