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

## Phase 2: recording and audio items

The spec amendment is recorded in `decisions.md`. The item model and its REAPER mapping are in `reaper-model.md`.

### New and changed modules

```
core/
  items.rs      AudioItem, Asset, FadeShape, flick time base; item edits on Project
                (split, split at grid, trim, fades, gain, loop, duplicate, delete, paste,
                normalize, rate); ItemRt and the per-sample item DSP (gain, fades, loop, rate)
  spsc.rs       + SampleRing: lock-free bulk f32 SPSC ring (capture and monitor paths)
  record.rs     InputSource trait, SineSource (synthetic), Recorder: CaptureSink
                (callback side), writer thread → WAV (.part → rename), xruns, meter
  resample.rs   streaming windowed-sinc file resampler (offline, bounded memory)
  peaks.rs      chunked min/max peak computation
  compile.rs    + CompiledSong.items (song mode / export)
  engine.rs     + integer timeline frame counter, active-item mixer, count-in,
                capture gate, monitor input, loop suspension while recording
  device.rs     + cpal input: device list, open input (mono channel / stereo pair)
app/
  record.rs     record controller: arm, count-in, start/stop, meter, xruns, item creation
  views/recording.rs  record panel (device, channels, count-in, monitoring, meter, timer)
  views/playlist.rs   items: waveform, selection, rubber band, move/snap, trim,
                fades, gain, split, duplicate, loop, normalize, copy/paste
  peaks.rs      background peak cache
```

### Milestones
- **R1 core**: InputSource, synthetic source, recorder → WAV, resample on rate mismatch. Headless tests.
- **R2 record UX**: arm, count-in, overdub, meter, xruns, item creation.
- **R3 audio items**: import (drag & drop, Browser), peaks, playlist playback mixed with patterns.
- **R4 editing**: select, move, snap, split, trim, fades, gain, loop, duplicate, with undo.
- **R5**: normalize, tape-style rate, polish, README.

## Distribution (website and releases)

```
site/                    static page (index.html, assets/site.css; tokens.css copied in at build)
scripts/release/         release_lib.py (artifact matrix), build_site.py, manifest.py,
                         verify_release.py, package-{deb,rpm,macos,windows}.sh, installer.nsi,
                         publish.sh, deploy_site.sh, tests/
.github/workflows/       site.yml (push to main → site), release.yml (tag v* → everything)
```

Milestones: W1 site skeleton · W2 packaging · W3 CI + S3 + atomic manifest · W4 downloads wired,
build-from-source docs, README "Install" · W5 link-checker and contrast tests, docs. See `docs/release.md`.

## Mixer

```
crates/core/src/mixer.rs    fader law, Strip (view over channel / track / master state), TrackMix,
                            meter ballistics and colour bands
crates/core/src/engine.rs   track fader after the track chain; channel / track / master gain
                            smoothing (5 ms); meter taps → Shared::meter_peaks / meter_clips
crates/app/src/mixer.rs     StripView, Gesture (one undo step per drag), MeterBoard (30 Hz poll)
crates/app/src/views/mixer.rs  the panel (F9)
crates/core/tests/mixer.rs  bit-identity with the pre-mixer engine, gain nodes, solo/mute, meters
```

Milestones: M1 core (fader maths, track gain node, smoothing, solo/mute, save/load) · M2 meters ·
M3 panel · M4 polish and docs (README "Mixer", gap-analysis MIX-M1…M10, decisions).

## Poly synth

```
crates/core/src/polysynth/mod.rs      SynthPatch model (INIT pinned), PatchField (lenient inline patch),
                                      parameter registry (sections → ParamSpec + accessors)
crates/core/src/polysynth/dsp.rs      sine, four-point polyBLEP, ExpEnv, the voice (PolySynth instrument)
crates/core/src/polysynth/presets.rs  factory bank (compiled-in JSON), user presets, copy-on-assign, resolve
crates/core/presets/factory/*.json    the eight factory presets
crates/app/src/views/synth.rs         editor dialog from the registry, preset bar, audition strip
crates/core/tests/polysynth.rs        Goertzel spectra, envelopes, filter, voices, legacy golden, presets
```

Milestones: S1 oscillators + polyBLEP + envelopes · S2 filter, LFO, mono/legato/glide, stealing ·
S3 patch model, presets, project integration, legacy golden · S4 editor · S5 docs.


## Local test builds

```
scripts/dev/build-local.sh       all platforms → dist/, -local.N: Linux x86-64 (native), Linux ARM64 (container),
                                 Windows x64 + ARM64 (cargo-xwin), macOS universal (zigbuild, needs SDKROOT)
scripts/dev/build-linux-arm64.sh Linux ARM64 inside an emulated arm64 Ubuntu container (docker + qemu binfmt)
scripts/dev/macos-app.sh         lipo + Info.plist + ad-hoc sign (ldid on Linux, codesign on a Mac) → Beatloom.app
scripts/dev/ldid.Dockerfile      ldid from pinned upstream source, run in a container
scripts/dev/build-macos.sh       fallback: the macOS universal tar.gz built on a Mac
scripts/dev/build-windows.ps1    fallback: build the Windows zip on the Windows machine itself
scripts/dev/README-TEST.txt      template shipped inside each archive
scripts/dev/TEST-CHECKLIST.md    template for dist/TEST-CHECKLIST.md (manual protocol, per platform)
```

Milestones: L1 Linux build + smoke + checksums · L2 Windows cross build + zip · L3 checklist, README-TEST, docs.

## Guitar (plucked strings)

```
crates/core/src/polysynth/string.rs   Karplus–Strong string: fractional delay, tuning/decay maths, seeded burst
crates/core/src/polysynth/mod.rs      Wave::Pluck, PluckSpec per slot, PatchParam.when + visible_params
crates/core/src/polysynth/dsp.rs      Pluck slots in the voice (excite on first sample, retune per block)
crates/core/src/engine.rs             frame clock → NoteCtx::excite_seed
crates/core/presets/factory/          electric-guitar, bass-guitar, electric-guitar-palm, bass-guitar-mute
crates/core/tests/guitar.rs           tuning, decay, determinism, lifecycle, serialization
```

Milestones: G1 KS core · G2 integration (wave, registry visibility, voice, engine seed, editor) · G3 presets, README "Guitar sounds", gap rows.

## Kick drums

```
crates/core/src/polysynth/kick.rs     KickOsc: phase-accumulated exponential sweep, seeded click, drive, DC blocker
crates/core/src/polysynth/mod.rs      Wave::Kick, KickSpec per slot, kick_choke / kick_hold, When::Kick / AnyKick
crates/core/src/polysynth/dsp.rs      Kick slots in the voice (TUNE on the detune ramp, drive ramps, one-shot amp)
crates/core/src/compile.rs            ChannelRt.no_glide / self_choke from the patch
crates/core/src/engine.rs             self-choke fade on note-on; porta off for kick patches
crates/core/presets/factory/          kick-808, kick-punch, kick-909, 808-bass
crates/core/tests/kick.rs             tuning, sweep shape, slope bound, drive, click, decay, choke, hold, determinism
```

Milestones: K1 kick core + headless tests · K2 integration (registry, choke, glide off, one-shot/hold, editor test, golden) · K3 presets, README "Kick drums", gap rows.
