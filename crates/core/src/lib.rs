//! Beatloom core: headless audio engine, sequencer, project model and offline renderer.
//!
//! No UI dependencies; everything is unit-testable without an audio device.

#![allow(clippy::should_implement_trait)]

pub mod assets;
pub mod clipboard;
pub mod compile;
pub mod cursor;
pub mod engine;
pub mod envelope;
pub mod fretboard;
pub mod fx;
pub mod instrument;
pub mod items;
pub mod library;
pub mod mixer;
pub mod model;
pub mod nav;
pub mod peaks;
pub mod polysynth;
pub mod record;
pub mod resample;
pub mod render;
pub mod sample;
pub mod spsc;
pub mod stringmodel;
pub mod synth;
pub mod time;

#[cfg(feature = "device")]
pub mod device;

pub use compile::{compile, compile_for_export, CompiledSong, PlayMode};
pub use engine::{Command, Controller, Engine};
pub use library::SampleLibrary;
pub use items::{Asset, AudioItem, FadeShape, ItemId};
pub use model::*;

/// Opens the default audio output. Always available; without the `device`
/// feature it reports that audio support was not compiled in.
pub fn open_audio_output() -> Result<AudioOutput, String> {
    open_audio_output_named(None)
}

/// Open a specific output device by name (`None` = system default).
pub fn open_audio_output_named(name: Option<&str>) -> Result<AudioOutput, String> {
    #[cfg(feature = "device")]
    {
        device::AudioOutput::open_device(name)
    }
    #[cfg(not(feature = "device"))]
    {
        let _ = name;
        Err("audio output support not compiled in".into())
    }
}

/// Names of available output devices (empty without the `device` feature).
pub fn list_output_devices() -> Vec<String> {
    #[cfg(feature = "device")]
    {
        device::list_output_devices()
    }
    #[cfg(not(feature = "device"))]
    {
        Vec::new()
    }
}

#[cfg(feature = "device")]
pub use device::AudioOutput;

/// Placeholder when built without audio device support.
#[cfg(not(feature = "device"))]
pub struct AudioOutput {
    pub controller: Controller,
    pub sample_rate: u32,
    pub device_name: String,
}

/// Input devices (empty without the `device` feature).
#[cfg(feature = "device")]
pub use device::InputDeviceInfo;

/// Input device description (placeholder without the `device` feature).
#[cfg(not(feature = "device"))]
#[derive(Clone, Debug, PartialEq)]
pub struct InputDeviceInfo {
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

/// Available input devices (empty without the `device` feature or with no input hardware).
pub fn list_input_devices() -> Vec<InputDeviceInfo> {
    #[cfg(feature = "device")]
    {
        device::list_input_devices()
    }
    #[cfg(not(feature = "device"))]
    {
        Vec::new()
    }
}

/// Open an input device (`None` = default) as a recording source: one channel starting at
/// `first_channel`, or a stereo pair when `stereo`.
pub fn open_input_source(name: Option<&str>, first_channel: usize, stereo: bool) -> Result<Box<dyn record::InputSource>, String> {
    #[cfg(feature = "device")]
    {
        Ok(Box::new(device::DeviceInputSource::open(name, first_channel, stereo)?))
    }
    #[cfg(not(feature = "device"))]
    {
        let _ = (name, first_channel, stereo);
        Err("audio input support not compiled in".into())
    }
}
