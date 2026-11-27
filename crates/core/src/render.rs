//! Offline (non-realtime) rendering and WAV export. Deterministic: the same
//! project renders bit-identical output.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::compile::{compile_for_export, CompiledSong};
use crate::engine::Engine;
use crate::library::SampleLibrary;
use crate::model::{PatternId, Project};
use crate::time::samples_per_tick;

pub const EXPORT_SAMPLE_RATE: u32 = 44_100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Sixteen,
    TwentyFour,
}

impl BitDepth {
    pub fn bits(self) -> u16 {
        match self {
            BitDepth::Sixteen => 16,
            BitDepth::TwentyFour => 24,
        }
    }
}

/// Exact number of frames for a compiled (non-looping) song.
pub fn song_frames(song: &CompiledSong, sample_rate: u32) -> usize {
    (song.length_ticks * samples_per_tick(song.bpm, sample_rate as f64)).round() as usize
}

/// Render a compiled song to interleaved stereo f32.
/// `progress` gets 0..=1; returning early when `cancel` is set yields `None`.
pub fn render_song(song: CompiledSong, sample_rate: u32, progress: &dyn Fn(f32), cancel: Option<&AtomicBool>) -> Option<Vec<f32>> {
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
    progress(1.0);
    Some(out)
}

/// Render the project as it would be exported (see [`compile_for_export`]).
pub fn render_project(project: &Project, current_pattern: Option<PatternId>, lib: &SampleLibrary, sample_rate: u32) -> Vec<f32> {
    let song = compile_for_export(project, current_pattern, lib);
    render_song(song, sample_rate, &|_| {}, None).unwrap_or_default()
}

/// Encode interleaved stereo f32 into a WAV file (clipped to ±1, no dither → deterministic).
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32, depth: BitDepth) -> Result<(), String> {
    let spec = hound::WavSpec { channels: 2, sample_rate, bits_per_sample: depth.bits(), sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    let max = ((1i64 << (depth.bits() - 1)) - 1) as f32;
    for &s in samples {
        let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        w.write_sample((v * max).round() as i32).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// Encode to an in-memory WAV (used by determinism tests).
pub fn wav_bytes(samples: &[f32], sample_rate: u32, depth: BitDepth) -> Vec<u8> {
    let spec = hound::WavSpec { channels: 2, sample_rate, bits_per_sample: depth.bits(), sample_format: hound::SampleFormat::Int };
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut cur, spec).expect("in-memory wav");
        let max = ((1i64 << (depth.bits() - 1)) - 1) as f32;
        for &s in samples {
            let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            w.write_sample((v * max).round() as i32).expect("write");
        }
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
    let song = compile_for_export(project, current_pattern, lib);
    let audio = render_song(song, EXPORT_SAMPLE_RATE, progress, cancel).ok_or_else(|| "export cancelled".to_string())?;
    write_wav(path, &audio, EXPORT_SAMPLE_RATE, depth)?;
    Ok(audio.len() as f64 / 2.0 / EXPORT_SAMPLE_RATE as f64)
}
