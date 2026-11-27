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
