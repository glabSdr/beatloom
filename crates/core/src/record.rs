//! Audio recording: input callback → SPSC sample ring → writer thread → WAV on disk.
//!
//! The callback side ([`CaptureSink::push`]) never allocates, locks, blocks or touches the
//! filesystem: it copies the block into a lock-free ring and updates atomics (meter, xruns).
//! The writer thread drains the ring into `<name>.wav.part` and renames it to `<name>.wav` when the
//! take is finalised, so a half-written file never appears under the final name.

use std::io::{Seek, Write};

/// File target, deliberately unbuffered: `WavStream` already writes 64 KiB blocks, and a buffer
/// could hold bytes a full disk will never accept, which would make the final header patch fail.
fn file_writer(f: std::fs::File) -> Box<dyn WriteSeek> {
    Box::new(f)
}
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::peaks::{PeakBuilder, Peaks};
use crate::spsc::{sample_ring, SampleConsumer, SampleProducer};

/// Ring capacity in seconds of audio.
pub const RING_SECS: usize = 4;

/// Live capture telemetry (shared between the callback, the writer and the UI).
#[derive(Default, Debug)]
pub struct CaptureStats {
    /// Frames accepted into the take.
    pub frames: AtomicU64,
    /// Callback blocks dropped because the ring was full.
    pub xruns: AtomicU64,
    /// Peak |sample| since the UI last read it (f32 bits; non-negative floats order like ints).
    peak_bits: AtomicU32,
    /// Any sample at or above 0 dBFS during the take.
    pub clipped: AtomicBool,
    /// The input device reported an error / disappeared.
    pub lost: AtomicBool,
    /// The writer failed (disk full, I/O error).
    pub write_failed: AtomicBool,
}

impl CaptureStats {
    /// Peak since the last call (and reset). Linear 0..; ≥ 1.0 means clipping.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.swap(0, Ordering::Relaxed))
    }
}

/// Peak in dBFS (−inf → `None`).
pub fn peak_dbfs(peak: f32) -> Option<f32> {
    (peak > 1e-9).then(|| 20.0 * peak.log10())
}

/// Callback-side handle. Owned by the input stream callback.
pub struct CaptureSink {
    tx: SampleProducer,
    channels: usize,
    gate: Arc<AtomicBool>,
    stats: Arc<CaptureStats>,
    monitor: Option<SampleProducer>,
}

impl CaptureSink {
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Realtime-safe: meter the block, and while the gate is open append it to the take.
    /// A block that does not fit the ring is dropped whole and counted as an xrun.
    pub fn push(&mut self, block: &[f32]) {
        let peak = block.iter().fold(0.0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m });
        self.stats.peak_bits.fetch_max(peak.to_bits(), Ordering::Relaxed);
        if peak >= 1.0 {
            self.stats.clipped.store(true, Ordering::Relaxed);
        }
        if self.gate.load(Ordering::Acquire) {
            if self.tx.push_all(block) {
                self.stats.frames.fetch_add((block.len() / self.channels) as u64, Ordering::Relaxed);
            } else {
                self.stats.xruns.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(m) = &mut self.monitor {
            let _ = m.push_all(block); // monitoring drops rather than delays
        }
    }

    /// Room for `samples` more (synthetic sources wait on this; real callbacks never do).
    pub fn has_room(&self, samples: usize) -> bool {
        self.tx.free() >= samples
    }

    pub fn gate_open(&self) -> bool {
        self.gate.load(Ordering::Acquire)
    }

    /// Called by a device source when the stream errors out (device unplugged…).
    pub fn mark_lost(&self) {
        self.stats.lost.store(true, Ordering::Relaxed);
    }
}

/// A running input stream. Dropping it stops delivery.
pub trait InputHandle: Send {
    /// False once the device has gone away.
    fn is_alive(&self) -> bool;
}

/// Something that delivers interleaved f32 blocks (1 or 2 channels) to a [`CaptureSink`].
pub trait InputSource: Send {
    fn name(&self) -> String;
    fn sample_rate(&self) -> u32;
    /// Channels delivered to the sink (1 = mono, 2 = stereo pair).
    fn channels(&self) -> usize;
    fn start(self: Box<Self>, sink: CaptureSink) -> Result<Box<dyn InputHandle>, String>;
}

/// Synthetic input for tests and demos: a sine wave delivered in 256-frame blocks.
pub struct SineSource {
    pub freq: f64,
    pub amplitude: f32,
    pub rate: u32,
    pub chans: usize,
    /// Pace blocks in real time (false = as fast as the writer can take them, without xruns).
    pub realtime: bool,
    /// Stop and report the device as lost after this many frames (simulated unplug).
    pub lose_after: Option<u64>,
    /// Stop after this many frames (end of the synthetic input).
    pub total: Option<u64>,
}

impl SineSource {
    pub fn new(freq: f64, rate: u32, chans: usize) -> Self {
        SineSource { freq, amplitude: 0.5, rate, chans: chans.clamp(1, 2), realtime: false, lose_after: None, total: None }
    }
}

struct ThreadHandle {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl InputHandle for ThreadHandle {
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

impl Drop for ThreadHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl InputSource for SineSource {
    fn name(&self) -> String {
        format!("Synthetic sine {} Hz", self.freq)
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> usize {
        self.chans
    }
    fn start(self: Box<Self>, mut sink: CaptureSink) -> Result<Box<dyn InputHandle>, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let (stop2, alive2) = (stop.clone(), alive.clone());
        let src = *self;
        let thread = std::thread::Builder::new()
            .name("beatloom-synth-input".into())
            .spawn(move || {
                const BLOCK: usize = 256;
                let ch = src.chans;
                let mut buf = vec![0.0f32; BLOCK * ch];
                let mut n: u64 = 0; // frames generated while the gate was open
                let step = src.freq / src.rate as f64;
                let t0 = std::time::Instant::now();
                let mut emitted: u64 = 0;
                while !stop2.load(Ordering::Relaxed) {
                    if src.lose_after.is_some_and(|l| n >= l) {
                        sink.mark_lost();
                        alive2.store(false, Ordering::Relaxed);
                        return;
                    }
                    let mut frames = BLOCK;
                    if let Some(t) = src.total {
                        if n >= t {
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                        frames = frames.min((t - n) as usize);
                    }
                    if let Some(l) = src.lose_after {
                        frames = frames.min((l - n) as usize);
                    }
                    if src.realtime {
                        let due = Duration::from_secs_f64(emitted as f64 / src.rate as f64);
                        if let Some(wait) = due.checked_sub(t0.elapsed()) {
                            std::thread::sleep(wait);
                        }
                    } else if !sink.has_room(frames * ch) {
                        std::thread::sleep(Duration::from_micros(200));
                        continue;
                    }
                    let gated = sink.gate_open();
                    for (i, f) in buf.chunks_exact_mut(ch).take(frames).enumerate() {
                        let ph = ((n + i as u64) as f64 * step).fract();
                        let v = (2.0 * std::f64::consts::PI * ph).sin() as f32 * src.amplitude;
                        f.fill(v);
                    }
                    sink.push(&buf[..frames * ch]);
                    emitted += frames as u64;
                    if gated {
                        n += frames as u64;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(ThreadHandle { stop, alive, thread: Some(thread) }))
    }
}

/// A finished take.
#[derive(Clone, Debug)]
pub struct Take {
    /// Final WAV path (`None` when writing to a custom target).
    pub path: Option<PathBuf>,
    pub frames: u64,
    pub sample_rate: u32,
    pub channels: usize,
    pub xruns: u64,
    pub clipped: bool,
    pub source_lost: bool,
    /// Write error that ended the take early (the partial take is still kept).
    pub error: Option<String>,
    pub peaks: Peaks,
}

impl Take {
    pub fn duration_secs(&self) -> f64 {
        self.frames as f64 / self.sample_rate.max(1) as f64
    }
}

/// Where the writer thread writes.
pub enum TakeTarget {
    /// A WAV file: written as `<path>.part`, renamed to `<path>` when finalised.
    File(PathBuf),
    /// Any seekable writer (tests inject failing writers here).
    Custom(Box<dyn WriteSeek>),
}

pub trait WriteSeek: Write + Seek + Send {}
impl<T: Write + Seek + Send> WriteSeek for T {}

struct WriterOut {
    frames: u64,
    error: Option<String>,
    peaks: Peaks,
}

/// A recording in progress.
pub struct Recorder {
    stats: Arc<CaptureStats>,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<Result<WriterOut, String>>>,
    input: Option<Box<dyn InputHandle>>,
    path: Option<PathBuf>,
    sample_rate: u32,
    channels: usize,
    write_error: Arc<Mutex<Option<String>>>,
}

fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

impl Recorder {
    /// Start `source` into a WAV file at `path` (32-bit float, source rate and channels).
    /// Audio is kept only while `gate` is true (the engine opens it after the count-in).
    pub fn start(source: Box<dyn InputSource>, path: &Path, gate: Arc<AtomicBool>, monitor: Option<SampleProducer>) -> Result<Recorder, String> {
        Self::start_to(source, TakeTarget::File(path.to_path_buf()), gate, monitor)
    }

    pub fn start_to(source: Box<dyn InputSource>, target: TakeTarget, gate: Arc<AtomicBool>, monitor: Option<SampleProducer>) -> Result<Recorder, String> {
        let (sr, ch) = (source.sample_rate().max(1), source.channels().clamp(1, 2));
        let (tx, rx) = sample_ring(sr as usize * ch * RING_SECS);
        let stats = Arc::new(CaptureStats::default());
        let stop = Arc::new(AtomicBool::new(false));
        let write_error = Arc::new(Mutex::new(None));
        let path = match &target {
            TakeTarget::File(p) => Some(p.clone()),
            TakeTarget::Custom(_) => None,
        };
        // Open the file before the stream so a bad path fails up front.
        let writer: Box<dyn WriteSeek> = match target {
            TakeTarget::File(p) => {
                if let Some(dir) = p.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
                }
                let f = std::fs::File::create(part_path(&p)).map_err(|e| format!("cannot create {}: {e}", p.display()))?;
                file_writer(f)
            }
            TakeTarget::Custom(w) => w,
        };
        let wav = WavStream::new(writer, ch as u16, sr).map_err(|e| format!("cannot start WAV: {e}"))?;
        let (stats2, stop2, err2, path2) = (stats.clone(), stop.clone(), write_error.clone(), path.clone());
        let writer = std::thread::Builder::new()
            .name("beatloom-rec-writer".into())
            .spawn(move || writer_loop(rx, wav, ch, sr, stats2, stop2, err2, path2))
            .map_err(|e| e.to_string())?;
        let sink = CaptureSink { tx, channels: ch, gate, stats: stats.clone(), monitor };
        let input = match source.start(sink) {
            Ok(h) => h,
            Err(e) => {
                stop.store(true, Ordering::Relaxed);
                let _ = writer.join();
                if let Some(p) = &path {
                    let _ = std::fs::remove_file(part_path(p));
                }
                return Err(e);
            }
        };
        Ok(Recorder { stats, stop, writer: Some(writer), input: Some(input), path, sample_rate: sr, channels: ch, write_error })
    }

    pub fn stats(&self) -> &CaptureStats {
        &self.stats
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Seconds captured so far.
    pub fn elapsed_secs(&self) -> f64 {
        self.stats.frames.load(Ordering::Relaxed) as f64 / self.sample_rate as f64
    }

    /// The input device went away (the UI should stop the take).
    pub fn source_lost(&self) -> bool {
        self.stats.lost.load(Ordering::Relaxed) || self.input.as_ref().is_some_and(|h| !h.is_alive())
    }

    /// The writer hit an I/O error (the UI should stop the take).
    pub fn write_failed(&self) -> Option<String> {
        if self.stats.write_failed.load(Ordering::Relaxed) {
            self.write_error.lock().ok().and_then(|e| e.clone())
        } else {
            None
        }
    }

    /// Stop the input, drain the ring and finalise the file. The partial take is kept on errors;
    /// `Err` only when nothing usable could be saved (the `.part` file is then removed).
    pub fn stop(mut self) -> Result<Take, String> {
        let lost = self.source_lost();
        self.input = None; // stops the stream
        self.stop.store(true, Ordering::Relaxed);
        let out = self.writer.take().map(|w| w.join().map_err(|_| "recording writer crashed".to_string())).unwrap_or_else(|| Err("not recording".into()))??;
        Ok(Take {
            path: self.path.clone(),
            frames: out.frames,
            sample_rate: self.sample_rate,
            channels: self.channels,
            xruns: self.stats.xruns.load(Ordering::Relaxed),
            clipped: self.stats.clipped.load(Ordering::Relaxed),
            source_lost: lost,
            error: out.error,
            peaks: out.peaks,
        })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.input = None;
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn writer_loop(
    mut rx: SampleConsumer,
    mut wav: WavStream,
    ch: usize,
    sr: u32,
    stats: Arc<CaptureStats>,
    stop: Arc<AtomicBool>,
    err_slot: Arc<Mutex<Option<String>>>,
    path: Option<PathBuf>,
) -> Result<WriterOut, String> {
    let mut buf = vec![0.0f32; 16_384 * ch];
    let mut peaks = PeakBuilder::new(ch, sr);
    let mut frames = 0u64;
    let mut error: Option<String> = None;
    'outer: loop {
        let n = rx.pop_into(&mut buf);
        let n = n - n % ch; // whole frames only (blocks are pushed whole, so this is a no-op)
        if n == 0 {
            if stop.load(Ordering::Relaxed) && rx.available() < ch {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        if let Err(e) = wav.write(&buf[..n]) {
            error = Some(format!("disk write failed: {e}"));
            break 'outer;
        }
        peaks.push(&buf[..n]);
        frames += (n / ch) as u64;
    }
    if let Some(e) = &error {
        if let Ok(mut slot) = err_slot.lock() {
            *slot = Some(e.clone());
        }
        stats.write_failed.store(true, Ordering::Relaxed);
        // Keep draining until stopped so the callback does not count spurious xruns.
        while !stop.load(Ordering::Relaxed) {
            rx.clear();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // The header only records completed writes, so a partial take is still a valid file.
    let finalized = wav.finalize();
    match (finalized, &path) {
        (Ok(()), Some(p)) => std::fs::rename(part_path(p), p).map_err(|e| {
            let _ = std::fs::remove_file(part_path(p));
            format!("cannot save the take: {e}")
        })?,
        (Ok(()), None) => {}
        (Err(e), Some(p)) => {
            let _ = std::fs::remove_file(part_path(p));
            return Err(format!("recording could not be saved: {e}"));
        }
        (Err(e), None) => return Err(format!("recording could not be saved: {e}")),
    }
    Ok(WriterOut { frames, error, peaks: peaks.finish() })
}

/// Streaming 32-bit float WAV writer. Unlike a buffered encoder it never holds unwritten data:
/// each block is written whole or reported as failed, and `finalize` only *overwrites* the two
/// size fields in the header, which needs no new disk space. That is what lets a take survive a
/// full disk (decisions.md, "Disk-write failure while recording").
struct WavStream {
    w: Box<dyn WriteSeek>,
    channels: u16,
    data_bytes: u64,
    scratch: Vec<u8>,
}

/// WAV data chunks are limited to 4 GiB.
const WAV_MAX_DATA: u64 = u32::MAX as u64 - 64;

impl WavStream {
    fn new(mut w: Box<dyn WriteSeek>, channels: u16, sr: u32) -> std::io::Result<Self> {
        let block_align = channels as u32 * 4;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&36u32.to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&3u16.to_le_bytes()); // WAVE_FORMAT_IEEE_FLOAT
        h.extend_from_slice(&channels.to_le_bytes());
        h.extend_from_slice(&sr.to_le_bytes());
        h.extend_from_slice(&(sr * block_align).to_le_bytes());
        h.extend_from_slice(&(block_align as u16).to_le_bytes());
        h.extend_from_slice(&32u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&0u32.to_le_bytes());
        w.write_all(&h)?;
        Ok(WavStream { w, channels, data_bytes: 0, scratch: Vec::with_capacity(16_384 * 8) })
    }

    /// Write interleaved samples (whole frames).
    fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        if self.data_bytes + samples.len() as u64 * 4 > WAV_MAX_DATA {
            return Err(std::io::Error::other("take reached the 4 GiB WAV size limit"));
        }
        self.scratch.clear();
        for v in samples {
            self.scratch.extend_from_slice(&v.to_le_bytes());
        }
        self.w.write_all(&self.scratch)?;
        self.data_bytes += self.scratch.len() as u64;
        Ok(())
    }

    fn finalize(mut self) -> std::io::Result<()> {
        let frame = self.channels as u64 * 4;
        let data = (self.data_bytes / frame * frame) as u32;
        self.w.flush()?;
        self.w.seek(std::io::SeekFrom::Start(4))?;
        self.w.write_all(&(36 + data).to_le_bytes())?;
        self.w.seek(std::io::SeekFrom::Start(40))?;
        self.w.write_all(&data.to_le_bytes())?;
        self.w.flush()
    }
}

/// After a take: convert to the project rate if needed (offline, streaming) and recompute peaks
/// from the final file in chunks. Updates `take` in place.
pub fn finalize_take(take: &mut Take, project_rate: u32) -> Result<(), String> {
    let Some(path) = take.path.clone() else { return Ok(()) };
    if take.sample_rate != project_rate && take.frames > 0 {
        let tmp = part_path(&path);
        let frames = crate::resample::resample_wav_file(&path, &tmp, project_rate).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        take.frames = frames;
        take.sample_rate = project_rate;
    }
    take.peaks = wav_file_peaks(&path)?;
    Ok(())
}

/// Peaks of a WAV file, read in 64 k-frame chunks (bounded memory for long takes).
pub fn wav_file_peaks(path: &Path) -> Result<Peaks, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let mut b = PeakBuilder::new(ch, spec.sample_rate);
    let mut chunk = Vec::with_capacity(65_536 * ch);
    let scale = if spec.sample_format == hound::SampleFormat::Int { 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32 } else { 1.0 };
    loop {
        chunk.clear();
        match spec.sample_format {
            hound::SampleFormat::Float => {
                for s in r.samples::<f32>().take(65_536 * ch) {
                    chunk.push(s.map_err(|e| e.to_string())?);
                }
            }
            hound::SampleFormat::Int => {
                for s in r.samples::<i32>().take(65_536 * ch) {
                    chunk.push(s.map_err(|e| e.to_string())? as f32 * scale);
                }
            }
        }
        b.push(&chunk);
        if chunk.len() < 65_536 * ch {
            break;
        }
    }
    Ok(b.finish())
}

/// File name for a new take: `rec-<unix seconds>[-n].wav`, unique inside `dir`.
pub fn take_file_name(dir: &Path) -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let base = format!("rec-{secs}");
    let mut name = format!("{base}.wav");
    let mut i = 2;
    while dir.join(&name).exists() || dir.join(format!("{name}.part")).exists() {
        name = format!("{base}-{i}.wav");
        i += 1;
    }
    name
}
