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
