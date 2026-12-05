# Beatloom vs FL Studio: gap analysis

| | |
|---|---|
| Date | 2026-11-27 |
| Commit | `0a117d7e8f5afa6ef66b979a63bbc22d850b9877` (`git rev-parse HEAD`), working tree clean |
| Updated | 2026-11-27: missing-closure (§11) closed 39 MISSING rows + B6, moved 4 to NOT-IN-SCOPE; #54 still MISSING. Earlier: every PARTIAL row was closed on branch `gap-closure` (head `333abcc`); see §10. Statuses and counts below reflect that state. |
| Method | Read-only audit. Every status below cites code (`file:line`), a test name exactly as `cargo test` prints it, or a manual click-path. Docs were not trusted on their own. |

## 1. Test baseline (verbatim)

`cargo test --workspace` (default features) exited 0:

| Test binary | Result line |
|---|---|
| `unittests src/main.rs` (beatloom app) | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `unittests src/lib.rs` (beatloom_ai) | `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `tests/pipeline.rs` (ai) | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `unittests src/lib.rs` (beatloom_core) | `test result: ok. 32 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `tests/engine.rs` (core) | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `tests/render.rs` (core) | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| Doc-tests beatloom_ai / beatloom_core | `0 passed` each |

**Total: 69 passed, 0 failed, 0 ignored.**

`cargo test --workspace --features ai` gave the same 69 passed and 0 failed. The app crate still has **0 tests** with the `ai` feature on.

**Compiler warnings: none.** `grep -c warning` on both logs printed `0`. A forced rebuild (`cargo test --workspace --features ai --no-run`) printed no warnings either, so there are no dead-code warnings.

Key fact: the whole `crates/app` crate (UI, file handling, device selection) has **no automated tests**. Everything that exists only there is at best NEEDS-MANUAL-CHECK or PARTIAL (untested).

## 2. Workspace map (from reading the code)

| Crate / module | What the code actually does |
|---|---|
| `crates/core` (`beatloom-core`) | Headless engine. No UI dependencies. |
| `core/src/model.rs` | Serde project model: `Project`, `Channel` (Sampler{path} or Synth{preset, params}, volume, pan, mute, solo, adsr, pitch, choke_group, polyphony), `Pattern` (steps_per_bar 8/16/32, length_steps 1–512, steps per channel, notes), `Note`, `Clip{pattern, track, start_bar, repeat}`, `LoopRegion`, `Playlist`. Also sanitize, clone_pattern, save (atomic tmp+rename) and load. |
| `core/src/time.rs` | PPQ 96 and fixed 4/4 (`BEATS_PER_BAR = 4`). BPM clamp 20–999, swing offset, bar:beat:16th display, note names. `ROOT_PITCH = 60` is hard-coded (`time.rs:14`). |
| `core/src/compile.rs` | Turns a Project into a sorted `Event` list plus per-channel gain, choke, poly and ADSR. Handles pattern mode and song mode (clips × repeat) and the loop region. **`Clip.track` is never read** (`compile.rs:167-179`), so tracks are only a display lane. |
| `core/src/engine.rs` | Real-time engine: 128-voice pool, per-channel polyphony with stealing, hard-cut choke, 64-sample kill fade (`engine.rs:20`), metronome, browser preview voice, master soft clip. Commands arrive over SPSC. |
| `core/src/instrument.rs` | Sampler: linear-interpolated resampling with semitone pitch and an ADSR. It always plays from frame 0 to the end. There is no loop, reverse, start offset or stretch. |
| `core/src/synth.rs` | Nine procedural presets, each with tune, decay and tone. |
| `core/src/envelope.rs` | Linear ADSR. |
| `core/src/sample.rs` | Decodes WAV with hound and MP3/OGG/FLAC with symphonia. Downmixes to at most stereo. |
| `core/src/library.rs` | Sample cache. Missing files are flagged on the channel. |
| `core/src/render.rs` | Offline render to a WAV file at 44.1 kHz and 16 or 24 bit. Has progress and cancel hooks. |
| `core/src/device.rs` | cpal output and device listing. |
| `crates/app` (`beatloom`) | Dioxus desktop UI. Views: `topbar` (file buttons, transport, BPM, swing, metronome, main volume), `tabs` (view and pattern selector, resolution, bars), `rack`, `channel_settings`, `piano_roll`, `playlist`, `browser`, `export`, `file_dialogs` (typed paths), `statusbar` (device picker), `help`, `ai` (feature-gated). `files.rs` handles new, open and save with sample-path rebasing. `state.rs` holds the AudioBridge with fallback to the default device. Keyboard shortcuts are in `main.rs:131` (`handle_key`). There is **no undo/redo** anywhere. |
| `crates/ai` (`beatloom-ai`) | Strict JSON arrangement contract and validation (`contract.rs`), apply-into-copy (`apply.rs`), and an Anthropic/OpenAI-compatible HTTP client with retries (`client.rs`). |

## 3. Promise sources

- **There is no standalone "v1 spec" file in the repository.** `find . -iname '*spec*'` outside `target`/`node_modules` returned nothing.
- Promises were therefore taken from `README.md` (feature bullets, keyboard table, Tests section), `docs/research.md` (concept map plus "What we deliberately do differently"), `docs/PLAN.md` (module map and milestones) and `docs/assumptions.md`.
- **NOT-IN-SCOPE** is used only where one of these files explicitly excludes a feature:
  - `research.md`: "There is no mixer insert or effect routing…"
  - `research.md` and `assumptions.md` §2: time signature fixed at 4/4.
- VST hosting, audio recording and MIDI are **not** excluded anywhere in the repo. They are marked MISSING, not NOT-IN-SCOPE. If an external v1 spec excludes them, reclassify those rows.

### 3a. Promise cross-check (Beatloom's own claims)

| # | Promise (source) | Code | Test | Status |
|---|---|---|---|---|
| B1 | Step grid with 8/16/32 steps per bar, on/off and velocity (README) | `model.rs` `Pattern::set_step`, `set_steps_per_bar`; `compile.rs:108-114` | `model::tests::pattern_lengths_and_resolution_change`, `compile::tests::pattern_mode_events_sorted_with_gates`. Velocity is covered only indirectly by the RMS golden `golden_swing_all_presets` (steps at 0.8, notes at 0.6, `tests/render.rs:99-100`). | IMPLEMENTED |
| B2 | Channel volume, pan, mute, solo (README) | `compile.rs:74-95` | `compile::tests::mute_solo_and_missing`, `channel_pan_hard_left_and_right`, `channel_volume_up_to_200_percent` | IMPLEMENTED (closed by gap-5) |
| B3 | Piano roll, C0–B8, start/length/velocity (README) | `model.rs` `Note`; `time.rs` PITCH_MIN/MAX; `piano_roll.rs` | `time::tests::conversions` asserts C0/B8. `compile::tests::pattern_mode_events_sorted_with_gates` asserts that the note gate equals its length. Editing gestures are untested. | IMPLEMENTED (core) / NEEDS-MANUAL-CHECK (UI) |
| B4 | Snap 1/4–1/32, default 1/16, Alt disables snap (README) | `piano_roll.rs:11`, `:154`, `:175`; `state.rs` default snap 24 | none | NEEDS-MANUAL-CHECK |
| B5 | Playlist: repeat, make unique, loop region, pattern/song mode (README) | `compile.rs:138-179`, `playlist.rs` | `compile::tests::song_mode_repeats_clips_and_loop_region`, `model::tests::clone_and_song_bars`, `loop_wraps_in_pattern_mode` | IMPLEMENTED |
| B6 | "Shift-click removes a clip" (`research.md` concept map, Playlist row) | `model.rs` `Project::remove_clip`; `playlist.rs` clip mousedown: right-click **or Shift-click** removes; Help lists both | `model::tests::remove_clip_by_index` | **IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK** (closed 2026-11-27, `fix(gap-B6)` on `missing-closure`; §9 MB6) |
| B7 | Browser: click to audition, assign to channel (README) | `engine.rs:283` `audition`; `browser.rs:55` `assign`, `:160`, `:173`, `:176` | `metronome_and_audition_and_preview_note` (engine side only) | IMPLEMENTED (engine) / NEEDS-MANUAL-CHECK (UI) |
| B8 | Sampler plays WAV, MP3, OGG, FLAC (README) | `sample.rs:54` extension list; `decode_symphonia` | `sample::tests::decodes_wav_16_and_24_bit_and_unicode_names`, `decodes_mp3_ogg_flac_fixtures`, `sampler_channels_play_mp3_ogg_flac` | IMPLEMENTED (closed by gap-28) |
| B9 | Sampler pitch shift in semitones by resampling (README) | `instrument.rs:71-78` | `pitch_plus_12_is_octave_up_and_twice_as_fast`, `instrument::tests::octave_up_is_twice_as_fast`, `instrument::tests::extreme_pitch_does_not_hang` | IMPLEMENTED. The UI slider now matches the model's ±48 st (gap-11). |
| B10 | ADSR envelope (README) | `envelope.rs`; `instrument.rs:77`, `:90` | `envelope::tests::shape`, `envelope::tests::zero_sustain_finishes`, `envelope::tests::nan_params_are_safe` | IMPLEMENTED |
| B11 | Choke groups (README) | `engine.rs:302-310` | `choke_group_stops_first_channel_instantly` | IMPLEMENTED |
| B12 | Polyphony limit, default 8 (README) | `model.rs` `DEFAULT_POLYPHONY`; `engine.rs:311-330` | `polyphony_limit_respected`, `voice_pool_overflow_steals_without_panic` | IMPLEMENTED |
| B13 | Synth bank: 9 procedural presets (README) | `synth.rs` | `synth::tests::every_preset_makes_finite_bounded_sound_and_ends`, `synth::tests::drums_are_one_shot_and_short`, `synth::tests::deterministic` | IMPLEMENTED |
| B14 | Each preset has tune, decay and tone (README) | `model.rs` `SynthParams`; `synth.rs` | **Closed 2026-11-27, `fix(gap-B14)` on `gap-closure`.** `synth::tests::tune_param_shifts_pitch_on_every_preset` (start frequency doubles at +12 st on all 9 presets; bass zero-crossing rate doubles), `synth::tests::decay_param_changes_every_preset` (drums ring longer; Pad stays brighter), `synth::tests::tone_param_brightens_every_preset`. The decay test failed first: **Pad ignored `decay`**. It now drives a brightness fade (`synth.rs` Pad arm; see `decisions.md`). Goldens pass unblessed. | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK (§9 C5) |
| B15 | Transport: play/stop, BPM 20–999, metronome, bar:beat:step, swing 0–100 % (README) | `engine.rs`, `time.rs`, `topbar.rs` | `rapid_play_stop_no_leak_no_deadlock`, `time::tests::bpm_extremes_clamped`, `bpm_extremes`, `metronome_and_audition_and_preview_note`, `time::tests::conversions`, `time::tests::swing_only_offbeats`, `compile::tests::swing_delays_offbeat_steps` | IMPLEMENTED |
| B16 | Export: 44.1 kHz WAV, 16/24 bit, deterministic (README) | `render.rs` | `acceptance_four_bars_at_128_bpm_duration`, `export_24_bit_readable`, `deterministic_bit_identical_render`, `empty_project_exports_one_silent_bar`, `single_channel_pattern_mode_export` | IMPLEMENTED |
| B17 | Export can be cancelled, with a progress bar (export dialog; `render_song` doc comment) | `render.rs:216-234`; `export.rs:67` | **Closed 2026-11-27, `fix(gap-B17)` on `gap-closure`.** `export_cancel_mid_render_writes_nothing`: cancels from the progress callback mid-render, expects `Err("export cancelled")`, and asserts that no file exists; an uncancelled run succeeds. Mutation-checked (fails if `render_song` ignores the flag). The UI path (`export.rs:67`) renders before writing, so it also leaves nothing behind. | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK (§9 E2) |
| B18 | Project is a single JSON file; missing samples are flagged and the project still loads (README) | `model.rs` save/load; `library.rs` `resolve_project` | `model::tests::json_roundtrip`, `library::tests::missing_sample_marks_channel_but_loads`, `missing_sample_project_still_renders` (does a real `save` then `load`). Sample-path rebasing on Save As (`files.rs:87-100`) is untested. | IMPLEMENTED (core) |
| B19 | AI arrangements (feature `ai`) (README) | `crates/ai/*`; `app/src/views/ai.rs` | 16 unit tests and 2 pipeline tests (`valid_reply_loads_as_new_patterns`, `malformed_json_gives_readable_error_and_no_change`) | IMPLEMENTED (core) / NEEDS-MANUAL-CHECK (dialog) |
| B20 | Output device picker with fallback to default (README) | `state.rs:80-99`, `statusbar.rs` | none | NEEDS-MANUAL-CHECK |
| B21 | Keyboard shortcuts table (README) | `main.rs:131-170` | none | NEEDS-MANUAL-CHECK |

## 4. Summary counts (FL Studio matrix, section 7: 75 rows)

| Status | Audit (0a117d7) | After gap closure (333abcc) |
|---|---|---|
| IMPLEMENTED | 15 | **26**: 16 fully headless, plus 10 "IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK" whose logic is tested and whose UI or sound needs §9 |
| PARTIAL | 11 | **0** |
| MISSING | 43 | **43** |
| NOT-IN-SCOPE | 4 | **4** |
| NEEDS-MANUAL-CHECK | 2 | **2** |

Beatloom's own promises (section 3a, 21 rows) break down as follows after gap closure:
- 17 IMPLEMENTED: B1–B3, B5, B7–B19. B3, B7 and B19 count for their core part; their UI part is in the manual checklist. B2, B8, B14 and B17 moved here from PARTIAL.
- 0 PARTIAL.
- 0 MISSING (B6 closed by the missing-closure work; it is now IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK).
- 3 NEEDS-MANUAL-CHECK only: B4, B20, B21.

## 5. Ledger A: DEBT (promised, not delivered or not proven): 5 items, all closed

Fix these first. They are promises the repository makes about itself.

| # | Debt | Evidence | What closes it | Effort |
|---|---|---|---|---|
| D1 | ✅ **Closed (gap-5).** Channel **pan** had no test (matrix #5, B2) | `compile.rs:74` `pan_gains` is never called from a test | A unit test for `pan_gains(1.0, ±1.0)`, plus an engine test that renders a hard-left channel and asserts the right channel is ≈0 | S |
| D2 | ✅ **Closed (gap-28).** **MP3/OGG/FLAC decoding** is promised but has no positive test (matrix #28, B8) | `sample.rs` tests cover only WAV and a garbage `.mp3` | Add tiny fixture files, or generate a FLAC; assert frames and sample rate. Today a broken symphonia feature flag would ship silently. | S |
| D3 | ✅ **Closed (gap-B14). The decay test also found that Pad ignored `decay` (fixed).** **Synth tune/decay/tone** have no test (B14) | `synth.rs:256` always uses `SynthParams::default()` | A test that tune +12 doubles the pitch, decay changes the tail length, and tone changes spectral content (zero-crossing rate) | S |
| D4 | ✅ **Closed (gap-B17).** **Export cancel** is untested (B17) | `render.rs:224` branch never exercised | A test that sets the `AtomicBool` and asserts `render_song` returns `None` | S |
| D5 | ✅ **Closed (gap-B6, missing-closure).** **"Shift-click removes a clip"** (`research.md`) is not implemented | `playlist.rs:174` deletes on right-click only; Shift is read only on the ruler (`playlist.rs:106`) | Either implement Shift-click delete or correct `research.md`. README already says right-click. | S |

Also note, though not counted as debt: every UI promise (B3–B5 editing, B4, B7, B19–B21) rests on zero automated tests. See the manual checklist in section 9.

## 6. Ledger B: ROADMAP (FL Studio has it, Beatloom never planned it): 50 items (audit: 56)

These are candidates for v2, not failures. After gap closure the ledger is made of:
- every MISSING row (43),
- every NOT-IN-SCOPE row (4),
- three sub-gaps moved here, with reasons, by the gap-closure work:
  - Step Mod X/Y (from #2) and note MODX/MODY (from #30): both need the instrument filter, row #19.
  - Persistent "Auto" pattern-length mode (from #12): Beatloom ships a one-shot Auto action; see `decisions.md`.

The 9 PARTIAL rows the audit counted here (#2, #11, #12, #17, #26, #30, #48, #64, #68) are now closed.

Grouped by area (numbers refer to the matrix):

- **Sampler (sampling core):**
  - Reverse #21, loop points #22, start offset #23, time-stretch #24, slicing #25.
  - Filter #19, LFO #20, normalize #27.
  - Declick (more modes) #26, drag-and-drop loading #17.
- **Channel rack:**
  - Persistent Auto pattern-length mode (from #12).
  - Graph-editor **Mod X / Mod Y** per step (moved from #2 by the gap-closure work: they need the instrument filter, #19), per-channel swing mix #4.
  - Mono/porta #10, root note #11, arbitrary pattern length #12, fill-each-N #13.
  - Filter groups #14, layer channels #15, arpeggiator #16.
- **Piano roll:**
  - Note **MODX / MODY** (moved from #30 by the gap-closure work: they need the instrument filter, #19), slide #32, porta #33, ghost channels #34.
  - Multi-select/copy/paste #35, quantize #36, chop/strum/arp #37, scale/stamp #38.
  - Event editor #39, mute notes #40, color groups #41, time markers #42.
- **Playlist:**
  - Track mute/solo #47, snap options #48, clip resize/slice #49.
  - Audio clips #50, automation clips #51, time markers #52.
  - Picker #53, performance mode #54.
- **Browser:** tags #56, search #57.
- **Project:** undo/history #61, zipped project #63.
- **Export:** MP3 / OGG export (from #65, which now ships FLAC: needs an encoder dependency outside the whitelist; see `decisions.md`), stems #67.
- **Large systems:**
  - NOT-IN-SCOPE: mixer #69, insert controls and EQ #70, mixer routing #7, time signature #59.
  - MISSING: PDC #71, audio recording #72, VST/AU #74, automation recording #75.
  - NOT-IN-SCOPE (moved by the missing-closure work, spec excludes MIDI): MIDI input #73.

## 7. Full matrix

FL Studio manual pages (Image-Line online manual, `…/fl-studio-online-manual/html/`). Every FL-side description is paraphrased from these pages, not from memory.

| Abbreviation | Page title (file) |
|---|---|
| **CR** | "Channel Rack & Step Sequencer" (`channelrack.htm`) |
| **MISC** | "Miscellaneous Channel Settings" (`chansettings_misc.htm`) |
| **SMP** | "Sampler Channel Settings" (`chansettings_sampler.htm`) |
| **INS** | "Envelope / Instrument Channel Settings" (`chansettings_ins.htm`) |
| **LAY** | "Layer Settings" (`chansettings_layer.htm`) |
| **PR** | "Piano roll" (`pianoroll.htm`) |
| **PRM** | "Piano roll Menu" (`pianoroll_menu.htm`) |
| **PL** | "The Playlist" (`playlist.htm`) |
| **PLP** | "Patterns - Playlist" (`playlist_patterns.htm`) |
| **PLA** | "Audio Clips - Playlist" (`playlist_audioclip.htm`) |
| **PLAC** | "Automation Clips - Playlist" (`playlist_automationclip.htm`) |
| **BR** | "Browser" (`browser.htm`) |
| **TB** | "Toolbar Panels" (`toolbar_panels.htm`) |
| **PGS** | "Project General Settings" (`songsettings_settings.htm`) |
| **EDIT** | "Edit Menu" (`menu_edit.htm`) |
| **EXP** | "Exporting Audio & MIDI" (`fformats_save_export.htm`) |
| **MIX** | "Mixer" (`mixer.htm`) |
| **MTP** | "Mixer Track Properties" (`mixer_trackprops.htm`) |
| **REC** | "Recording" (`recording.htm`) |
| **AREC** | "Mouse & Controller Recording" (`recording_automation.htm`) |
| **WRAP** | "Plugin Wrapper" (`plugins/wrapper.htm`) |

Caveat: parts of CR, PL and TB were longer than the fetch limit, and their tail sections were read through an extracted summary. Rows that depend on those tails are marked †.

### 7.1 Channel Rack & Step Sequencer

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 1 | Step buttons (CR "Stepsequencer" †) | Left-click turns a step on, right-click turns it off; one step per 16th | IMPLEMENTED | `rack.rs:138-148`; `model.rs` `set_step`; `compile::tests::pattern_mode_events_sorted_with_gates` | Nothing core. The UI gesture needs a manual check (§9 R1). | P0 | — |
| 2 | Graph editor (CR "Graph Editor & Step/Piano roll View") | Per-step Velocity, Release, Fine pitch, Mod X/Y, Shift, Rep, Pan | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-2)` on `gap-closure`.** `model.rs` `Step{pan, release, fine_pitch, shift, rep}` (neutral values not serialised; clamped by `Step::sanitize`), `GraphParam` with normalised `Step::graph`/`set_graph`; `compile.rs` shift (100 % = 0.99 × 16th) and rep retriggers, and `Event{pan, detune, release}`; `engine.rs` `trigger_with` (per-voice pan gains, detune, release × 4^(2r−1)); `rack.rs` `GraphEditor` lane (Velocity / Pan / Release / Fine pitch / Shift / Rep, click or drag to draw). Tests: `compile::tests::step_graph_params_compile_to_events`, `step_pan_fine_pitch_and_release_in_engine`, `model::tests::step_graph_params_defaults_and_sanitize`, `model::tests::graph_param_normalised_mapping`. Goldens unchanged. | **Mod X / Mod Y moved to ROADMAP:** they drive the instrument filter (manual: "Normally Filter Cutoff/Resonance"), which is row #19. Lane look and alignment: §9 R7. | P1 | M |
| 3 | Global swing (CR "Global Swing") | Delays odd steps | IMPLEMENTED | `time.rs` `swing_offset`; `time::tests::swing_only_offbeats`, `compile::tests::swing_delays_offbeat_steps` | Only 16th off-beats swing, so 1/32 grids get no swing on odd 32nds | P0 | — |
| 4 | Per-channel swing mix (MISC "Time") | Channel multiplier on global swing | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-4)` on `missing-closure`.** `model.rs` `Channel.swing_mix` (default 100 %, clamped); `compile.rs` applies `project.swing × swing_mix` to that channel's steps and notes; `channel_settings.rs` Swing mix slider. Test: `compile::tests::per_channel_swing_mix` (100 / 50 / 0 %, clamp, old files). | None in logic. UI: §9 M4. | P2 | S |
| 5 | Channel volume & pan (CR "Pan & Volume") | Per-channel pan and volume knobs | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-5)` on branch `gap-closure` (base `0a117d7`).** `compile.rs:74-95`; `model.rs` `MAX_CHANNEL_VOLUME = 2.0`; `rack.rs:100` slider 0–200. Tests: `channel_pan_hard_left_and_right` (mutation-checked: fails if `pan_gains` ignores pan), `channel_volume_up_to_200_percent`, `model::tests::sanitize_fixes_garbage`. | None in logic. Slider look and feel: §9 R5. | P0 | S |
| 6 | Channel mute / solo (CR "Channel Options Menu", "Mute Control" †) | Mute or solo channels | IMPLEMENTED | `compile.rs:92-93`; `compile::tests::mute_solo_and_missing` | No group mute/solo with Alt-click | P0 | — |
| 7 | Channel → Mixer track routing (CR overview) | Choose which mixer track a channel feeds | NOT-IN-SCOPE | `research.md` "no mixer insert or effect routing" | No routing at all | P2 | L |
| 8 | Cut / Cut-by groups (MISC "Cut Groups") | Cut sends note-off to channels whose Cut-by matches | IMPLEMENTED | `engine.rs:302-310`; `choke_group_stops_first_channel_instantly` | One symmetric group number instead of separate Cut and Cut-by. A channel always chokes itself (like FL's "cut itself"). | P0 | — |
| 9 | Polyphony MAX (MISC "Polyphony") | Limits voices | IMPLEMENTED | `engine.rs:311-330`; `polyphony_limit_respected` | — | P0 | — |
| 10 | Mono / Slide / Porta (MISC "Polyphony") | Mono playback and portamento between notes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-10)` on `missing-closure`.** `model.rs` `Channel.mono/porta/slide_time`; `engine.rs` `trigger_with` (mono fades the channel's other voices; porta glide from the last pitch per channel, reset on Play) and per-frame `VoiceState.pitch_mod`; the sampler and synth apply `pitch_mod`; `channel_settings.rs` Mono / Porta switches and Slide time slider. Test: `mono_and_porta_glide` (poly keeps 2 voices, mono 1; with porta the C5 note starts near 441 Hz and reaches 882 Hz; without porta it is immediate). | None in logic. On legacy channels the porta glide retriggers the note rather than bending legato (`decisions.md`). **Poly-synth channels (2026-11-28) add true mono legato** (`legato_keeps_the_envelope_running_and_retrigger_restarts_from_zero`). UI: §9 M10. | P1 | M |
| 11 | Root note & pitch (MISC "Preview Keyboard (Root note)") | Set the channel root key | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-11)` on `gap-closure`.** `model.rs` `Channel.root_note` (serde default C4, clamped C0–B8); `compile.rs` `channel_runtime` transposes by `ROOT_PITCH − root_note`; `channel_settings.rs` Root note picker and Pitch slider ±48. Tests: `root_note_maps_sample_native_pitch` (root plays native; root C3 → C4 is 2× speed; root C5 → C4 is ½ speed; steps follow the root; old files default to C4; clamp), `pitch_plus_12_is_octave_up_and_twice_as_fast`. | None in logic. Picker UI: §9 C6. | P1 | S |
| 12 | Pattern length (CR "Pattern Length") | Auto or 1–512 steps | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-12)` on `gap-closure`.** `tabs.rs` Steps field (1–512) and Auto button; `model.rs` `Pattern::auto_length`; `compile.rs` pattern mode loops at `length_ticks()`; `length_ticks` fixed to match its doc. Tests: `compile::tests::odd_pattern_length_loops_exactly` (12 steps @1/16 → 288 ticks; 7 @1/32; a note past the steps extends to whole bars), `model::tests::auto_length_fits_content`, `model::tests::pattern_lengths_and_resolution_change`. | None in logic. Auto is a one-shot action, not FL's persistent mode (`decisions.md`). UI: §9 R6. | P1 | S |
| 13 | Fill each N steps (CR channel menu) | Fill every 2, 4 or 8 steps | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-13)` on `missing-closure`.** `model.rs` `Pattern::fill_each` (every n-th step on, the rest off, kept values preserved, odd lengths respected); `rack.rs` "Fill each 2 / 4 / 8" buttons for the selected channel. Test: `model::tests::fill_each_n_steps` (mutation-checked). | None in logic. "Advanced fill" (the FL fill tool) is not part of this row. UI: §9 M13. | P1 | S |
| 14 | Channel filter groups (CR "Channel Filter Groups") | Show subsets of channels | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-14)` on `missing-closure`.** `model.rs` `Channel.group`, `GroupFilter {All, Unsorted, Group}`, `Project::channel_groups`, `Project::filtered_channels`; `rack.rs` Show filter (All / Unsorted / groups) and Page Up/Down to switch; `channel_settings.rs` Group field; `UiState.rack_group`. Test: `model::tests::channel_filter_groups`. | None in logic. UI: §9 M14. | P2 | S |
| 15 | Layer channels (LAY) | One channel triggers child channels | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-15)` on `missing-closure`.** `model.rs` `ChannelKind::Layer {children, mode}`, `LayerMode {All, Sequential, Random}`, `Channel::layer`, `layer_children` (sanitize prunes missing/nested children; deleting a channel removes it from layers); `compile.rs` `expand_layers` (fan-out with each child's own gate type) and `is_one_shot`; `rack.rs` "+ Layer"; `channel_settings.rs` mode and child switches. Test: `compile::tests::layer_channels_fan_out_to_children`. | None in logic for All/Sequential/Random. FL's Crossfade and Split children modes are not implemented. UI: §9 M15. | P2 | M |
| 16 | Arpeggiator (MISC "Arpeggiator") | Real-time arpeggio | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-16)` on `missing-closure`.** `model.rs` `ArpDirection` and `ArpOpts {direction, time, gate, range, repeat}` on `Channel.arp`; `compile.rs` `arp_events` (held notes → steps; restarts on chord change; deterministic random); `channel_settings.rs` Arpeggiator section. Test: `compile::tests::arpeggiator_directions_range_gate_repeat` (up / down / up-down, 2-octave range, 50 % gate, repeat ×2, deterministic random, off). | None in logic for these options. No arp slide or chord modes (`decisions.md`). UI: §9 M16. | P2 | M |

### 7.2 Sampler channel

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 17 | Load sample by dragging from Browser onto the Channel Rack (SMP intro; BR "Drag and drop") | Drag and drop loads a sample | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-17)` on `gap-closure`.** Load logic moved to `model.rs` `Project::assign_sample` (shared by buttons, double-click and drop). `browser.rs`: entries are `draggable` and `ondragstart` stores `UiState.dragged_sample`. `rack.rs`: `ondrop` on a row loads into that channel; `ondrop` on empty rack space creates a new sampler channel. `main.rs`: `with_disable_drag_drop_handler(true)`. Test: `model::tests::assign_sample_to_channel_or_new`. | None in logic. The drag gesture itself can only be verified by a human: §9 B4. | P1 | S |
| 18 | Volume envelope (INS "Volume") | DAHDSR with amount and tempo sync | IMPLEMENTED | `envelope.rs`; `instrument.rs:77`, `:90`; `envelope::tests::shape` | ADSR only: no Delay, Hold, Amount or tempo sync. Audible result needs §9 C2. | P1 | S |
| 19 | Filter cutoff/resonance and Mod X/Y envelopes (INS "Filter Section") | Per-channel filter with envelopes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-19)` on `missing-closure`.** `model.rs` `FilterOpts {enabled, cutoff, resonance, env_amount, env}` and `Channel.filter`; `engine.rs` per-voice `svf_lowpass` (TPT state-variable) with a filter `EnvState` released with the gate; `channel_settings.rs` Filter switch with Cutoff (Hz), Resonance, Env amount and Env ADSR. Test: `channel_filter_cutoff_resonance_envelope` (a low cutoff darkens noise; resonance boosts a sine at the cutoff more than 2×; the envelope sweeps the cutoff down; disabled is bit-identical). | None in logic. Low-pass only (`decisions.md`). Sound: §9 M19. | P1 | M |
| 20 | LFO (INS "LFO Section") | Sine, triangle or square LFO on pan, volume, cutoff, resonance, pitch | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-20)` on `missing-closure`.** `model.rs` `LfoShape {Sine, Triangle, Square}` and `LfoOpts {rate_hz, volume, pan, cutoff, pitch}` on `Channel.lfo`; `engine.rs` per-voice LFO phase (restarts on each note), `lfo_value`, tremolo / auto-pan / cutoff (±4 octaves) / vibrato through `pitch_mod`; `channel_settings.rs` LFO section. Test: `channel_lfo_targets` (tremolo range, auto-pan L↔R at the rate, vibrato ±2 st, cutoff sweep, square shape, disabled is bit-identical). | None in logic. One LFO per channel with per-target depths (FL has one per target); no resonance target. Sound: §9 M20. | P2 | M |
| 21 | Reverse (SMP "Precomputed Processes › Tools") | Reverses the sample | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-21)` on `missing-closure` (base `8781d3d`).** `model.rs` `SampleOpts.reverse` (new `Channel.sample`, omitted from JSON when default); `instrument.rs` `Sampler::frame_at` reads mirrored indices; `channel_settings.rs` Reverse switch. Test: `sampler_reverse_plays_backwards`. | None in logic. Done as a playback-direction flag instead of FL's precomputed copy (same audible result, nothing to recompute). UI: §9 M21. | P0 | S |
| 22 | Loop points / ping-pong (SMP "Playback") | Loop start/end and ping-pong loop | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-22)` on `missing-closure`.** `model.rs` `LoopMode {Off, Forward, PingPong}`, `SampleOpts.loop_start/loop_end` (fractions, invalid ranges reset); `instrument.rs` `Sampler::apply_loop` (forward wrap; ping-pong bounces by negating the read rate); `compile.rs` gates looping sampler steps for one step; `channel_settings.rs` Loop selector with start/end sliders. Test: `sampler_loop_forward_and_ping_pong` (a 0.1 s sample sustains a 1 s note; ping-pong reverses at the loop end and stays inside the loop; a looping step stops after one step). | None in logic. No loop crossfade (that is FL's Crossfade declick mode, not defined in the manual). UI: §9 M22. | P0 | M |
| 23 | Start offset (SMP "Playback › Start Offset") | Start playback partway into the sample | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-23)` on `missing-closure`.** `model.rs` `SampleOpts.start` (fraction 0–0.999, clamped by `SampleOpts::sanitize`); `instrument.rs` `Sampler::start` sets `pos`/`pos0` (declick fade-in measured from the offset); `channel_settings.rs` Start offset slider. Test: `sampler_start_offset` (exact value at 50 %, half length, works with reverse, clamp on load). | None in logic. Automating it is row #51. UI: §9 M23. | P0 | S |
| 24 | Time stretching (SMP "Time stretching / Pitch shifting") | Resample, Stretch and e3 modes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-24)` on `missing-closure`.** `model.rs` `StretchMode {Resample, Stretch}` and `SampleOpts.stretch_beats`; `instrument.rs` `Sampler::next_granular` (two Hann grains, 50 % overlap, `GRAIN_SECS`) and `Sampler.speed`; `compile.rs` sets the time factor from `stretch_beats` and the BPM; `channel_settings.rs` Time / pitch selector and "Fit to beats". Test: `time_stretch_and_tempo_sync` (Resample +12 halves the length; Stretch +12 keeps the length at 882 Hz; fit to 4 beats at 120 BPM = 2 s, Resample lower, Stretch same pitch; follows the BPM; no dropouts between grains). | None in logic. Granular rather than FL's élastique algorithms (`decisions.md`); artefacts on real material are a listening test: §9 M24. | P1 | L |
| 25 | Slice stretch / Slice map (SMP "Mode (Stretch Method)") | Slice-based playback of beats | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-25)` on `missing-closure`.** `sample.rs` `SampleData::detect_slices` (10 ms energy-jump transient detection, 50 ms minimum gap) and `SampleData::equal_slices`; `model.rs` `SampleOpts.slices`/`slice_map` (sanitized and sorted) and `Project::chop_slices_to_pattern`; `instrument.rs` slice-mapped playback (key `root + n` plays slice `n` at native speed, stop at the slice end via `VoiceState.end`); `channel_settings.rs` Auto / ÷4 / ÷8 / ÷16 / Clear, Slice map switch, Chop → pattern. Tests: `slice_detection_and_equal_division`, `slice_map_plays_one_slice_per_key`, `chop_slices_into_pattern_notes`. | None in logic. Slice *stretch* (slices following tempo changes) reuses chop: re-chop after a tempo change. Detection quality on real material: §9 M25. | P0 | L |
| 26 | Declicking (SMP "Declicking") | Several fade modes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-26)` on `gap-closure`.** `model.rs` `DeclickMode {None, OutOnly (default), Generic}` and `Channel.declick` (old files → Out only); `instrument.rs` `Sampler::next` applies ~2 ms edge fades (`DECLICK_SECS`) without changing the length; `channel_settings.rs` Declick selector for samplers. The 64-sample kill fade for stop/steal is unchanged. Tests: `instrument::tests::declick_modes_fade_sample_edges`, `sampler_channel_declick_end_to_end`. | None in logic. Choke stays a hard cut (acceptance criterion, `decisions.md`); FL's Transient/Smooth/Crossfade modes are not defined in the manual. Audible check: §9 C7. | P2 | S |
| 27 | Normalize (SMP "Tools") | Maximize sample level | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-27)` on `missing-closure`.** `sample.rs` `SampleData::peak`; `model.rs` `SampleOpts.normalize`; `compile.rs` sets `Sampler.gain = 1/peak`; `instrument.rs` applies the gain (resample and stretch paths); `channel_settings.rs` Normalize switch. Test: `sampler_normalize` (peak 0.2 → full scale; silence stays 0). | None in logic. Done as a playback gain rather than a destructive edit (same audible result). UI: §9 M27. | P2 | S |
| 28 | Sample formats (BR "Preview Player": wav/mp3/ogg) | Plays common audio formats | IMPLEMENTED | **Closed 2026-11-27, `fix(gap-28)` on `gap-closure` (base `0a117d7`).** `sample.rs:54`, `decode_symphonia`. Fixtures in `crates/core/tests/fixtures/` (generated once with ffmpeg; see its README). Tests: `sample::tests::decodes_wav_16_and_24_bit_and_unicode_names`, `decodes_mp3_ogg_flac_fixtures` (rate, channels, duration, 440 Hz pitch), `sampler_channels_play_mp3_ogg_flac` (end to end through sampler channels). Both new tests fail when the symphonia mp3/ogg/vorbis/flac features are removed (mutation-checked). | None. Audition of these formats in the UI: §9 B2. | P0 | S |

### 7.3 Piano roll

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 29 | Add, move, resize, delete notes (PR "Adding Notes", "Moving & resizing notes", "Deleting notes") | Draw, drag, resize from the end, right-click to delete | NEEDS-MANUAL-CHECK | `piano_roll.rs:151-236`. Playback of notes is tested by `compile::tests::pattern_mode_events_sorted_with_gates`. | No automated UI test (§9 P1–P4). No resize-from-left. | P0 | — |
| 30 | Note properties (PR "Note Properties Dialog") | VEL, PAN, REL, MODX, MODY | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-30)` on `gap-closure`.** `model.rs` `Note{pan, release}` (neutral values not serialised, clamped in `Pattern::sanitize`); `compile.rs` copies them into `Event`; played via `engine.rs` `trigger_with` (from gap-2); `piano_roll.rs` selected-note Pan and Rel sliders next to Vel. Tests: `compile::tests::note_properties_compile_to_events`, `note_pan_and_release_in_engine`, `model::tests::note_properties_defaults_and_sanitize`. | **MODX / MODY moved to ROADMAP:** they need the instrument filter (#19), as in row #2. UI: §9 P7. | P1 | M |
| 31 | Snap with Alt bypass (PRM "Snap"; PR "Moving & resizing notes") | Snap to Main, Line, Cell, steps, beats, bar…; Alt sets no snap | NEEDS-MANUAL-CHECK | `piano_roll.rs:11` (1/4, 1/8, 1/16, 1/32, None), `:154`, `:175` (Alt) | No triplet, beat, bar or cell snap | P1 | S |
| 32 | Slide notes (PR "How slide notes work") | Overlapping slide note glides pitch | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-32)` on `missing-closure`.** `model.rs` `Note.slide`; `compile.rs` `Event.slide`; `engine.rs` `slide_to` bends sounding voices (per-voice base pitch, held `bend` with a target and step) without triggering; `piano_roll.rs` Slide switch for new notes, "Slide sel.", dashed ↗ drawing. Test: `slide_notes_bend_without_retrigger` (441 Hz → glide → held 882 Hz with one voice; a slide note alone is silent). | None in logic. Works for samplers and synths alike (FL: "native instruments only"). UI: §9 M32. | P2 | M |
| 33 | Porta notes (PR "How portamento notes work") | Glide between consecutive notes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-33)` on `missing-closure`.** `model.rs` `Note.porta`; `compile.rs` `Event.porta`; `engine.rs` `fire` sets `porta_note` so `trigger_with` glides from the channel's previous pitch over its slide time even when channel porta is off; `piano_roll.rs` "Porta sel." and a ⌒ marker. Test: `porta_notes_glide_individually` (porta note glides; a plain note jumps; arrives after the slide time). | None in logic. UI: §9 M33. | P2 | M |
| 34 | Ghost channels (PR "Ghost Notes"; PRM View) | Other channels' notes shown greyed out | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-34)` on `missing-closure`.** `model.rs` `Pattern::ghost_notes`; `piano_roll.rs` draws them grey and non-interactive behind the channel's own notes, with a Ghosts switch (on by default). Test: `model::tests::ghost_notes_are_other_channels`. | None in logic. The look is visual: §9 M34. | P1 | S |
| 35 | Multi-select, copy/paste, duplicate (PR "Selecting…", "Copy & Paste", "Duplicate selection") | Lasso, Ctrl+C/V, Ctrl+B | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Extended 2026-11-28 (timeline-nav):** Ctrl+X cut, Ctrl+D duplicate after the selection, Shift+click toggle, one global dispatcher, each clipboard op one undo step (`keys::tests::routing_table`, `viewport::tests::click_selection_semantics`). **Closed 2026-11-27, `fix(gap-35)` on `missing-closure`.** `model.rs` `Pattern::notes_in_rect`, `copy_notes`, `paste_notes`, `duplicate_notes`, `move_notes`, `delete_notes`; `piano_roll.rs` multi-selection: Ctrl-drag lasso, Ctrl-click toggle, group drag of a selection, Shift-drag copy, and Ctrl+A / Ctrl+C / Ctrl+V (at the last clicked tick) / Ctrl+B / Delete (handled locally); clipboard in `UiState.note_clipboard`. Test: `model::tests::note_selection_clipboard_duplicate`. | None in logic. No magic lasso (FL Ctrl+Alt free-form). UI: §9 M35. | P1 | M |
| 36 | Quantize (PRM Tools) | Quick quantize, quantize start times, Quantizer dialog | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-36)` on `missing-closure`.** `model.rs` `Pattern::quantize(ch, grid, strength, starts_only)`; `piano_roll.rs` Quantize (starts and lengths) and Q starts buttons using the snap grid (1/16 when snap is None), plus a strength selector (100/75/50/25 %). Test: `model::tests::quantize_notes` (nearest grid, starts only, 50 % strength, other channels untouched, grid 0 no-op). | None in logic. UI: §9 M36. | P1 | S |
| 37 | Chop / Strum / Arpeggiate (PRM Tools) | Note-transform tools | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-37)` on `missing-closure`.** `model.rs` `Pattern::chop_notes`, `strum_notes` (up/down, ends kept), `arpeggiate_notes` (chords → runs across their length); `piano_roll.rs` Chop / Strum ↑↓ / Arp ↑↓ buttons on the selection and Ctrl+U / Alt+S / Alt+A. Test: `model::tests::chop_strum_arpeggiate_tools`. | None in logic. Fixed parameters (strum 6 ticks, snap-sized steps) instead of FL's tool dialogs. UI: §9 M37. | P2 | M |
| 38 | Scale highlighting / Stamp (PRM View › Helpers; toolbar Stamp) | Scale guides and chord stamping | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-38)` on `missing-closure`.** `time.rs` `Scale` (10 scales, `contains`) and `Chord` (9 shapes); `model.rs` `Pattern::stamp`; `piano_roll.rs` Scale and key selectors (out-of-scale rows shaded, root rows tinted) and Stamp selector (a click places the chord). Tests: `time::tests::scales_and_chords`, `model::tests::stamp_chord`. | None in logic. No "snap to scale" (moving notes into the scale) or percussion stamps. UI: §9 M38. | P2 | S |
| 39 | Event editor (PR "Event Editor") | Velocity, pan, pitch, cutoff lanes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-39)` on `missing-closure`.** `model.rs` `CtrlParam {Pitch, Cutoff}`, `CtrlPoint`, `Pattern.ctrl`, `Pattern::note_at_tick`, `PITCH_BEND_RANGE`; `compile.rs` `ctrl_lanes` (pattern mode and per clip with slip/length) and `LaneTarget::Pitch`; `engine.rs` channel `bend` added to every voice; `piano_roll.rs` sticky event-editor lane (Velocity / Pan / Release bars; Pitch / Cutoff curves with add, drag and delete). Test: `event_editor_lanes` (note under tick; +2 st bend reaches 495 Hz; clip offset in song mode; cutoff lane closes the filter). | None in logic. UI: §9 M39. | P2 | M |
| 40 | Mute notes (PR toolbar "Mute"; PRM Edit) | Mute or unmute notes | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-40)` on `missing-closure`.** `model.rs` `Note.muted` and `Pattern::toggle_mute`; `compile.rs` skips muted notes; `piano_roll.rs` Mute button and Alt+M on the selection, muted notes drawn grey and hatched. Test: `compile::tests::muted_notes_are_silent`. | None in logic. UI: §9 M40. | P2 | S |
| 41 | Note color groups (PR "Color Groups") | Up to 16 note colors | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-41)` on `missing-closure`.** `model.rs` `Note.color` (0–15, `MAX_NOTE_COLOR`, clamped), `Pattern::notes_with_color`, `Pattern::set_color`; `piano_roll.rs` Color selector for new or stamped notes, "Paint sel." and "Select color", notes drawn in their group's hue. Test: `model::tests::note_color_groups`. | None in logic. No colour-linked slide/porta behaviour. UI: §9 M41. | P2 | S |
| 42 | Piano roll time markers (PRM "Time Markers") | Markers, time signature and key markers | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-42)` on `missing-closure`.** `model.rs` `Marker`, `Pattern.markers`, `add_marker` (sorted), `add_markers_every`, `remove_marker_near`; `piano_roll.rs` sticky marker strip with dashed lines, + Marker, Key marker (named from the Scale/key selectors) and Every bar; click a label to set the paste position, right-click to delete. Test: `model::tests::pattern_time_markers`. | **Time-signature markers are NOT-IN-SCOPE** (fixed 4/4, `assumptions.md` §2). UI: §9 M42. | P2 | S |

### 7.4 Playlist

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 43 | Pattern clips (PLP "Pattern Clips") | Place patterns as clips | IMPLEMENTED | `compile.rs:167-179`; `compile::tests::song_mode_repeats_clips_and_loop_region`; `playlist.rs:141-148` (place) and `:174` (delete) | Whole-bar positions only. Clip `track` is ignored by playback. UI needs a manual check (§9 L1–L4). | P0 | — |
| 44 | Pattern / Song mode (TB "Pat/Song") | Play the current pattern or the whole playlist | IMPLEMENTED | `compile.rs:141-161`; `compile::tests::pattern_mode_events_sorted_with_gates`, `compile::tests::song_mode_repeats_clips_and_loop_region`, `loop_wraps_in_pattern_mode` | — | P0 | — |
| 45 | Song loop / timeline selection (PL "Song Loop", "Timeline Selection") | Loop a range of the song | IMPLEMENTED | `compile.rs:154-160`; `playlist.rs:103-117` (ruler); `compile::tests::song_mode_repeats_clips_and_loop_region` | Whole bars only; no Ctrl-drag selection | P0 | — |
| 46 | Make unique (PL "Clone Clips"; clip menu) | Clone the clip's pattern | IMPLEMENTED | `model.rs` `clone_pattern`; `model::tests::clone_and_song_bars`; `playlist.rs` "Make unique" button | — | P0 | — |
| 47 | Track mute / solo (PL "Track Mute/Solo") | Mute or solo playlist tracks | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-47)` on `missing-closure`.** `model.rs` `Playlist.muted_tracks`/`solo_tracks` with `toggle_track_mute`/`toggle_track_solo`/`track_audible`; `compile.rs` `arrangement_events` skips clips on silent tracks; `playlist.rs` M/S buttons per track header, and clips on silent tracks are dimmed. Test: `compile::tests::playlist_track_mute_and_solo` (mute, solo, mute beats solo, survives save/load). | None in logic. No Alt-click group mute or Shift-click lock (FL extras). UI: §9 M47. | P1 | S |
| 48 | Playlist snap (PL "Playlist Snap") † | Selectable snap; Alt for none | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-48)` on `gap-closure`.** `model.rs` `Clip.offset` (serde default 0, folded into `start_bar` by `sanitize`), `Clip::start_tick` / `set_start_tick`; `compile.rs` places repeats from `start_tick()`; `song_bars` rounds up; `time.rs` `snap_tick`; `playlist.rs` Snap selector (Bar / Beat / 1/8 / 1/16 / None), Alt = none while placing or dragging. Tests: `compile::tests::clip_sub_bar_offset_positions_events`, `model::tests::clip_start_tick_and_normalisation`, `time::tests::snap_to_grid`. | None in logic. The loop region stays whole bars (row #45, not in this queue). UI: §9 L7. | P1 | S |
| 49 | Clip resize, slice, slip-edit, chop (PL "Slicing Clips", "Resizing & Slip-editing Clips") | Trim, slice and slip clips | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Extended 2026-11-28 (edit cursor + split):** S splits pattern clips at the edit cursor, at any grid point, through the same slip offset (`split::pattern_clips_split_anywhere_and_render_identically`, `projects_saved_before_this_phase_load_unchanged`). **Closed 2026-11-27, `fix(gap-49)` on `missing-closure`.** `model.rs` `Clip.length` (custom length; the pattern loops inside) and `Clip.slip` (content offset), `Clip::len_ticks`, `Project::playlist_slice_clip`, `Project::playlist_chop_clip`; `compile.rs` windows the looping pattern by slip and length; `playlist.rs` right edge = resize, left edge = slip-edit, Ctrl+click = slice at the mouse (snapped), Chop bars / Chop beats. Test: `compile::tests::clip_length_slip_slice_and_chop` (1.5-bar resize, slip, slice preserves events, chop into beats, old files unchanged). | None in logic. UI: §9 M49. | P1 | M |
| 50 | Audio clips (PLA) | Audio files placed directly on the timeline | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Superseded 2026-11-28 by phase-2 audio items** (`items.rs`). **Browser → lane drag and drop rebuilt 2026-11-28** as a pointer state machine (`app/src/dnd.rs`, `core/src/assets.rs`: copy with dedupe, `.part` → rename, one undo step, new-track row). Tests: `dnd::tests` (8), `assets::tests` (6, plus a 200 MB `#[ignore]`d test), `items::browser_drop_imports_once_and_undoes_in_one_step`. Legacy `AudioClip`s migrate to `AudioItem`s on load. **Originally closed 2026-11-27, `fix(gap-50)` on `missing-closure`.** `model.rs` `AudioClip {channel, track, start, length}`, `Playlist.audio_clips`, `Playlist::is_empty`, `Project::add_audio_clip` (reuses the channel for the same file); `compile.rs` plays each audio clip as its sampler channel at the root key (native pitch), gated to the clip length; track mute/solo and the song length apply; exports pick song mode for audio-only songs; `playlist.rs` drop a browser sample on a track (sized from its duration at the current BPM), striped audio clips with drag move, right-edge resize and right-click delete. Tests: `audio_clips_on_the_playlist`, `export_song_with_only_audio_clips`. | None in logic. Audio clips use their channel's settings (stretch, declick, filter…); per-clip slip is not offered. UI: §9 M50. | P1 | L |
| 51 | Automation clips (PLAC) | Clips that automate parameters | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-51)` on `missing-closure`.** `model.rs` `AutoTarget {Volume, Pan, Cutoff, MasterVolume}`, `AutoPoint`, `AutomationClip` (with `value_at`), `Playlist.automation`, `Project::add_automation_clip`; `compile.rs` `automation_lanes` → `AutoLane` (holds between and after clips, track mute/solo applies); `engine.rs` `apply_automation` every `AUTOMATION_INTERVAL` frames (gains, cutoff and master, no allocation); `playlist.rs` "+ Automation…" target picker, SVG curve, add/drag/delete points, move and resize. Tests: `automation_clips_drive_parameters` (volume ramp and hold, pan sweep, cutoff sweep, master to 0, save/load, channel deletion drops lanes), `model::tests::create_automation_clip_at_current_value`. | None in logic for these targets. No tempo automation (`decisions.md`). UI: §9 M51. | P1 | L |
| 52 | Time markers (PL "Timeline, Time Markers & Time Signatures") † | Named markers, loop and time-signature markers | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-52)` on `missing-closure`.** `model.rs` `Playlist.markers`, `Playlist::loop_from_marker` (FL "Song loop" to the next marker), `marker_after`/`marker_before`; `playlist.rs` Alt+click on the ruler adds a marker; labels in the ruler: click = jump (Seek), double-click = loop to the next marker, right-click = delete. Test: `model::tests::playlist_markers_and_loop`. | **Time-signature markers are NOT-IN-SCOPE** (fixed 4/4). UI: §9 M52. | P2 | S |
| 53 | Picker panel (PL "Picker Panel") | Clip browser panel | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-53)` on `missing-closure`.** `model.rs` `Project::unused_patterns`, `Pattern.color` and `Pattern::clip_hue` (clips use it); `playlist.rs` `PickerPanel` (Picker button / Alt+P): patterns with recolor swatch, inline rename, focus to paint, "unused" badges and "Delete unused"; lists of audio-clip sources and automation clips. Test: `model::tests::picker_unused_patterns_and_colors`. | None in logic. UI: §9 M53. | P2 | S |
| 54 | Performance mode (PL menu) † | Live clip triggering | MISSING | not found | — | P2 | L |

### 7.5 Browser

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 55 | Audition on click (BR "Preview Player") | Click a sample to preview it | IMPLEMENTED | `engine.rs:283`; `browser.rs` onclick; `metronome_and_audition_and_preview_note` | The UI click path needs §9 B1 | P0 | — |
| 56 | Tags (BR "Tags") | Tag files and filter by tag | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-56)` on `missing-closure`.** `library.rs` `TagStore` (`set_tags` / `add_tags` with comma-separated input, `tags_of`, `all_tags`, `files_with` Any/All; serde) and `TagMatch`; `settings.rs` `tags`, persisted per user; `browser.rs` Tags field for the selected file, tag chips that filter the list, any/all toggle. Test: `library::tests::browser_tags`. | None in logic. Tags are per user (settings file), not written into the audio files. UI: §9 M56. | P2 | M |
| 57 | Search (BR "Search") | Find with wildcards and AND/OR/NOT | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-57)` on `missing-closure`.** `library.rs` `search_samples` (recursive, hidden entries skipped, depth ≤ 12, limit) and `query_matches` (spaces = AND, `a|b` = OR, `-x` = NOT, `*` wildcard, case-insensitive); `browser.rs` search box (Enter runs it in the background), results list with click to audition, double-click to assign and drag to the rack. Test: `library::tests::search_samples_by_name`. | None in logic. No F2/F3 previous/next hotkeys. UI: §9 M57. | P1 | S |

### 7.6 Transport & project

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 58 | Tempo (TB "Tempo") | Song tempo 10–522 BPM | IMPLEMENTED | `time.rs` `clamp_bpm`; `time::tests::bpm_extremes_clamped`, `bpm_extremes` | Range is 20–999 (wider at the top, narrower at the bottom). No tempo automation. | P0 | — |
| 59 | Time signature (PGS "Time Settings"; TB "Pattern Panel") | Project and per-pattern time signature, plus markers | NOT-IN-SCOPE | `assumptions.md` §2, `research.md`; `time.rs:3` `BEATS_PER_BAR = 4` | 4/4 only | P2 | M |
| 60 | Metronome (TB "Toolbar Shortcut Icons" †) | Click on each beat | IMPLEMENTED | `engine.rs:402-409`; `metronome_and_audition_and_preview_note` | Not rendered into exports (deliberate, `assumptions.md` §16) | P1 | — |
| 61 | Undo / history (EDIT "Undo"; BR "History") | Multi-level undo with a history list | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-61)` on `missing-closure`.** `model.rs` `History<T>` (undo/redo, cap, `jump_back`, same-label coalescing within `HISTORY_COALESCE_MS`); `state.rs` `Studio::edit` (`#[track_caller]`) records a labelled snapshot for every edit, plus `undo`/`redo`/`undo_steps` (200 levels); `main.rs` Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y; `topbar.rs` ↶ ↷ buttons and a History list; history clears on New/Open; AI arrangements are undoable. Test: `model::tests::history_undo_redo_jump_and_coalesce`. | None in logic. Labels name the view and source line, not the action (e.g. "Piano roll · line 197"). UI: §9 M61. | P1 | M |
| 62 | Project save / load (BR "FL Studio project files") | `.flp` project files | IMPLEMENTED | `model.rs` save and load; `model::tests::json_roundtrip`, `missing_sample_project_still_renders` | App-level Save As path rebasing (`files.rs:87-100`) is untested | P0 | — |
| 63 | Zipped project with samples (BR "FL Studio project files") | `.zip` bundles the samples | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-63)` on `missing-closure`.** `library.rs` `zip_stored` / `unzip_stored` (in-house STORED ZIP with CRC-32 and UTF-8 names), `save_project_zip` (samples bundled as `samples/<file>`; unreadable ones reported) and `load_project_zip` (zip-slip guard); `files.rs` `save_zip`, and Open accepts `.zip` (extracted to `<name>_unzipped/`; Save and reopen use the extracted file); `topbar.rs` "Save .zip". Test: `zipped_project_roundtrip_and_zip_slip_guard` (self-contained after moving the originals; bit-identical sample; missing stays missing; a `../` entry is refused). `unzip -t` and Python `zipfile` accept the archive (manual dev check). | None in logic. Uncompressed archives only (`decisions.md`). UI: §9 M63. | P2 | S |

### 7.7 Export

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 64 | WAV bit depth and rate (EXP "WAV bit depth", "Output format") | 16-bit int, 24-bit int, 32-bit float | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-64)` on `gap-closure`.** `render.rs` `BitDepth::Float32` (IEEE float WAV, lossless, unclipped), `EXPORT_RATES = [44100, 48000, 88200, 96000]`, `ExportOptions.sample_rate` (other rates are refused before writing); `export.rs` 32-bit float button and Sample rate selector (persisted in settings). Tests: `export_float32_and_sample_rates` (float header and bit-exact samples; 7.5 s ±10 ms at every rate; bad rate → error and no file), `acceptance_four_bars_at_128_bpm_duration`, `export_24_bit_readable`. | None in logic. Dialog: §9 E4. | P2 | S |
| 65 | MP3 / OGG / FLAC export (EXP "Output format") | Several output formats | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed for FLAC 2026-11-27, `fix(gap-65)` on `missing-closure`.** `render.rs` `encode_flac` (in-house encoder: FIXED order 0–4, Rice-2, CONSTANT/VERBATIM, CRC-8/16, 4096-sample blocks), `ExportFormat {Wav, Flac}`, `ExportOptions.format`; `export.rs` Format selector (32-bit float disabled for FLAC; the extension follows the format). Test: `export_flac_lossless_roundtrip` (16 and 24 bit decode back exactly to the quantised render; smaller than WAV; float refused). ffmpeg `-err_detect crccheck` decodes the files without errors (manual dev check). | **MP3 / OGG moved to ROADMAP:** no encoder on the whitelist. Candidate crates and the reason are in `decisions.md`; adding them needs owner approval. UI: §9 M65. | P1 | M |
| 66 | Offline render (EXP "About Rendering") | Non-real-time render | IMPLEMENTED | `render.rs` `render_song`; `deterministic_bit_identical_render`, `golden_starter_song` | — | P0 | — |
| 67 | Split mixer tracks / stems (EXP "Split Mixer Tracks") | One WAV per track | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-67)` on `missing-closure`.** `render.rs` `stem_jobs` and `export_stems` (one file per audible channel with content, named `"{base} - {n} {channel}"`, optional `"{base} - Master"`; muted, un-soloed and empty channels skipped; any format, rate, depth or tail); `export.rs` Stems and Include master switches. Test: `export_stems_per_channel_sum_to_mix` (file names; the muted channel is skipped; stems are equally long and sum to the master within rounding; no master when off). | None in logic. Stems are per channel, since there are no mixer tracks (`decisions.md`). UI: §9 M67. | P1 | M |
| 68 | Tail options (EXP "Tail") | Leave, wrap or cut the remainder | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-68)` on `gap-closure`.** `render.rs` `TailMode {Cut, Leave, Wrap}`, `MAX_TAIL_SECS = 30`, `ExportOptions`, `render_song_with`, `render_project_with`, `export_wav_with`; `export.rs` Tail selector (Cut is the default, per `assumptions.md` §9). Test: `export_tail_cut_leave_wrap` (Cut has exact length; Leave appends an audible tail ending in silence with the song part bit-identical; Wrap keeps the length and equals song + tail sample by sample; an empty project has no tail). Existing duration tests unchanged. | None in logic. Dialog: §9 E3. | P1 | S |

### 7.8 Mixer, recording, MIDI, plugins, automation

| # | FL Studio feature | What FL Studio does (manual) | Status | Evidence | Gap: what exactly is absent | Pri | Eff |
|---|---|---|---|---|---|---|---|
| 69 | Mixer inserts, effect slots, sends (MIX "Mixer Insert Tracks", "Effects slots", "Send Tracks") | 500 inserts, 10 effect slots each, sends and sidechain | PARTIAL | **Effect slots delivered 2026-11-28 (track FX, branch `timeline-nav`).** Every playlist track (64) and the master have an ordered chain of up to 16 built-in effects with per-effect and per-chain bypass: `core::fx`, `engine.rs` track buses, `views/fx.rs`. Tests: `tests/fx.rs` (19), `fx::tests` (5), `views::fx::tests` (3), `no_alloc`. | Sends between tracks and sidechain are out of scope; the playlist tracks act as the inserts (there is no separate mixer). | P2 | L |
| 70 | Insert volume/pan/mute/solo and 3-band EQ (MIX "Level Faders"…; MTP "Panel Controls") | Per-insert controls and built-in EQ | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-28 via track FX.** Track mute/solo already existed (gap 47). Level and pan come from the Gain/Pan effect and EQ from the 3-band EQ effect in the track chain. Tests: `bank_1_effects_do_what_they_say`, `master_chain_minus_6db_halves_the_export_peak`. **Dedicated faders added 2026-11-28 (mixer phase):** a track fader in the render path (`Playlist::mix`, post chain), a mixer panel with per-channel, per-track and master strips (fader, pan, M/S, peak meter, clip latch). Tests: `tests/mixer.rs` (`track_fader_minus_6db_halves_only_that_track`, `channel_fader_minus_6db_halves_only_that_channel`, `master_fader_minus_6db_halves_the_export_peak`, `solo_and_mute_semantics`, `unity_mixer_renders_bit_identical_to_the_pre_mixer_engine`), `mixer::tests::*` (core and app). | None in logic. Feel: §Mixer MIX-M1…M10. | P2 | L |
| 71 | Plugin Delay Compensation (MTP "Plugin Delay Compensation (PDC)") | Automatic and manual latency compensation | NOT-IN-SCOPE | **Moved to ROADMAP 2026-11-27 (`docs(gap-71)`, branch `missing-closure`).** No code added. | Reason: PDC compensates plugin latency; it depends on plugin hosting (VST), which the spec excludes ('no VST/recording/MIDI'). | P2 | L |
| 72 | Audio recording (REC "Recording Audio") | Arm a mixer track and record | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK (real devices) | **Back in scope through the phase-2 spec amendment (2026-11-28, see `decisions.md`).** `record.rs` (InputSource, SineSource, CaptureSink → SampleRing → writer thread → `.part` WAV, renamed on finish), `device.rs` (cpal input: devices, mono channel or stereo pair), `engine.rs` (count-in, capture gate, monitoring, loop suspended while recording), `resample.rs` (offline, streaming), app `recording.rs` + `views/recording.rs` (arm, Rec/Ctrl+R, meter + clip, timer, xruns, input panel). Tests: `crates/core/tests/recording.rs` (11, plus a 60-min `#[ignore]`d test), `no_alloc.rs`. | Mixer-track arming (there is no mixer; takes go to a playlist track), takes/comping, punch-in/out and multi-input recording are out of scope for this phase. Input/output latency compensation is on the roadmap. | P2 | L |
| 73 | MIDI input (REC "Recording Notes") | Play and record from MIDI controllers | NOT-IN-SCOPE | **Moved to ROADMAP 2026-11-27 (`docs(gap-73)`, branch `missing-closure`).** Excluded by the gap-closure ground rules ("no VST/recording/MIDI"), which restate the original v1 spec constraint. No code added. | Reason: MIDI input is excluded by the spec; it also needs a MIDI crate outside the whitelist (`deps.md`). | P1 | M |
| 74 | VST/AU hosting (WRAP; BR "Plugin Database") | Load VST 1/2/3 and AU plugins | NOT-IN-SCOPE | **Moved to ROADMAP 2026-11-27 (`docs(gap-74)`, branch `missing-closure`). 2026-11-28: the track FX phase delivers the REAPER FX workflow with built-in DSP and keeps third-party hosting out of scope (`decisions.md`, "Built-in DSP, not VST hosting").** No code added. | Reason: VST/AU hosting is excluded by the spec ('no VST/recording/MIDI'). | P2 | L |
| 75 | Automation recording (AREC "Recording automation") | Record knob moves into automation | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK | **Closed 2026-11-27, `fix(gap-75)` on `missing-closure`.** `model.rs` `Project::record_automation` (writes into the target's clip, creating it bar-aligned on a new track or growing it; thins points within 6 ticks); `state.rs` `Studio::record_move` (armed, song mode, playing); `rack.rs` volume and pan sliders and `topbar.rs` Main slider record their moves; "● Auto" toggle. Test: `model::tests::record_automation_into_clips`. | Mouse recording only. **Controller (MIDI) recording is NOT-IN-SCOPE** (spec excludes MIDI). UI: §9 M75. | P2 | M |

## 8. Top 10 recommended next features

Ranked by user value per unit of effort for a **sampling and arrangement** DAW. Close the 5 DEBT items first: each is S effort, and together they make the existing claims provable.

1. **Sample start offset and reverse (#23, #21). Effort S.** Both are a one-line change to `Sampler::start` and `next` (`instrument.rs:71-95`) plus two channel fields. They are the most basic sample-mangling tools: trimming silence or a drum's attack, and reverse cymbals and swells. Today every sample plays from frame 0 forwards, so a sampling-first DAW can't use the first second of a loop differently from the rest.

2. **Loop points with ping-pong (#22). Effort M.** Without sustain loops, a short sample can't hold a long piano-roll note. The voice simply ends at the last frame (`instrument.rs:84`), which makes melodic sampling (pads, bass from one-shots) impractical. It fits the existing `VoiceState.pos/rate` design and the ADSR release.

3. **Playlist track mute/solo (#47). Effort S.** The data is already there: every clip stores `track`, but `compile.rs:167-179` ignores it. Filtering clips by a per-track mute/solo flag at compile time is a few lines. It is also the main way to audition arrangement sections, which is the "arrangement" half of the mission.

4. **Undo / redo (#61). Effort M.** Every edit goes through `Studio::edit` (`state.rs`) on a cheaply clonable `Project`. A bounded stack of snapshots gives multi-level undo with almost no design risk. With no undo at all, every accidental right-click in the rack, piano roll or playlist is destructive, and that blocks real use of the arrangement tools.

5. **Piano roll and playlist multi-select, copy/paste, duplicate (#35, and the same model for clips). Effort M.** Arranging is mostly duplicating and shifting material. Both editors currently hold a single selected index (`piano_roll.rs:65`, `UiState.selected_clip`). Selection sets plus Ctrl+C/V/B would remove most of the repetitive clicking.

6. **Ghost channels (#34). Effort S.** The notes of every channel are already loaded in the pattern; the piano roll just filters them out (`piano_roll.rs:73`). Drawing them greyed out lets users write bass against chords and line melodies up with drums. Low cost, high daily value.

7. **Quantize (#36). Effort S.** A pure function over `Pattern.notes` using the current snap value. Alt-placed notes and AI-generated or imported material need it to tighten timing. It is useful straight away and also prepares for MIDI input (#73).

8. **Clip resize, slice and sub-bar snap in the playlist (#49, #48). Effort M.** Clips can only be whole bars × `repeat`. Adding `length` and `offset` to `Clip`, plus a snap selector, enables fills, breaks and half-bar edits. These are core arrangement moves that the current bar grid makes impossible.

9. **Per-channel stems export (#67, without a mixer). Effort M.** The offline engine is deterministic and already supports solo. Rendering once per audible channel with only that channel un-muted gives bit-exact stems that line up. Users get a path into other DAWs for mixing, which partly compensates for the deliberately excluded mixer (#69).

10. **Sample slicing / slice map (#25). Effort L.** Chopping a break into slices and mapping them onto keys or steps is the signature workflow of sample-based production. It needs onset detection or a manual grid, slice storage on the channel, and per-slice start/end playback. It builds directly on items 1 and 2, which is why it comes last despite its high value.

## 9. NEEDS-MANUAL-CHECK checklist (human tester)

**Setup:**
- Run `cargo run --release -p beatloom` (for A1, use `--features ai`).
- On first launch the starter project loads: 124 BPM; Kick, Clap, Closed Hat, Bass and Keys channels; Pattern 1 placed ×4.
- Use headphones and confirm that the status bar at the bottom shows a device, not "playback unavailable".

**Transport (B15, B21)**
- T1. Press Space and confirm the beat plays and the position display advances `1:1:01 → …`. Press Esc: playback stops and the position resets.
- T2. Press M and confirm a click on every beat, higher-pitched on beat 1. Press M again to turn it off.
- T3. Type `5` in the BPM box and press Enter. Expect a red toast "BPM must be between 20 and 999" and the box showing 20. Type `abc`: the box reverts with an error toast.
- T4. Drag Swing to 100 % and confirm the hats (steps 3, 7, 11, 15) are audibly late.
- T5. Press 1, 2 and 3 and confirm the view switches to Channel Rack, Piano Roll and Playlist. Press F1 or ? to open help.

**Channel rack (B1, B2, #1, #5)**
- R1. Click an empty Kick step: it lights up and previews the sound. Right-click it: it clears.
- R2. Shift-click a lit step repeatedly. The velocity bar cycles 100 → 75 → 50 → 25 → 100 % and the playback level follows.
- R3. Hover a lit step and scroll the mouse wheel. The velocity changes in 5 % steps.
- R4. Click the green LED on Kick: it mutes. Click S on Clap: only Clap is audible.
- R7. Select Closed Hat. The Graph editor lane appears under the rack, with its bars lined up under the step buttons (check alignment at 16 and 32 steps). Choose Pan and drag across the bars: they draw from the centre line, and playback auto-pans left and right. Choose Rep and set step 3 to ×3: that hat plays a fast triple. Choose Shift and raise one step to 100 %: it plays almost a 16th late. Choose Fine pitch on a sampler and set +100 ct: it sounds one semitone higher. Choose Release on Pad: higher values ring longer. Toggle a step off and on again: its graph values are kept.
- R6. Type 12 in the Steps field: the grid shows 12 steps, and PAT-mode playback loops every 12 steps (three beats). Turn on step 30 at 32 steps, then press Auto: the length becomes 32 (two bars). Type 0 or 600: an error toast appears and the length is unchanged.
- R5. Set the Closed Hat pan slider fully left and confirm the hats come only from the left ear. Do the same on the right. Then drag the volume slider to its maximum: the tooltip reads "Volume 200%" and the hats are clearly louder than at 100 %.

**Channel settings (B9, B10, B11, B12, B14)**
- C1. Select Bass and set Pitch to +12. ▶ Preview sounds one octave higher.
- C2. Load a long sample (see B2) and set Attack to 1 s. The sample fades in. With Release at 2 s, a piano-roll note with a short length fades out after its end.
- C3. Put two sampler channels in Choke group 1 and step them on beats 1 and 2. The first sound cuts off instantly when the second starts.
- C4. Set Polyphony to 1 on Keys and draw overlapping notes. Only one voice sounds at a time.
- C5. On a synth channel, move Tune, Decay and Tone and confirm each audibly changes the sound (D3).
- C7. Assign a sample that ends abruptly, mid-waveform (e.g. a truncated sine), and step it on every beat. With Declick = None there is a click at the end of each hit. With Out only the click is gone and the attack still snaps. With Generic the attack is slightly softer as well.
- C6. Assign a sample recorded at a known pitch (e.g. a C3 piano note) to a sampler channel. Set Root note to C3, then play C3 in the piano roll: it sounds at its recorded pitch. Play C4: one octave higher. Drag the Pitch slider to −48 and +48: the label reads −48 st / 48 st.

**Piano roll (B3, B4, #29, #31)**
- P1. Select Bass and press 2. Click on the grid: a note appears and previews. Drag right immediately after the click: the note lengthens in 1/16 steps.
- P2. Drag an existing note body: it moves in time and pitch on the 1/16 grid. Hold Alt while dragging: the movement is free (unsnapped).
- P3. Drag a note's right edge: the note resizes.
- P4. Right-click a note: it is deleted.
- P5. Change Snap to 1/4, then to 1/32, and confirm that placement and movement follow the new grid.
- P7. Click a Pad note to select it. Drag Pan fully right: the note plays only in the right ear. Set Rel to 0 %: it stops almost at once. Set Rel to 100 %: its release rings about 4× longer than at 50 %. Save and reopen the project: the values are kept.
- P6. Confirm the keyboard runs from C0 at the bottom to B8 at the top, and that clicking a key previews that pitch.

**Playlist (B5, B6, #43–#46)**
- L1. Press 3. Click an empty cell to place the current pattern. Drag the clip to another bar or track. Right-click it to delete it.
- L2. Select a clip and press Repeat + twice. The clip shows ×3 and spans 3 bars.
- L3. Select the clip and press "Make unique". A new pattern "Pattern 1 copy" is selected, and editing it does not change the other clips.
- L4. Double-click a clip: the Piano Roll opens on that pattern.
- L5. Click ruler bar 3, then Shift-click bar 6. The "Loop 3–6" badge appears. In SONG mode (L), playback starts at bar 3 and loops back from bar 6 to bar 3.
- L7. Set Snap to Beat and click in the middle of bar 2: the clip starts on a beat (toolbar shows `2:2:01`, `2:3:01`, …). Set 1/16 and drag the clip: it moves in 16th steps. Hold Alt while dragging: it moves freely. In SONG mode, the clip plays exactly from where it is drawn.
- L6. Shift-click a clip. `research.md` says this deletes it; the code only selects it (D5). Record what happens.

**Browser (B7, B8, #17, #55)**
- B1. Type a sample folder path and press Enter. Click a `.wav` file: it plays in full. Click ■ to stop it.
- B2. Repeat B1 with an `.mp3`, an `.ogg` and a `.flac` file (D2).
- B4. Drag a `.wav` from the browser onto the Clap row: Clap becomes a sampler playing that file (name kept, toast "Assigned …"). Drag another file onto empty space below the rows: a new sampler channel named after the file appears. Drag a folder: nothing happens. Repeat on Windows and macOS if available (the native drop handler is disabled for HTML drag-and-drop).
- B3. Select a file and press "+ Channel": a new sampler channel named after the file appears. Double-click another file while a channel is selected: that channel's sample is replaced.

**Files (B18, B20)**
- F1. Ctrl+Shift+S and save to `~/bl-test/a.beatloom.json`, with a sample from inside `~/bl-test`. Open the JSON and confirm the sample path is relative.
- F2. Rename the sample file and reopen the project with Ctrl+O. The channel shows a red "missing" badge, the project opens, and a toast names the file. Rename it back and press Reload in channel settings: the badge clears.
- F3. Pick a different output device in the status bar. Sound moves to that device. Restart with that device unplugged: the status bar says it is "unavailable, using default".

**Export (B16, B17)**
- E1. Ctrl+E, choose 24-bit, and export. The progress bar fills, and the file plays in another player at the expected length (song bars × 4 beats × 60 / BPM).
- E2. Start a long export (raise the clip repeat to 200), then press "Cancel render". The dialog reports "Export cancelled" and no partial file is left behind (D4).

- E3. Add a Pad note in the last beat of a 1-bar song. Export three times with Tail = Cut, Leave and Wrap. Cut is exactly 2.00 s at 120 BPM and the pad stops abruptly. Leave is longer and the pad fades out naturally. Wrap is 2.00 s and the pad's release is audible at the very start, so looping the file is seamless.

- E4. In the export dialog, choose 32-bit float and 96.0 kHz and export. Another player or editor reports the file as 32-bit float at 96000 Hz, with the same length as the 44.1 kHz export. Reopen the dialog: the choices are remembered.

**AI (B19), with `--features ai`**
- A1. Click ✦ AI, enter an API key, and type a prompt. New channels and patterns are added after the last clip, and BPM and swing change.
- A2. Enter an invalid key. A readable error appears and the project is unchanged.

**Added by the missing-closure work**
- M21. Assign a spoken-word sample and turn on Reverse in channel settings: the step plays it backwards and the length is unchanged. Turn it off: it plays forwards again.
- M23. On a drum-loop sampler, drag Start offset to 50 %: the step starts mid-loop. With Reverse also on, it plays backwards starting from the middle.
- M22. Load a short sustained sample (an organ or string hit), set Loop = Forward with points at 20 % and 80 %, and draw a 2-bar note: it sustains for the full note and stops after the release. Switch to Ping-pong: the timbre audibly sweeps back and forth. Steps on that channel each last one step.
- M25. Load a drum break and press Auto: the slice count roughly matches the hits. Turn on Slice map and play C4, C#4, D4… (root C4): each key plays one hit. Press Chop → pattern: the pattern now holds one note per slice and plays the break back. Change BPM: the hits follow the new tempo (each slice keeps its own length).
- M13. Select Kick and press Fill each 4: steps 1, 5, 9 and 13 light up and every other step clears. Press 2: every other step is on.
- M34. In the starter project, open the piano roll on Keys: the Bass notes show as faint grey bars that can't be clicked or dragged. Turn Ghosts off and they disappear.
- M36. Draw notes off-grid with Alt held, set Snap to 1/8 and press Quantize: the notes jump to the 1/8 grid and their lengths become whole eighths. Undo-free check: draw again, choose 50 % and Q starts: the starts move half-way and the lengths are unchanged.
- M47. Put clips on tracks 1–3 and play in SONG mode. Click M on track 2: its clips dim and fall silent. Click S on track 3: only track 3 plays. Clear the solo: tracks 1 and 3 play again.
- M57. In the browser search box, type `kick -loop` and press Enter: matching kicks from all sub-folders are listed. Click one to audition it, double-click to assign it, or drag it onto the rack. Press ✕ clear to return to the folder view.
- M61. Toggle three steps, then press Ctrl+Z three times: they revert one by one. Ctrl+Shift+Z redoes them. Drag a volume slider back and forth, then undo once: it returns to the value before the drag. Open the History list and pick an older entry: the project jumps back to that point. Ctrl+N clears the history.
- M35. In the piano roll, Ctrl-drag a rectangle over three notes: they highlight and a "3 selected" badge appears. Drag one of them: all three move together. Ctrl+C, click an empty spot at bar 2, Ctrl+V: copies appear there. Ctrl+B: the selection repeats right after itself. Shift-drag a note: a copy follows the mouse and the original stays. Delete removes the selection.
- M49. Drag a clip's right edge to 1.5 bars: the pattern plays one and a half times and stops at the clip end. Drag its left edge right by one beat: the clip starts later and the remaining notes stay where they were. Ctrl+click in the middle of a 2-bar clip: it splits in two and playback is unchanged. Select a clip and press Chop beats: it becomes one-beat clips.
- M10. On Bass, turn on Mono and draw overlapping notes: only one sounds at a time. Turn on Porta with Slide time 0.3 s: each note audibly glides from the previous pitch.
- M19. On Bass, turn on Filter at 300 Hz: it sounds muffled. Raise Resonance to 0.8: a whistling peak appears. Set Env amount to 0.7 with Env decay 0.2 s: each note opens bright and closes quickly (a "pluck").
- M65. Export with Format = FLAC at 24-bit. The `.flac` file plays in another player, is noticeably smaller than the WAV, and its length matches. The 32-bit float button is greyed out while FLAC is selected.
- M67. Export with Stems on, to `~/stems/song.wav`. The folder gets `song - Master.wav` plus one file per sounding channel. Load them into another DAW at 0:00: together they sound like the master.
- M24. Load a 1-bar drum loop recorded at 100 BPM and set Fit to beats = 4. At project tempo 124 the loop lines up with the bar in both modes. In Resample it sounds faster and higher; in Stretch it keeps its pitch, with a slight grainy texture. On a melodic sample in Stretch mode, play C4 and C5 notes: they have the same length but different pitch.
- M50. Browser → playlist drag (NEEDS-MANUAL-CHECK, all three platforms): (1) Press 3, set Snap to 1/16. Press on a `.wav` in the Browser and move about 3 px, then release: it auditions and no item appears. (2) Press on it again and drag onto the playlist: after about 5 px a chip with the name and duration follows the pointer. Over Track 3 the lane tints blue and a cyan line snaps in 1/16 steps; Alt moves it freely. (3) Release at bar 5 + one beat: an item appears on Track 3 at 5:2:01 and is selected. The file is now in `<project>/assets/`. (4) Drag the same file again onto Track 4: a second item appears, and `assets/` still holds one copy. (5) Drag over the track headers, the ruler or the Browser: the chip turns red ("drop on a track lane"). Release there: nothing happens and no error is shown. (6) Start a drag and press Esc: the chip disappears, and releasing afterwards does nothing. (7) Drag onto the dashed "+ Drop here for a new track" row: a new track is added with the item on it. (8) Ctrl+Z removes the item, and Ctrl+Shift+Z brings it back. (9) Mid-drag, type in the Browser search box (or press Enter to filter): the drag keeps the original file. (10) Drag a non-audio file shown by search, if any: the chip says "not an audio file" and the drop is refused. (11) Drag a 200 MB FLAC: the chip shows its length at once. On drop the status bar shows "Copying … %", and playback and the UI keep running. (12) Drop a file onto a channel row in the rack (press 1): that channel loads it, as before. (13) From the file manager, drop a WAV on a lane: it imports the same way.
- M51. Choose "+ Automation… → Pad · Volume": a violet clip appears on a new track. Click inside it to add a point at the bottom-left and one at the top-right. In SONG mode the pad fades in across the clip and stays at the last level afterwards. Drag a point and the curve follows; right-click it to delete it; drag the top strip to move the clip.
- M4. Set global Swing to 80 % and the Closed Hat's Swing mix to 0 %: the hats play straight while the clap and bass still swing.
- M14. Set Group = Drums on Kick, Clap and Hat. In the rack, choose Show → Drums: only those three rows remain. Unsorted shows the others. With the rack focused, Page Down cycles through All, Unsorted and Drums.
- M27. Load a quiet sample and turn on Normalize: it gets noticeably louder without distorting. Turn it off: back to the original level.
- M38. Choose Scale = Minor and key A: rows outside A minor are shaded and the A rows are tinted. Choose Stamp = Min7 and click at C4: four notes (C, E♭, G, B♭) appear together and are selected.
- M40. Select two notes and press Alt+M: they turn grey and hatched and fall silent, but stay where they are. Press Alt+M again: they play again.
- M41. Pick Color 5 and draw notes: they appear in a different hue. Select some old notes and press "Paint sel.": they take that colour. "Select color" selects exactly the Color 5 notes.
- M42. In the piano roll press "Every bar": "Bar 1", "Bar 2", … labels appear in the strip above the grid, with dashed lines through the notes. Click an empty spot, then press "+ Marker": a marker appears there. Right-click a label to remove it.
- M52. Alt+click the playlist ruler at bars 5 and 9: "Marker 1" and "Marker 2" labels appear. Click Marker 2 while playing: the playhead jumps to bar 9. Double-click Marker 1: the loop region becomes bars 5–8. Right-click a label to delete it.
- M53. In the playlist press Picker (or Alt+P): a side panel lists every pattern. Unused ones show an "unused" badge, and Delete unused removes them. Click a swatch: that pattern's clips change colour. Edit a name: the clips show the new name. Audio and automation clips are listed below.
- M63. With a sampler channel in the project, press "Save .zip". Move or rename the original sample folder, then use Open on the `.zip`: the project opens with the sample playing (from `<name>_unzipped/samples/`). Edit and save: the changes go to the extracted project and the archive is unchanged.
- MB6. In the playlist, Shift-click a clip: it is removed, the same as right-click.
- M20. On Pad, turn on the LFO at 5 Hz with → Pitch 0.3 st: gentle vibrato. Set → Volume 0.8: tremolo. Set → Pan 1 at 0.5 Hz: the pad sweeps between the ears. With the filter on, → Cutoff 0.6 gives a wah-like sweep.
- M32. On Bass, draw a long C3 note, turn on Slide, and draw a short G3 note overlapping its middle: it is dashed with ↗. Playback bends the C3 up to G3 and holds there; no second note starts.
- M33. Draw C4 then C5 one after the other on a melodic channel with Porta off. Select the C5 note and press "Porta sel." (it shows ⌒): only that transition now glides up; other notes still jump.
- M16. On Keys, turn on the Arpeggiator (Up, 1/16, 2 oct) and hold a C-minor chord for a bar in the piano roll: it plays as a running 16th-note arpeggio over two octaves. Try Up & down and Repeat ×2.
- M15. Press "+ Layer". In its settings, switch on Kick and Bass as children. Steps on the layer row now play both, and the layer row itself makes no sound. Set Mode = Sequential: the steps alternate kick, bass, kick…
- M37. Select a long chord and press Strum ↑: its notes start one after another, lowest first. Press Arp ↑ on another chord: it becomes a run of single notes. Select a long note and press Ctrl+U: it splits into snap-sized pieces.
- M39. In the piano roll choose Lane = Velocity and drag across the lane: the bars follow and the notes get louder or softer. Choose Pitch, click a point at the centre at bar 1 and another at the top at bar 2: a held note bends up two semitones. Right-click a point to delete it.
- M56. Select a sample in the browser and type `Kick, 808` in the Tags field: chips "#808" and "#Kick" appear. Tag another file `808`. Click #808: both files are listed. Switch to "all" and add #Kick: only the first file remains. Restart the app: the tags are still there.
- M75. Press "● Auto" (it turns red), switch to SONG and play. Drag the Bass volume slider up and down for a few bars, then stop. A "Bass · Volume" automation clip with the drawn curve appears on a new track, and playback repeats the moves.

## 10. Gap-closure summary (2026-11-27, branch `gap-closure`)

The audit's commit (`0a117d7`) matched `HEAD` when this work started, so no row evidence was stale. Rows were worked P0 → P1 → P2, smallest effort first, with one commit per row.

### Rows closed: 13

That is all 11 PARTIAL rows in the matrix, plus the two section 3a PARTIAL promises that had no matrix row (B14 and B17).

| Row | Commit | New tests (names as printed by `cargo test`) |
|---|---|---|
| #5 volume & pan (P0) | `a3095d1` | `channel_pan_hard_left_and_right`, `channel_volume_up_to_200_percent` |
| #28 sample formats (P0) | `6a5e28d` | `decodes_mp3_ogg_flac_fixtures`, `sampler_channels_play_mp3_ogg_flac` |
| B14 synth params (debt D3) | `f1ae1b2` | `synth::tests::tune_param_shifts_pitch_on_every_preset`, `synth::tests::decay_param_changes_every_preset`, `synth::tests::tone_param_brightens_every_preset` |
| B17 export cancel (debt D4) | `721d027` | `export_cancel_mid_render_writes_nothing` |
| #11 root note (P1) | `0661fbf` | `root_note_maps_sample_native_pitch` |
| #12 pattern length (P1) | `4226a8b` | `compile::tests::odd_pattern_length_loops_exactly`, `model::tests::auto_length_fits_content` |
| #17 drag-and-drop (P1) | `d4eac69` | `model::tests::assign_sample_to_channel_or_new` |
| #48 playlist snap (P1) | `cfaa7e8` | `compile::tests::clip_sub_bar_offset_positions_events`, `model::tests::clip_start_tick_and_normalisation`, `time::tests::snap_to_grid` |
| #68 export tail (P1) | `4063eeb` | `export_tail_cut_leave_wrap` |
| #2 graph editor (P1) | `e9aef84` | `compile::tests::step_graph_params_compile_to_events`, `step_pan_fine_pitch_and_release_in_engine`, `model::tests::step_graph_params_defaults_and_sanitize`, `model::tests::graph_param_normalised_mapping` |
| #30 note properties (P1) | `cb6a135` | `compile::tests::note_properties_compile_to_events`, `note_pan_and_release_in_engine`, `model::tests::note_properties_defaults_and_sanitize` |
| #26 declicking (P2) | `0da2c49` | `instrument::tests::declick_modes_fade_sample_edges`, `sampler_channel_declick_end_to_end` |
| #64 float WAV & rates (P2) | `333abcc` | `export_float32_and_sample_rates` |

**Tests: 69 passed before, 95 passed after** (26 new). The counts are identical with and without `--features ai`: 0 failed, 0 ignored, no compiler or clippy warnings.

There is one extra commit, `5c90cb3`. It repairs `rapid_play_stop_no_leak_no_deadlock`, which was **flaky on the audit baseline**: it failed in 12 of 30 runs. The audit's "69 passed" was a lucky run. The cause was a race in the test, not in the engine (`decisions.md`). After the fix it passed 40 of 40 runs, and 15 of 15 again on the final tree.

### Real defects found while writing the failing tests

- **Pad ignored `decay`.** The README promises three parameters per preset; Pad now uses `decay` for a brightness fade (B14).
- **`Pattern::length_ticks` contradicted its own doc comment.** It rounded any note up to a whole bar (#12).
- **Pattern mode looped at whole bars,** so odd pattern lengths could not loop where they end (#12).

### Moved to ROADMAP (§6) instead of being implemented

- Step Mod X/Y (#2) and note MODX/MODY (#30). They require the instrument filter, row #19, and ground rule 1 forbids building it here.
- A persistent "Auto" pattern-length mode (#12).

### Remaining manual checks

These need a human to look or listen. Each row's logic is covered by the tests above.

- **New or extended in this work:** R5, R6, R7, C5, C6, C7, P7, L7, B2, B4, E2, E3, E4.
- **Still open from the audit:** T1–T5, R1–R4, C1–C4, P1–P6, L1–L6, B1, B3, F1–F3, E1, A1, A2.

### Known documentation drift (not fixed: README is outside this task's output scope)

These README statements are now out of date:
- "Renders offline to a 44.1 kHz WAV at 16 or 24 bit": 44.1/48/88.2/96 kHz and 32-bit float now exist.
- The Keyboard & mouse table doesn't mention:
  - drag-and-drop from the browser,
  - the graph editor,
  - playlist snap and Alt.
- The architecture diagram's "mixer: vol/pan" now also includes per-voice pan.

Debt item D5 (`research.md` "Shift-click removes a clip") is still open.

## 11. Missing-closure summary (2026-11-27, branch `missing-closure`, base `8781d3d`)

The queue was the 43 MISSING matrix rows plus debt item B6/D5.

**Closed: 39 rows plus B6.** They are now IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK, each with a named test in its row:
- **Channel rack:** #4, #10, #13–#16
- **Sampler and filter:** #19–#25, #27
- **Piano roll:** #32–#42
- **Playlist:** #47, #49–#53
- **Browser and project:** #56, #57, #61, #63
- **Export:** #65 (FLAC only), #67
- **Automation recording:** #75

**Moved to ROADMAP as NOT-IN-SCOPE (4 rows).** The spec says "no VST/recording/MIDI":
- MIDI input #73
- Plugin Delay Compensation #71
- Audio recording #72
- VST/AU hosting #74

**Sub-gaps moved to ROADMAP (2).** Each is recorded in `decisions.md`:
- **MP3/OGG export (#65):** needs an encoder crate outside the whitelist, which is the owner's decision. Candidates are listed in `decisions.md`.
- **Controller recording (#75):** it is MIDI, which the spec excludes.

**Still open: 1 row.** #54 Performance mode (P2, effort L) was not started; the session's usage limit was reached.

**Tests:** 95 passed before, 139 after (44 new). Both `cargo test --workspace` and `--features ai` pass, with no warnings.

**Commits:** 43 on `missing-closure` (`git log --oneline 8781d3d..HEAD`), one per row, plus the 4 roadmap moves.

**Process note:** `fix(gap-40)` was first committed while the suite was red, because my test runner script ignored failures. The commit was amended before anything else built on it, and the runner now exits non-zero on failure.

**Manual checks:** every closed row has a numbered click-path in §9 under "Added by the missing-closure work" (M4 … M75, MB6).

## Timeline navigation and clipboard (2026-11-28, branch `timeline-nav`)

No row of the table above covered zoom, pan or a playlist clipboard (none was PARTIAL), so this work adds capability rather than closing a row. Row 35 is extended. Evidence:

| Capability | Status | Tests |
|---|---|---|
| Cursor-anchored zoom, clamping, pinch, bursts | IMPLEMENTED | `nav::tests::anchor_law_holds_for_random_views_cursors_and_factors`, `acceptance_bar_3_5_stays_under_px_500`, `pinch_is_proportional_and_bursts_compose`, `zoom_limits_are_sticky_and_sane`, `viewport::tests::wheel_zooms_at_the_cursor_in_client_coordinates` |
| Wheel map, deltaMode, middle-drag pan, Home/End/PageUp/PageDown, Ctrl+0/1 | IMPLEMENTED / NEEDS-MANUAL-CHECK (feel) | `nav::tests::wheel_map_and_delta_modes`, `scroll_clamps_with_one_screen_margin`, `pan_follows_the_pointer_and_fit_shows_everything`, `viewport::tests::middle_drag_pans_both_axes`, `navigation_keys` |
| Adaptive grid and bar.beat ruler | IMPLEMENTED | `nav::tests::grid_adapts_bars_to_sixteenths_and_stays_under_50_lines` |
| Culling, frame budget | IMPLEMENTED (model) / NEEDS-MANUAL-CHECK (DOM) | `nav::tests::culling_keeps_only_intersecting_spans`, `viewport::tests::render_list_contains_only_visible_items`, `ten_seconds_of_rapid_zoom_and_pan_stay_far_under_100ms_per_frame` |
| Focus-routed shortcuts | IMPLEMENTED | `keys::tests::routing_table`, `text_focus_suppresses_every_daw_shortcut` |
| Typed clipboard, cut / paste / duplicate, undo | IMPLEMENTED | `clipboard::tests::*` (6) |

Manual checks (run each on Windows, macOS and Linux):
- N-M1. Press 3. Hover over bar 5 and turn the mouse wheel with Ctrl held: the bar under the pointer stays under it while the grid goes from bars to beats to 1/16. Ctrl+wheel the other way to minimum zoom: only bar lines and bar numbers remain.
- N-M2. Trackpad pinch over the playlist: the zoom follows the fingers smoothly, anchored at the pointer, with no page zoom. Pinch over the channel settings panel or the Browser: nothing zooms.
- N-M3. Plain wheel scrolls tracks up and down; Shift+wheel scrolls time; a two-finger horizontal swipe scrolls time. After a fast flick (momentum), the view coasts and stops at the content edges.
- N-M4. Middle-drag on the lanes, on a track header and on the ruler: the view pans in both directions. Press Space during and after: playback starts and stops.
- N-M5. Ctrl+= and Ctrl+− zoom around the centre; Ctrl+0 restores the default; Ctrl+1 fits the whole song; Home jumps to bar 1; End shows the last bar at the right edge; PageDown repeatedly stops at the end.
- N-M6. Start playback and zoom or pan: the view does not jump, and the playhead keeps moving across it.
- N-M7. Select items on tracks 1 and 3 (click, then Shift+click). Ctrl+C, click the ruler at bar 8, Ctrl+V: copies appear on tracks 1 and 3 at bar 8 with the same spacing. Ctrl+Z once removes both.
- N-M8. Ctrl+X on an item, change something else, Ctrl+V elsewhere: the item appears; Ctrl+Z twice undoes the paste, then the edit (and a third Ctrl+Z restores the cut item).
- N-M9. Select a 2-bar group of clips and items, then press Ctrl+D: the copies start exactly at the group's end on the same tracks.
- N-M10. Click in the Browser search box, type text, select it, Ctrl+C, then Ctrl+V into a sample tag field: the text pastes. Nothing was copied in the playlist (a later Ctrl+V on the canvas pastes the previous clipboard or does nothing).
- N-M11. With an empty clipboard, Ctrl+V on the playlist: nothing happens and no message appears. Ctrl+A selects every clip and item; Escape clears the selection; Escape again stops playback.
- N-M12. Press 2: Ctrl+wheel and pinch zoom the piano roll at the pointer; the wheel scrolls pitches; Shift+wheel scrolls time; Ctrl-drag selects notes in a time-by-pitch box; Shift+click toggles a note; Shift+drag copies; Ctrl+C, a click elsewhere, Ctrl+V pastes there.
- N-M13. On a HiDPI display (125 %, 200 %), repeat N-M1: the anchor holds to the pixel.

## Track FX (2026-11-28)

Rows 69 (effect slots, partial) and 70 (EQ / level / pan) are closed above. Manual checks (each platform):
- FX-M1. Press 3 and load a drum loop onto Track 1. Click **FX**: the chain editor opens and the button is grey. Add **Delay**: the button turns cyan and echoes appear on playback.
- FX-M2. While playing, click **⏻** on the track header ten times in a row: the effect switches cleanly each time, with no clicks or pops (5 ms crossfade). In the editor, flip the Delay's own switch during playback: also click-free.
- FX-M3. Drag the Delay **Feedback** slider back and forth for a few seconds: no zipper noise; the existing echoes keep ringing (state is kept). Ctrl+Z once returns to the value before the drag.
- FX-M4. Set Delay **Sync** to *Note* and **Note** to *3/16 (1/8D)*: the echoes lock to the beat; change the BPM and they follow.
- FX-M5. Add **Compressor** and lower **Threshold** to −30 dB: the yellow GR meter moves with the loud hits.
- FX-M6. Add **Reverb**, set **Decay** to 6 s and stop playback: the tail rings out. Change **Size** while it rings: no dropout.
- FX-M7. Reorder effects with ↑ / ↓ during playback: the sound changes order without a gap. Remove one with ✕; Ctrl+Z restores it.
- FX-M8. Open **Master FX**, add Gain/Pan at −6 dB: the whole mix is quieter, including pattern mode. Export: the file is quieter too.
- FX-M9. Mute Track 1: its chain stops (no reverb tail continues from it). Solo another track: only that track and its chain play.
- FX-M10. Save, reopen: chains, order, bypass states and parameter values are all as left.
- FX-M11. Edit the saved JSON to rename one effect_id to "vst3.Unknown" and open it: the slot shows **missing**, the rest of the chain plays, and saving keeps the unknown entry.
- FX-M12. Check the header layout at 125 % / 200 % display scaling: Track name, M, S, FX and ⏻ fit without overlap.

## Edit cursor and split at cursor (2026-11-28)

No row tracked the edit cursor or "split at cursor" separately (row 49 covers clip slicing and is extended above). Both promises are now delivered:

| Capability | Status | Tests |
|---|---|---|
| Edit cursor: snapped placement, keyboard steps, clamping, typed positions | IMPLEMENTED | `cursor::tests::ruler_click_snaps_or_lands_exactly`, `keyboard_steps_snap_bar_and_clamp`, `typed_positions`; `keys::tests::routing_table` (←/→ rows) |
| Play from the cursor, Stop returns, seek while playing | IMPLEMENTED (engine) / NEEDS-MANUAL-CHECK (feel) | `engine::play_from_edit_cursor_and_stop_returns_there` |
| S: targets, item maths, fades, guards, one undo step, 1,000 items | IMPLEMENTED | `split::four_second_item_at_bar_2_split_at_bar_2_5`, `no_selection_splits_everything_crossing_and_one_undo_restores`, `a_selection_limits_the_split`, `cursor_on_an_edge_or_within_a_millisecond_is_a_no_op`, `fades_follow_the_cut_and_are_clamped_to_the_parts`, `missing_asset_items_split_like_any_other`, `a_thousand_items_split_fast_and_undo_restores_all`, `split_then_move_then_undo_restores_everything` |
| Looped items and pattern clips render identically after a split | IMPLEMENTED | `split::looped_items_split_bit_identically`, `pattern_clips_split_anywhere_and_render_identically` |
| Cursor not saved; old projects load unchanged | IMPLEMENTED | `split::projects_saved_before_this_phase_load_unchanged` |

Manual checks (each platform):
- EC-M1. Press 3. Click the ruler at bar 5: the white edit cursor (with a ▼ handle) jumps there, snapped to the grid. Set Snap to None and click between grid lines: it lands exactly where clicked.
- EC-M2. Drag along the ruler: the cursor follows the mouse smoothly; release outside the window: it stays at the last position.
- EC-M3. Press Space: playback starts at the edit cursor, and the accent playhead moves away from the white line. Press Space again: the playhead returns to the edit cursor.
- EC-M4. While playing, click the ruler at bar 3: playback jumps to bar 3 and the edit cursor moves there too.
- EC-M5. ← / → step the cursor by the snap; Ctrl+← / Ctrl+→ by a bar; Home goes to bar 1 and End to the song end; the view scrolls to keep the cursor visible.
- EC-M6. Click the position readout, type 5.3 and press Enter: the cursor goes to bar 5 beat 3. Type abc and press Enter, or press Esc: nothing changes.
- EC-M7. Put audio items on three tracks across the cursor, select none, press S: all three split at the cursor; Ctrl+Z once restores them all. Select one and press S on a fresh set: only that one splits.
- EC-M8. Press S during playback: the split lands at the white edit cursor, not at the moving playhead.
- EC-M9. Split a pattern clip in the middle of a bar and play: the music is unchanged across the cut. Move the right half: it starts mid-pattern.
- EC-M10. At 125 % / 200 % display scaling, click the ruler: the cursor lands under the mouse pointer.

## Distribution (2026-11-28)

No gap row covered packaging or a website. Delivered and evidenced:

| Capability | Status | Evidence |
|---|---|---|
| Static site on the app's tokens (header, hero, features, open source, downloads, screenshots, build from source) | IMPLEMENTED / NEEDS-MANUAL-CHECK (visual) | `site_audit::*` (contrast, tokens only, no external code, anchors, weight, claims vs code); `test_release.SiteLinks` |
| Downloads baked from the manifest; works without JS; rows = SHA256SUMS | IMPLEMENTED | `test_release.ManifestAndSite.test_site_rows_match_sha256sums_and_work_without_js`, `test_missing_manifest_falls_back_to_the_baked_version` |
| deb / rpm / universal dmg / Windows installers | IMPLEMENTED (deb built and checked locally) / CI-ONLY (rpm, dmg, exe) / NEEDS-MANUAL-CHECK (install on real machines, REL-M1…M4) | `scripts/release/package-*.sh`, `installer.nsi` |
| Tag-triggered release, gated publish, immutable versions, atomic latest.json, HTTP verification | IMPLEMENTED (logic tested) / CI-ONLY (end to end) | `test_release.Versions`, `Verify.*`, `release.yml` (`publish` needs every artifact job) |

## Mixer (2026-11-28)

Row 70 now has dedicated faders, and row 69 stays PARTIAL: there is still no insert routing or sends, which this phase keeps out of scope. Evidence by acceptance criterion:

| Criterion | Status | Test |
|---|---|---|
| Unity faders render bit-identical to the pre-mixer engine; old files load at unity | IMPLEMENTED | `unity_mixer_renders_bit_identical_to_the_pre_mixer_engine`, `old_project_file_loads_at_unity_and_renders_identically`, `track_faders_save_and_load_and_old_files_default_to_unity` |
| Channel / track / master at −6 dB halve exactly their contribution | IMPLEMENTED | `channel_fader_minus_6db_halves_only_that_channel`, `track_fader_minus_6db_halves_only_that_track`, `master_fader_minus_6db_halves_the_export_peak` |
| p = 0 is silence and the meter reads −∞ | IMPLEMENTED | `fader_at_zero_is_silence_and_reads_minus_inf` |
| Solo, unsolo, all soloed, mute wins, channel × track solo | IMPLEMENTED | `solo_and_mute_semantics` |
| −6 dBFS sine reads −6 dB; clip latch and reset | IMPLEMENTED | `minus_6dbfs_sine_reads_minus_6_on_track_and_master_meters`, `minus_6dbfs_sine_reads_minus_6_on_a_channel_meter`, `clip_latches_until_reset`, `mixer::tests::meter_board_polls_engine_atomics` |
| 5 ms ramp, no step discontinuity | IMPLEMENTED | `fader_moves_ramp_over_5ms_without_steps`, `channel_fader_ramps_too` |
| Rack knob ↔ mixer fader, one state | IMPLEMENTED | `mixer::tests::rack_knob_and_mixer_fader_are_one_state` |
| One undo step per drag, redo; rapid solo toggles | IMPLEMENTED | `a_fader_drag_is_one_undo_step`, `rapid_solo_toggles_are_separate_steps` |
| Double-click 0 dB, wheel, keys, clamping, typed entry | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK (UI) | `nudges_wheel_keys_and_pages`, `strips_edit_the_existing_fields`, `readout_and_typed_entry`, `drags_are_relative_clamped_and_shift_is_fine` |
| 100+ strips: no frame over 100 ms; audio path fixed-index atomics only | IMPLEMENTED (poll cost, audio budget) / NEEDS-MANUAL-CHECK (real frames) | `meter_board_polls_engine_atomics` (165 strips), `a_hundred_channels_and_all_tracks_meter_in_realtime`, `no_alloc` (audio path), review of `Engine::publish_mixer_meters` |
| Deleted soloed channel: solo none, no glitch | IMPLEMENTED | `deleting_a_soloed_channel_falls_back_to_no_solo_and_keeps_playing` |
| Live fader moves cannot affect an offline export | IMPLEMENTED | `fader_moves_during_offline_export_do_not_affect_it` |
| Frozen pan law; missing-asset channel meters flat | IMPLEMENTED | `pan_law_is_frozen`, `meters_never_alter_samples_and_missing_assets_meter_flat` |

Manual checks for fader feel, meter ballistics and layout:
- MIX-M1. Press F9: the mixer opens under the editors, with Channels, Tracks and the Master on the right. F9 again closes it. The top-bar **Mixer** button does the same and lights while open.
- MIX-M2. Play the starter song and drag the Kick fader slowly from top to bottom: the level falls evenly in dB (no sudden drop until the last few pixels), the readout tracks it, and there is no zipper noise. Release, then Ctrl+Z: the fader returns in one step. Ctrl+Shift+Z restores the drag.
- MIX-M3. Shift+drag a fader: it moves about 10× slower. Wheel over it: ±0.5 dB per notch. Tab to it and press ↑ ↓ PageUp PageDown: ±0.5 / ±6 dB, and the playlist does not page. Double-click: 0.0.
- MIX-M4. Click a readout, type `-12`, Enter: the fader jumps to −12.0. Type `abc`, Enter: nothing changes. Type `-3`, Esc: nothing changes. While typing, Space does not start playback.
- MIX-M5. With the Channel Rack visible behind the mixer (press 1), move a rack volume slider: the mixer fader and readout move at the same time. Move the mixer fader: the rack slider follows. Do the same for pan, M (the LED) and S.
- MIX-M6. Meter ballistics: on the kick strip, the meter jumps on each hit and falls smoothly (about 20 dB per second), and the thin peak tick holds about 1.5 s before falling. The colours are green at low levels, amber from −18 and red above −6.
- MIX-M7. Push the master fader to the top on a loud song: the master clip dot turns red and stays red after you lower the fader. Click it: it clears. Make two strips clip and press **Reset clips**: both clear.
- MIX-M8. Solo the Clap, then solo Track 2 where only Track 1 has clips: silence (solo multiplies). Mute the soloed Clap: silence (mute wins). Click S twice quickly: two undo steps.
- MIX-M9. Add 100 channels (or open a large project) and play with the mixer open: playback does not stutter, scrolling the strip area stays smooth, and the master stays pinned on the right. Check at 125 % and 200 % display scaling: strips stay 72 px, the readouts and M/S fit.
- MIX-M10. Open a different project while the mixer is open: the strips switch to the new project. Rename a channel in Channel settings: its strip name updates. Delete a soloed channel while playing: the other channels come back without a click.

## Poly synth (2026-11-28)

No row tracked a programmable synthesizer; the procedural bank (B13, B14) is unchanged. Evidence by acceptance criterion (tests in `crates/core/tests/polysynth.rs` unless noted):

| Criterion | Status | Test |
|---|---|---|
| A4 sine dominates; semitone neighbours ≥ 40 dB down | IMPLEMENTED | `sine_a4_dominates_and_neighbour_semitones_are_40db_down` |
| Saw harmonics 1–10 at −6 dB/oct ± 1.5 dB | IMPLEMENTED | `saw_harmonics_fall_6db_per_octave` |
| C7 saw aliases < −40 dBFS (polyBLEP) | IMPLEMENTED (worst −47.6 dBFS) | `saw_at_c7_aliases_stay_below_minus_40dbfs`, `polysynth::dsp::tests::four_point_residual_is_a_smooth_step` |
| Square: odd harmonics only, −6 dB/oct | IMPLEMENTED | `square_has_odd_harmonics_only_falling_6db_per_octave` |
| Attack 100 ms on time; release ≤ −60 dBFS after 250 ms | IMPLEMENTED | `attack_reaches_full_level_on_time_and_release_reaches_minus_60db`, `polysynth::dsp::tests::envelope_is_exactly_as_documented` |
| Note-off during attack: release from the current value, no click | IMPLEMENTED | `note_off_during_attack_releases_from_the_current_value_without_a_click` |
| LP 500 Hz on a 440 Hz saw: 12 dB/oct | IMPLEMENTED (first partial above 1 kHz, see `decisions.md`) | `lp_500hz_on_a_440hz_saw_is_12db_per_octave` |
| Maximum resonance bounded, no NaN, no self-oscillation | IMPLEMENTED | `maximum_resonance_stays_bounded_and_never_self_oscillates` |
| Velocity 1.0 vs 0.25 = 4:1 ± 0.5 dB | IMPLEMENTED | `velocity_quarter_is_12db_down_at_full_sensitivity` |
| 8-note chord = 8 voices; 9th steals the oldest, ramped | IMPLEMENTED | `eight_note_chord_sounds_eight_voices_and_a_ninth_steals_the_oldest_smoothly` |
| Mono glide 200 ms between a fifth | IMPLEMENTED | `mono_glide_200ms_ramps_between_two_notes_a_fifth_apart` |
| Same project → bit-identical WAVs | IMPLEMENTED | `the_same_poly_synth_project_renders_bit_identical_wavs` |
| Pre-phase legacy project → bit-identical | IMPLEMENTED | `legacy_synth_projects_render_bit_identical_to_the_pre_phase_engine`, `mixer::unity_mixer_renders_bit_identical_to_the_pre_mixer_engine` |
| Preset saved and reloaded = identical patch | IMPLEMENTED | `a_saved_user_preset_reloads_exactly_with_unicode_names` |
| 16 voices × 3 osc + filter, 60 s < 4× realtime | IMPLEMENTED | `sixteen_voices_three_oscillators_and_filter_render_60s_under_4x_realtime` |
| 100 parameter changes / s ramp ~5 ms | IMPLEMENTED | `rapid_parameter_changes_ramp_without_steps` |
| Deleted user preset → missing, INIT, project opens | IMPLEMENTED | `missing_presets_and_unknown_waves_load_as_missing_and_play_init` |
| Two channels on one preset stay independent | IMPLEMENTED | `two_channels_on_one_preset_never_share_state` |
| Key track, filter env (±), LFO depth, legato, flood of notes, edge settings | IMPLEMENTED | `key_track_and_filter_envelope_move_the_cutoff`, `lfo_pitch_vibrato_moves_the_frequency_by_its_depth`, `legato_keeps_the_envelope_running_and_retrigger_restarts_from_zero`, `polyphony_limits_hold_under_a_flood_of_notes`, `edge_settings_are_bounded_and_silent_where_they_should_be` |
| Editor rendered from the registry; one undo step per drag | IMPLEMENTED (logic) / NEEDS-MANUAL-CHECK (feel) | `views::synth::tests::*`, `polysynth::tests::registry_covers_every_section_with_unique_keys` |

Manual checks for sound character and editor feel:
- SYN-M1. In the Channel Rack, choose **+ Synth… → Poly synth (programmable)**: the editor opens on Init. Click the audition keys: a clean sine, no click at the start or end.
- SYN-M2. Set Osc 1 to Saw and play C7 (the top audition key, then higher in the piano roll): bright but without inharmonic whistling or "birdies" when you play a slow scale up to the top.
- SYN-M3. Lower Cutoff to about 400 Hz and raise Resonance to the maximum: a strong peak that whistles but never runs away or screams after the note ends. Sweep the cutoff while holding a note: smooth, no zipper noise.
- SYN-M4. Filter env: Env amount +4 octaves, decay 300 ms, sustain 0: each note has a "pew" opening. Set the amount to −4: the note opens slowly instead.
- SYN-M5. Amp env: attack 1 s, release 2 s: notes swell in and ring out. Release a note half-way through its attack: it fades from where it was, without a click.
- SYN-M6. Voices 8, then play a 9-note chord in the piano roll: the oldest note drops out without a click. Mono + Glide 200 ms: two overlapping notes slide. Legato on: the second note does not re-attack.
- SYN-M7. LFO on Pitch at 5 Hz, depth 0.2: gentle vibrato. Target Cutoff: wah. Target Amp: tremolo. Rate 20 Hz at full depth: a buzzy growl, never silence or noise bursts.
- SYN-M8. Load each factory preset and play a phrase: Deep Bass and Sub Bass are mono basses; Pluck is short; Saw Lead glides; Detuned Pad swells; Soft Keys follow velocity; Brass Stab has a short filter bite.
- SYN-M9. Change a factory preset: "(modified)" appears and **Save** stays disabled. **Save As…** "Мой бас": it appears under User in the list. Change it again and press **Save**. Restart Beatloom: the user preset is still there.
- SYN-M10. Save the project, delete the user preset file from `<config>/beatloom/presets`, reopen: the channel still plays its saved sound (inline patch). Edit the JSON to remove the channel's `patch` and keep only `"preset": "user:…"`: it opens with a "preset not found" warning, a **missing** badge, and plays Init.


## Guitar: plucked strings (2026-11-29)

No row tracked string or guitar sounds. Evidence by acceptance criterion (tests in `crates/core/tests/guitar.rs` unless noted):

| Criterion | Status | Test |
|---|---|---|
| Electric Guitar A4 and E5, Bass Guitar E1 tuned ±10 cents | IMPLEMENTED (measured 0.00 ct) | `electric_guitar_a4_and_e5_and_bass_e1_are_in_tune_within_10_cents`, `strings_stay_in_tune_across_the_range_and_at_48khz` (≤ 0.25 ct, A1…E8, 44.1/48 kHz) |
| Decay 3 s → −60 dB at about 3 s (±20 %) | IMPLEMENTED (3.05 s, fundamental-based definition) | `decay_3s_reaches_minus_60db_at_3s` |
| Same project twice → bit-identical WAVs | IMPLEMENTED | `the_same_guitar_project_renders_bit_identical_wavs` (golden `guitar_bit_identity.json`), `same_seed_renders_identically_and_other_seeds_differ`, `polysynth::string::tests::same_seed_same_string_other_seed_other_burst` |
| The same note at two times → different bursts, still reproducible | IMPLEMENTED | `the_same_note_at_two_times_gets_different_bursts_and_still_renders_reproducibly` |
| Brightness 2.5 vs 6 kHz → partials ≥ 4× f0 at least 6 dB quieter | IMPLEMENTED | `darker_brightness_makes_partials_from_the_4th_up_at_least_6db_quieter` |
| Palm mute 250 ms → −60 dB within about 250 ms | IMPLEMENTED | `palm_mute_250ms_reaches_minus_60db_within_250ms` |
| Pre-phase project golden bit-identical | IMPLEMENTED (goldens not re-blessed) | `polysynth.rs`: `legacy_synth_projects_render_bit_identical_to_the_pre_phase_engine`, `the_same_poly_synth_project_renders_bit_identical_wavs`; `mixer.rs` goldens; `projects_from_before_this_phase_render_as_recorded` |
| 16 pluck voices, 60 s, under 4× realtime | IMPLEMENTED (6.7 s, debug build) | `sixteen_pluck_voices_render_60s_under_4x_realtime` |
| E1 held 10 s: no DC drift, no NaN | IMPLEMENTED | `bass_e1_held_10s_has_no_dc_drift_and_no_nan` |
| Note-off during the ring: VCA release, no click | IMPLEMENTED | `note_off_during_the_ring_hands_over_to_the_release_without_a_click` |
| Steal a ringing string: ramped out, no click | IMPLEMENTED | `stealing_a_ringing_string_ramps_it_out_without_a_click` |
| Pluck patch save/load exact; old app falls back | IMPLEMENTED | `a_pluck_patch_round_trips_exactly_and_old_patches_save_unchanged`, `polysynth.rs` `missing_presets_and_unknown_waves_load_as_missing_and_play_init` |
| String params shown only for pluck slots | IMPLEMENTED | `string_controls_show_only_for_pluck_slots`, app `views::synth::tests::choosing_pluck_reveals_the_string_controls_for_that_slot_only` |
| Edge cases: retrigger, glide a fifth, poly 1, layered strings, pluck + sub, 48 kHz, C0/B8, velocity 0.25, LFO→cutoff, release 0, 100 note-ons | IMPLEMENTED | `retrigger_mid_ring_restarts_the_string_with_a_new_burst`, `glide_across_a_fifth_bends_the_string_and_stays_stable`, `stealing_a_ringing_string_…` (poly 1), `layered_strings_pluck_plus_sub_and_velocity`, `strings_stay_in_tune_…`, `edge_settings_lfo_release_zero_extremes_and_a_flood`, `polysynth::string::tests::extremes_are_clamped_or_muted_never_unstable` |

NEEDS-MANUAL-CHECK (string feel; numbered steps):
- GTR-M1. Add a poly synth and pick **Factory · Electric Guitar**. Play single notes from E2 to E5 in the piano roll. Each should sound plucked, with a bright attack that mellows as it rings, not like a decaying synth tone. Repeated eighth notes on one pitch should each sound slightly different (no machine gun).
- GTR-M2. Play an open-position chord (E2 B2 E3 G#3 B3 E4) with notes 20 ms apart: a strum with no beating or out-of-tune notes against a tuner or a reference sine.
- GTR-M3. Put the channel's clips on a track. Add the README's crunch chain (EQ → Distortion 0.6 → EQ high 5 kHz −12 dB → Delay). It should sound like an amp, and fizz should only appear when the cabinet EQ is removed.
- GTR-M4. Pick **Electric Guitar (Palm)** and play a chugging 16th-note riff on E2: tight, muted, percussive.
- GTR-M5. Pick **Bass Guitar** and play a bass line from E1 to E3: round, with a clear pitch at E1 on headphones or monitors. Hold a note for 8 s: the string rings out and the sub sine keeps holding (documented). Then pick **Bass Guitar (Mute)**: short, thumpy notes.
- GTR-M6. In the editor, set Osc 1 to Pluck. Decay, Brightness, Pick hardness and Pick position should appear only on that slot. Sweep each while auditioning: decay changes the length, brightness the darkness of the tail, hardness the attack, position the tone colour (0.5 is hollow).
- GTR-M7. Mono + Legato + Glide 200 ms on Electric Guitar: overlapping notes bend the string like a slide, with no zipper noise or pitch jumps.
- GTR-M8. Open the project in a build from before this phase (for example the `local.2` test build): pluck channels show **missing** and play Init, and other channels are unaffected.

## Kick drums (2026-11-29)

No row tracked a tunable bass drum (the legacy bank's Kick has only TUNE/DECAY/TONE). Evidence by acceptance criterion (tests in `crates/core/tests/kick.rs` unless noted):

| Criterion | Status | Test |
|---|---|---|
| Kick 808 at F1, and C2 / A1, ±10 cents (Goertzel, post-sweep) | IMPLEMENTED (0.00 ct; Punch +0.25 ct). TUNE is played at the root note C4, see decisions | `kick_808_plays_f1_and_punch_c2_and_909_a1_within_10_cents`, `kick_tunes_to_f1_c2_and_a1_within_10_cents_at_44k1_and_48k` |
| Key track off → every hit at TUNE | IMPLEMENTED (bit-identical hits) | `key_track_on_offsets_tune_by_the_played_note_and_off_always_plays_tune` |
| PITCH TIME 60 ms: first 10 ms ≥ 2× f0, at 80 ms ±10 cents | IMPLEMENTED (3.82×, +0.22 ct) | `pitch_time_60ms_starts_high_and_lands_on_tune_by_80ms`, `the_sweep_follows_the_exponential_curve_and_the_chirp_bug_would_not` |
| No inter-sample step beyond the sine's slope (chirp bug fails) | IMPLEMENTED (with negative controls) | `no_sample_step_exceeds_the_sines_own_slope` |
| DRIVE 0: 2f, 3f ≥ 40 dB down; DRIVE 100 %: 2f, 3f ≥ −20 dB | IMPLEMENTED (−107/−125 dB; −16/−9.7 dB) | `drive_0_is_a_pure_sine_and_drive_100_adds_2f_and_3f` |
| CLICK 0: only the sweep; CLICK 100 %: first 3 ms ≥ 12 dB over steady state | IMPLEMENTED (+93 dB; +41 dB over the bare sweep) | `click_0_is_only_the_sweep_and_click_100_is_a_short_broadband_burst` |
| Decay 1.5 s → ≤ −60 dBFS at about 1.5 s (±20 %) | IMPLEMENTED (1.52 s) | `decay_1500ms_falls_below_minus_60_dbfs_at_1500ms`, `factory_kicks_match_their_recipes` |
| Same project twice → bit-identical WAVs; same note at two times → different clicks | IMPLEMENTED | `the_same_kick_project_renders_bit_identical_wavs_and_hits_differ` (golden `kick_bit_identity.json`), `the_click_is_seeded_repeat_hits_differ_and_one_seed_renders_identically`, `a_project_with_the_factory_kicks_renders_bit_identically` |
| SELF-CHOKE on: first voice ramps out within one block | IMPLEMENTED (64 samples; bit-identical to the lone hit after) | `self_choke_on_ramps_the_ringing_voice_out_within_one_block` |
| Pre-phase project golden bit-identical | IMPLEMENTED (no golden re-blessed) | `polysynth.rs` legacy + poly-synth goldens, `guitar.rs` and `mixer.rs` goldens, `projects_from_before_this_phase_never_select_kick` |
| 16 kick voices, 60 s, under 4× realtime | IMPLEMENTED (9.4 s, debug build; limit 15 s) | `sixteen_kick_voices_render_60s_under_4x_realtime` |
| 4 s decay at E1: mean < 1e-4, no NaN | IMPLEMENTED (≤ 7.8e-5 at drive 0/25/100 %) | `a_4s_decay_at_e1_has_no_dc_drift_and_no_nan` |
| Kick slot save/load exact; old app falls back | IMPLEMENTED | `a_kick_slot_round_trips_exactly_and_old_patches_save_unchanged`, `polysynth.rs` `missing_presets_and_unknown_waves_load_as_missing_and_play_init` |
| Kick params only on kick slots | IMPLEMENTED | `kick_controls_show_only_for_kick_slots`, app `views::synth::tests::choosing_kick_reveals_the_drum_controls_for_that_slot_and_the_drum_switches` |
| Glide disabled for kick voices | IMPLEMENTED | `kick_patches_never_glide` |
| HOLD (stretch): note length sustains, note-off releases; held 8 s | IMPLEMENTED | `one_shot_ignores_note_length_and_hold_sustains_until_note_off`, `the_808_bass_holds_a_bassline_note_and_releases_on_note_off` |
| Edge cases: retrigger mid-sweep, PITCH TIME 1 ms, decay 20 ms, C0/B8, velocity 0.25, 48 kHz, two kick slots + fine, kick + sub, LFO→amp, release 0, 100 note-ons, note-off during sweep | IMPLEMENTED | `edge_settings_retrigger_extremes_layers_lfo_release_zero_velocity`, `rolls_of_100_note_ons_survive_the_pool`, `one_shot_ignores_note_length_…` (note-off during sweep), `kick_tunes_…_48k` |

NEEDS-MANUAL-CHECK (kick feel; numbered steps):
- KICK-M1. Add a poly synth, pick **Factory · Kick 808**, and fill steps 1, 5, 9, 13 at 120 BPM. On monitors or headphones: a deep boom with a clear pitch and a short knock at the start, ringing for about a beat and a half. Each hit's tail is cut cleanly by the next (self-choke), with no click.
- KICK-M2. Play the same pattern on laptop speakers. With Drive at 25 % the kick is audible; set Drive to 0 %: it nearly disappears; 60 %: clearly audible, more aggressive. This is the README's "why Drive exists".
- KICK-M3. Pick **Kick Punch** and **Kick 909** in turn: Punch is short and tight (no long boom); 909 is brighter, with an audible click and grit. Click 0 % on either: the attack is smooth; 100 %: a sharp tick.
- KICK-M4. In the editor set Osc 1 to Kick: Tune, Key track, Pitch start, Pitch time, Click and Drive appear on that slot only, and the Voice section shows Self-choke and Hold. Sweep Pitch time from 1 to 150 ms while the pattern plays: from a dull thump to a laser "pew"; no zipper noise when moving Drive during a hit.
- KICK-M5. Put a bass line in F minor next to Kick 808 (Tune F1): kick and bass sound locked. Change Tune to F#1: the low end beats and muddies. Back to F1.
- KICK-M6. Pick **808 Bass**, write a bass line with long and short notes in the piano roll: long notes hold the tone, short notes are short, each note starts with the little pitch drop. No glide between notes even with Mono + Glide set.
- KICK-M7. Self-choke off on Kick 808, steps on every 8th: tails overlap into a rumble. Back on: clean.
- KICK-M8. Open a project with a kick channel in a build from before this phase (for example `local.2`): the channel shows **missing** and plays Init; other channels are unaffected.


## Guitar string model and fretboard (2026-12-04)

No row tracked an additive string channel or a fretboard. Both are closed here. Evidence by acceptance criterion
(tests in `crates/core/tests/string_model.rs` unless noted):

| Criterion | Status | Test |
|---|---|---|
| Oracle E2…E4 open, fret 12 and 24, decay 3.0, matched seed: first 2 s within 1e-6 (f64) | IMPLEMENTED (max 2.1e-13; literal port bit-identical) | `ported_engine_matches_the_console_oracle_within_1e6`, `the_literal_closed_form_port_is_bit_identical_and_streaming_stays_within_1e12_for_60_s`, `other_decays_and_the_console_note_table_frequencies_match_too`, `oracle_extract_is_verbatim` |
| Same project twice → bit-identical WAVs; same note at two times → different noise | IMPLEMENTED | `the_same_guitar_project_renders_bit_identical_wavs` (golden `string_model_bit_identity.json`), `the_same_note_at_two_times_gets_different_noise_bursts_in_the_engine`, `the_same_note_at_two_times_gets_different_noise_and_the_same_body` |
| Note-off 500 ms, release 250 ms → ≤ −60 dBFS at 750 ms, no click | IMPLEMENTED (0 at 750 ms; Δ within the ramp bound) | `note_off_releases_from_the_current_level_without_a_click` |
| Fretboard E2 fret 5 → A2 110 Hz ±10 ct; open E2 82.41; Drop D string 6 → D2 73.42; Bass 4 lowest → E1 41.2 | IMPLEMENTED (+0.50, +0.18, +0.16, +0.39 ct) | `fretboard_positions_render_the_right_pitch_within_10_cents` (also E6 fret 24) |
| Fret x strictly monotonic, fret 12 at half scale | IMPLEMENTED | `fretboard::tests::fret_positions_follow_the_twelfth_root_law`, app `views::fretboard::tests::neck_pixels_follow_the_fret_law` |
| Drag across six rows → 6 note-ons, pool survives; 100 rapid clicks → no deadlock, no leak | IMPLEMENTED | `a_strum_across_six_rows_starts_six_voices_staggered_and_the_pool_survives`, `fretboard::tests::a_drag_across_six_rows_sounds_each_once_with_a_speed_driven_stagger`, `a_hundred_rapid_clicks_never_deadlock_or_leak`, `a_hundred_rapid_note_ons_never_leak_voices` |
| Insert ON + click → one note at the cursor, snapped; one undo removes it | IMPLEMENTED | `fretboard::tests::insert_snaps_to_the_grid_and_is_one_step_long`, app `views::fretboard::tests::insert_adds_one_note_at_the_cursor_and_one_undo_removes_it` |
| Pre-phase project golden bit-identical | IMPLEMENTED (no golden re-blessed) | every existing golden (`polysynth.rs`, `guitar.rs`, `kick.rs`, `mixer.rs`, `render.rs`), `legacy_channel_kinds_serialize_exactly_as_before` |
| 16 voices, 60 s, under 4× realtime | IMPLEMENTED (4.4 s debug-opt test profile = 13.7×; the unoptimized closed form was 3.5×) | `sixteen_voices_for_sixty_seconds_render_faster_than_4x_realtime` |
| Old app opens a project with string-model channels: missing, still loads | IMPLEMENTED (also checked with a real build of 06256f9) | `an_old_app_loads_a_project_with_guitar_channels_and_marks_them_missing`, `an_unreadable_guitar_patch_loads_missing_plays_the_default_and_saves_verbatim` |
| Audition through the channel and its track's FX | IMPLEMENTED | `an_audition_on_a_track_goes_through_that_tracks_fx_chain`, `fretboard::audition_track` |
| Sounding-note highlight from the engine snapshot | IMPLEMENTED | `the_watched_channel_publishes_its_sounding_pitches`, `fretboard::tests::highlights_prefer_the_played_position_else_the_lowest_fret` |
| Realtime rule (no allocation) with a guitar channel and delayed notes | IMPLEMENTED | `no_alloc.rs` `input_callback_and_render_never_allocate` (guitar channel added) |
| Edge cases: fret 0/24, < 80 ms note, decay 0, steal during exhaustion, deleted target, two guitars, save/load tuning, velocity extremes, B min/max, 48 kHz | IMPLEMENTED | `a_short_note_under_80_ms_never_engages_vibrato_and_ends_cleanly`, `b_param_extremes_and_decay_floor_stay_bounded`, `polyphony_defaults_to_six_and_steals_the_oldest_with_a_ramp`, `save_load_round_trips_tuning_and_params_through_the_legacy_wire_format`, `velocity_scales_linearly_and_extremes_are_safe`, `the_noise_window_is_15_ms_at_48k_too`, `stringmodel::tests::decay_zero_clamps_to_the_minimum_and_nan_to_default` |
| Neck linked to the piano roll: sounding pitches light keys and rows; a neck note scrolls into view (2026-12-05, replaces F10) | IMPLEMENTED | app `views::piano_roll::neck_link_tests::pitch_mask_matches_the_engine_sounding_layout`, `a_pitch_played_on_the_neck_scrolls_into_view_only_when_hidden` |

Smoke-checked in the running app (nested X server, 2026-12-04): the neck renders, a click lights A2, a
six-string strum lights all six strings, and Insert adds a note that one Ctrl+Z removes. Re-checked on
2026-12-05 after the neck moved into the piano roll: **+ Guitar** opens the piano roll with the neck. A neck click
on D3 scrolls the grid to D3 and lights its key and row. Clicking the C3 piano key lights C3 on the neck. An
Insert note lands at the cursor, selected, and outlined on the neck.

NEEDS-MANUAL-CHECK (the developer is the ear; numbered steps):
- SM-M1. Add a guitar with **+ Guitar** in the rack and play E2, A2, D3, G3, B3 and E4 at Decay 3.0. Compare with the console
  synth (`bass-synth -d 2 -k 3 E2 A2 D3 G3 B3 E4`): it should be the same sound. The only difference is that
  the console renders at volume 0.8.
- SM-M2. Open the guitar in the piano roll (the neck is under the grid). Fret spacing should look right (shrinking toward the body, 12 at mid-scale),
  the inlays should be in place, the strings should get thicker toward the bottom, and the hover label should
  read the correct note.
- SM-M3. Strum slowly, then flick fast: a slow drag should sound like an arpeggio, a flick like a strum, with
  every string sounding once and no dropouts.
- SM-M4. While a guitar pattern plays, sounding notes light up on the neck and on the piano-roll keys and rows,
  in step with the sound. Clicked notes light where you clicked.
- SM-M5. Put the guitar's clips on a track with the README's crunch chain, switch to song mode, and click the
  neck: the click sounds through the chain.
- SM-M6. Turn Insert on and click a few positions: the notes appear in the grid above at the cursor, one grid step
  long. Ctrl+Z removes one per press.
- SM-M7. On a HiDPI screen the neck is sharp, and clicks land on the fret under the pointer.
