//! Realtime output via cpal (feature `device`).
//!
//! The cpal stream lives on its own thread (streams are not `Send` on every
//! platform); dropping [`AudioOutput`] stops it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::engine::{Controller, Engine};

pub struct AudioOutput {
    pub controller: Controller,
    pub sample_rate: u32,
    pub device_name: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioOutput {
    /// Open the default output device. Errors are human-readable ("no audio device", …).
    pub fn open() -> Result<AudioOutput, String> {
        Self::open_device(None)
    }

    /// Open the output device called `name` (as listed by [`list_output_devices`]),
    /// or the system default for `None`.
    pub fn open_device(name: Option<&str>) -> Result<AudioOutput, String> {
        let wanted = name.map(str::to_string);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<(Controller, u32, String), String>>();
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("beatloom-audio".into())
            .spawn(move || {
                let stream = match build(wanted.as_deref()) {
                    Ok((stream, ctrl, sr, name)) => {
                        let _ = tx.send(Ok((ctrl, sr, name)));
                        stream
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                while !stop2.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(200));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok((controller, sample_rate, device_name))) => Ok(AudioOutput { controller, sample_rate, device_name, stop, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("audio device did not respond".into())
            }
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "unnamed output".into())
}

/// ALSA exposes resamplers, mixers and a null sink as "devices"; they are not useful outputs.
fn is_helper_plugin(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("discard all samples") || n.starts_with("rate converter") || n.contains("plugin")
}

/// Names of all output devices on the default host (duplicates removed, order kept).
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            let n = device_name(&d);
            if !is_helper_plugin(&n) && !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

fn build(wanted: Option<&str>) -> Result<(cpal::Stream, Controller, u32, String), String> {
    let host = cpal::default_host();
    let device = match wanted {
        Some(w) => host
            .output_devices()
            .map_err(|e| format!("cannot list audio devices ({e})"))?
            .find(|d| device_name(d) == w)
            .ok_or_else(|| format!("audio device \"{w}\" not found"))?,
        None => host.default_output_device().ok_or_else(|| "no audio device".to_string())?,
    };
    let name = device_name(&device);
    let supported = device.default_output_config().map_err(|e| format!("cannot use audio device \"{name}\" ({e})"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.config();
    let channels = config.channels.max(1) as usize;
    let sr = config.sample_rate;
    let (engine, ctrl) = Engine::new(sr);
    let err_fn = |e: cpal::Error| eprintln!("audio stream error: {e}");
    use cpal::SampleFormat as F;
    let stream = match format {
        F::F32 => build_typed::<f32>(&device, config, engine, channels, err_fn),
        F::I16 => build_typed::<i16>(&device, config, engine, channels, err_fn),
        F::U16 => build_typed::<u16>(&device, config, engine, channels, err_fn),
        F::I32 => build_typed::<i32>(&device, config, engine, channels, err_fn),
        other => return Err(format!("unsupported device sample format {other:?}")),
    }?;
    stream.play().map_err(|e| format!("cannot start audio stream: {e}"))?;
    Ok((stream, ctrl, sr, name))
}

fn build_typed<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut engine: Engine,
    channels: usize,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    // Scratch buffer allocated once here, never in the callback; larger host
    // blocks are rendered in several chunks.
    let mut scratch = vec![0.0f32; 16_384 * channels];
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                let mut done = 0;
                while done < data.len() {
                    let n = (data.len() - done).min(scratch.len());
                    let buf = &mut scratch[..n];
                    engine.render(buf, channels);
                    for (d, s) in data[done..done + n].iter_mut().zip(buf.iter()) {
                        *d = T::from_sample(s.clamp(-1.0, 1.0));
                    }
                    done += n;
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("cannot open audio stream: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Audio input (recording). The stream runs on its own thread, like the output. Its callback converts
// samples into a scratch buffer allocated up front and hands them to the recorder's `CaptureSink`:
// no allocation, no lock, no filesystem access.

use crate::record::{CaptureSink, InputHandle, InputSource};

/// An input device as offered in the record panel.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDeviceInfo {
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

/// Input devices on the default host (helper plugins and duplicates removed).
pub fn list_input_devices() -> Vec<InputDeviceInfo> {
    let host = cpal::default_host();
    let default = host.default_input_device().map(|d| device_name(&d));
    let mut out: Vec<InputDeviceInfo> = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            let name = device_name(&d);
            if is_helper_plugin(&name) || out.iter().any(|o| o.name == name) {
                continue;
            }
            if let Ok(cfg) = d.default_input_config() {
                out.push(InputDeviceInfo { is_default: default.as_deref() == Some(name.as_str()), name, channels: cfg.channels(), sample_rate: cfg.sample_rate() });
            }
        }
    }
    out
}

/// A real input device as an [`InputSource`]: mono (one channel) or a stereo pair starting at `first_channel`.
pub struct DeviceInputSource {
    device: Option<String>,
    name: String,
    first_channel: usize,
    chans: usize,
    rate: u32,
}

impl DeviceInputSource {
    /// `device = None` means the system default input.
    pub fn open(device: Option<&str>, first_channel: usize, stereo: bool) -> Result<Self, String> {
        let host = cpal::default_host();
        let d = find_input(&host, device)?;
        let name = device_name(&d);
        let cfg = d.default_input_config().map_err(|e| format!("cannot use input \"{name}\" ({e})"))?;
        let dev_ch = cfg.channels().max(1) as usize;
        let chans = if stereo && dev_ch >= 2 { 2 } else { 1 };
        let first_channel = first_channel.min(dev_ch - chans);
        Ok(DeviceInputSource { device: device.map(str::to_string), name, first_channel, chans, rate: cfg.sample_rate() })
    }
}

fn find_input(host: &cpal::Host, wanted: Option<&str>) -> Result<cpal::Device, String> {
    match wanted {
        Some(w) => host
            .input_devices()
            .map_err(|e| format!("cannot list input devices ({e})"))?
            .find(|d| device_name(d) == w)
            .ok_or_else(|| format!("input device \"{w}\" not found")),
        None => host.default_input_device().ok_or_else(|| "no input device".to_string()),
    }
}

struct DeviceInputHandle {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl InputHandle for DeviceInputHandle {
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

impl Drop for DeviceInputHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl InputSource for DeviceInputSource {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> usize {
        self.chans
    }
    fn start(self: Box<Self>, sink: CaptureSink) -> Result<Box<dyn InputHandle>, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let (stop2, alive2) = (stop.clone(), alive.clone());
        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let src = *self;
        let thread = std::thread::Builder::new()
            .name("beatloom-audio-in".into())
            .spawn(move || {
                let stream = match build_input(&src, sink, alive2.clone()) {
                    Ok(s) => {
                        let _ = tx.send(Ok(()));
                        s
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                while !stop2.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(200));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Box::new(DeviceInputHandle { stop, alive, thread: Some(thread) })),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("input device did not respond".into())
            }
        }
    }
}

fn build_input(src: &DeviceInputSource, sink: CaptureSink, alive: Arc<AtomicBool>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = find_input(&host, src.device.as_deref())?;
    let supported = device.default_input_config().map_err(|e| format!("cannot use input \"{}\" ({e})", src.name))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.config();
    let err_fn = move |e: cpal::Error| {
        eprintln!("audio input error: {e}");
        alive.store(false, Ordering::Relaxed);
    };
    use cpal::SampleFormat as F;
    let stream = match format {
        F::F32 => build_input_typed::<f32>(&device, config, src, sink, err_fn),
        F::I16 => build_input_typed::<i16>(&device, config, src, sink, err_fn),
        F::U16 => build_input_typed::<u16>(&device, config, src, sink, err_fn),
        F::I32 => build_input_typed::<i32>(&device, config, src, sink, err_fn),
        other => return Err(format!("unsupported input sample format {other:?}")),
    }?;
    stream.play().map_err(|e| format!("cannot start input stream: {e}"))?;
    Ok(stream)
}

fn build_input_typed<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    src: &DeviceInputSource,
    mut sink: CaptureSink,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    use cpal::Sample;
    let dev_ch = config.channels.max(1) as usize;
    let (first, chans) = (src.first_channel, src.chans);
    // Allocated once here; larger host blocks are delivered in several pushes.
    const MAX_FRAMES: usize = 8192;
    let mut scratch = vec![0.0f32; MAX_FRAMES * chans];
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                for block in data.chunks(MAX_FRAMES * dev_ch) {
                    let frames = block.len() / dev_ch;
                    for (f, out) in block.chunks_exact(dev_ch).zip(scratch.chunks_exact_mut(chans)) {
                        for (c, o) in out.iter_mut().enumerate() {
                            *o = f32::from_sample(f[first + c]);
                        }
                    }
                    sink.push(&scratch[..frames * chans]);
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("cannot open input stream: {e}"))
}
