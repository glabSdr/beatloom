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
- **Playlist.** Pattern clips and audio items share the same tracks on one timeline. You can repeat clips, clone patterns ("make unique"), set a loop region and switch between pattern and song mode.
- **Recording.** Records from a microphone, line-in or loopback input (one mono channel or a stereo pair), with a 1–8 bar count-in, overdub over the playing song, optional input monitoring, a peak meter with a clip indicator and an xrun count. Takes are saved as 32-bit float WAV at the project rate.
- **Audio items (REAPER-style).** Import WAV, MP3, OGG or FLAC files, or record them. Every edit is non-destructive and undoable: split, trim, fade (linear or equal power), gain from −inf to +12 dB, loop source, tape-style rate, normalize, duplicate, copy and paste. Source files are never modified.
- **Browser.** Points at your sample folder. Clicking a file auditions it, and you can assign it to a channel.
- **Sampler.** Plays WAV, MP3, OGG or FLAC files. It pitch-shifts in semitones by resampling and has an ADSR envelope, choke groups and a polyphony limit (default 8).
- **Synth bank.** All sounds are generated procedurally, with no sample files: kick, snare, clap, closed and open hat, tom, bass, pluck/keys and pad/strings. Each preset has three parameters: tune, decay and tone.
- **Transport.** Play/stop, BPM from 20 to 999, metronome, a bar:beat:step display and swing from 0 to 100 %.
- **Export.** Renders offline to a 44.1 kHz WAV at 16 or 24 bit. The render is deterministic: the same project always produces a bit-identical file.
- **Project files.** A project is a single JSON file. If a sample file is missing, its channel is flagged and the project still loads.
- **AI (feature `ai`).** Works with Anthropic or any OpenAI-compatible API. The response is validated against a strict JSON contract, and only a fully valid result is applied.


## Install

Installers are on the Beatloom website's **Downloads** section:
- Windows: x64 and ARM64 setup.exe;
- macOS: one universal .dmg for Apple Silicon and Intel;
- Linux: .deb and .rpm for x86-64 and ARM64.

Each file is listed with its SHA-256 and is also in `SHA256SUMS`. The site address is the repository's `SITE_URL`, see `docs/release.md`. The installers are not code-signed:
- **macOS:** the first time, right-click Beatloom → **Open**.
- **Windows:** when SmartScreen appears, choose **More info → Run anyway**.

Linux packages pull in WebKitGTK through the package manager: `sudo apt install ./beatloom_<version>_amd64.deb`.

Releases are built by CI from `v*` tags; see `docs/release.md`.

For hand-testing on other machines, `scripts/dev/build-local.sh` builds test archives for Linux x86-64 and ARM64 (the ARM64 one in an emulated container), Windows x64 and ARM64 (cross-compiled with cargo-xwin) and, given a macOS SDK, a universal macOS app into `dist/`; without the SDK, `scripts/dev/build-macos.sh` makes the macOS one on a Mac. Each build is named `<version>-local.N` and comes with `SHA256SUMS` and a test checklist. These are never releases.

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

All visual values (colors, radii, spacing, type) are design tokens in `crates/app/assets/tokens.css`, loaded after
the compiled Tailwind stylesheet. `cargo test -p beatloom design_audit` checks that the rest of the UI uses only
those tokens: no stray hex colors, radii of 3 px / 5 px / 50 % only, spacing on the 4 px grid, and WCAG contrast.

The Tailwind stylesheet is precompiled into `crates/app/assets/tailwind.css` and embedded with
`include_str!`, so a normal build needs neither Node nor `dx`. Regenerate it only if you change classes. Use the
[standalone Tailwind v4 CLI](https://github.com/tailwindlabs/tailwindcss/releases):

```sh
tailwindcss -i crates/app/tailwind.input.css -o crates/app/assets/tailwind.css --minify
```

## Recording and audio items

**Record.** Click the playlist ruler to put the **edit cursor** (the thin white line) where the take should start.
Then press **● Rec** in the top bar (or **Ctrl+R**). The metronome counts in (1 bar by default),
the song starts playing from the cursor (overdub), and capture begins on the downbeat. Press
**Space**, **Esc** or the button again to stop. The take is saved to `<project>/assets/rec-….wav` and
placed as an item at the cursor on the chosen track. The top bar then shows the take length and
how many buffers were dropped (xruns).

Open **Input** next to the meter to choose the device, mono input or stereo pair, count-in (1–8 bars),
target track and **monitoring** (off by default, because it adds latency; a warning explains this).
Turn on **Armed** to watch the input level before you record. If the input device runs at a different rate
from the project (for example 48 kHz into 44.1 kHz), the take is captured at the device rate and
converted offline after you stop. If the device disappears mid-take, or the disk fills up, the recording stops
cleanly and keeps what was captured.

Check your hardware from the terminal with `cargo run -p beatloom-core --example record_input`, which
records 5 s from the default input to `take.wav`.

**Import.** Press on a file in the Browser and drag it onto a playlist track. A chip with the file name and
length follows the pointer, the lane lights up, and a vertical line shows where the item will start (snapped
like item moves, 1/16 by default; hold Alt for free placement). Release to drop. The dashed row below the last
lane creates a new track. **Escape**, or releasing anywhere outside the lanes, cancels without changing anything.
A plain click still auditions the file. You can also drop files from your file manager. The file is
**copied** into the project's `assets/` folder; identical content is reused instead of copied again. It is
referenced by a relative path, so the project folder can be moved to another machine. The status bar shows
the progress of large copies. One drop is one undo step. A missing asset shows its items as "missing" and the project still opens.
Unsaved projects keep their assets in a temporary session folder, and the first Save copies them next to the project file.

**Edit** (REAPER model, see `docs/reaper-model.md`). Every edit only changes item data:

| Gesture | Effect |
|---|---|
| Click / Shift- or Ctrl-click / right-drag on empty space | Select / add to selection / rubber-band select |
| Drag an item | Move (snaps to the grid, 1/16 by default; Alt = free); vertical moves change track |
| Drag the left / right edge | Trim. The audio stays in place; with **⟳ Loop** on, the right edge repeats the source |
| Drag a top-corner handle | Fade in / out; Ctrl+click the handle switches linear ↔ equal power |
| Drag the gain label (top right) | Item gain (Shift = fine). Type an exact value in the toolbar |
| S / G | Split at the edit cursor / at every grid line in the selection |
| Ctrl+D / Ctrl+C / Ctrl+X / Ctrl+V / Del | Duplicate right after the selection / copy / cut / paste at the playhead or edit cursor / delete |
| Right-click an item | Delete |

The toolbar for the selected items also has numeric fade lengths and shapes, the tape-style **Rate**
(0.25–4×, pitch follows), **Normalize** (peak to −0.1 dBFS by setting the gain), loop and split buttons.
Overlapping items on one track simply sum, with no crossfade. Undo (Ctrl+Z) covers every item operation.
History is kept in memory only and resets when a project is opened.

## Edit cursor and splitting

Beatloom uses REAPER's two-cursor model:

- **Edit cursor** (thin white line, with a handle in the ruler). Click or drag in the ruler to place it, use ←/→ (snap step) or
  Ctrl+←/→ (bar), Home/End, or click the position readout and type a position. Splits, pastes and recordings
  always happen here, never at the playhead.
- **Playhead** (accent colour). Shown only while playing. **Play starts at the edit cursor, and Stop returns to it.**
  Clicking the ruler while playing moves both: playback jumps there.

**S** splits at the edit cursor: the selected items and clips that cross it, or, with nothing selected, every
item and pattern clip on every track that crosses it. Nothing crossing the cursor means nothing happens. One S is one undo
step, however many items it splits. Halves render exactly like the original. That includes looped items and pattern clips,
which can be split at any 1/16 point. A cursor less than 1 ms (items) or one step (clips) from an edge
leaves that item alone, so no sliver is created.

## Track FX

Every playlist track and the master have an effect chain, in the REAPER style (see `docs/reaper-fx-model.md`):

1. On a track header, click **FX** to open the track's chain editor. The button lights up once the chain has effects.
2. Click an effect in the library on the left to add it to the end of the chain. Audio flows top to bottom.
3. Each effect has a bypass switch, **↑ / ↓** to reorder it, **✕** to remove it, and a slider plus a number box for every parameter.
4. **⏻** next to FX on the track header bypasses the whole chain with one click. The **Master** pair in the playlist toolbar does the same for the master chain.

Signal flow: clips on a track → the track's chain → all tracks summed → master chain → main volume. Bypass and
parameter changes crossfade over 5 ms, so they don't click. Muted tracks don't run their chain. In pattern mode
(no playlist tracks) only the master chain applies. All effects are built in. Beatloom does not host VST/AU
plug-ins (see `docs/decisions.md`). A chain saved with an effect this version doesn't know shows it as
**missing** and skips it.

| Effect | Parameters |
|---|---|
| Gain / Pan | gain (−60 … +24 dB), pan |
| EQ (3-band) | low shelf freq / gain, mid peak freq / Q / gain, high shelf freq / gain (±18 dB) |
| Filter | low-pass or high-pass, 12 dB/oct; cutoff, resonance |
| Overdrive | drive, tone, mix (tanh soft clip; drive 0 is transparent) |
| Distortion | drive (0 … 36 dB into a hard clip), tone, mix |
| Compressor | threshold, ratio, attack, release, makeup; live gain-reduction meter |
| Chorus | rate, depth, mix |
| Delay | sync (time or note), time (1 … 2000 ms), note (1/32 … 1/1, dotted, triplet), feedback (≤ 0.99), mix |
| Reverb | size, decay (0.2 … 20 s RT60), mix |

## Poly synth

Besides the nine fixed drum and synth presets, Beatloom has a programmable subtractive synthesizer, modelled on the
classic Minimoog signal path. Add one with **+ Synth… → Poly synth (programmable)** in the Channel Rack. The patch
editor opens; reopen it later with the channel's **Edit** button or **Edit patch…** in Channel settings. Play it
from the piano roll like any other channel.

```
OSC 1 + OSC 2 + OSC 3 + NOISE → mixer → filter (12 dB/oct LP / HP) → amp → channel volume / pan → track
                                          ↑ filter env, key track, LFO     ↑ amp env, velocity, LFO
```

| Section | Controls |
|---|---|
| Osc 1–3 | wave (sine, triangle, saw, square, **pluck**, **kick**), octave −2…+2, semitone ±12, fine ±100 cents, level; a Pluck slot adds decay, brightness, pick hardness and pick position; a Kick slot adds tune, key track, pitch start, pitch time, click and drive |
| Noise | level (white noise) |
| Filter | low-pass / high-pass, cutoff 20 Hz…20 kHz, resonance, filter-env amount ±8 octaves, key track 0…100 % |
| Filter env / Amp env | attack, decay, sustain, release |
| LFO | wave, rate 0.01…20 Hz, depth, target: pitch (±100 cents), cutoff (±2 octaves) or amp (tremolo) |
| Voice | voices 1…16, mono, legato, glide (ms), velocity sensitivity; with a Kick slot also self-choke and hold |

- **Envelopes.** The attack is a straight line. Decay and release are exponential: each takes its set time to fall
  60 dB. A note released mid-attack fades from wherever it is, without a click. Times are at least 1 ms.
- **Clean high notes.** Saw and square use polyBLEP, a band-limited correction at their edges, so high notes don't
  produce inharmonic aliasing. Sine and triangle are exact.
- **Voices.** When all voices are busy, the oldest note is faded out over 64 samples to make room. In **mono**,
  glide slides between notes. With **legato**, a note played while another is held changes pitch without
  restarting the envelopes.
- **Presets.**
  - The **preset bar** loads presets. The sixteen factory presets (Init, Deep Bass, Sub Bass, Pluck, Saw Lead,
    Detuned Pad, Soft Keys, Brass Stab, and the guitars and kicks below) are read-only: change one and use **Save As…**.
  - **User presets** are files in `presets/` inside Beatloom's settings folder (`~/.config/beatloom` on Linux,
    `~/Library/Application Support/beatloom` on macOS, `%APPDATA%\beatloom` on Windows).
  - Loading a preset copies its sound into the channel. Editing the channel never changes the preset or other
    channels that use it.
- **Moving projects between computers.** A project stores every poly-synth channel's full patch, so it sounds the
  same on another computer. **User presets don't travel with the project:** copy the `presets/` folder yourself
  if you want them on the other machine. A channel that names a preset Beatloom can't find shows **missing** and
  plays the INIT sound. The project still opens.
- Projects made before the poly synth sound exactly as they did: the old presets are a separate code path,
  checked bit for bit by `tests/polysynth.rs`.

## Guitar

Beatloom has two ways to make a guitar. **Guitar (string model)** is a channel of its own: the additive string
from the console guitar synth Beatloom grew out of, ported sample-for-sample. The **Pluck** wave inside the poly
synth (next section, *Guitar sounds*) is a Karplus–Strong string. Both go through the same amp chain on a track.

### The string-model channel

In the channel rack, press **+ Guitar** (next to + Sampler). Each note is 12 harmonics with their own decay
(the high ones die first), slightly stretched like a steel string, plus 15 ms of pick noise, a faint body
resonance at 90 Hz and a little vibrato that fades in after 80 ms. Its controls are in the channel settings:

| Control | Range | Default | What it does |
|---|---|---|---|
| Decay | 0.1 … 20 /s | 3.0 | how fast the string dies (higher = shorter; harmonic n dies faster still) |
| Release | 1 ms … 10 s | 250 ms | fade after note-off, from wherever the string is |
| Pick noise | 0 … 1 | 0.25 | the pick's click at the start of every note |
| Body | 0 … 0.2 | 0.04 | the 90 Hz body hum (full below 200 Hz, 30 % above) |
| Vibrato | 0 … 1 % | 0.2 % | depth of the fade-in vibrato layer |
| Inharmonicity | 0 … 4× | 1× | stretch of the upper harmonics (0 = perfectly harmonic) |
| Voices | 1 … 16 | 6 | notes at once; a new note past the limit fades the oldest out |
| Tuning | Standard, Drop D, Half-step down, Bass 4, Bass 5 | Standard | the fretboard's strings for this channel |

- The defaults are the console synth's values. With them, the channel's output matches the original within
  1e-6 per sample (measured 2e-13). `tests/reference/guitar_synth.rs` is the original, kept unmodified as the
  reference the tests compare against. Its mp3 encoder never became a dependency.
- Each note's pick noise is seeded from where it starts, its pitch and the channel. Repeated notes differ from
  one another, and the same project still exports identically every time.
- The pitch is fixed when the note starts: glide, pitch bends and the channel LFO's pitch don't move this kind.
  Velocity scales the note. The note length sets the note-off.
- Projects with guitar channels open in older Beatloom builds. There the channel shows **missing** and plays
  the Init sound, and its settings are kept when that build saves the project.

### Fretboard

The guitar is an instrument of the channel rack: **+ Guitar** adds a guitar channel and opens it in the piano
roll. When the piano roll edits a guitar channel it gets a second block under the note grid: the guitar neck.
**Neck** in the piano-roll toolbar hides or shows it; **Neck** on a guitar's rack row opens it again.

The neck and the note grid are linked:

- Every pitch sounding on the channel lights its piano key and grid row, and its position on the neck. That
  includes neck clicks and strums, piano-key previews and pattern playback.
- A note played on the neck scrolls the grid to its row when the row is off screen.
- Notes selected in the grid are outlined on the neck.
- With **Insert** on, a note written from the neck becomes the grid's selection.

On the neck:

- **Click** a position to hear it. The note plays through the channel: its volume, pan and, in song mode, the
  FX chain of the track its clips are on. Hovering shows the string, fret and note (`String 6 · fret 5 · A2`).
- **Drag across the strings** to strum. Each string sounds once per drag, at the fret under the pointer. The
  time between strings follows your hand: a flick is a fast strum, a slow drag is an arpeggio.
- **Velocity** sets how hard the panel plays.
- **Insert** on: a click also writes the note into the current pattern at the piano-roll cursor (snapped to the
  piano-roll grid, one grid step long). Each insert is one undo step. **‹ ›** move the cursor one step; it does
  not advance by itself, so clicking several strings builds a chord. Strums don't write notes.
- Sounding notes light up in the accent colour, including notes the song is playing. A note you played on the
  neck lights where you played it. A note from the song lights at its lowest fret.
- The neck is drawn to scale: fret *n* sits at 1 − 2^(−n/12) of the string length, so fret 12 is halfway. It
  has 24 frets, the high string on top (as in tab), and string thickness follows the gauge.

## Guitar sounds

Oscillator slots have a fifth wave, **Pluck**: a plucked string instead of a waveform. The slot becomes a
Karplus–Strong string tuned to the note (octave, semitone and fine still shift it; level sets its volume).
Each note plucks the string with a short burst of noise, and the string rings and fades on its own. Four
string controls appear in the slot when its wave is Pluck:

| Control | Range | What it does |
|---|---|---|
| Decay | 30 ms … 8 s | time for the note's fundamental to fall 60 dB |
| Brightness | 500 Hz … 16 kHz | how long the upper partials ring: lower is darker and more muted |
| Pick hardness | 1 … 16 kHz | the attack: low is a soft thumb, high is a hard plectrum |
| Pick position | 0 … 0.5 | where along the string it is plucked: near 0.5 is hollow, small values are bright and twangy; 0 = off |

Factory presets: **Electric Guitar**, **Bass Guitar** (string plus a sine at −12 dB for weight),
**Electric Guitar (Palm)** (250 ms palm-mute) and **Bass Guitar (Mute)**.

- Every pluck is a new burst, so repeated notes don't sound like a machine gun. The bursts come from a seed made
  from the note's position since Play, its pitch and the channel, so an export is still identical every time.
- Strings are tuned with fractional delays: from A1 to E8, at 44.1 and 48 kHz, the measured pitch is within 0.25 cent
  (the test's resolution).
- Release, voice stealing, glide (the string bends) and legato work as for the other waves. Strings below about
  11 Hz at 44.1 kHz (23 Hz at 96 kHz) play at that lowest pitch; see `docs/decisions.md`.
- **Bass Guitar's sub sine** holds as long as the note is held (sustain 1.0, like the string's VCA). For very
  long notes, lower its Osc 2 level or the amp sustain.

**The amp is half the sound.** The channel makes the string; a playlist **track** makes the amplifier. Put the
guitar's clips on their own track, click **FX**, and build this chain (top to bottom):

| # | Effect | Electric (crunch) | Electric (clean) | Bass |
|---|---|---|---|---|
| 1 | EQ (3-band) | low 100 Hz −3 dB, mid 800 Hz Q 1 +4 dB, high 8 kHz −2 dB | low 100 Hz −2 dB, mid 2 kHz Q 1 +2 dB | low 80 Hz +3 dB, mid 700 Hz Q 1 −3 dB, high 5 kHz −6 dB |
| 2 | Overdrive / Distortion | Distortion drive 0.6, tone 0.5, mix 1 (or Overdrive 0.7 for blues) | Overdrive drive 0.15, tone 0.7 | Overdrive drive 0.25, tone 0.4, mix 0.5 |
| 3 | EQ (3-band) ("cabinet") | high 5 kHz −12 dB, low 80 Hz −6 dB | high 6 kHz −8 dB | high 4 kHz −8 dB |
| 4 | Compressor | — | threshold −20 dB, ratio 3:1, attack 10 ms | threshold −18 dB, ratio 4:1, attack 20 ms |
| 5 | Chorus / Delay / Reverb | Delay 1/8, feedback 0.25, mix 0.2 | Chorus mix 0.3 → Reverb size 0.5, mix 0.2 | — |

The second EQ stands in for a speaker cabinet: real amp speakers roll off steeply above about 5 kHz, and that cut
is most of the difference between "fizzy" and "amp". Distortion before the cabinet EQ, never after.

## Kick drums

Oscillator slots have a sixth wave, **Kick**: a bass drum built the way the 808 and 909 build theirs. A sine starts
several octaves above its note and drops exponentially onto it (the pitch envelope), a short noise click marks the
attack, and a soft clipper adds harmonics. The patch's **amp envelope** sets how long it rings (attack at minimum,
sustain 0, decay = the length of the drum). Six controls appear in the slot when its wave is Kick:

| Control | Range | What it does |
|---|---|---|
| Tune | C0 … B8 | the drum's note (its fundamental) |
| Key track | on / off | on: the played note moves the drum (C4 plays Tune, D4 two semitones higher); off: every hit plays Tune, like a drum machine |
| Pitch start | +0.5 … +4 oct | how far above the note the sweep starts: more is a harder, "laser" attack |
| Pitch time | 1 … 150 ms | how long the sweep takes to land on the note (within 5 cents) |
| Click | 0 … 100 % | a ≤ 3 ms noise burst at the start: the beater hitting the head |
| Drive | 0 … 100 % | soft clipping: 0 is a pure sine, higher adds 2nd and 3rd harmonics and more |

With a Kick slot, the **Voice** section adds two switches:

- **Self-choke** (on by default): a new hit cuts the previous one's tail within 64 samples, like a drum machine.
  Off lets tails overlap.
- **Hold** (off by default): off, a kick is a one-shot — the note's length doesn't matter and the amp decays to
  silence. On, the note length holds the tone at the amp **sustain** and note-off starts the release: the kick
  becomes an **808 bassline**. Raise Sustain (0.6–0.8) when you turn Hold on.

Factory presets: **Kick 808** (F1, long boom), **Kick Punch** (C2, short and tight), **Kick 909** (A1, clicky and
driven) and **808 Bass** (Hold on, for basslines).

- **Tune it to the song.** Set Tune to the track's root: a song in F minor wants F1, in A minor A1. A kick a few
  cents or a semitone off the bass line muddies the low end; in tune, kick and bass reinforce each other.
- **Why Drive exists.** A pure 40–50 Hz sine is nearly inaudible on laptop speakers and earbuds, which cannot
  reproduce it. Drive adds harmonics at 2× and 3× the note (80–150 Hz), which small speakers can play, and the ear
  fills in the fundamental. Turn it up until the kick is audible on the smallest speaker you care about.
- Write kick notes on C4 (the default step note) and set the pitch with Tune; or turn Key track on and write the
  notes of your bass line, with Hold on, for an 808 bass.
- Every hit gets a fresh click (seeded from its position since Play, its note and the channel), and exports are
  still identical every time. Kick patches never glide: a pitch sweep plus glide is mud.

## Mixer

Press **F9** (or **Mixer** in the top bar) to show the mixer under the editors. It has one strip per channel (rack
order), per playlist track (playlist order) and the master, which stays pinned on the right while the other strips
scroll. Each strip has a name, a pan knob, a fader with a peak meter, **M** / **S** and a dB readout.

The mixer is a second view of the controls you already have, not a second volume system. A channel strip moves the
same volume, pan, mute and solo as that channel's row in the Channel Rack (move one and the other follows live).
Track strips use the playlist's track mute / solo plus the new track fader. The master strip is the top bar's main
volume (up to its existing 150 %, about +3.5 dB).

- **Fader.** It reads in dB: the bottom stop is silence (−∞), and above it the travel is linear in dB from −60 to
  +6 dB, with 0 dB at about 91 % (the line on the track). Drag it (Shift = fine), use the wheel (±0.5 dB), or
  focus it and press ↑ / ↓ (±0.5 dB) or PageUp / PageDown (±6 dB). Double-click returns to 0 dB. A whole drag is
  one undo step. Click the readout to type a value (`-6`, `+2.5`, `-inf`); Enter applies, Esc cancels, and
  anything else leaves the fader as it was.
- **Pan knob.** Drag up / down, wheel ±1 %, double-click to centre.
- **Meters.** Peak, −60 … 0 dBFS: green below −18, amber from −18 to −6, red above −6. They fall at 20 dB/s, and
  the peak tick holds for 1.5 s. The dot above a meter lights red when the strip reaches 0 dBFS and stays lit until
  you click it (or **Reset clips** for all strips). Channel meters measure after the channel's volume and pan,
  track meters after the track's FX chain and fader, and the master meter after the master fader (before the
  output's soft clipper).
- **Mute / solo.** Solo works among channels and among tracks separately. A note is heard only if both its channel
  and its track are audible. Mute always wins: a muted strip stays silent even when soloed.

Signal flow: channel volume / pan → that channel's voices in every pattern → each clip's track → the track's FX
chain → the track fader → all tracks summed → master chain → master fader → output. Fader and pan changes ramp
over 5 ms during playback, so nothing zips or clicks. With every fader where it was, an old project sounds exactly
as before: renders stay bit-identical (`tests/mixer.rs`). Channel → insert routing, sends, fader automation, VCA
groups and mixer presets are not part of the mixer.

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
   ◄──────────── garbage SPSC (old songs/samples) ──┤ mixer: channel vol/pan → track FX → track
   ◄──────────── atomics: playhead, voices, meters ─┘ fader → master FX → master; metronome, preview
```

- **Real-time safety.** `Engine::render` never allocates, locks or blocks. Commands arrive on a
  hand-written bounded SPSC ring (`core::spsc`). Replaced objects go back to the UI thread on a
  second ring, so nothing is ever freed on the audio thread.
- **Determinism.** Offline export runs the same `Engine` without queues. Synth oscillators use
  pure-arithmetic sine and noise functions, and no dither is applied, so renders are bit-identical.
- **Timing.** PPQ is 96 and the meter is 4/4. Swing delays odd 16ths by `swing × ½ sixteenth`.
- **No audio device?** The UI still runs, the status bar shows "no audio device", and export still works.

More in `docs/`: `PLAN.md`, `research.md`, `assumptions.md`, `decisions.md`, `deps.md`, `reaper-model.md`, `reaper-fx-model.md`.

Recording path: input callback → lock-free sample ring (`spsc::SampleRing`) → writer thread → WAV
(`.part`, renamed on finish). The callback never touches the filesystem. Audio items are mixed by the same
engine as the voices (fixed-capacity active list, integer "flick" time addressing), so live playback and
export match exactly.

## Keyboard & mouse

Shortcuts act on the active editor (Playlist or Piano Roll). While a text field has focus, Ctrl+C, Ctrl+V and Ctrl+A edit
the text instead, and no DAW shortcut fires. Space is always play / stop.

**Global**

| Input | Action |
|---|---|
| Space | Play / stop (also stops a recording) |
| Esc | Deselect / cancel a drag; with nothing selected, stop |
| L / M | Pattern ↔ song mode / metronome |
| 1 / 2 / 3 | Channel rack / piano roll / playlist |
| Ctrl+N / Ctrl+O | New / open project |
| Ctrl+S / Ctrl+Shift+S | Save / save as |
| Ctrl+Z / Ctrl+Shift+Z (Ctrl+Y) | Undo / redo |
| Ctrl+R | Record at the edit cursor / stop |
| Ctrl+E | Export audio |
| F9 | Show / hide the mixer |
| F1 or ? | Help |

**Mixer**

| Input | Action |
|---|---|
| Fader: drag / Shift+drag | Level / fine level (one undo step per drag) |
| Fader: wheel | ±0.5 dB |
| Focused fader: ↑ / ↓ · PageUp / PageDown | ±0.5 dB · ±6 dB |
| Fader: double-click | Back to 0 dB |
| Readout: click, type, Enter (Esc cancels) | Exact level in dB (`-6`, `+2.5`, `-inf`) |
| Pan knob: drag / wheel / double-click | Pan / ±1 % / centre |
| M / S | Mute / solo (mute wins over solo) |
| Clip dot / Reset clips | Clear that strip's clip indicator / all of them |

**Navigation (Playlist and Piano Roll)**

| Input | Action |
|---|---|
| Wheel | Scroll tracks (piano roll: pitches) |
| Shift+wheel, horizontal swipe | Scroll time |
| Ctrl+wheel, trackpad pinch | Zoom at the pointer |
| Middle-button drag | Pan in both directions |
| Ctrl+= / Ctrl+− | Zoom in / out at the view centre |
| Ctrl+0 / Ctrl+1 | Default zoom / fit the whole project (pattern) |
| Home / End | Jump to the start / the end (playlist: the edit cursor too) |
| PageUp / PageDown | One screen earlier / later |

**Selection and clipboard (Playlist: audio items and pattern clips; Piano Roll: notes)**

| Input | Action |
|---|---|
| Click / Shift+click / Ctrl+click | Select / add or remove / toggle |
| Right-drag on empty space (playlist), Ctrl+drag (piano roll) | Rubber-band select (piano roll: time × pitch box) |
| Ctrl+A | Select all in the editor |
| Ctrl+C / Ctrl+X | Copy / cut (cut is one undo step) |
| Ctrl+V | Paste at the edit cursor, same tracks, same spacing |
| Ctrl+D | Duplicate right after the selection |
| Del / Backspace | Delete the selection |
| S / G (playlist) | Split at the edit cursor (the selection, or everything crossing it) / split items at grid lines |

**Mouse**

| Input | Action |
|---|---|
| Step: click / Shift+click / wheel / right-click | Toggle / cycle velocity / fine velocity / clear |
| Piano roll: click / drag / drag edge / right-click | Add / move / resize / delete (Alt: no snap); Shift+drag copies |
| Playlist: click / drag / right-click / double-click | Place pattern / move / delete / edit |
| Playlist ruler: click or drag / Ctrl+click / Shift+click / Alt+click | Edit cursor (seeks while playing) / loop start / loop end / marker |
| ← / → (playlist) | Edit cursor one snap step back / forward |
| Ctrl+← / Ctrl+→ (playlist) | Edit cursor one bar back / forward |
| Click the position readout | Type a position: `5`, `5.3` (bar.beat), `5:3:02` or `12.5s`; Enter jumps, Esc cancels |
| Browser: click / double-click | Audition / assign to selected channel |
| Browser: drag a file onto a playlist lane / the channel rack | Add an audio item at the snapped position / load a sampler channel (Esc cancels) |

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
- recording with a synthetic input (no device needed): a 10 s take, 48 kHz → 44.1 kHz at 440 Hz ± 1 %, device loss, disk-full,
  clipping input, count-in and cancel, overdub over a pattern, recording inside a loop region, a 5-minute streamed take
  (the 60-minute one is `#[ignore]`d: `cargo test -p beatloom-core --test recording -- --ignored`)
- audio items: split renders bit-identical, trims leave the source checksum unchanged, fades, −6 dB gain, a 1 s loop ×4,
  exact undo/redo of every item edit, tape rate, normalize, overlap, 1,000-item render and a 10,000-item drag
- timeline navigation: the zoom anchor law (property test), zoom limits, wheel and pinch mapping, adaptive grid,
  culling and a 1,000-item frame-budget test; the keyboard routing table and text-focus contract; the typed
  clipboard (paste at bar 8 on the same tracks, cut + paste undo steps, duplicate after the selection)
- track FX: a bypassed chain is bit-identical to none, `[EQ(bypassed), Delay]` equals `[Delay]`, delay echo timing
  (250 ms → sample 11 025; 3/16 at 120 BPM → 375 ms) and feedback decay, the compressor curve, reverb T60, transparent
  neutral overdrive, NaN/Inf and denormal safety, bit-identical renders with effects, a 60 s / 10-effect render under
  4× realtime, unknown effect ids, the bypass ramp law (mutation-checked), muted tracks not processed, master −6 dB
- a counting global allocator that proves the input callback and `Engine::render` (with items, count-in and monitoring) never allocate

To update the goldens after an intended change to the sound, run `BEATLOOM_BLESS=1 cargo test -p beatloom-core --test render`.

## License

GPL-3.0. See `LICENSE`. Credits for third-party work are in `CREDITS.md`.
