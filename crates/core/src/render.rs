//! Offline (non-realtime) rendering and WAV export. Deterministic: the same
//! project renders bit-identical output.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::compile::{compile_for_export, CompiledSong};
use crate::engine::Engine;
use crate::library::SampleLibrary;
use crate::model::{PatternId, Project};
use crate::time::samples_per_tick;

/// Default export sample rate.
pub const EXPORT_SAMPLE_RATE: u32 = 44_100;
/// Sample rates the export dialog offers.
pub const EXPORT_RATES: [u32; 4] = [44_100, 48_000, 88_200, 96_000];

/// WAV sample format (FL Studio "Exporting Audio & MIDI" › WAV bit depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Sixteen,
    TwentyFour,
    /// IEEE 32-bit float: lossless copy of the renderer's output, no clipping.
    Float32,
}

impl BitDepth {
    pub fn bits(self) -> u16 {
        match self {
            BitDepth::Sixteen => 16,
            BitDepth::TwentyFour => 24,
            BitDepth::Float32 => 32,
        }
    }

    fn spec(self, sample_rate: u32) -> hound::WavSpec {
        let sample_format = if self == BitDepth::Float32 { hound::SampleFormat::Float } else { hound::SampleFormat::Int };
        hound::WavSpec { channels: 2, sample_rate, bits_per_sample: self.bits(), sample_format }
    }
}

/// What happens to sound still ringing at the end of the song
/// (FL Studio "Exporting Audio & MIDI" › Project type › Tail).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TailMode {
    /// Stop exactly at the song end (default; matches the export-duration acceptance criterion).
    #[default]
    Cut,
    /// Keep rendering after the end until every voice has finished (capped at [`MAX_TAIL_SECS`]).
    Leave,
    /// Render the tail, then mix it into the start of the song; the length stays exact (seamless loops).
    Wrap,
}

/// Longest tail rendered by [`TailMode::Leave`] / [`TailMode::Wrap`].
pub const MAX_TAIL_SECS: u32 = 30;

/// Output file format (FL Studio "Exporting Audio & MIDI" › Output format).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExportFormat {
    #[default]
    Wav,
    /// Lossless FLAC (16 or 24 bit), encoded in-house (see [`encode_flac`]).
    Flac,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Wav => "wav",
            ExportFormat::Flac => "flac",
        }
    }
}

/// Export settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportOptions {
    pub depth: BitDepth,
    pub tail: TailMode,
    /// One of [`EXPORT_RATES`].
    pub sample_rate: u32,
    pub format: ExportFormat,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { depth: BitDepth::Sixteen, tail: TailMode::Cut, sample_rate: EXPORT_SAMPLE_RATE, format: ExportFormat::Wav }
    }
}

/// Exact number of frames for a compiled (non-looping) song.
pub fn song_frames(song: &CompiledSong, sample_rate: u32) -> usize {
    (song.length_ticks * samples_per_tick(song.bpm, sample_rate as f64)).round() as usize
}

/// Render a compiled song to interleaved stereo f32.
/// `progress` gets 0..=1; returning early when `cancel` is set yields `None`.
pub fn render_song(song: CompiledSong, sample_rate: u32, progress: &dyn Fn(f32), cancel: Option<&AtomicBool>) -> Option<Vec<f32>> {
    render_song_with(song, sample_rate, TailMode::Cut, progress, cancel)
}

/// [`render_song`] with a tail mode.
pub fn render_song_with(song: CompiledSong, sample_rate: u32, tail: TailMode, progress: &dyn Fn(f32), cancel: Option<&AtomicBool>) -> Option<Vec<f32>> {
    let frames = song_frames(&song, sample_rate);
    let mut engine = Engine::offline(sample_rate, song);
    engine.play();
    let mut out = vec![0.0f32; frames * 2];
    const BLOCK: usize = 1024;
    let total_blocks = frames.div_ceil(BLOCK).max(1);
    for (i, chunk) in out.chunks_mut(BLOCK * 2).enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return None;
        }
        engine.render(chunk, 2);
        if i % 64 == 0 {
            progress(i as f32 / total_blocks as f32);
        }
    }
    if tail != TailMode::Cut {
        // Render the remainder block by block until every voice has finished.
        let cap = MAX_TAIL_SECS as usize * sample_rate as usize * 2;
        let mut rest = Vec::new();
        let mut block = vec![0.0f32; BLOCK * 2];
        while engine.active_voices() > 0 && rest.len() < cap {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return None;
            }
            engine.render(&mut block, 2);
            rest.extend_from_slice(&block);
        }
        // Drop the silent end of the last block (keep whole stereo frames).
        let end = rest.iter().rposition(|v| *v != 0.0).map_or(0, |i| (i / 2 + 1) * 2);
        rest.truncate(end.min(cap));
        match tail {
            TailMode::Leave => out.extend_from_slice(&rest),
            TailMode::Wrap if !out.is_empty() => {
                let n = out.len();
                for (i, v) in rest.iter().enumerate() {
                    out[i % n] += *v;
                }
            }
            _ => {}
        }
    }
    progress(1.0);
    Some(out)
}

/// Render the project as it would be exported (see [`compile_for_export`]).
pub fn render_project(project: &Project, current_pattern: Option<PatternId>, lib: &SampleLibrary, sample_rate: u32) -> Vec<f32> {
    let song = compile_for_export(project, current_pattern, lib);
    render_song(song, sample_rate, &|_| {}, None).unwrap_or_default()
}

/// [`render_project`] with export options (tail mode, sample rate).
pub fn render_project_with(project: &Project, current_pattern: Option<PatternId>, lib: &SampleLibrary, opts: &ExportOptions) -> Vec<f32> {
    let song = compile_for_export(project, current_pattern, lib);
    render_song_with(song, opts.sample_rate, opts.tail, &|_| {}, None).unwrap_or_default()
}

/// Write samples: integers are clipped to ±1 and rounded (no dither, so deterministic);
/// float is written as is (non-finite values become 0).
fn encode<W: std::io::Write + std::io::Seek>(w: &mut hound::WavWriter<W>, samples: &[f32], depth: BitDepth) -> Result<(), String> {
    if depth == BitDepth::Float32 {
        for &s in samples {
            w.write_sample(if s.is_finite() { s } else { 0.0 }).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let max = ((1i64 << (depth.bits() - 1)) - 1) as f32;
    for &s in samples {
        let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        w.write_sample((v * max).round() as i32).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Encode interleaved stereo f32 into a WAV file.
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32, depth: BitDepth) -> Result<(), String> {
    let mut w = hound::WavWriter::create(path, depth.spec(sample_rate)).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    encode(&mut w, samples, depth)?;
    w.finalize().map_err(|e| e.to_string())
}

/// Encode to an in-memory WAV (used by determinism tests).
pub fn wav_bytes(samples: &[f32], sample_rate: u32, depth: BitDepth) -> Vec<u8> {
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut cur, depth.spec(sample_rate)).expect("in-memory wav");
        encode(&mut w, samples, depth).expect("write");
        w.finalize().expect("finalize");
    }
    cur.into_inner()
}

/// Full export: compile, render, write. Returns duration in seconds.
pub fn export_wav(
    project: &Project,
    current_pattern: Option<PatternId>,
    lib: &SampleLibrary,
    path: &Path,
    depth: BitDepth,
    progress: &dyn Fn(f32),
    cancel: Option<&AtomicBool>,
) -> Result<f64, String> {
    export_wav_with(project, current_pattern, lib, path, &ExportOptions { depth, ..ExportOptions::default() }, progress, cancel)
}

// ---------------------------------------------------------------------------------------------
// FLAC encoder (no dependency): fixed linear predictors (order 0–4) with Rice-coded residuals,
// CONSTANT / VERBATIM fallbacks, 4096-sample blocks, independent stereo channels.
// Format reference: https://xiph.org/flac/format.html

const FLAC_BLOCK: usize = 4096;

struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter { buf: Vec::new(), acc: 0, n: 0 }
    }
    /// Append the low `bits` bits of `v` (bits ≤ 32), most significant first.
    fn put(&mut self, v: u64, bits: u32) {
        if bits == 0 {
            return;
        }
        self.acc = (self.acc << bits) | (v & ((1u64 << bits) - 1));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.buf.push((self.acc >> self.n) as u8);
        }
        self.acc &= (1u64 << self.n) - 1;
    }
    fn put_signed(&mut self, v: i64, bits: u32) {
        self.put(v as u64, bits);
    }
    /// `q` zero bits followed by a one.
    fn unary(&mut self, mut q: u64) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q as u32 + 1);
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |mut c, &b| {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
        c
    })
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |mut c, &b| {
        c ^= (b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
        }
        c
    })
}

/// FLAC's UTF-8-style coding of the frame number.
fn put_utf8(bw: &mut BitWriter, v: u64) {
    if v < 0x80 {
        return bw.put(v, 8);
    }
    let n = match v {
        0..=0x7FF => 2,
        0x800..=0xFFFF => 3,
        0x1_0000..=0x1F_FFFF => 4,
        0x20_0000..=0x3FF_FFFF => 5,
        _ => 6,
    };
    let lead = (0xFF00u32 >> n) as u64 & 0xFF;
    bw.put(lead | (v >> (6 * (n - 1))), 8);
    for i in (0..n - 1).rev() {
        bw.put(0x80 | ((v >> (6 * i)) & 0x3F), 8);
    }
}

fn fixed_residual(x: &[i32], order: usize) -> Vec<i64> {
    (order..x.len())
        .map(|i| {
            let s = |k: usize| x[i - k] as i64;
            match order {
                0 => s(0),
                1 => s(0) - s(1),
                2 => s(0) - 2 * s(1) + s(2),
                3 => s(0) - 3 * s(1) + 3 * s(2) - s(3),
                _ => s(0) - 4 * s(1) + 6 * s(2) - 4 * s(3) + s(4),
            }
        })
        .collect()
}

fn zigzag(r: i64) -> u64 {
    ((r << 1) ^ (r >> 63)) as u64
}

/// Rice parameter (0..=30) and total residual bits for a partition.
fn rice_cost(res: &[i64]) -> (u32, u64) {
    let sum: u64 = res.iter().map(|&r| zigzag(r)).sum();
    let mean = sum / res.len().max(1) as u64;
    let k = if mean == 0 { 0 } else { (63 - mean.leading_zeros()).min(30) };
    let bits = res.iter().map(|&r| (zigzag(r) >> k) + 1 + k as u64).sum();
    (k, bits)
}

fn encode_subframe(bw: &mut BitWriter, x: &[i32], bps: u32) {
    if x.iter().all(|&v| v == x[0]) {
        bw.put(0b0000_0000, 8); // CONSTANT
        return bw.put_signed(x[0] as i64, bps);
    }
    let verbatim_bits = bps as u64 * x.len() as u64;
    let best = (0..=4usize.min(x.len().saturating_sub(1)))
        .map(|order| {
            let res = fixed_residual(x, order);
            let (k, bits) = rice_cost(&res);
            (order, res, k, bits + order as u64 * bps as u64 + 2 + 4 + 5)
        })
        .min_by_key(|(_, _, _, bits)| *bits);
    match best {
        Some((order, res, k, bits)) if bits < verbatim_bits => {
            bw.put(0, 1);
            bw.put(0b001000 | order as u64, 6); // FIXED, predictor order
            bw.put(0, 1);
            for &v in &x[..order] {
                bw.put_signed(v as i64, bps);
            }
            bw.put(0b01, 2); // RICE2 (5-bit parameters)
            bw.put(0, 4); // partition order 0
            bw.put(k as u64, 5);
            for &r in &res {
                let u = zigzag(r);
                bw.unary(u >> k);
                bw.put(u & ((1u64 << k) - 1), k);
            }
        }
        _ => {
            bw.put(0b0000_0010, 8); // VERBATIM
            for &v in x {
                bw.put_signed(v as i64, bps);
            }
        }
    }
}

/// Encode interleaved stereo f32 as a FLAC stream (16 or 24 bit, same rounding as WAV).
pub fn encode_flac(samples: &[f32], sample_rate: u32, depth: BitDepth) -> Result<Vec<u8>, String> {
    let bps = match depth {
        BitDepth::Sixteen => 16u32,
        BitDepth::TwentyFour => 24,
        BitDepth::Float32 => return Err("FLAC export supports 16 or 24 bit only".into()),
    };
    let max = ((1i64 << (bps - 1)) - 1) as f32;
    let q = |s: f32| ((if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }) * max).round() as i32;
    let frames = samples.len() / 2;
    let (left, right): (Vec<i32>, Vec<i32>) = (0..frames).map(|i| (q(samples[2 * i]), q(samples[2 * i + 1]))).unzip();
    let block = FLAC_BLOCK.min(frames.max(1));
    let mut out = b"fLaC".to_vec();
    // STREAMINFO (last metadata block).
    let mut bw = BitWriter::new();
    bw.put(1, 1);
    bw.put(0, 7);
    bw.put(34, 24);
    bw.put(block as u64, 16);
    bw.put(block as u64, 16);
    bw.put(0, 24); // min frame size unknown
    bw.put(0, 24); // max frame size unknown
    bw.put(sample_rate as u64, 20);
    bw.put(1, 3); // channels - 1
    bw.put(bps as u64 - 1, 5);
    bw.put((frames as u64) >> 32, 4);
    bw.put(frames as u64 & 0xFFFF_FFFF, 32);
    for _ in 0..4 {
        bw.put(0, 32); // MD5 unknown
    }
    out.extend_from_slice(&bw.buf);
    for (fi, start) in (0..frames).step_by(block).enumerate() {
        let end = (start + block).min(frames);
        let mut bw = BitWriter::new();
        bw.put(0xFFF8, 16); // sync, fixed blocksize
        bw.put(0b0111, 4); // block size: 16-bit (n-1) at end of header
        bw.put(0b0000, 4); // sample rate: from STREAMINFO
        bw.put(0b0001, 4); // two independent channels
        bw.put(if bps == 16 { 0b100 } else { 0b110 }, 3);
        bw.put(0, 1);
        put_utf8(&mut bw, fi as u64);
        bw.put((end - start - 1) as u64, 16);
        let crc = crc8(&bw.buf);
        bw.put(crc as u64, 8);
        encode_subframe(&mut bw, &left[start..end], bps);
        encode_subframe(&mut bw, &right[start..end], bps);
        bw.align();
        let crc = crc16(&bw.buf);
        bw.put(crc as u64, 16);
        out.extend_from_slice(&bw.buf);
    }
    Ok(out)
}

/// [`export_wav`] with full export options (format, bit depth, rate, tail).
pub fn export_wav_with(
    project: &Project,
    current_pattern: Option<PatternId>,
    lib: &SampleLibrary,
    path: &Path,
    opts: &ExportOptions,
    progress: &dyn Fn(f32),
    cancel: Option<&AtomicBool>,
) -> Result<f64, String> {
    let rate = opts.sample_rate;
    if !EXPORT_RATES.contains(&rate) {
        return Err(format!("unsupported export sample rate {rate} Hz (use one of {EXPORT_RATES:?})"));
    }
    if opts.format == ExportFormat::Flac && opts.depth == BitDepth::Float32 {
        return Err("FLAC export supports 16 or 24 bit only".into());
    }
    let song = compile_for_export(project, current_pattern, lib);
    let audio = render_song_with(song, rate, opts.tail, progress, cancel).ok_or_else(|| "export cancelled".to_string())?;
    match opts.format {
        ExportFormat::Wav => write_wav(path, &audio, rate, opts.depth)?,
        ExportFormat::Flac => std::fs::write(path, encode_flac(&audio, rate, opts.depth)?).map_err(|e| format!("cannot write {}: {e}", path.display()))?,
    }
    Ok(audio.len() as f64 / 2.0 / rate as f64)
}

/// File-name-safe version of a channel or project name.
fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || " -_().".contains(c) { c } else { '_' }).collect();
    let t = t.trim().to_string();
    if t.is_empty() { "Untitled".into() } else { t }
}

/// The files [`export_stems`] writes: each output path with the project variant to render
/// (all other channels muted for a stem; the project as is for the master).
pub fn stem_jobs(project: &Project, dir: &Path, base: &str, include_master: bool, format: ExportFormat) -> Vec<(std::path::PathBuf, Project)> {
    let any_solo = project.channels.iter().any(|c| c.solo);
    let ext = format.extension();
    let base = safe_name(base);
    let mut jobs = Vec::new();
    if include_master {
        jobs.push((dir.join(format!("{base} - Master.{ext}")), project.clone()));
    }
    for (i, c) in project.channels.iter().enumerate() {
        let audible = !c.mute && (!any_solo || c.solo);
        let has_content = project.patterns.iter().any(|p| p.has_content_for(c.id));
        if audible && has_content {
            let mut p = project.clone();
            for o in &mut p.channels {
                o.mute = o.id != c.id;
                o.solo = false;
            }
            p.playlist.items.clear();
            jobs.push((dir.join(format!("{base} - {} {}.{ext}", i + 1, safe_name(&c.name))), p));
        }
    }
    // Audio items get one stem of their own (they belong to no channel).
    if project.playlist.items.iter().any(|i| project.playlist.track_audible(i.track)) {
        let mut p = project.clone();
        for o in &mut p.channels {
            o.mute = true;
            o.solo = false;
        }
        jobs.push((dir.join(format!("{base} - Audio items.{ext}")), p));
    }
    jobs
}

/// Stems (FL "Split Mixer Tracks"; Beatloom has no insert routing, so one stem per channel): render every
/// audible channel that has content on its own into `dir`, named `"{base} - {n} {channel}.{ext}"`
/// (`n` = position in the rack), plus `"{base} - Master.{ext}"` when `include_master`.
/// Muted (or un-soloed) and empty channels are skipped. All files are sample-aligned and equally long.
#[allow(clippy::too_many_arguments)]
pub fn export_stems(
    project: &Project,
    current_pattern: Option<PatternId>,
    lib: &SampleLibrary,
    dir: &Path,
    base: &str,
    include_master: bool,
    opts: &ExportOptions,
    progress: &dyn Fn(f32),
    cancel: Option<&AtomicBool>,
) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let jobs = stem_jobs(project, dir, base, include_master, opts.format);
    let n = jobs.len().max(1) as f32;
    let mut written = Vec::new();
    for (k, (path, p)) in jobs.into_iter().enumerate() {
        let sub = |f: f32| progress((k as f32 + f) / n);
        export_wav_with(&p, current_pattern, lib, &path, opts, &sub, cancel)?;
        written.push(path);
    }
    progress(1.0);
    Ok(written)
}
