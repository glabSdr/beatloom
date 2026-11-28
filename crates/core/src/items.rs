//! Audio items: REAPER-style, non-destructive windows onto source files (see `docs/reaper-model.md`).
//!
//! An item is pure data: `{source, position, length, offset into source, gain, fades, loop}`.
//! Every edit here rewrites those numbers; source files are never touched. All times are integer
//! *flicks* (1/705 600 000 s), which divide every common sample rate, so splits and trims are exact.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::Project;
use crate::sample::SampleData;
use crate::time::{clamp_bpm, PPQ};

/// Flicks per second.
pub const TIME_BASE: u64 = 705_600_000;
/// Items shorter than this after an edit are deleted (1 ms).
pub const MIN_ITEM_LEN: u64 = TIME_BASE / 1000;
/// Gain at or below this is silence (−inf; JSON cannot store infinity).
pub const GAIN_DB_MIN: f32 = -144.0;
pub const GAIN_DB_MAX: f32 = 12.0;
pub const RATE_MIN: f64 = 0.25;
pub const RATE_MAX: f64 = 4.0;
/// Normalize target (peak dBFS).
pub const NORMALIZE_DBFS: f32 = -0.1;

pub type ItemId = u32;
pub type AssetId = u32;

/// Seconds → flicks (rounded, clamped at 0).
pub fn secs(s: f64) -> u64 {
    if s.is_finite() && s > 0.0 { (s * TIME_BASE as f64).round() as u64 } else { 0 }
}

/// Flicks → seconds.
pub fn to_secs(t: u64) -> f64 {
    t as f64 / TIME_BASE as f64
}

/// Playlist ticks at `bpm` → flicks.
pub fn ticks_to_flicks(ticks: f64, bpm: f64) -> u64 {
    secs(ticks * 60.0 / (clamp_bpm(bpm) * PPQ as f64))
}

/// Flicks → playlist ticks at `bpm`.
pub fn flicks_to_ticks(t: u64, bpm: f64) -> f64 {
    to_secs(t) * clamp_bpm(bpm) * PPQ as f64 / 60.0
}

/// Frames at `rate` → flicks (exact when `rate` divides [`TIME_BASE`]).
pub fn frames_to_flicks(frames: u64, rate: u32) -> u64 {
    (frames as u128 * TIME_BASE as u128 / rate.max(1) as u128) as u64
}

/// Linear gain for a dB value (0 at/below [`GAIN_DB_MIN`]).
pub fn db_to_gain(db: f32) -> f32 {
    if !db.is_finite() || db <= GAIN_DB_MIN { 0.0 } else { 10f32.powf(db / 20.0) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    #[default]
    Linear,
    /// sin(x·π/2): constant power when paired with its mirror.
    EqualPower,
}

impl FadeShape {
    /// Gain for fade progress `x` in 0..=1.
    #[inline]
    pub fn curve(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            FadeShape::Linear => x,
            FadeShape::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            FadeShape::Linear => "Linear",
            FadeShape::EqualPower => "Equal power",
        }
    }
}

/// An audio file the project references. `path` is relative to the project folder
/// (normally `assets/…`); legacy absolute paths are still resolved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub id: AssetId,
    pub path: String,
    pub name: String,
    /// Source duration in flicks (0 = unknown). Cached so trims can clamp while the file is missing.
    #[serde(default)]
    pub length: u64,
    /// Set by [`crate::library::SampleLibrary::resolve_project`]; not saved.
    #[serde(skip)]
    pub missing: bool,
}

fn one_f64() -> f64 {
    1.0
}
fn is_one_f64(v: &f64) -> bool {
    *v == 1.0
}
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
fn is_linear(v: &FadeShape) -> bool {
    *v == FadeShape::Linear
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioItem {
    pub id: ItemId,
    pub source_id: AssetId,
    pub track: u32,
    /// Timeline position (flicks).
    pub start_time: u64,
    /// Where in the source playback begins (source flicks).
    pub offset: u64,
    /// Timeline duration (flicks).
    pub length: u64,
    /// Source window length repeated by `loop_source` (source flicks).
    pub span: u64,
    /// Where inside the loop window playback begins (only used with `loop_source`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub loop_phase: u64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub fade_in: u64,
    #[serde(default)]
    pub fade_out: u64,
    #[serde(default, skip_serializing_if = "is_linear")]
    pub fade_in_shape: FadeShape,
    #[serde(default, skip_serializing_if = "is_linear")]
    pub fade_out_shape: FadeShape,
    #[serde(default)]
    pub loop_source: bool,
    /// Tape-style playback rate (pitch follows); 1.0 = normal.
    #[serde(default = "one_f64", skip_serializing_if = "is_one_f64")]
    pub rate: f64,
}

impl AudioItem {
    pub fn new(id: ItemId, source_id: AssetId, track: u32, start_time: u64, length: u64) -> Self {
        AudioItem {
            id,
            source_id,
            track,
            start_time,
            offset: 0,
            length,
            span: length,
            loop_phase: 0,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: FadeShape::Linear,
            fade_out_shape: FadeShape::Linear,
            loop_source: false,
            rate: 1.0,
        }
    }

    pub fn end_time(&self) -> u64 {
        self.start_time.saturating_add(self.length)
    }

    /// Timeline flicks → source flicks consumed (rate applied).
    #[inline]
    fn src_dt(&self, dt: u64) -> u64 {
        if self.rate == 1.0 { dt } else { (dt as f64 * self.rate).round() as u64 }
    }

    /// Source window actually played: (start, length) in source flicks.
    pub fn source_window(&self) -> (u64, u64) {
        if self.loop_source { (self.offset, self.span) } else { (self.offset, self.src_dt(self.length)) }
    }

    /// The two halves of a split at timeline position `at` (the right half gets `right_id`), or
    /// `None` when `at` is not at least [`MIN_ITEM_LEN`] inside the item. Left keeps the fade-in
    /// (clamped to its length) and loses the fade-out; right loses the fade-in and keeps the
    /// fade-out (clamped). A looped item's right half keeps the same window and continues at the
    /// matching phase, so left + right render bit-identically to the unsplit item.
    pub fn split_parts(&self, at: u64, right_id: ItemId) -> Option<(AudioItem, AudioItem)> {
        if at < self.start_time.saturating_add(MIN_ITEM_LEN) || at.saturating_add(MIN_ITEM_LEN) > self.end_time() {
            return None;
        }
        let d = at - self.start_time;
        let sd = self.src_dt(d);
        let mut left = AudioItem { length: d, fade_out: 0, ..*self };
        let mut right = AudioItem { id: right_id, start_time: at, length: self.length - d, fade_in: 0, ..*self };
        if self.loop_source {
            right.loop_phase = (self.loop_phase + sd) % self.span.max(1);
        } else {
            left.span = sd.max(1);
            right.offset = self.offset + sd;
            right.span = self.span.saturating_sub(sd).max(1);
        }
        left.fade_in = left.fade_in.min(left.length);
        right.fade_out = right.fade_out.min(right.length);
        Some((left, right))
    }

    /// Fades scaled down together so they fit the item (REAPER limits fades to the item).
    pub fn effective_fades(&self) -> (u64, u64) {
        let (fi, fo) = (self.fade_in.min(self.length), self.fade_out.min(self.length));
        let sum = fi as u128 + fo as u128;
        if sum <= self.length as u128 || sum == 0 {
            (fi, fo)
        } else {
            let fi2 = (fi as u128 * self.length as u128 / sum) as u64;
            (fi2, self.length - fi2)
        }
    }

    fn sanitize(&mut self) {
        self.length = self.length.max(1);
        self.span = self.span.max(1);
        if self.loop_source {
            self.loop_phase %= self.span;
        }
        if !self.gain_db.is_finite() || self.gain_db < GAIN_DB_MIN {
            self.gain_db = GAIN_DB_MIN;
        }
        self.gain_db = self.gain_db.min(GAIN_DB_MAX);
        self.rate = if self.rate.is_finite() { self.rate.clamp(RATE_MIN, RATE_MAX) } else { 1.0 };
    }
}

// ---------------------------------------------------------------------------------------------
// Edits on the project. Every one rewrites item numbers only.

impl Project {
    pub fn next_item_id(&self) -> ItemId {
        self.playlist.items.iter().map(|i| i.id).max().unwrap_or(0) + 1
    }

    pub fn next_asset_id(&self) -> AssetId {
        self.assets.iter().map(|a| a.id).max().unwrap_or(0) + 1
    }

    pub fn asset(&self, id: AssetId) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }

    /// Register an asset (reusing one with the same path). Returns its id.
    pub fn add_asset(&mut self, path: &str, name: &str, length: u64) -> AssetId {
        if let Some(a) = self.assets.iter_mut().find(|a| a.path == path) {
            if length > 0 {
                a.length = length;
            }
            return a.id;
        }
        let id = self.next_asset_id();
        self.assets.push(Asset { id, path: path.to_string(), name: name.to_string(), length, missing: false });
        id
    }

    /// Place an item playing `source` from its start. Returns the new item id.
    pub fn add_item(&mut self, source: AssetId, track: u32, start_time: u64, length: u64) -> ItemId {
        let id = self.next_item_id();
        self.playlist.items.push(AudioItem::new(id, source, track, start_time, length.max(1)));
        id
    }

    /// Register a finished recording (`frames` at `rate`, file at `rel_path`) and place it as an
    /// item at `start` on `track`. Returns the item id.
    pub fn place_take(&mut self, rel_path: &str, name: &str, frames: u64, rate: u32, track: u32, start: u64) -> ItemId {
        let len = frames_to_flicks(frames, rate).max(1);
        let src = self.add_asset(rel_path, name, len);
        let track = track.min(self.playlist.tracks.saturating_sub(1));
        self.add_item(src, track, start, len)
    }

/// Drop an imported file onto the timeline: register (or reuse) the asset and place an item
    /// playing the whole file at `start` on `track`. `track == tracks` (the row below the last lane)
    /// adds a track first. Callers wrap this in one undo step. Returns the item id.
    pub fn drop_audio(&mut self, rel_path: &str, name: &str, len: u64, track: u32, start: u64) -> ItemId {
        if track >= self.playlist.tracks {
            self.playlist.tracks = (self.playlist.tracks + 1).min(64);
        }
        let track = track.min(self.playlist.tracks - 1);
        let src = self.add_asset(rel_path, name, len);
        self.add_item(src, track, start, len.max(1))
    }

    pub fn item(&self, id: ItemId) -> Option<&AudioItem> {
        self.playlist.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut AudioItem> {
        self.playlist.items.iter_mut().find(|i| i.id == id)
    }

    fn source_len(&self, it: &AudioItem) -> u64 {
        self.asset(it.source_id).map_or(0, |a| a.length)
    }

    /// Split item `id` at timeline position `at` (REAPER `S`). The left part keeps the id; the
    /// right part continues exactly where the left stops. Returns the right part's id.
    pub fn split_item(&mut self, id: ItemId, at: u64) -> Option<ItemId> {
        let it = *self.item(id)?;
        let (left, right) = it.split_parts(at, self.next_item_id())?;
        let rid = right.id;
        *self.item_mut(id)? = left;
        self.playlist.items.push(right);
        Some(rid)
    }

    /// What S would split at the edit cursor: (item indices, clip indices). With a selection, only
    /// selected items / clips crossing the cursor; without one, everything crossing it (REAPER
    /// §7.2.1: "To split all items, make sure no item is selected, press S"). Parts shorter than
    /// 1 ms (items) or one pattern step (clips) are never created: the cursor counts as on the edge.
    pub fn split_targets(&self, at: u64, at_tick: u32, sel_items: &[ItemId], sel_clips: &[usize]) -> (Vec<usize>, Vec<usize>) {
        let any_sel = !sel_items.is_empty() || !sel_clips.is_empty();
        let set = id_set(sel_items);
        let items = self
            .playlist
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| !any_sel || set.contains(&it.id))
            .filter(|(_, it)| it.split_parts(at, 0).is_some())
            .map(|(i, _)| i)
            .collect();
        let clips = self
            .playlist
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| !any_sel || sel_clips.contains(i))
            .filter(|(_, c)| {
                let Some(pat) = self.pattern(c.pattern) else { return false };
                let (start, len, step) = (c.start_tick(), c.len_ticks(pat.bars()), pat.step_ticks().max(1));
                at_tick >= start + step && at_tick + step <= start + len
            })
            .map(|(i, _)| i)
            .collect();
        (items, clips)
    }

    /// S: split at the edit cursor (`at` in flicks for items, `at_tick` for pattern clips) — see
    /// [`Self::split_targets`]. One pass; callers wrap it in ONE undo step (and skip the step when
    /// [`Self::split_targets`] finds nothing). Returns the ids of both halves of every split item
    /// and the indices of both halves of every split clip.
    pub fn split_at_cursor(&mut self, at: u64, at_tick: u32, sel_items: &[ItemId], sel_clips: &[usize]) -> (Vec<ItemId>, Vec<usize>) {
        let (items, clips) = self.split_targets(at, at_tick, sel_items, sel_clips);
        let mut next = self.next_item_id();
        let mut out_items = Vec::with_capacity(items.len() * 2);
        let mut rights = Vec::with_capacity(items.len());
        for i in items {
            let it = self.playlist.items[i];
            if let Some((left, right)) = it.split_parts(at, next) {
                next += 1;
                out_items.push(left.id);
                out_items.push(right.id);
                self.playlist.items[i] = left;
                rights.push(right);
            }
        }
        self.playlist.items.extend(rights);
        let mut out_clips = Vec::new();
        for ci in clips {
            if let Some(r) = self.playlist_slice_clip(ci, at_tick) {
                out_clips.push(ci);
                out_clips.push(r);
            }
        }
        (out_items, out_clips)
    }

    /// Split every item in `ids` at every position in `at` that falls inside it (split at grid
    /// lines / at the cursor across a selection). Returns all resulting item ids.
    pub fn split_items_at(&mut self, ids: &[ItemId], at: &[u64]) -> Vec<ItemId> {
        let mut out = Vec::new();
        for &id in ids {
            let mut cur = id;
            out.push(cur);
            let mut cuts: Vec<u64> = at.to_vec();
            cuts.sort_unstable();
            for t in cuts {
                if let Some(r) = self.split_item(cur, t) {
                    out.push(r);
                    cur = r;
                }
            }
        }
        out.retain(|i| self.item(*i).is_some());
        out
    }

    /// Drag the left edge to `new_start`: position and source offset move together, so the
    /// audio stays put in time. Clamped to the source start (unless looping). Returns false if
    /// the item was deleted because it became (nearly) empty.
    pub fn trim_item_left(&mut self, id: ItemId, new_start: u64) -> bool {
        let Some(it) = self.item(id).copied() else { return false };
        let end = it.end_time();
        let mut ns = new_start.min(end);
        if !it.loop_source {
            // Cannot reveal audio before the source start.
            let max_back = if it.rate == 1.0 { it.offset } else { (it.offset as f64 / it.rate) as u64 };
            ns = ns.max(it.start_time.saturating_sub(max_back));
        }
        let it = self.item_mut(id).expect("checked");
        if ns >= it.start_time {
            let d = ns - it.start_time;
            let sd = it.src_dt(d);
            if it.loop_source {
                it.loop_phase = (it.loop_phase + sd) % it.span.max(1);
            } else {
                it.offset += sd;
                it.span = it.span.saturating_sub(sd).max(1);
            }
        } else {
            let d = it.start_time - ns;
            let sd = it.src_dt(d);
            if it.loop_source {
                let span = it.span.max(1);
                it.loop_phase = (it.loop_phase + span - sd % span) % span;
            } else {
                it.offset = it.offset.saturating_sub(sd);
                it.span += sd;
            }
        }
        it.start_time = ns;
        it.length = end - ns;
        self.drop_tiny_items();
        self.item(id).is_some()
    }

    /// Drag the right edge to `new_end`. Without loop_source the item cannot run past the end
    /// of its source (when the source length is known). Returns false if the item was deleted.
    pub fn trim_item_right(&mut self, id: ItemId, new_end: u64) -> bool {
        let Some(it) = self.item(id).copied() else { return false };
        let src_len = self.source_len(&it);
        let mut ne = new_end.max(it.start_time);
        if !it.loop_source && src_len > 0 {
            let avail = src_len.saturating_sub(it.offset);
            let max_len = if it.rate == 1.0 { avail } else { (avail as f64 / it.rate) as u64 };
            ne = ne.min(it.start_time + max_len.max(1));
        }
        let it = self.item_mut(id).expect("checked");
        it.length = ne - it.start_time;
        if !it.loop_source {
            it.span = it.src_dt(it.length).max(1);
        }
        self.drop_tiny_items();
        self.item(id).is_some()
    }

    /// Remove items shorter than [`MIN_ITEM_LEN`] (zero-length after trim → auto-delete).
    fn drop_tiny_items(&mut self) {
        self.playlist.items.retain(|i| i.length >= MIN_ITEM_LEN);
    }

    pub fn set_item_fades(&mut self, id: ItemId, fade_in: u64, fade_out: u64) {
        if let Some(it) = self.item_mut(id) {
            it.fade_in = fade_in.min(it.length);
            it.fade_out = fade_out.min(it.length);
        }
    }

    pub fn set_item_gain(&mut self, id: ItemId, db: f32) {
        if let Some(it) = self.item_mut(id) {
            it.gain_db = if db.is_finite() { db.clamp(GAIN_DB_MIN, GAIN_DB_MAX) } else { GAIN_DB_MIN };
        }
    }

    /// Toggle loop_source. Turning it on makes the current content the loop window.
    pub fn toggle_item_loop(&mut self, id: ItemId) {
        if let Some(it) = self.item_mut(id) {
            if !it.loop_source {
                it.span = it.src_dt(it.length).max(1);
                it.loop_phase = 0;
            }
            it.loop_source = !it.loop_source;
        }
    }

    /// Tape-style rate: the item keeps its source window, so its timeline length scales by
    /// old / new rate (and the pitch changes with it).
    pub fn set_item_rate(&mut self, id: ItemId, rate: f64) {
        if let Some(it) = self.item_mut(id) {
            let r = if rate.is_finite() { rate.clamp(RATE_MIN, RATE_MAX) } else { 1.0 };
            let scale = it.rate / r;
            it.length = ((it.length as f64 * scale).round() as u64).max(1);
            it.fade_in = (it.fade_in as f64 * scale) as u64;
            it.fade_out = (it.fade_out as f64 * scale) as u64;
            it.rate = r;
        }
    }

    pub fn move_items(&mut self, ids: &[ItemId], dt: i64, dtrack: i32) {
        let tracks = self.playlist.tracks.max(1);
        let set = id_set(ids);
        for it in self.playlist.items.iter_mut().filter(|i| set.contains(&i.id)) {
            it.start_time = (it.start_time as i64).saturating_add(dt).max(0) as u64;
            it.track = (it.track as i64 + dtrack as i64).clamp(0, tracks as i64 - 1) as u32;
        }
    }

    pub fn delete_items(&mut self, ids: &[ItemId]) {
        let set = id_set(ids);
        self.playlist.items.retain(|i| !set.contains(&i.id));
    }

    /// Copies of `ids`, with start times relative to the earliest one (clipboard form).
    pub fn copy_items(&self, ids: &[ItemId]) -> Vec<AudioItem> {
        let set = id_set(ids);
        let sel: Vec<AudioItem> = self.playlist.items.iter().filter(|i| set.contains(&i.id)).copied().collect();
        let t0 = sel.iter().map(|i| i.start_time).min().unwrap_or(0);
        let tr0 = sel.iter().map(|i| i.track).min().unwrap_or(0);
        sel.into_iter().map(|i| AudioItem { start_time: i.start_time - t0, track: i.track - tr0, ..i }).collect()
    }

    /// Paste clipboard items at `at` on `track` (+ their relative track). Returns the new ids.
    pub fn paste_items(&mut self, clip: &[AudioItem], at: u64, track: u32) -> Vec<ItemId> {
        let tracks = self.playlist.tracks.max(1);
        let mut ids = Vec::new();
        let mut next = self.next_item_id();
        for c in clip {
            if self.asset(c.source_id).is_none() {
                continue;
            }
            let id = next;
            next += 1;
            self.playlist.items.push(AudioItem { id, start_time: at + c.start_time, track: (track + c.track).min(tracks - 1), ..*c });
            ids.push(id);
        }
        ids
    }

    /// Duplicate the selection to the next grid slot after it (REAPER Ctrl+D): the copies start
    /// `ceil(selection span / grid) · grid` later. Returns the new ids.
    pub fn duplicate_items(&mut self, ids: &[ItemId], grid: u64) -> Vec<ItemId> {
        let set = id_set(ids);
        let sel: Vec<&AudioItem> = self.playlist.items.iter().filter(|i| set.contains(&i.id)).collect();
        let (Some(t0), Some(t1)) = (sel.iter().map(|i| i.start_time).min(), sel.iter().map(|i| i.end_time()).max()) else { return Vec::new() };
        let tr0 = sel.iter().map(|i| i.track).min().unwrap_or(0);
        let g = grid.max(1);
        let shift = (t1 - t0).div_ceil(g) * g;
        let clip = self.copy_items(ids);
        self.paste_items(&clip, t0 + shift, tr0)
    }

    /// Set the item's gain so its loudest sample in the played window reaches −0.1 dBFS
    /// (REAPER "Normalize items" › Peak). `source` is the decoded asset. Silent items are left alone.
    pub fn normalize_item(&mut self, id: ItemId, source: &SampleData) -> bool {
        let Some(it) = self.item(id).copied() else { return false };
        let peak = window_peak(source, &it);
        if peak <= 1e-9 {
            return false;
        }
        self.set_item_gain(id, NORMALIZE_DBFS - 20.0 * peak.log10());
        true
    }

    /// Items migrated from legacy channel audio clips, plus item sanitising (called by `sanitize`).
    pub(crate) fn sanitize_items(&mut self) {
        // Legacy gap-50 audio clips → items (one audio clip type on the playlist).
        let legacy = std::mem::take(&mut self.playlist.audio_clips);
        for a in legacy {
            let Some(ch) = self.channel(a.channel) else { continue };
            let Some(path) = ch.sample_path().map(str::to_string) else { continue };
            let (name, vol) = (ch.name.clone(), ch.volume);
            let src = self.add_asset(&path, &name, 0);
            let (start, len) = (ticks_to_flicks(a.start as f64, self.bpm), ticks_to_flicks(a.length as f64, self.bpm).max(1));
            let id = self.add_item(src, a.track, start, len);
            let db = if vol > 0.0 { 20.0 * vol.log10() } else { GAIN_DB_MIN };
            self.set_item_gain(id, db);
        }
        let asset_ids: Vec<AssetId> = self.assets.iter().map(|a| a.id).collect();
        self.playlist.items.retain(|i| asset_ids.contains(&i.source_id));
        let max_track = self.playlist.tracks.saturating_sub(1);
        let mut seen = std::collections::BTreeSet::new();
        let mut next = self.next_item_id();
        for it in &mut self.playlist.items {
            it.sanitize();
            it.track = it.track.min(max_track);
            if !seen.insert(it.id) {
                it.id = next;
                seen.insert(next);
                next += 1;
            }
        }
    }

    /// Timeline end of the last item in flicks (0 if none).
    pub fn items_end(&self) -> u64 {
        self.playlist.items.iter().map(|i| i.end_time()).max().unwrap_or(0)
    }
}

/// Hash set of ids (selections can hold thousands of items).
pub fn id_set(ids: &[ItemId]) -> std::collections::HashSet<ItemId> {
    ids.iter().copied().collect()
}

/// Loudest absolute sample of the item's played source window (before gain and fades).
pub fn window_peak(src: &SampleData, it: &AudioItem) -> f32 {
    let (w0, wlen) = it.source_window();
    let sr = src.sample_rate.max(1) as u128;
    let a = (w0 as u128 * sr / TIME_BASE as u128) as usize;
    let b = ((w0 as u128 + wlen as u128) * sr).div_ceil(TIME_BASE as u128) as usize;
    let ch = src.channels.max(1);
    let (a, b) = (a.min(src.frames()), b.min(src.frames()));
    src.data[a * ch..b * ch].iter().fold(0.0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m })
}

// ---------------------------------------------------------------------------------------------
// Compiled form + per-sample DSP (used by the realtime engine and offline render).

/// An item ready for the engine: source data plus precomputed gain and effective fades.
#[derive(Clone, Debug)]
pub struct ItemRt {
    pub source: Arc<SampleData>,
    /// Playlist track (its bus and effect chain).
    pub track: u32,
    pub start: u64,
    pub end: u64,
    pub offset: u64,
    pub span: u64,
    pub phase: u64,
    pub looping: bool,
    pub rate: f64,
    pub gain: f32,
    pub fade_in: u64,
    pub fade_out: u64,
    pub in_shape: FadeShape,
    pub out_shape: FadeShape,
}

impl ItemRt {
    pub fn new(it: &AudioItem, source: Arc<SampleData>) -> Self {
        let (fade_in, fade_out) = it.effective_fades();
        ItemRt {
            source,
            track: it.track,
            start: it.start_time,
            end: it.end_time(),
            offset: it.offset,
            span: it.span.max(1),
            phase: it.loop_phase,
            looping: it.loop_source,
            rate: it.rate,
            gain: db_to_gain(it.gain_db),
            fade_in,
            fade_out,
            in_shape: it.fade_in_shape,
            out_shape: it.fade_out_shape,
        }
    }

    /// Stereo output at timeline time `t` (flicks); silence outside the item.
    /// Pure integer source addressing (exact across splits), linear interpolation between frames.
    #[inline]
    pub fn sample_at(&self, t: u64) -> [f32; 2] {
        if t < self.start || t >= self.end || self.gain == 0.0 {
            return [0.0, 0.0];
        }
        let rel = t - self.start;
        let mut src_rel = if self.rate == 1.0 { rel } else { (rel as f64 * self.rate) as u64 };
        if self.looping {
            src_rel = (src_rel + self.phase) % self.span;
        }
        let src_t = self.offset as u128 + src_rel as u128;
        let s = &*self.source;
        let num = src_t * s.sample_rate as u128;
        let idx = (num / TIME_BASE as u128) as usize;
        let rem = (num % TIME_BASE as u128) as u64;
        let (l0, r0) = s.frame(idx);
        let (l, r) = if rem == 0 {
            (l0, r0)
        } else {
            let f = (rem as f64 / TIME_BASE as f64) as f32;
            let (l1, r1) = s.frame(idx + 1);
            (l0 + (l1 - l0) * f, r0 + (r1 - r0) * f)
        };
        let mut g = self.gain;
        if rel < self.fade_in {
            g *= self.in_shape.curve(rel as f32 / self.fade_in as f32);
        }
        let left = self.end - t;
        if left <= self.fade_out {
            // The last frame inside the item is the quietest, the first frame after it silent.
            g *= self.out_shape.curve((left - 1) as f32 / self.fade_out as f32);
        }
        [l * g, r * g]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj_with_item(len_s: f64) -> (Project, ItemId) {
        let mut p = Project::empty();
        let src = p.add_asset("assets/a.wav", "a", secs(10.0));
        let id = p.add_item(src, 0, secs(1.0), secs(len_s));
        (p, id)
    }

    #[test]
    fn split_conserves_offsets_and_lengths() {
        let (mut p, id) = proj_with_item(5.0);
        let r = p.split_item(id, secs(3.0)).unwrap();
        let (a, b) = (*p.item(id).unwrap(), *p.item(r).unwrap());
        assert_eq!((a.length, b.length), (secs(2.0), secs(3.0)));
        assert_eq!(a.length + b.length, secs(5.0));
        assert_eq!(b.offset, a.offset + a.length);
        assert_eq!(b.start_time, a.end_time());
        assert!(p.split_item(id, secs(1.0)).is_none(), "split at the edge is a no-op");
    }

    #[test]
    fn left_trim_moves_offset_and_clamps_to_source_start() {
        let (mut p, id) = proj_with_item(5.0);
        assert!(p.trim_item_left(id, secs(1.5)));
        let it = *p.item(id).unwrap();
        assert_eq!((it.start_time, it.offset, it.length), (secs(1.5), secs(0.5), secs(4.5)));
        // Dragging back past the source start stops at offset 0.
        p.trim_item_left(id, 0);
        let it = *p.item(id).unwrap();
        assert_eq!((it.start_time, it.offset, it.length), (secs(1.0), 0, secs(5.0)));
        // Right trim cannot exceed the 10 s source.
        p.trim_item_right(id, secs(30.0));
        assert_eq!(p.item(id).unwrap().length, secs(10.0));
    }

    #[test]
    fn trim_to_zero_deletes() {
        let (mut p, id) = proj_with_item(5.0);
        assert!(!p.trim_item_right(id, secs(1.0)));
        assert!(p.playlist.items.is_empty());
    }

    #[test]
    fn fades_scale_to_fit_short_items() {
        let (mut p, id) = proj_with_item(1.0);
        p.item_mut(id).unwrap().fade_in = secs(0.75);
        p.item_mut(id).unwrap().fade_out = secs(0.75);
        let (fi, fo) = p.item(id).unwrap().effective_fades();
        assert_eq!(fi + fo, secs(1.0));
        assert_eq!(fi, fo);
    }

    #[test]
    fn duplicate_goes_to_next_grid_slot() {
        let (mut p, id) = proj_with_item(1.5);
        let ids = p.duplicate_items(&[id], secs(1.0));
        assert_eq!(p.item(ids[0]).unwrap().start_time, secs(3.0));
    }

    #[test]
    fn loop_toggle_and_looped_split_keep_the_window() {
        let (mut p, id) = proj_with_item(1.0);
        p.toggle_item_loop(id);
        p.trim_item_right(id, secs(5.0));
        let it = *p.item(id).unwrap();
        assert_eq!((it.span, it.length), (secs(1.0), secs(4.0)));
        let r = p.split_item(id, secs(2.5)).unwrap();
        let b = *p.item(r).unwrap();
        assert_eq!((b.offset, b.span, b.loop_phase), (0, secs(1.0), secs(0.5)));
    }

    #[test]
    fn legacy_audio_clips_migrate_to_items() {
        let j = r#"{"bpm":120,"channels":[{"id":1,"name":"loop","kind":{"type":"sampler","path":"loop.wav"},"volume":0.5}],
            "playlist":{"audio_clips":[{"channel":1,"track":2,"start":384,"length":192}]}}"#;
        let p = Project::from_json(j).unwrap();
        assert!(p.playlist.audio_clips.is_empty());
        let it = p.playlist.items[0];
        assert_eq!((it.track, it.start_time, it.length), (2, secs(2.0), secs(1.0)));
        assert!((it.gain_db + 6.02).abs() < 0.01);
        assert_eq!(p.asset(it.source_id).unwrap().path, "loop.wav");
        assert!(!p.to_json().contains("audio_clips"));
    }

    #[test]
    fn fade_curves() {
        assert_eq!(FadeShape::Linear.curve(0.5), 0.5);
        assert!((FadeShape::EqualPower.curve(0.5) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
        assert_eq!(FadeShape::EqualPower.curve(1.0), 1.0);
        assert_eq!(db_to_gain(GAIN_DB_MIN), 0.0);
    }
}
