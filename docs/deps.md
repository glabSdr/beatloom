# Dependencies

Direct dependencies are exactly the whitelist:

- dioxus (desktop)
- cpal (behind the `device` feature)
- hound
- symphonia (0.5)
- serde
- serde_json
- ureq (2.x, only in `beatloom-ai`, which is compiled only with the app's `ai` feature)

There are no dev-dependencies. Tests use `std` only.

| crate | justification |
|---|---|
| *(none beyond the whitelist)* | The SPSC queue, async helpers, settings storage and class merging are written in-house. |

Transitive notes: `cpal` pulls in `alsa`/`alsa-sys` on Linux, which needs `libasound2-dev` at build time. `ureq` uses `rustls` for TLS.

**Phase 2 (recording and audio items): no new dependencies.** cpal captures the input, and a small in-house streaming
WAV writer (`record.rs`) saves the take. hound is not used on that path because its buffered writer cannot finalise a
partial file on a full disk (see `decisions.md`). hound still reads WAVs for resampling and peaks, and symphonia
decodes imported MP3/OGG/FLAC. The resampler, sample ring and peak builder are written in-house. The tests use a
counting `#[global_allocator]` from `std` only.

**Track FX: no new dependencies.** All nine effects (biquads, waveshapers, compressor, chorus, delay, FDN reverb) and the parameter smoothing are written in-house in `core::fx`. VST hosting was deliberately not added (see `decisions.md`).

