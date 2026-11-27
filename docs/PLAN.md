# Beatloom — Plan

## Module map

```
crates/
  core/  (beatloom-core)   no UI deps; fully headless-testable
    spsc.rs        bounded lock-free single-producer/single-consumer ring
    model.rs       Project, Channel, Pattern, Step, Note, Clip, Playlist (serde)
    time.rs        PPQ, tick/bar/sample conversion, swing
    sample.rs      SampleData (f32 interleaved, 1–2 ch) + decoding (hound / symphonia)
    envelope.rs    ADSR (linear, sample-accurate)
    instrument.rs  `Instrument` trait, VoiceState, Sampler instrument
    synth.rs       procedural preset bank (kick … pad), deterministic noise/sine
    compile.rs     Project → CompiledSong (sorted events + channel runtime data)
    engine.rs      realtime engine: transport clock, sequencer cursor, voice
                   allocator (poly limit, stealing, choke), mixer, metronome,
                   command/garbage queues. Zero alloc / zero lock in render().
    render.rs      offline render + WAV export (16/24 bit)
    device.rs      cpal output (feature `device`, default on)
    library.rs     SampleCache: path → Arc<SampleData>, missing detection
  app/  (beatloom)          Dioxus desktop UI, Tailwind dark theme
    ui/            rust-ui components (copied, adapted)
    views/         transport, rack, piano_roll, playlist, browser, export, ai
  ai/   (beatloom-ai)       arrangement contract, validation, apply, HTTP client
```

Data flow: the UI owns `Project`. On every edit it runs `compile()` to build a `Box<CompiledSong>` and
pushes it through the SPSC command queue. The audio thread swaps the pointer in and
pushes the old box onto a *garbage* SPSC queue, and the UI thread frees it there. Playhead and
voice-count telemetry come back through atomics.

## Dependencies

| crate | where | why |
|---|---|---|
| dioxus 0.7 (desktop) | app | UI |
| cpal 0.18 | core (feature `device`) | audio output |
| hound 3 | core | WAV read/write |
| symphonia 0.5 | core | MP3/OGG/FLAC (and odd WAV) decode |
| serde, serde_json | core, ai, app | project + AI JSON |
| ureq 2 | ai | HTTP (only compiled when app feature `ai` is on) |
| tempfile-free tests | — | tests use `std::env::temp_dir()` |

Anything else is listed in `deps.md`.

## Milestones
- **M1 audio core**: spsc, sample decode, ADSR, sampler + pitch, voice allocator, choke, mixer, cpal device. Headless tests.
- **M2 sequencer core**: model, compile (steps, notes, playlist, swing), engine transport/loop, offline render, WAV export, golden tests.
- **M3 UI shell**: Dioxus app, Tailwind dark theme, rust-ui components, transport, rack + step grid, browser.
- **M4**: piano roll UI, synth bank, project save/load.
- **M5**: `ai` crate + settings UI + generate flow.
- **M6**: export dialog, polish, README.
