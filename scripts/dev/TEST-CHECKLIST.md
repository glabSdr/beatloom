# Beatloom {{VERSION}}: manual test checklist

Five archives, six kinds of machine. The macOS archive is one universal app that has to be tested on
**both** an Intel Mac and an Apple Silicon (M-series) Mac. Each machine gets its own section, A to F.
Every section uses the same 14 steps, written out once in **The steps** below. Record each step in
that section's table as **Pass**, **Fail** or **Skip**, and write what you saw under Notes.

Use a machine or user account that has never run Beatloom: a fresh account counts. A Fail needs the
exact steps and `stderr.txt` (see README-TEST.txt, "Reporting a crash"). Fill in the crash block at
the end for each crash.

| Section | Archive | Machine |
|---|---|---|
| A | `beatloom-{{VERSION}}-linux-x86_64.tar.gz` | Linux PC, x86-64 |
| B | `beatloom-{{VERSION}}-linux-aarch64.tar.gz` | Linux ARM64 (Raspberry Pi 4/5 with a 64-bit OS, Ampere, Asahi, an ARM VM) |
| C | `beatloom-{{VERSION}}-win-x64.zip` | Windows 10/11, x64 |
| D | `beatloom-{{VERSION}}-win-arm64.zip` | Windows 11 on ARM (Snapdragon, Surface Pro X, an ARM VM) |
| E | `beatloom-{{VERSION}}-macos-universal.tar.gz` | Intel Mac, macOS 11 or newer |
| F | `beatloom-{{VERSION}}-macos-universal.tar.gz` | Apple Silicon Mac, macOS 11 or newer |

## 0. Check the download

Run this in the folder that holds the archive and `SHA256SUMS`. Expect `OK` for the archive you copied.

- Linux: `sha256sum -c --ignore-missing SHA256SUMS`
- macOS: `shasum -a 256 -c --ignore-missing SHA256SUMS`
- Windows (PowerShell): `Get-FileHash .\beatloom-*.zip`. Compare the hash with that file's line in `SHA256SUMS` (case doesn't matter).

## The steps

Each machine's section says how to unpack and launch. Everything else is the same everywhere.

1. **Launch and startup time.** Start a stopwatch, then launch Beatloom **from a terminal**, so stderr stays visible (see the section). Stop the stopwatch when the main window is fully drawn.
   *Expect:* the window opens with a top bar, the Channel Rack, the Playlist and a status bar. Record the seconds, plus any SmartScreen, Gatekeeper or antivirus prompts and what you clicked.
2. **Audio device.** Look at the status bar at the bottom.
   *Expect:* "audio" and the device name in the device dropdown. On a machine with no audio device it says "no audio device" and the app keeps working: mark Pass. Later steps that need audio may then be Skip.
3. **Pattern play and stop.** In the Channel Rack, click a few steps on the first channel so they light up. Press **Space**, then press **Space** again.
   *Expect:* the lit steps loop audibly, and the second Space stops playback at once.
4. **Browser to Playlist drag.** In the Browser, type a folder with audio files into the folder box and press Enter. Windows: `C:\Windows\Media`. macOS: `/System/Library/Sounds`. Linux: any folder with `.wav`, `.mp3`, `.ogg` or `.flac` files. Press on a file and drag it onto a Playlist track lane.
   *Expect:* an audio item with a waveform appears where you dropped it. Click the item area and press Space: you hear the file.
5. **Split at cursor.** Click the Playlist ruler (the strip above the tracks) in the middle of the item from step 4, then press **S**.
   *Expect:* the item becomes two items at the white edit-cursor line, and playback across the split sounds as before. Ctrl+Z (macOS: ⌘Z or Ctrl+Z) joins them again.
6. **Record 10 s.** Click the ruler at an empty spot. Press **Ctrl+R** (or the Rec button). Speak or play into the input for about 10 s, then press **Space**. On macOS, allow microphone access if asked; if it was refused, the take is silent.
   *Expect:* a count-in, then a new item about 10 s long with a visible waveform, and the top bar shows the take length. With no input device, a message says "No audio input device found": mark Skip.
7. **Mixer meters.** Press **F9** (or click Mixer in the top bar), then press Space.
   *Expect:* the mixer appears under the editors and its meters move with the sound. Space stops playback.
8. **FX add and bypass.** On a track header, click **FX**. In the library on the left, click an effect (for example a filter or delay). Play, then switch that effect's bypass on and off.
   *Expect:* you hear the effect. Bypass removes it with no click or pop, and the track's FX button is lit.
9. **Synth editor with guitar and kick presets.** In the Channel Rack, click **+ Synth…**, then **Poly synth (programmable)**. In the preset bar pick **Electric Guitar** and click a key on the audition strip. Then pick **Kick 808** and click a key.
   *Expect:* the guitar sounds plucked and rings out. The kick is a deep boom with a short click. With **Osc 1 = Kick**, the slot shows Tune, Key track, Pitch start, Pitch time, Click and Drive.
10. **Export WAV and check duration.** Press **Ctrl+E**, choose WAV and a file name, and export. Open the file in another player (Windows: Media Player; macOS: QuickTime or Finder's Get Info; Linux: any player).
    *Expect:* the file plays, and its length matches the song (or the pattern length in pattern mode). Write down both durations.
11. **Save and reopen.** Press **Ctrl+S** and save as `test project` (with a space) in the default folder. Quit the app (title-bar ✕; macOS: also try ⌘Q). Start it again and open the project with Ctrl+O.
    *Expect:* the pattern, audio items, recording, FX and poly synth from steps 3–9 are all back, and playback sounds the same.
12. **Startup time, second launch.** Quit, then launch again with the stopwatch running.
    *Expect:* the window appears; a second launch is usually faster. Record the seconds.
13. **stderr output.** Look at the terminal you launched from after steps 1–12.
    *Expect:* nothing alarming. Paste anything printed, or write "none". Panics (`thread 'main' panicked`) are a Fail.
14. **Quit cleanly.** Close the window.
    *Expect:* the app exits within a few seconds. No process is left (Windows: Task Manager; macOS: Activity Monitor or the Dock; Linux: `pgrep beatloom` prints nothing), and the terminal returns to the prompt.

## A. Linux x86-64: `linux-x86_64.tar.gz`

Unpack and launch: `tar xzf beatloom-*-linux-x86_64.tar.gz && cd beatloom-*-linux-x86_64 && ./beatloom 2> >(tee stderr.txt >&2)`.
If it fails to start, run `ldd ./beatloom | grep "not found"` and install the missing library (usually `libxdo3`). It needs glibc 2.39 or newer (`ldd --version`): Ubuntu 24.04+, Debian 13+, Fedora 40+. On an older distro "GLIBC_2.39 not found" is expected; record it as Skip, not Fail.

| Field | Value |
|---|---|
| Distro and version, desktop (X11/Wayland) | |
| CPU, RAM | |
| Audio output / input (or "none") | |
| Username with non-ASCII letters, or a path with spaces? | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| A1 Launch (startup ___ s) | | |
| A2 Audio device | | |
| A3 Pattern play/stop | | |
| A4 Browser → Playlist | | |
| A5 Split at cursor | | |
| A6 Record 10 s | | |
| A7 Mixer meters | | |
| A8 FX add + bypass | | |
| A9 Synth: Electric Guitar, Kick 808 | | |
| A10 Export WAV (expected ___ / got ___) | | |
| A11 Save / reopen | | |
| A12 Second launch (___ s) | | |
| A13 stderr output | | |
| A14 Quit cleanly | | |

## B. Linux ARM64: `linux-aarch64.tar.gz`

Check the machine first: `uname -m` must print `aarch64`, and `ldd --version` must show glibc 2.39 or newer (Ubuntu 24.04+, Debian 13+, Raspberry Pi OS based on trixie; **not** Raspberry Pi OS bookworm). Unpack and launch: `tar xzf beatloom-*-linux-aarch64.tar.gz && cd beatloom-*-linux-aarch64 && ./beatloom 2> >(tee stderr.txt >&2)`.
Same libraries as x86-64 (`ldd ./beatloom | grep "not found"`). On a Raspberry Pi, note the model and whether the GPU driver is in use. The WebKit UI can be slow there: that is a note, not a Fail.

| Field | Value |
|---|---|
| Board / machine, distro and version | |
| RAM, desktop (X11/Wayland) | |
| Audio output / input (or "none") | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| B1 Launch (startup ___ s) | | |
| B2 Audio device | | |
| B3 Pattern play/stop | | |
| B4 Browser → Playlist | | |
| B5 Split at cursor | | |
| B6 Record 10 s | | |
| B7 Mixer meters | | |
| B8 FX add + bypass | | |
| B9 Synth: Electric Guitar, Kick 808 | | |
| B10 Export WAV (expected ___ / got ___) | | |
| B11 Save / reopen | | |
| B12 Second launch (___ s) | | |
| B13 stderr output | | |
| B14 Quit cleanly | | |

## C. Windows x64: `win-x64.zip`

Right-click the zip → Extract All… into a folder; a path with spaces is fine. Launch from PowerShell in that folder: `Start-Process .\beatloom.exe -RedirectStandardError stderr.txt -Wait`. Open `stderr.txt` after quitting for step 13.
If SmartScreen appears, click "More info", then "Run anyway". If the window never appears, install the WebView2 Runtime (README-TEST.txt).

| Field | Value |
|---|---|
| Windows edition and version (e.g. 11 23H2) | |
| CPU, RAM | |
| WebView2 preinstalled? (Settings → Apps → "WebView2") | |
| Antivirus product | |
| Audio output / input (or "none") | |
| Username with non-ASCII letters, or a path with spaces? | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| C1 Launch (startup ___ s; SmartScreen? ___) | | |
| C2 Audio device | | |
| C3 Pattern play/stop | | |
| C4 Browser → Playlist | | |
| C5 Split at cursor | | |
| C6 Record 10 s | | |
| C7 Mixer meters | | |
| C8 FX add + bypass | | |
| C9 Synth: Electric Guitar, Kick 808 | | |
| C10 Export WAV (expected ___ / got ___) | | |
| C11 Save / reopen | | |
| C12 Second launch (___ s) | | |
| C13 stderr output | | |
| C14 Quit cleanly | | |

## D. Windows ARM64: `win-arm64.zip`

Check the machine: Settings → System → About → "System type" should say ARM-based processor. Unpack and launch as in C.
In Task Manager → Details, add the "Architecture" column: beatloom.exe must show **ARM64** (not x64, which would mean the wrong zip is running emulated). An unsigned ARM64 exe is rare, so antivirus and SmartScreen may be stricter: write down exactly what they say, and don't disable protection to get past it.

| Field | Value |
|---|---|
| Device, Windows edition and version | |
| Task Manager architecture of beatloom.exe | |
| WebView2 preinstalled? | |
| Antivirus product and verdict | |
| Audio output / input (or "none") | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| D1 Launch (startup ___ s; SmartScreen/AV? ___) | | |
| D2 Audio device | | |
| D3 Pattern play/stop | | |
| D4 Browser → Playlist | | |
| D5 Split at cursor | | |
| D6 Record 10 s | | |
| D7 Mixer meters | | |
| D8 FX add + bypass | | |
| D9 Synth: Electric Guitar, Kick 808 | | |
| D10 Export WAV (expected ___ / got ___) | | |
| D11 Save / reopen | | |
| D12 Second launch (___ s) | | |
| D13 stderr output | | |
| D14 Quit cleanly | | |

## E. macOS on an Intel Mac: `macos-universal.tar.gz`

Check the machine:  → About This Mac shows an Intel processor. Unpack in Terminal: `tar xzf beatloom-*-macos-universal.tar.gz`, or double-click it in Finder.
Before launching, record:
- `xattr -l beatloom-*-macos-universal/Beatloom.app` (is `com.apple.quarantine` there?);
- `codesign -dv beatloom-*-macos-universal/Beatloom.app 2>&1 | grep Signature` (expect `Signature=adhoc`);
- `lipo -archs beatloom-*-macos-universal/Beatloom.app/Contents/MacOS/beatloom` (expect `x86_64 arm64`).

Launch from Terminal: `./beatloom-*-macos-universal/Beatloom.app/Contents/MacOS/beatloom 2> >(tee stderr.txt >&2)`. Then also quit, double-click Beatloom.app in Finder, and note any Gatekeeper dialog and how you got past it (README-TEST.txt). An "is damaged" or "can't be opened" dialog on a copy that isn't quarantined is a Fail.

| Field | Value |
|---|---|
| Mac model, macOS version | |
| Quarantined? / codesign Signature / lipo archs | |
| Gatekeeper dialog on Finder launch, and the fix used | |
| Audio output / input (or "none") | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| E1 Launch (startup ___ s) | | |
| E2 Audio device | | |
| E3 Pattern play/stop | | |
| E4 Browser → Playlist | | |
| E5 Split at cursor | | |
| E6 Record 10 s (mic permission prompt?) | | |
| E7 Mixer meters | | |
| E8 FX add + bypass | | |
| E9 Synth: Electric Guitar, Kick 808 | | |
| E10 Export WAV (expected ___ / got ___) | | |
| E11 Save / reopen | | |
| E12 Second launch (___ s) | | |
| E13 stderr output | | |
| E14 Quit cleanly | | |

## F. macOS on an Apple Silicon Mac: `macos-universal.tar.gz`

Check the machine:  → About This Mac shows "Chip: Apple M…". Same preparation and launch as E.
In Activity Monitor → CPU, the "Kind" column for beatloom must say **Apple** (native arm64), not Intel (which would mean it is running under Rosetta). This section exists because Apple Silicon refuses unsigned arm64 code. If the process is killed at once (Terminal prints `Killed: 9`), the ad-hoc signature is broken: that is a Fail, so paste `codesign -dv --verbose=4` output into Notes.

| Field | Value |
|---|---|
| Mac model and chip, macOS version | |
| Quarantined? / codesign Signature / lipo archs | |
| Activity Monitor "Kind" | |
| Gatekeeper dialog on Finder launch, and the fix used | |
| Audio output / input (or "none") | |
| Tester, date | |

| Step | Result (Pass/Fail/Skip) | Notes |
|---|---|---|
| F1 Launch (startup ___ s) | | |
| F2 Audio device | | |
| F3 Pattern play/stop | | |
| F4 Browser → Playlist | | |
| F5 Split at cursor | | |
| F6 Record 10 s (mic permission prompt?) | | |
| F7 Mixer meters | | |
| F8 FX add + bypass | | |
| F9 Synth: Electric Guitar, Kick 808 | | |
| F10 Export WAV (expected ___ / got ___) | | |
| F11 Save / reopen | | |
| F12 Second launch (___ s) | | |
| F13 stderr output | | |
| F14 Quit cleanly | | |

## Crash reproduction (one block per crash)

- Section and step (e.g. D8):
- Exact actions since launch:
- Happens every time? (yes / no / N of M tries)
- `stderr.txt` attached? (yes / no)
- Windows: Event Viewer → Windows Logs → Application, the error entry for beatloom.exe (paste the "Faulting module" line):
- macOS: the crash report from Console → Crash Reports (or `~/Library/Logs/DiagnosticReports/beatloom-*.ips`), attached? (yes / no)
- Linux: `coredumpctl info beatloom` output, if systemd-coredump is installed:
