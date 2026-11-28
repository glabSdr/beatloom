//! Typed playlist clipboard: audio items and pattern clips as deep copies.
//!
//! The clipboard is a snapshot of data, never references. It also carries copies of the assets
//! and patterns its contents use, so a paste still works after the originals were edited or
//! deleted (a deleted asset comes back as an asset whose file may show "missing"). Items keep
//! their absolute tracks and their offsets relative to the earliest selected start.

use crate::items::{flicks_to_ticks, ticks_to_flicks, Asset, AudioItem, ItemId};
use crate::model::{Clip, Pattern, Project};

/// A copied pattern clip, its start relative to the clipboard origin in (fractional) ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipCopy {
    pub clip: Clip,
    pub rel_ticks: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemClipboard {
    /// Items with `start_time` relative to the origin (flicks).
    pub items: Vec<AudioItem>,
    pub clips: Vec<ClipCopy>,
    /// Snapshots of every asset / pattern referenced above.
    pub assets: Vec<Asset>,
    pub patterns: Vec<Pattern>,
}

impl ItemClipboard {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.clips.is_empty()
    }
    pub fn len(&self) -> usize {
        self.items.len() + self.clips.len()
    }
}

impl Project {
    /// Timeline span (flicks) of a selection of items and pattern clips (by index).
    pub fn selection_bounds(&self, items: &[ItemId], clips: &[usize]) -> Option<(u64, u64)> {
        let set = crate::items::id_set(items);
        let spans = self
            .playlist
            .items
            .iter()
            .filter(|i| set.contains(&i.id))
            .map(|i| (i.start_time, i.end_time()))
            .chain(clips.iter().filter_map(|&ci| {
                let c = self.playlist.clips.get(ci)?;
                let bars = self.pattern(c.pattern)?.bars();
                Some((ticks_to_flicks(c.start_tick() as f64, self.bpm), ticks_to_flicks((c.start_tick() + c.len_ticks(bars)) as f64, self.bpm)))
            }));
        spans.fold(None, |acc, (a, b)| Some(acc.map_or((a, b), |(x, y): (u64, u64)| (x.min(a), y.max(b)))))
    }

    /// Deep-copy the selection.
    pub fn copy_selection(&self, items: &[ItemId], clips: &[usize]) -> ItemClipboard {
        let Some((origin, _)) = self.selection_bounds(items, clips) else { return ItemClipboard::default() };
        let set = crate::items::id_set(items);
        let mut cb = ItemClipboard::default();
        for it in self.playlist.items.iter().filter(|i| set.contains(&i.id)) {
            cb.items.push(AudioItem { start_time: it.start_time - origin, ..*it });
            if let Some(a) = self.asset(it.source_id) {
                if !cb.assets.iter().any(|x| x.id == a.id) {
                    cb.assets.push(a.clone());
                }
            }
        }
        let origin_ticks = flicks_to_ticks(origin, self.bpm);
        let mut seen = std::collections::BTreeSet::new();
        for &ci in clips {
            if !seen.insert(ci) {
                continue;
            }
            let Some(c) = self.playlist.clips.get(ci) else { continue };
            cb.clips.push(ClipCopy { clip: *c, rel_ticks: c.start_tick() as f64 - origin_ticks });
            if let Some(p) = self.pattern(c.pattern) {
                if !cb.patterns.iter().any(|x| x.id == p.id) {
                    cb.patterns.push(p.clone());
                }
            }
        }
        cb
    }

    /// Delete items and pattern clips (clip indices may be in any order).
    pub fn delete_selection(&mut self, items: &[ItemId], clips: &[usize]) {
        self.delete_items(items);
        let mut idx: Vec<usize> = clips.to_vec();
        idx.sort_unstable();
        idx.dedup();
        for ci in idx.into_iter().rev() {
            if ci < self.playlist.clips.len() {
                self.playlist.clips.remove(ci);
            }
        }
    }

    /// Paste at `at` (flicks): same tracks, relative offsets preserved. Missing assets / patterns
    /// are restored from the clipboard's snapshots. Returns the new item ids and clip indices.
    pub fn paste_clipboard(&mut self, cb: &ItemClipboard, at: u64) -> (Vec<ItemId>, Vec<usize>) {
        let max_track = self.playlist.tracks.saturating_sub(1);
        // Assets: reuse by id or path, else restore the snapshot.
        let mut asset_map = std::collections::HashMap::new();
        for a in &cb.assets {
            let id = match self.assets.iter().find(|x| x.id == a.id && x.path == a.path).or_else(|| self.assets.iter().find(|x| x.path == a.path)) {
                Some(x) => x.id,
                None => {
                    let id = if self.asset(a.id).is_none() { a.id } else { self.next_asset_id() };
                    self.assets.push(Asset { id, ..a.clone() });
                    id
                }
            };
            asset_map.insert(a.id, id);
        }
        let mut pattern_map = std::collections::HashMap::new();
        for p in &cb.patterns {
            let id = if self.pattern(p.id).is_some() {
                p.id
            } else {
                let id = self.next_pattern_id();
                let name = self.unique_pattern_name(&p.name);
                self.patterns.push(Pattern { id, name, ..p.clone() });
                id
            };
            pattern_map.insert(p.id, id);
        }
        let mut new_items = Vec::new();
        let mut next = self.next_item_id();
        for it in &cb.items {
            let Some(&src) = asset_map.get(&it.source_id) else { continue };
            self.playlist.items.push(AudioItem { id: next, source_id: src, start_time: at + it.start_time, track: it.track.min(max_track), ..*it });
            new_items.push(next);
            next += 1;
        }
        let at_ticks = flicks_to_ticks(at, self.bpm);
        let mut new_clips = Vec::new();
        for cc in &cb.clips {
            let Some(&pat) = pattern_map.get(&cc.clip.pattern) else { continue };
            let mut c = Clip { pattern: pat, track: cc.clip.track.min(max_track), ..cc.clip };
            c.set_start_tick((at_ticks + cc.rel_ticks).round().max(0.0) as u32);
            self.playlist.clips.push(c);
            new_clips.push(self.playlist.clips.len() - 1);
        }
        (new_items, new_clips)
    }

    /// Ctrl+D: a copy placed immediately after the selection's end, on the same tracks.
    pub fn duplicate_selection(&mut self, items: &[ItemId], clips: &[usize]) -> (Vec<ItemId>, Vec<usize>) {
        let Some((_, end)) = self.selection_bounds(items, clips) else { return (Vec::new(), Vec::new()) };
        let cb = self.copy_selection(items, clips);
        self.paste_clipboard(&cb, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::secs;
    use crate::model::History;
    use crate::time::TICKS_PER_BAR;

    /// 120 BPM: one bar = 2 s.
    fn proj() -> (Project, ItemId, ItemId) {
        let mut p = Project::empty();
        let src = p.add_asset("assets/a.wav", "a", secs(10.0));
        let a = p.add_item(src, 0, secs(2.0), secs(1.0)); // track 1, bar 2
        let b = p.add_item(src, 2, secs(3.0), secs(1.0)); // track 3, half a bar later
        (p, a, b)
    }

    #[test]
    fn copy_paste_at_bar_8_keeps_tracks_and_offsets_and_undoes_in_one_step() {
        let (mut p, a, b) = proj();
        let cb = p.copy_selection(&[a, b], &[]);
        assert_eq!(cb.len(), 2);
        let mut h: History<Project> = History::new(100);
        let before = p.to_json();
        h.push("paste", p.clone(), 0);
        let bar8 = ticks_to_flicks((7 * TICKS_PER_BAR) as f64, p.bpm); // ruler bar 8
        let (ids, _) = p.paste_clipboard(&cb, bar8);
        let (na, nb) = (*p.item(ids[0]).unwrap(), *p.item(ids[1]).unwrap());
        assert_eq!((na.track, na.start_time), (0, bar8), "track 1 at bar 8");
        assert_eq!((nb.track, nb.start_time), (2, bar8 + secs(1.0)), "track 3, same relative offset");
        assert_eq!(p.playlist.items.len(), 4);
        p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), before, "one undo removes both");
    }

    #[test]
    fn cut_then_paste_is_two_steps_and_the_clipboard_is_a_snapshot() {
        let (mut p, a, b) = proj();
        let mut h: History<Project> = History::new(100);
        let s0 = p.to_json();
        // Cut = copy + delete in ONE step.
        h.push("cut", p.clone(), 0);
        let cb = p.copy_selection(&[a], &[]);
        p.delete_selection(&[a], &[]);
        let s1 = p.to_json();
        // An edit in between: the remaining item changes, the asset is even deleted.
        h.push("edit", p.clone(), 10_000);
        p.set_item_gain(b, -12.0);
        p.assets.clear();
        p.playlist.items.clear();
        let s2 = p.to_json();
        h.push("paste", p.clone(), 20_000);
        let (ids, _) = p.paste_clipboard(&cb, secs(20.0));
        let it = *p.item(ids[0]).unwrap();
        assert_eq!(it.gain_db, 0.0, "snapshot, not a reference");
        assert_eq!(p.asset(it.source_id).unwrap().path, "assets/a.wav", "deleted asset restored from the snapshot");
        p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), s2);
        p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), s1);
        p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), s0, "undoing the cut brings the item back");
    }

    #[test]
    fn duplicate_lands_right_after_the_selection_end() {
        let (mut p, a, b) = proj();
        // Selection spans 2 s .. 4 s (= bars 2–3 at 120 BPM: a 1-bar span here).
        let (ids, _) = p.duplicate_selection(&[a, b], &[]);
        let (da, db) = (*p.item(ids[0]).unwrap(), *p.item(ids[1]).unwrap());
        assert_eq!((da.track, da.start_time), (0, secs(4.0)));
        assert_eq!((db.track, db.start_time), (2, secs(5.0)));
    }

    #[test]
    fn pattern_clips_ride_along_in_the_same_clipboard() {
        let (mut p, a, _) = proj();
        p.playlist.clips.push(Clip { pattern: 1, track: 1, start_bar: 1, ..Clip::default() }); // bar 2 = 2 s
        p.playlist.clips.push(Clip { pattern: 1, track: 4, start_bar: 2, ..Clip::default() }); // 2-bar sel: bars 2–3
        let cb = p.copy_selection(&[a], &[0, 1]);
        assert_eq!((cb.items.len(), cb.clips.len()), (1, 2));
        // Duplicate a 2-bar selection: copies start right at its end, same tracks.
        let (_, clips) = p.duplicate_selection(&[a], &[0, 1]);
        let starts: Vec<(u32, u32)> = clips.iter().map(|&i| (p.playlist.clips[i].track, p.playlist.clips[i].start_tick())).collect();
        assert_eq!(starts, vec![(1, 3 * TICKS_PER_BAR), (4, 4 * TICKS_PER_BAR)]);
        // A deleted pattern is restored from the snapshot on paste.
        let cb = p.copy_selection(&[], &[0]);
        p.playlist.clips.clear();
        p.patterns.retain(|x| x.id != 1);
        p.patterns.push(Pattern::new(9, "Other"));
        let (_, new) = p.paste_clipboard(&cb, 0);
        let pid = p.playlist.clips[new[0]].pattern;
        assert!(p.pattern(pid).is_some());
        // Cut all then undo: everything is back.
        let mut h: History<Project> = History::new(10);
        let snap = p.to_json();
        h.push("cut", p.clone(), 0);
        let all_items: Vec<ItemId> = p.playlist.items.iter().map(|i| i.id).collect();
        let all_clips: Vec<usize> = (0..p.playlist.clips.len()).collect();
        p.delete_selection(&all_items, &all_clips);
        assert!(p.playlist.is_empty());
        assert_eq!(h.undo(p).unwrap().to_json(), snap);
    }

    #[test]
    fn empty_selection_and_empty_clipboard_are_no_ops() {
        let (mut p, _, _) = proj();
        let cb = p.copy_selection(&[], &[]);
        assert!(cb.is_empty());
        let before = p.to_json();
        assert_eq!(p.paste_clipboard(&cb, secs(5.0)), (vec![], vec![]));
        assert_eq!(p.to_json(), before);
        assert_eq!(p.duplicate_selection(&[], &[]), (vec![], vec![]));
    }

    #[test]
    fn selection_across_fifty_tracks() {
        let mut p = Project::empty();
        p.playlist.tracks = 64;
        let src = p.add_asset("assets/a.wav", "a", secs(1.0));
        let ids: Vec<ItemId> = (0..50).map(|t| p.add_item(src, t, secs(t as f64 * 0.1), secs(0.5))).collect();
        let cb = p.copy_selection(&ids, &[]);
        let (new, _) = p.paste_clipboard(&cb, secs(100.0));
        let tracks: Vec<u32> = new.iter().map(|i| p.item(*i).unwrap().track).collect();
        assert_eq!(tracks, (0..50).collect::<Vec<_>>());
    }
}
