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

/// Export settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportOptions {
    pub depth: BitDepth,
    pub tail: TailMode,
    /// One of [`EXPORT_RATES`].
    pub sample_rate: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { depth: BitDepth::Sixteen, tail: TailMode::Cut, sample_rate: EXPORT_SAMPLE_RATE }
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

/// [`export_wav`] with full export options.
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
    let song = compile_for_export(project, current_pattern, lib);
    let audio = render_song_with(song, rate, opts.tail, progress, cancel).ok_or_else(|| "export cancelled".to_string())?;
    write_wav(path, &audio, rate, opts.depth)?;
    Ok(audio.len() as f64 / 2.0 / rate as f64)
}
