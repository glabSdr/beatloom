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

**Distribution: no new dependencies.** The site is plain HTML/CSS with one inline script. The release tooling is stdlib-only Python and shell. CI uses system tools (`dpkg-deb`, `dpkg-shlibdeps`, `rpmbuild`, `lipo`, `codesign`, `hdiutil`, NSIS, the aws CLI) and the GitHub actions `checkout`, `upload-artifact`/`download-artifact`, `setup-python`, `dtolnay/rust-toolchain` and `aws-actions/configure-aws-credentials`. None of them becomes a crate dependency.

**Mixer: no new dependencies.** Fader maths, meters (std atomics) and the panel (Dioxus, existing tokens) use only what the workspace already has.

**Poly synth: no new dependencies.** PolyBLEP, the sine polynomial, the envelopes and the Goertzel test helper are hand-written. The filter is the existing FX biquad, and presets use the existing serde/serde_json.


**Local test builds: no new dependencies.** Only build-machine tooling, nothing the app links or ships:
- `cargo-xwin` (`cargo install cargo-xwin --locked`), which downloads the Windows SDK and CRT on first use;
- the rustup target `x86_64-pc-windows-msvc`;
- system `clang` (used as `clang-cl`) and `llvm-lib`;
- rustup's bundled `rust-lld` (used as `lld-link`);
- `zip`, `file` and `sha256sum`.

The PowerShell fallback needs rustup and the Visual Studio Build Tools on the Windows machine.

**Local test builds, all platforms (2026-11-30): no new dependencies.** More build-machine tooling only; nothing the app links or ships:
- the rustup targets `aarch64-pc-windows-msvc`, and for the macOS cross path `x86_64-apple-darwin` and `aarch64-apple-darwin` (added by the script);
- docker, with a qemu-aarch64 binfmt handler (`tonistiigi/binfmt:qemu-v9.2.2 --install arm64`), for the Linux ARM64 container; inside it, Ubuntu 24.04's GTK/WebKitGTK/ALSA/libxdo/libssl dev packages and rustup;
- zig 0.14.1 (official tarball from ziglang.org, sha256-checked against its `index.json`, in `~/.local/opt`) and `cargo-zigbuild` (`cargo install cargo-zigbuild --locked`);
- `llvm-lipo`, `llvm-otool` and `llvm-objdump` (LLVM 18, already installed);
- ldid, built from ProcursusTeam/ldid at a pinned commit into the local image `beatloom-ldid:procursus8` (`scripts/dev/ldid.Dockerfile`; not packaged by Debian or Ubuntu);
- for the macOS cross path only, Apple's macOS SDK via `SDKROOT` (not downloaded, see decisions). On a Mac, `build-macos.sh` needs the Xcode Command Line Tools and rustup.

**Guitar: no new dependencies.** The Karplus–Strong string (delay line, one-pole filters, comb, DC blocker, xorshift, splitmix seed) and the test helpers (Goertzel peak search, Hann window) are hand-written.

**Kick: no new dependencies.** The swept-sine integrator, exponential sweep multiplier, one-pole click filter, tanh shaper, DC blocker and xorshift are hand-written; the tests reuse the hand-written Goertzel and Hann helpers.

**Guitar string model and fretboard: no new dependencies.** The console synth's DSP (partials, LCG noise, body,
vibrato layer), the recursive phasors, the fretboard geometry and the strum tracker are hand-written.
`mp3lame_encoder`, which the console synth used, is not in any `Cargo.toml`: the reference file is never
compiled whole.
