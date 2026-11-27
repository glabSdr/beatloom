# Beatloom

> [!WARNING]
> **Disclaimer.** This project was generated entirely by artificial intelligence, just for fun.
> No human has tested or debugged it. The automated tests in this repository were written by the
> AI as well. Use it at your own risk.

A pattern-based desktop DAW written in pure Rust. You load sounds, program beats on a step
sequencer, write melodies in a piano roll, arrange patterns into a song and export a WAV.
An optional AI module can generate whole arrangements from a text prompt.

- **Channel rack.** Synth and sampler channels, each with a step grid of 8, 16 or 32 steps per bar. Every step has on/off and a velocity. Each channel has volume, pan, mute and solo.
- **Piano roll.** Notes from C0 to B8 with start, length and velocity. Snap is 1/4 to 1/32 (default 1/16), and holding **Alt** turns snap off.
- **Playlist.** Pattern clips on tracks along a bar timeline. You can repeat clips, clone patterns ("make unique"), set a loop region and switch between pattern and song mode.
- **Browser.** Points at your sample folder. Clicking a file auditions it, and you can assign it to a channel.
- **Sampler.** Plays WAV, MP3, OGG or FLAC files. It pitch-shifts in semitones by resampling and has an ADSR envelope, choke groups and a polyphony limit (default 8).
- **Synth bank.** All sounds are generated procedurally, with no sample files: kick, snare, clap, closed and open hat, tom, bass, pluck/keys and pad/strings. Each preset has three parameters: tune, decay and tone.
- **Transport.** Play/stop, BPM from 20 to 999, metronome, a bar:beat:step display and swing from 0 to 100 %.
- **Export.** Renders offline to a 44.1 kHz WAV at 16 or 24 bit. The render is deterministic: the same project always produces a bit-identical file.
- **Project files.** A project is a single JSON file. If a sample file is missing, its channel is flagged and the project still loads.
- **AI (feature `ai`).** Works with Anthropic or any OpenAI-compatible API. The response is validated against a strict JSON contract, and only a fully valid result is applied.

## Website

The project website lives in [`site/`](site/). It is built with React, Vite and shadcn/ui.
Prebuilt binaries for Linux, Windows and macOS are published on
[GitHub Releases](https://github.com/glabSdr/beatloom/releases).

## Build & run

You need stable Rust 1.85 or newer (`rustup`).

```sh
cargo run --release -p beatloom                 # app
cargo run --release -p beatloom --features ai   # app with the AI module
cargo test --workspace                          # all tests (headless)
```

### Linux

Install the WebKitGTK and ALSA development packages first.

```sh
# Debian/Ubuntu
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libxdo-dev libasound2-dev pkg-config build-essential
# Fedora
sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel libxdo-devel alsa-lib-devel
# Arch
sudo pacman -S webkit2gtk-4.1 gtk3 libsoup3 xdotool alsa-lib pkgconf
```

Without the ALSA headers you can still build and test the headless core:
`cargo test -p beatloom-core --no-default-features`.

### macOS

Install the Xcode command-line tools (`xcode-select --install`). Nothing else is needed, because WebKit and CoreAudio ship with the OS.

### Windows

Install the MSVC build tools ("Desktop development with C++") and the WebView2 runtime. WebView2 comes preinstalled on Windows 10 and 11. Audio uses WASAPI.

### Styling (optional)

The Tailwind stylesheet is precompiled into `crates/app/assets/tailwind.css` and embedded with
`include_str!`, so a normal build needs neither Node nor `dx`. Regenerate it only if you change classes. Use the
[standalone Tailwind v4 CLI](https://github.com/tailwindlabs/tailwindcss/releases):

```sh
tailwindcss -i crates/app/tailwind.input.css -o crates/app/assets/tailwind.css --minify
```

## Audio output device

Pick the output in the **status bar** at the bottom of the window. Click ⟳ to rescan after you plug in a device.
The choice is saved in your settings. If the device is missing when the app starts, it falls back to the
system default and says so in the status bar.

On Linux with PipeWire or PulseAudio (most desktops today), choose **PipeWire Sound Server** or
**PulseAudio Sound Server**, then route that to headphones or USB devices in your system sound settings.
Raw hardware entries (for example "…, USB Audio") are usually held exclusively by the sound server
and report as busy. To see what the app can find, run:
`cargo run -p beatloom-core --example list_devices`.

## Architecture

```
crates/core  beatloom-core  headless engine; no UI dependencies (unit + golden tests)
crates/app   beatloom       Dioxus desktop UI (rust-ui components, Tailwind dark theme)
crates/ai    beatloom-ai    arrangement contract, validation, HTTP client (feature `ai`)
```

```
 UI thread (Dioxus)                                 audio thread (cpal callback)
 ──────────────────                                 ────────────────────────────
 Project ──compile()──► Box<CompiledSong> ──SPSC──► Engine::render()
 (JSON model)            sorted events +            ├ transport clock (ticks, swing baked in)
                         channel runtime data       ├ sequencer cursor (binary-search reseek)
                                                    ├ voice pool (128): poly limit, stealing, choke
   ◄──────────── garbage SPSC (old songs/samples) ──┤ mixer: vol/pan, mute/solo, soft clip
   ◄──────────── atomics: playhead, voices ─────────┘ metronome, browser preview voice
```

- **Real-time safety.** `Engine::render` never allocates, locks or blocks. Commands arrive on a
  hand-written bounded SPSC ring (`core::spsc`). Replaced objects go back to the UI thread on a
  second ring, so nothing is ever freed on the audio thread.
- **Determinism.** Offline export runs the same `Engine` without queues. Synth oscillators use
  pure-arithmetic sine and noise functions, and no dither is applied, so renders are bit-identical.
- **Timing.** PPQ is 96 and the meter is 4/4. Swing delays odd 16ths by `swing × ½ sixteenth`.
- **No audio device?** The UI still runs, the status bar shows "no audio device", and export still works.

More in `docs/`: `PLAN.md`, `research.md`, `assumptions.md`, `decisions.md`, `deps.md`.

## Keyboard & mouse

| Input | Action |
|---|---|
| Space / Esc | Play-stop / stop |
| L | Pattern ↔ song mode |
| M | Metronome |
| 1 / 2 / 3 | Channel rack / piano roll / playlist |
| Ctrl+N / Ctrl+O | New / open project |
| Ctrl+S / Ctrl+Shift+S | Save / save as |
| Ctrl+E | Export WAV |
| F1 or ? | Help |
| Step: click / Shift+click / wheel / right-click | Toggle / cycle velocity / fine velocity / clear |
| Piano roll: click / drag / drag edge / right-click | Add / move / resize / delete (Alt: no snap) |
| Playlist: click / drag / right-click / double-click | Place pattern / move / delete / edit |
| Playlist ruler: click / Shift+click | Loop start / loop end |
| Browser: click / double-click | Audition / assign to selected channel |

## AI arrangements

1. Build with `--features ai`.
2. Click **✦ AI** and choose a provider:
   - **Anthropic.** The base URL defaults to `https://api.anthropic.com` and the model to `claude-opus-5-5`.
   - **OpenAI-compatible.** Any `/chat/completions` endpoint, including local servers.
3. Enter an API key. If you leave it empty, `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` is read from the environment instead. The key is stored in plain text in `<config dir>/beatloom/settings.json`.

The model only writes JSON in the contract format. Requests that fail with HTTP 429, 5xx or a network
error are retried 3 times, with backoff of 1, 2 and 4 seconds (or the server's `retry-after`). After that you get a readable error.
Validation rejects the whole response if it has an unknown instrument, a step or pitch out of range, a BPM outside
20–999 or a negative velocity. A rejected response leaves the project untouched.

## Tests

`cargo test --workspace` covers:

- the SPSC queue and the envelopes
- sampler pitch: +12 semitones is an octave up and twice as fast
- choke groups, polyphony and voice stealing
- rapid play/stop with no leaked voices
- 10,000-note projects
- the export-duration acceptance case: 4 bars at 128 BPM is 7.5 s ± 10 ms
- bit-identical renders
- golden RMS profiles
- BPM extremes
- 0.5 s and 10-minute samples at mismatched sample rates
- unicode and emoji filenames
- missing samples
- AI validation and retry logic with a mock transport

To update the goldens after an intended change to the sound, run `BEATLOOM_BLESS=1 cargo test -p beatloom-core --test render`.

## License

GPL-3.0. See `LICENSE`. Credits for third-party work are in `CREDITS.md`.
