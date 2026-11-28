# REAPER's item model and how Beatloom maps it

Source: *Up and Running: A REAPER User Guide*, v7.86 (reaper.fm, November 2026). We used these sections:
§3 recording preferences (count-in), §3.15 overdubbing, §3.27 input monitoring, §7.2.1 basic item
editing (split at the edit cursor with `S`, copy/paste, delete), "Media Item Properties" (p. 134), §7.11
overlapping items, §7.13 slip editing, §7.25 normalizing, §7.26 snapping, §7.31 item fades and §7.32 crossfades.
REAPER itself was never run. This is the model as the guide documents it.

## 1. The core idea: editing changes numbers, not files

A REAPER *media item* is a window onto a source file. The item properties dialog (p. 134) lists the
fields that matter:

| REAPER property | Meaning |
|---|---|
| Position | where the item starts on the timeline |
| Length | how long it lasts on the timeline |
| Start in source (take) | where playback begins inside the file |
| Playback rate (take) | tape-style speed; when "preserve pitch" is off, the pitch changes with it |
| Item / take volume | gain in dB, with "Normalize" offered next to it (§7.25) |
| Fade in / fade out | a length plus one of seven shapes each (§7.31) |
| Loop source | when the item is longer than its source window, the window repeats |
| Snap offset, timebase, mute, lock, takes… | not mapped in this phase (see §4) |

Every edit only rewrites these fields:

* **Split** (`S`, p. 135) turns one item into two. The left part keeps its position and gets a shorter length.
  The right part starts at the cut, and its *start in source* moves forward by the same amount. Nothing is rendered.
* **Slip / edge trim** (§7.13) drags an edge. Dragging the left edge moves *position* and *start in source*
  together and shortens *length*, so the audio stays where it was in time. Dragging the right edge changes
  only *length*. With *loop source* on, dragging past the end repeats the window.
* **Fades** (§7.31) are lengths drawn from the item's corners. Their shape is chosen per fade.
* **Normalize** (§7.25) analyses the source and sets the item's *volume*. The file is not touched.
* **Glue** is the only operation that renders a new file. Beatloom does not have it in this phase.

The source file stays read-only for its whole life. Undo only has to restore the numbers.

## 2. Beatloom's `AudioItem`

```text
AudioItem {
  id, source_id,              // source_id → Project.assets[*].id
  track, start_time,          // placement on the playlist (shared with pattern clips)
  offset,                     // "start in source", in source time
  length,                     // timeline duration
  span,                       // source window used by loop_source (REAPER: the source length)
  loop_phase,                 // where inside the window playback begins (only matters when looping)
  gain_db, fade_in, fade_out, fade_in_shape, fade_out_shape,
  loop_source: bool,
  rate                        // tape-style playback rate (1.0 = normal); pitch follows
}
Asset { id, path /* relative to the project folder, normally "assets/…" */, name }
```

**Time unit.** Every time field is an integer count of *flicks*, 1/705 600 000 s. That number divides
evenly by every common sample rate (8 k … 192 k, including 44.1 k, 48 k, 88.2 k and 96 k), so a sample
boundary is an exact integer. Because of this, a split and an edge trim are exact integer arithmetic. The
"split renders bit-identical" criterion depends on this. Floating-point seconds would drift by an ulp at
the cut. The UI converts flicks to and from bars and seconds at the project tempo.

**Timebase.** Items use REAPER's *Time* timebase. When the BPM changes, an item stays at the same position
in seconds while pattern clips, which live in ticks, move. Recorded audio cannot be re-timed without
stretching, so this is the honest choice. REAPER offers *Beats (position only)* as an alternative; it is on
the roadmap.

**Why there is `loop_phase` as well as `span`.** The spec defines looping as "repeat
`source[offset .. offset+span]`". A split or left trim of a *looped* item must keep the same window and
start part-way into it. Without a phase field the right half of a split looped item would restart the
window and no longer sound like the unsplit item. `loop_phase` is serialised only when it is non-zero.

## 3. One timeline, two clip types

The playlist already holds pattern clips (`Playlist.clips`, tick-based). Audio items live next to them in
`Playlist.items`, on the **same tracks**:

* A track can hold both kinds. Track mute/solo, the loop region and markers apply to both.
* `Project::song_bars` takes items into account, so song length, export length and the playlist width do too.
* `compile()` builds `CompiledSong.items`, a list sorted by start that carries each `Arc<SampleData>`.
  The realtime engine keeps a fixed-capacity *active item* list (no allocation) and mixes items right next
  to the instrument voices, before the master gain and the soft clipper. Pattern and item audio therefore go
  through the same master path in live playback and in export.
* The old channel-based `AudioClip` (gap 50) is **migrated** into `AudioItem`s when a project loads.
  The playlist then has one audio clip type, not two (see `decisions.md`).

## 4. What we did not map (this phase)

Takes and comping, take envelopes, auto-crossfade on overlap (overlapping items simply **sum**, which is
REAPER's behaviour with auto-crossfade off, §7.11), ripple editing, glue, snap offset, item lock/mute,
pitch-preserving stretch, punch-in/out, and REAPER's other five fade shapes. Beatloom ships *linear* and
*equal power*.

## 5. Recording, mapped

| REAPER | Beatloom |
|---|---|
| Record arm + record input (§3.5) | Arm button and input device / channel selection (mono channel or stereo pair) |
| Count-in before recording, N measures (§3, Recording prefs) | Count-in of 1–8 bars, default 1, with the metronome audible |
| Input monitoring (§3.27). REAPER defaults it to on | **Off** by default (spec), with a latency warning when switched on |
| Recorded file goes to the project's media path | `<project>/assets/rec-<unix time>.wav`, 32-bit float at the project rate |
| Overdub (§3.15): existing items keep playing | the song keeps playing while recording |
| Recording inside a loop: new takes on each pass | no takes in this phase. Looping is **suspended** while recording, so the take is one linear item |
