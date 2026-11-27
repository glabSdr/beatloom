# Research: the pattern-based DAW workflow

Beatloom takes its *workflow* from FL Studio, as documented in Image-Line's public
online manual. We read only the manual. We did not run, decompile or inspect the
software, and we copied no names, graphics, icons, samples or text. Every
identifier, string and visual in Beatloom is original.

Sources consulted (2026-11):
- Channel Rack & Step Sequencer — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/channelrack.htm
- Channel / Step Sequencer menu — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/stepsequencer_menu.htm
- Making music (basic workflow) — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/basics_workflow.htm
- Piano roll — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll.htm
- Playlist / Patterns — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist.htm , …/playlist_patterns.htm
- Browser — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/browser.htm
- Sampler channel settings — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/chansettings_sampler.htm
- Toolbar / snap — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/toolbar_panels.htm
- Missing files — https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/app_files.htm

## Concept map

| Manual concept | What it does (paraphrased) | Beatloom equivalent |
|---|---|---|
| **Channel Rack** | Holds every instrument channel in the project. Each row has mute, volume and pan controls, plus a button grid. | **Rack** view. Each row is a `Channel` (`core::model::Channel`) with mute, solo, volume, pan and a step grid. |
| **Step Sequencer** | A grid of step buttons per channel inside the current pattern. Left-click turns a step on, right-click turns it off. Suited to drum loops. | Per-pattern, per-channel `Vec<Step>` with on/off and velocity. Click toggles a step, shift-click cycles its velocity, right-click clears it. The step resolution is 8, 16 or 32 steps per bar. |
| **Pattern** | A container of step and note data for all channels. Patterns are reused in the Playlist. | `Pattern` holds `steps` (channel id → steps) and `notes` (piano-roll notes). Patterns can be cloned and are referenced by clips. |
| **Piano roll** | Note editor for one channel. Each note has pitch, start, length and velocity. A *snap* setting sets the grid, and holding a modifier bypasses snap. | **Piano Roll** view. `Note { channel, pitch, start, length, velocity }` in ticks (96 PPQ). Snap is 1/4, 1/8, 1/16 (the default) or 1/32. The pitch range is C0–B8. |
| **Playlist** | Arranges pattern clips on tracks along a bar timeline. Any clip can go on any track. Double-clicking a clip opens its editor. | **Playlist** view. `Clip { pattern, track, start_bar, repeat }` on a bar grid. Clicking an empty cell places the selected pattern, and clicking a clip selects that clip's pattern. Shift-click removes a clip. The view also has a loop region. |
| **Pattern mode vs Song mode** | Pattern mode loops only the current pattern. Song mode plays the whole Playlist arrangement. | Transport toggle `PAT` / `SONG`. This is the `PlayMode` used by `core::compile`. |
| **Browser** | A file tree of sample folders. Clicking a sample auditions it, and the sample can then be dragged onto a channel. | **Browser** panel. You pick a user sample folder. Clicking a file auditions it on a dedicated preview voice, and the "→ channel" action assigns the sample to the selected channel. |
| **Sampler channel** | Plays an audio file with pitch, envelope and "cut" (choke) settings. | `ChannelKind::Sampler`. Pitch shifting works by resampling (semitones). The channel also has an ADSR envelope, a choke group and a polyphony limit (default 8). |
| **Generator plugins** | Built-in synthesizers and drum machines. | `ChannelKind::Synth`. Original procedural presets: kick, snare, clap, closed and open hat, tom, bass, pluck/keys and pad, each with three parameters (tune, decay, tone). |
| **Transport** | Play/stop, tempo, metronome, song position, and global swing in the Channel Rack. | Transport bar with play/stop, BPM (20–999), metronome, a `bar:beat` display and swing (0–100 %). |
| **Missing files** | The project still opens and reports the missing samples. | `Channel.missing = true`. The channel is silent and shows a red "missing" badge, and the project still loads. |
| **Export** | Renders the song to an audio file. | **Export** dialog. Offline, deterministic render to a 44.1 kHz WAV at 16 or 24 bit. |

## What we deliberately do differently

- The data model is a plain JSON document. There is no binary project format.
- Time signature is fixed at 4/4 in v1 (see `assumptions.md`).
- There is no mixer insert or effect routing. Each channel has only volume and pan, and the master bus has a single volume control.
- The AI arranger is new. It produces structured patterns and an arrangement, never audio.
