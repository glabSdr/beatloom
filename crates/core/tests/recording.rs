//! Phase 2 acceptance tests: recording with a synthetic input (no device needed).

use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::{Command, Engine};
use beatloom_core::items::{frames_to_flicks, secs, ticks_to_flicks};
use beatloom_core::model::*;
use beatloom_core::record::{finalize_take, Recorder, SineSource, TakeTarget};
use beatloom_core::render::render_project;
use beatloom_core::SampleLibrary;

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("beatloom-rec-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("assets")).unwrap();
    d
}

fn open_gate() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(true))
}

/// Wait (bounded) until the recorder has captured `frames`.
fn wait_frames(r: &Recorder, frames: u64) {
    let t = Instant::now();
    while r.stats().frames.load(Ordering::Relaxed) < frames {
        assert!(t.elapsed() < Duration::from_secs(60), "capture stalled at {}", r.stats().frames.load(Ordering::Relaxed));
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn zero_crossing_hz(x: &[f32], sr: u32) -> f64 {
    x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f64 / 2.0 / (x.len() as f64 / sr as f64)
}

#[test]
fn ten_seconds_of_synthetic_input_become_a_wav_and_an_item_at_the_playhead() {
    let dir = tmp_dir("10s");
    let path = dir.join("assets/take.wav");
    let src = SineSource { total: Some(441_000), ..SineSource::new(440.0, 44_100, 1) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    wait_frames(&rec, 441_000);
    let mut take = rec.stop().unwrap();
    finalize_take(&mut take, 44_100).unwrap();
    assert!(path.exists() && !dir.join("assets/take.wav.part").exists(), "renamed from .part");
    let r = hound::WavReader::open(&path).unwrap();
    let spec = r.spec();
    assert_eq!((spec.sample_format, spec.bits_per_sample, spec.sample_rate), (hound::SampleFormat::Float, 32, 44_100));
    let dur = r.duration() as f64 / 44_100.0;
    assert!((dur - 10.0).abs() <= 0.05, "{dur} s");
    assert_eq!(take.xruns, 0);
    assert_eq!(take.peaks.pairs.len(), 441_000usize.div_ceil(256));
    // Placed at the playhead (bar 3 at 120 BPM = 4 s).
    let mut p = Project::empty();
    let playhead = ticks_to_flicks(768.0, p.bpm);
    let id = p.place_take("assets/take.wav", "take", take.frames, take.sample_rate, 0, playhead);
    let it = *p.item(id).unwrap();
    assert_eq!((it.start_time, it.length), (secs(4.0), secs(10.0)));
}

#[test]
fn device_48k_into_project_44k1_keeps_440hz() {
    let dir = tmp_dir("rate");
    let path = dir.join("assets/take.wav");
    let src = SineSource { total: Some(48_000 * 2), ..SineSource::new(440.0, 48_000, 1) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    wait_frames(&rec, 96_000);
    let mut take = rec.stop().unwrap();
    assert_eq!(take.sample_rate, 48_000, "captured at the device rate");
    finalize_take(&mut take, 44_100).unwrap();
    assert_eq!((take.sample_rate, take.frames), (44_100, 88_200), "resampled offline after stop");
    // Render the clip through the project.
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.place_take("assets/take.wav", "take", take.frames, take.sample_rate, 0, 0);
    let mut lib = SampleLibrary::new(Some(dir));
    assert!(lib.resolve_project(&mut p).is_empty());
    let out: Vec<f32> = render_project(&p, None, &lib, 44_100).iter().step_by(2).copied().collect();
    let hz = zero_crossing_hz(&out[1000..87_000], 44_100);
    assert!((hz - 440.0).abs() <= 4.4, "{hz} Hz");
}

#[test]
fn input_device_lost_mid_take_keeps_the_partial_audio() {
    let dir = tmp_dir("lost");
    let path = dir.join("assets/take.wav");
    let src = SineSource { lose_after: Some(30_000), ..SineSource::new(220.0, 44_100, 2) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    let t = Instant::now();
    while !rec.source_lost() {
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    let take = rec.stop().unwrap();
    assert!(take.source_lost);
    assert_eq!(take.frames, 30_000);
    assert_eq!(hound::WavReader::open(&path).unwrap().duration(), 30_000);
    let mut p = Project::empty();
    p.place_take("assets/take.wav", "take", take.frames, take.sample_rate, 0, 0);
    assert_eq!(p.playlist.items.len(), 1);
}

/// In-memory writer that fails every write past `limit` bytes (simulated full disk).
#[derive(Clone)]
struct FailingDisk {
    buf: Arc<Mutex<Cursor<Vec<u8>>>>,
    limit: u64,
}

impl Write for FailingDisk {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut c = self.buf.lock().unwrap();
        if c.position() + data.len() as u64 > self.limit {
            return Err(std::io::Error::other("No space left on device"));
        }
        c.write(data)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for FailingDisk {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.buf.lock().unwrap().seek(pos)
    }
}

#[test]
fn disk_write_failure_stops_cleanly_and_keeps_the_partial_take() {
    let disk = FailingDisk { buf: Arc::new(Mutex::new(Cursor::new(Vec::new()))), limit: 200_000 };
    let src = SineSource::new(440.0, 44_100, 1); // endless
    let rec = Recorder::start_to(Box::new(src), TakeTarget::Custom(Box::new(disk.clone())), open_gate(), None).unwrap();
    let t = Instant::now();
    while rec.write_failed().is_none() {
        assert!(t.elapsed() < Duration::from_secs(10), "failure not reported");
        std::thread::sleep(Duration::from_millis(2));
    }
    let take = rec.stop().unwrap();
    assert!(take.error.as_deref().unwrap().contains("disk write failed"));
    assert!(take.frames > 0 && take.frames < 50_000, "{} frames kept", take.frames);
    // What was kept is a valid WAV whose header matches the frames written.
    let bytes = disk.buf.lock().unwrap().get_ref().clone();
    let r = hound::WavReader::new(Cursor::new(bytes)).unwrap();
    assert!(r.duration() as u64 <= take.frames + 1024 / 4);
}

#[test]
fn disk_failure_on_a_bad_path_errors_before_recording() {
    let src = SineSource::new(440.0, 44_100, 1);
    let bad = std::path::Path::new("/proc/definitely/not/writable/take.wav");
    assert!(Recorder::start(Box::new(src), bad, open_gate(), None).is_err());
}

#[test]
fn clipping_input_is_recorded_unclipped_and_flagged() {
    let dir = tmp_dir("clip");
    let path = dir.join("assets/take.wav");
    let src = SineSource { amplitude: 1.5, total: Some(4410), ..SineSource::new(100.0, 44_100, 1) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    wait_frames(&rec, 4410);
    assert!(rec.stats().take_peak() > 1.4, "meter sees > 0 dBFS");
    let take = rec.stop().unwrap();
    assert!(take.clipped);
    let mx = hound::WavReader::open(&path).unwrap().samples::<f32>().map(|s| s.unwrap().abs()).fold(0.0, f32::max);
    assert!(mx > 1.4, "float WAV keeps the overs");
}

/// Full overdub flow through the engine: count-in, gate, song keeps playing, export has both.
#[test]
fn overdub_over_a_playing_pattern_exports_both() {
    let dir = tmp_dir("overdub");
    let sr = 44_100u32;
    let mut p = Project::empty();
    p.bpm = 120.0; // 1 bar = 2 s = 88 200 frames
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    for i in [0, 4, 8, 12] {
        p.patterns[0].set_step(k, i, Step { on: true, velocity: 1.0, ..Step::default() });
    }
    p.playlist.clips.push(Clip { pattern: 1, repeat: 4, ..Clip::default() });
    let lib = SampleLibrary::new(Some(dir.clone()));
    let (mut engine, mut ctrl) = Engine::new(sr);
    ctrl.send(Command::SetSong(Box::new(compile(&p, PlayMode::Song, &lib))));
    ctrl.send(Command::Seek(384.0)); // record from bar 2
    ctrl.send(Command::Record { count_in_bars: 1 });
    let gate = ctrl.shared.capture_gate.clone();
    let path = dir.join("assets/take.wav");
    let src = SineSource { realtime: false, ..SineSource::new(1000.0, sr, 1) };
    let rec = Recorder::start(Box::new(src), &path, gate.clone(), None).unwrap();
    let mut buf = vec![0.0f32; 512 * 2];
    // Count-in: one bar of metronome, the gate stays closed, nothing is captured.
    let mut rendered = 0usize;
    while rendered + 512 <= 88_200 - 512 {
        engine.render(&mut buf, 2);
        rendered += 512;
    }
    assert!(!gate.load(Ordering::Relaxed) && ctrl.shared.counting_in.load(Ordering::Relaxed));
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(rec.stats().frames.load(Ordering::Relaxed), 0, "nothing kept during the count-in");
    engine.render(&mut buf, 2);
    engine.render(&mut buf, 2);
    assert!(gate.load(Ordering::Relaxed), "gate opens after the count-in");
    assert!(ctrl.shared.playhead() >= 384.0, "song plays from the record position (overdub)");
    // Record ~1 bar while the song plays.
    for _ in 0..172 {
        engine.render(&mut buf, 2);
    }
    wait_frames(&rec, 44_100);
    ctrl.send(Command::Stop);
    engine.render(&mut buf, 2);
    assert!(!gate.load(Ordering::Relaxed));
    let mut take = rec.stop().unwrap();
    finalize_take(&mut take, 44_100).unwrap();
    assert!(take.frames >= 44_100);
    p.place_take("assets/take.wav", "take", take.frames, take.sample_rate, 0, ticks_to_flicks(384.0, p.bpm));
    let mut lib = SampleLibrary::new(Some(dir));
    let mut p2 = p.clone();
    assert!(lib.resolve_project(&mut p2).is_empty());
    let out: Vec<f32> = render_project(&p2, None, &lib, sr).iter().step_by(2).copied().collect();
    // Bar 1: kick only (no 1 kHz). Bar 2: kick + the 1 kHz take.
    let s = sr as usize;
    let tone_energy = |x: &[f32]| {
        // Goertzel at 1 kHz.
        let w = 2.0 * std::f64::consts::PI * 1000.0 / sr as f64;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for v in x {
            let s0 = *v as f64 + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt() / x.len() as f64
    };
    assert!(tone_energy(&out[2 * s + 2000..2 * s + 30_000]) > 20.0 * tone_energy(&out[2000..30_000]).max(1e-6), "take audible in bar 2");
    assert!(out[..s].iter().any(|v| v.abs() > 0.1), "pattern audible");
    let kick_bar2 = out[2 * s..2 * s + 2000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(kick_bar2 > 0.3, "pattern still plays under the take");
}

#[test]
fn canceled_count_in_records_nothing() {
    let (mut engine, mut ctrl) = Engine::new(44_100);
    ctrl.send(Command::Record { count_in_bars: 2 });
    let mut buf = vec![0.0f32; 1024];
    engine.render(&mut buf, 2);
    assert!(ctrl.shared.counting_in.load(Ordering::Relaxed));
    ctrl.send(Command::Stop);
    engine.render(&mut buf, 2);
    for _ in 0..400 {
        engine.render(&mut buf, 2);
    }
    assert!(!ctrl.shared.capture_gate.load(Ordering::Relaxed));
    assert!(!ctrl.shared.counting_in.load(Ordering::Relaxed));
}

#[test]
fn recording_inside_a_loop_region_runs_straight_through() {
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.playlist.clips.push(Clip { pattern: 1, repeat: 8, ..Clip::default() });
    p.playlist.loop_region = Some(LoopRegion { start_bar: 0, end_bar: 1 });
    let mut e = Engine::offline(44_100, compile(&p, PlayMode::Song, &SampleLibrary::default()));
    e.record(0);
    let mut buf = vec![0.0f32; 1024];
    for _ in 0..(44_100 * 3 / 512) {
        e.render(&mut buf, 2);
    }
    assert!(e.tick() > 384.0, "loop suspended while recording: tick {}", e.tick());
    e.stop();
    e.play();
    for _ in 0..(44_100 * 3 / 512) {
        e.render(&mut buf, 2);
    }
    assert!(e.tick() < 384.0, "looping again after the take");
}

#[test]
fn record_into_an_empty_project_and_mono_into_stereo() {
    let dir = tmp_dir("empty");
    let path = dir.join("assets/take.wav");
    let src = SineSource { total: Some(22_050), ..SineSource::new(440.0, 44_100, 1) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    wait_frames(&rec, 22_050);
    let take = rec.stop().unwrap();
    assert_eq!(take.channels, 1);
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.place_take("assets/take.wav", "take", take.frames, take.sample_rate, 0, 0);
    let mut lib = SampleLibrary::new(Some(dir));
    lib.resolve_project(&mut p);
    let out = render_project(&p, None, &lib, 44_100);
    // Mono source plays on both stereo channels.
    assert!(out.chunks(2).take(22_000).all(|f| f[0] == f[1]));
    assert!(out.iter().any(|v| v.abs() > 0.4));
    assert_eq!(p.items_end(), frames_to_flicks(22_050, 44_100));
}

/// A long take keeps memory bounded: the ring is fixed-size, the writer streams and peaks are
/// computed incrementally (one pair per 256 frames). 5 minutes here; the 60-minute variant is
/// `#[ignore]`d because it writes a 600 MB file (`cargo test -- --ignored sixty`).
fn long_take(minutes: u64, sr: u32) {
    let dir = tmp_dir(&format!("long{minutes}"));
    let path = dir.join("assets/take.wav");
    let frames = minutes * 60 * sr as u64;
    let src = SineSource { total: Some(frames), ..SineSource::new(440.0, sr, 1) };
    let rec = Recorder::start(Box::new(src), &path, open_gate(), None).unwrap();
    wait_frames(&rec, frames);
    let take = rec.stop().unwrap();
    assert_eq!(take.frames, frames);
    assert_eq!(take.xruns, 0);
    assert_eq!(take.peaks.pairs.len() as u64, frames.div_ceil(256));
    let peaks = beatloom_core::record::wav_file_peaks(&path).unwrap();
    assert_eq!(peaks.pairs.len() as u64, frames.div_ceil(256));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn five_minute_take_streams_with_bounded_memory() {
    long_take(5, 8_000);
}

#[test]
#[ignore]
fn sixty_minute_take_streams_with_bounded_memory() {
    long_take(60, 44_100);
}
