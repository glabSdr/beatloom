//! Executes routed keyboard actions (`keys::route`) against the active editor.
//! Clipboard operations are separate undo steps (`Studio::edit_step`); selection is not undoable.

use beatloom_core::items::{ticks_to_flicks, ItemId};
use dioxus::prelude::*;
use beatloom_core::time::{clamp_bpm, PITCH_MAX, PITCH_MIN, PPQ, TICKS_PER_BAR};

use crate::keys::{Action, Editor};
use crate::state::{Modal, Studio, View};

pub fn editor(s: Studio) -> Editor {
    match s.ui.peek().view {
        View::Rack => Editor::Rack,
        View::PianoRoll => Editor::PianoRoll,
        View::Playlist => Editor::Playlist,
    }
}

fn secs_per_tick(bpm: f64) -> f64 {
    60.0 / (clamp_bpm(bpm) * PPQ as f64)
}

/// Playlist extents: (seconds of content, lane height px).
pub fn playlist_content(s: Studio) -> (f64, f64) {
    let p = s.project.peek();
    let songs = p.song_bars() as f64 * TICKS_PER_BAR as f64 * secs_per_tick(p.bpm);
    let items = beatloom_core::items::to_secs(p.items_end());
    (songs.max(items), p.playlist.tracks as f64 * crate::views::playlist::TRACK_H)
}

/// Piano-roll extents: the pattern plus one bar, all pitch rows.
pub fn piano_content(s: Studio) -> (f64, f64) {
    let p = s.project.peek();
    let bars = p.pattern(s.current_pattern()).map(|pt| pt.bars()).unwrap_or(1) + 1;
    (bars as f64 * TICKS_PER_BAR as f64 * secs_per_tick(p.bpm), (PITCH_MAX - PITCH_MIN + 1) as f64 * crate::views::piano_roll::ROW_H)
}

/// Run an action. Returns true when it did something.
pub fn dispatch(s: Studio, a: Action) -> bool {
    let mut ui = s.ui;
    match a {
        Action::PlayStop => s.toggle_play(),
        Action::Escape => escape(s),
        Action::Save => crate::files::save(s),
        Action::SaveAs => ui.write().modal = Modal::SaveAs,
        Action::Undo => s.undo(),
        Action::Redo => s.redo(),
        Action::Record => crate::recording::toggle_record(s),
        Action::Open => ui.write().modal = Modal::Open,
        Action::Export => ui.write().modal = Modal::Export,
        Action::New => crate::files::new_project(s),
        Action::ShowRack => ui.write().view = View::Rack,
        Action::ShowPiano => ui.write().view = View::PianoRoll,
        Action::ShowPlaylist => ui.write().view = View::Playlist,
        Action::ToggleSongMode => {
            let m = !ui.peek().song_mode;
            ui.write().song_mode = m;
        }
        Action::Metronome => {
            let m = !ui.peek().metronome;
            ui.write().metronome = m;
        }
        Action::Help => ui.write().modal = Modal::Help,
        Action::ToggleMixer => {
            let open = ui.peek().mixer_open;
            ui.write().mixer_open = !open;
        }
        Action::ToggleFretboard => {
            let open = ui.peek().fretboard_open;
            ui.write().fretboard_open = !open;
        }
        Action::ZoomIn | Action::ZoomOut | Action::ZoomReset | Action::ZoomFit | Action::Home | Action::End | Action::PageBack | Action::PageForward => {
            return nav_key(s, a);
        }
        Action::Split => crate::views::items::split_at_cursor(s),
        Action::CursorBack | Action::CursorForward | Action::CursorBarBack | Action::CursorBarForward => move_cursor(s, a),
        Action::SplitGrid => crate::views::items::split_at_grid(s),
        Action::Copy | Action::Cut | Action::Paste | Action::Duplicate | Action::SelectAll | Action::Delete => {
            return match editor(s) {
                Editor::Playlist => playlist_clipboard(s, a),
                Editor::PianoRoll => piano_clipboard(s, a),
                Editor::Rack => false,
            };
        }
    }
    true
}

/// Keyboard moves of the edit cursor (playlist), clamped to [0, project end]; the view scrolls
/// to keep the cursor visible.
fn move_cursor(s: Studio, a: Action) {
    let (end, _) = playlist_content(s);
    let bpm = s.project.peek().bpm;
    let snap = s.ui.peek().playlist_snap;
    let c = *s.cursor.peek();
    let next = match a {
        Action::CursorBack => c.step(false, snap, bpm, end),
        Action::CursorForward => c.step(true, snap, bpm, end),
        Action::CursorBarBack => c.bar_step(false, bpm, end),
        Action::CursorBarForward => c.bar_step(true, bpm, end),
        _ => return,
    };
    s.set_cursor(next, true);
    reveal_cursor(s);
}

/// Scroll the playlist so the edit cursor is on screen.
fn reveal_cursor(s: Studio) {
    let t = s.cursor.peek().secs;
    let mut nav = s.nav_pl;
    let (secs, h) = playlist_content(s);
    let n = *nav.peek();
    let (t0, t1) = n.view.visible(n.w);
    if t < t0 || t > t1 {
        let mut v = n.view;
        v.scroll_x = (t - 0.25 * n.w / v.zoom_x).max(0.0);
        let b = beatloom_core::nav::Bounds { content_secs: secs, content_h: h, viewport_w: n.w, viewport_h: n.h };
        nav.write().view = beatloom_core::nav::clamp_scroll(v, &b);
    }
}

fn nav_key(s: Studio, a: Action) -> bool {
    // Home / End in the playlist also move the edit cursor to the project start / end.
    if editor(s) == Editor::Playlist && matches!(a, Action::Home | Action::End) {
        let (end, _) = playlist_content(s);
        let c = if a == Action::Home { beatloom_core::cursor::EditCursor::home() } else { beatloom_core::cursor::EditCursor::end(end) };
        s.set_cursor(c, true);
    }
    match editor(s) {
        Editor::Playlist => {
            let (secs, h) = playlist_content(s);
            let mut n = s.nav_pl;
            let done = n.write().key(a, secs, h);
            done
        }
        Editor::PianoRoll => {
            let (secs, h) = piano_content(s);
            let mut n = s.nav_pr;
            let done = n.write().key(a, secs, h);
            done
        }
        Editor::Rack => false,
    }
}

/// Escape: deselect in the active editor; with nothing selected, stop the transport.
fn escape(s: Studio) {
    let mut ui = s.ui;
    match editor(s) {
        Editor::Playlist if !ui.peek().selected_items.is_empty() || !ui.peek().selected_clips.is_empty() || ui.peek().selected_clip.is_some() => {
            let mut u = ui.write();
            u.selected_items.clear();
            u.selected_clips.clear();
            u.selected_clip = None;
        }
        Editor::PianoRoll if !s.note_sel.peek().is_empty() => {
            let mut n = s.note_sel;
            n.write().clear();
        }
        _ => s.stop(),
    }
}

/// Playlist selection: live item ids and in-range clip indices (the primary clip included).
pub fn playlist_selection(s: Studio) -> (Vec<ItemId>, Vec<usize>) {
    let items = crate::views::items::live_selection(s);
    let n = s.project.peek().playlist.clips.len();
    let ui = s.ui.peek();
    let mut clips: Vec<usize> = ui.selected_clips.iter().copied().chain(ui.selected_clip).filter(|i| *i < n).collect();
    clips.sort_unstable();
    clips.dedup();
    (items, clips)
}

fn set_playlist_selection(s: Studio, items: Vec<ItemId>, clips: Vec<usize>) {
    let mut ui = s.ui;
    let mut u = ui.write();
    u.selected_clip = clips.first().copied();
    u.selected_clips = clips;
    u.selected_items = items;
}

/// Paste position: always the edit cursor, never the playhead (two-cursor model).
fn paste_tick(s: Studio) -> u32 {
    s.cursor_tick().round().max(0.0) as u32
}

fn playlist_clipboard(s: Studio, a: Action) -> bool {
    let (items, clips) = playlist_selection(s);
    let has_sel = !items.is_empty() || !clips.is_empty();
    match a {
        Action::Copy if has_sel => {
            let cb = s.project.peek().copy_selection(&items, &clips);
            let n = cb.len();
            let mut ui = s.ui;
            ui.write().item_clipboard = cb;
            s.notify(format!("Copied {n} clip{}", if n == 1 { "" } else { "s" }), false);
        }
        Action::Cut if has_sel => {
            let mut cb = Default::default();
            s.edit_step("Cut", |p| {
                cb = p.copy_selection(&items, &clips);
                p.delete_selection(&items, &clips);
            });
            let mut ui = s.ui;
            ui.write().item_clipboard = cb;
            set_playlist_selection(s, Vec::new(), Vec::new());
        }
        Action::Paste => {
            let cb = s.ui.peek().item_clipboard.clone();
            if cb.is_empty() {
                return false; // empty clipboard: silently nothing
            }
            let at = { let bpm = s.project.peek().bpm; ticks_to_flicks(paste_tick(s) as f64, bpm) };
            let mut out = (Vec::new(), Vec::new());
            s.edit_step("Paste", |p| out = p.paste_clipboard(&cb, at));
            set_playlist_selection(s, out.0, out.1);
        }
        Action::Duplicate if has_sel => {
            let mut out = (Vec::new(), Vec::new());
            s.edit_step("Duplicate", |p| out = p.duplicate_selection(&items, &clips));
            set_playlist_selection(s, out.0, out.1);
        }
        Action::SelectAll => {
            let p = s.project.peek();
            let all_items = p.playlist.items.iter().map(|i| i.id).collect();
            let all_clips = (0..p.playlist.clips.len()).collect();
            drop(p);
            set_playlist_selection(s, all_items, all_clips);
        }
        Action::Delete if has_sel => {
            s.edit_step("Delete", |p| p.delete_selection(&items, &clips));
            set_playlist_selection(s, Vec::new(), Vec::new());
        }
        _ => return false,
    }
    true
}

fn piano_clipboard(s: Studio, a: Action) -> bool {
    let Some(ch) = s.selected_channel() else { return false };
    let pat = s.current_pattern();
    let sel: Vec<usize> = s.note_sel.peek().clone();
    let mut note_sel = s.note_sel;
    let mut ui = s.ui;
    match a {
        Action::Copy if !sel.is_empty() => {
            let clip = s.project.peek().pattern(pat).map(|pt| pt.copy_notes(&sel)).unwrap_or_default();
            ui.write().note_clipboard = clip;
        }
        Action::Cut if !sel.is_empty() => {
            let mut clip = Vec::new();
            s.edit_step("Cut notes", |p| {
                if let Some(pt) = p.pattern_mut(pat) {
                    clip = pt.copy_notes(&sel);
                    pt.delete_notes(&sel);
                }
            });
            ui.write().note_clipboard = clip;
            note_sel.set(Vec::new());
        }
        Action::Paste => {
            let clip = ui.peek().note_clipboard.clone();
            if clip.is_empty() {
                return false;
            }
            let at = {
                let (tick, playing) = *s.transport.peek();
                let len = s.project.peek().pattern(pat).map(|pt| pt.length_ticks()).unwrap_or(TICKS_PER_BAR).max(1);
                if playing && !ui.peek().song_mode { tick.max(0.0) as u32 % len } else { *s.note_cursor.peek() }
            };
            let mut new = Vec::new();
            s.edit_step("Paste notes", |p| if let Some(pt) = p.pattern_mut(pat) { new = pt.paste_notes(&clip, at, ch) });
            note_sel.set(new);
        }
        Action::Duplicate if !sel.is_empty() => {
            let mut new = Vec::new();
            s.edit_step("Duplicate notes", |p| if let Some(pt) = p.pattern_mut(pat) { new = pt.duplicate_notes(&sel, 1) });
            note_sel.set(new);
        }
        Action::SelectAll => {
            let all: Vec<usize> = s.project.peek().pattern(pat).map(|pt| pt.notes.iter().enumerate().filter(|(_, n)| n.channel == ch).map(|(i, _)| i).collect()).unwrap_or_default();
            note_sel.set(all);
        }
        Action::Delete if !sel.is_empty() => {
            s.edit_step("Delete notes", |p| if let Some(pt) = p.pattern_mut(pat) { pt.delete_notes(&sel) });
            note_sel.set(Vec::new());
        }
        _ => return false,
    }
    true
}
