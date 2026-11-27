//! Beatloom core: headless audio engine, sequencer, project model and offline renderer.
//!
//! No UI dependencies; everything is unit-testable without an audio device.

#![allow(clippy::should_implement_trait)]

pub mod compile;
pub mod engine;
pub mod envelope;
pub mod instrument;
pub mod library;
pub mod model;
pub mod render;
pub mod sample;
pub mod spsc;
pub mod synth;
pub mod time;

#[cfg(feature = "device")]
pub mod device;

pub use compile::{compile, compile_for_export, CompiledSong, PlayMode};
pub use engine::{Command, Controller, Engine};
pub use library::SampleLibrary;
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
