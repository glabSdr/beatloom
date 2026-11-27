# Assumptions

These are decisions we made where the spec was open. We recorded them here instead of asking.

1. **Name / license.** The project is called **Beatloom**. The license is **GPL-3.0** (`GPL-3.0-only`), as chosen for the GitHub repository. The MIT-licensed rust-ui components we adapt are GPL-compatible, and their notice is kept in `CREDITS.md`.
2. **Meter.** Time signature is fixed at 4/4. A bar is 4 beats, and 1 beat is 96 ticks (PPQ = 96).
3. **Step resolution.** Each pattern has its own `steps_per_bar` (8, 16 or 32; default 16). `length_steps` counts steps at that resolution.
4. **Swing.** Swing delays every off-beat 16th (tick ≡ 24 mod 48) by `swing × 12` ticks, so 100 % equals half a 16th. Swing is applied when the project is compiled, so offline export and live playback match exactly.
5. **Pitch convention.** MIDI numbering puts C4 = 60, so C0 = 12 and B8 = 119. The note range is clamped to 12..=119. The root note of every sampler and synth is 60.
6. **Steps vs notes.** A step trigger plays at pitch 60.
   - **Sampler:** a step trigger is "one shot" and plays to the end of the sample, as in FL Studio.
   - **Melodic synth presets:** the gate is one step long.
   - **Drum synth presets:** they decay on their own envelope.
7. **Clips.** A clip occupies `ceil(pattern_length / bar)` whole bars and plays its pattern `repeat` times back to back.
8. **Song mode playback.** It loops the loop region if one is set, and otherwise the whole arrangement. **Export** never loops.
9. **Export length.**
   - **Song mode:** the length is exactly `song_bars × bar_duration`, with no reverb tail, which matches the acceptance criterion.
   - **Empty arrangement:** the current pattern is exported once.
   - **Fully empty project:** 1 bar of silence.
10. **AI import.** The AI result *adds* channels and patterns, with names suffixed when they clash. It places its arrangement after the last existing clip, or at bar 0 when the playlist is empty. It also sets BPM and swing. Validation runs first and the import is all-or-nothing.
11. **AI sampler files.** `file` paths are resolved against the project folder, then the browser folder. A file that does not exist is **not** a validation error. Instead the channel is created and marked *missing*, the same as when a project is loaded.
12. **API key storage.** The key is stored in plain text in the user settings file (`<config dir>/beatloom/settings.json`). If the key is empty, `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` is read from the environment.
13. **AI feature.** `ai` is a non-default cargo feature of the app (`cargo run -p beatloom --features ai`). This keeps the default build free of any networking code.
14. **File pickers.** There is no native file dialog, because that would need a crate outside the whitelist. Paths are typed or pasted into text fields, and the Browser lists folders.
15. **Audition.** The Browser plays the full sample once. Clicking another file replaces the current preview.
16. **Metronome.** It plays live only and is never rendered into exports.
