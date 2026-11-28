# Beatloom {{VERSION}}: manual test checklist

Run the whole list once per platform, on a machine that has never had Beatloom
(a fresh user account counts). Copy the results table for each platform. Mark
every step **Pass**, **Fail** or **Skip**, and write what you saw under Notes. A
Fail needs the exact steps and `stderr.txt` (see README-TEST.txt, "Reporting a
crash").

First, check the download (in the folder that holds `SHA256SUMS`):

- Linux: `sha256sum -c SHA256SUMS`
- Windows (PowerShell): `Get-FileHash .\beatloom-*-win-x64.zip`. Compare the hash with the line in `SHA256SUMS`.

## Machine

| Field | Value |
|---|---|
| Platform (Windows x64 / Linux x86-64) | |
| OS and version (e.g. Windows 11 23H2, Ubuntu 24.04) | |
| CPU, RAM | |
| Audio output device (or "none") | |
| Audio input (mic or line, or "none") | |
| Username with non-ASCII letters or a path with spaces? | |
| WebView2 preinstalled? (Windows: Settings → Apps → "WebView2") | |
| Antivirus product | |
| Tester, date | |

## Steps

Before step 1, start a stopwatch to measure startup time.

1. **Launch.** Windows: double-click `beatloom.exe`. If SmartScreen appears, click "More info", then "Run anyway". Linux: run `./beatloom` in a terminal. Stop the stopwatch when the main window is fully drawn. Record the seconds and any SmartScreen or antivirus prompts.
   *Expect:* the window opens with a top bar, the Channel Rack, the Playlist and a status bar.
   - Result: ___ Startup: ___ s Notes: ___
2. **Audio device.** Look at the status bar at the bottom.
   *Expect:* "audio" and the device name in the device dropdown. On a machine with no audio device, it should say "no audio device" and the app keeps working: mark Pass, and later steps that need audio may be Skip.
   - Result: ___ Notes: ___
3. **Pattern, play, stop.** In the Channel Rack, click a few steps on the first channel to light them up. Press **Space**, then press **Space** again.
   *Expect:* the lit steps sound in a loop; the second Space stops playback at once.
   - Result: ___ Notes: ___
4. **Browser to Playlist.** In the Browser, type a folder that holds audio files into the folder box and press Enter. Windows: `C:\Windows\Media`. Linux: any folder with `.wav`, `.mp3`, `.ogg` or `.flac` files. Press on a file and drag it onto a Playlist track lane.
   *Expect:* an audio item with a waveform appears at the drop position. Click on the item area and press Space: you hear the file.
   - Result: ___ Notes: ___
5. **Split at the cursor.** Click the Playlist ruler (the strip above the tracks) in the middle of the item from step 4. Press **S**.
   *Expect:* the item becomes two items at the white edit-cursor line. Playback across the split sounds the same as before. Ctrl+Z joins them again.
   - Result: ___ Notes: ___
6. **Record 10 s.** Click the ruler at an empty spot. Press **Ctrl+R** (or the Rec button). Speak or play into the input for about 10 s, then press **Space**.
   *Expect:* a count-in, then a new item about 10 s long with a visible waveform, and the top bar shows the take length. With no input device, a message says "No audio input device found": mark Skip.
   - Result: ___ Notes: ___
7. **Mixer meters.** Press **F9** (or click Mixer in the top bar). Press Space.
   *Expect:* the mixer appears under the editors and the meters move with the sound. Space stops playback.
   - Result: ___ Notes: ___
8. **Track FX and bypass.** On a track header, click **FX**. In the library on the left, click an effect (e.g. a filter or delay). Play, then click that effect's bypass switch on and off.
   *Expect:* the effect is heard; bypass removes it without a click or pop; the FX button on the track is lit.
   - Result: ___ Notes: ___
9. **Synth editor.** In the Channel Rack, click **+ Synth…**, then **Poly synth (programmable)**. In the editor that opens, click a key on the audition strip. Pick another preset (e.g. "Saw Lead") and click a key again.
   *Expect:* every key sounds a note; the preset change is audible.
   - Result: ___ Notes: ___
10. **Export WAV.** Press **Ctrl+E**. Choose WAV and a file name, then export. Open the file in another player (Windows: Media Player; Linux: any player).
   *Expect:* the file plays, and its length matches the song (or the pattern length in pattern mode).
   - Result: ___ Duration expected / got: ___ / ___ Notes: ___
11. **Save and reopen.** Press **Ctrl+S** and save as `test project` (with a space) in the default folder. Close the app. Start it again and open the project (Ctrl+O).
   *Expect:* the pattern, audio items, recording, FX and poly synth from steps 3–9 are all back, and playback sounds the same.
   - Result: ___ Notes: ___
12. **Close.** Close the window with the title-bar ✕.
   *Expect:* the app exits within a few seconds. Windows: no process left in Task Manager. Linux: the terminal returns to the prompt.
   - Result: ___ Notes: ___

## After the run

| Question | Answer |
|---|---|
| Startup time (step 1), seconds | |
| Any console / stderr output? (paste it, or "none") | |
| SmartScreen / antivirus behaviour | |
| Anything that looked wrong but did not fail a step | |

## Crash reproduction (one block per crash)

- Step number where it happened:
- Exact actions since launch:
- Happens every time? (yes / no / N of M tries)
- `stderr.txt` attached? (yes / no)
- Windows: Event Viewer → Windows Logs → Application, error entry for beatloom.exe (paste the "Faulting module" line):
