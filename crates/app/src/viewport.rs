//! Per-editor viewport state (Playlist, Piano Roll) on top of `core::nav`, plus the pure parts
//! of input plumbing: wheel events, middle-drag pan, navigation keys and the culled render list.
//! Everything here is in CSS pixels relative to the editor's timeline area.

use beatloom_core::items::{to_secs, AudioItem};
use beatloom_core::nav::{self, Bounds, DeltaMode, View, WheelAction};

use crate::keys::Action;

/// An in-progress middle-button pan: where it started and the view at that moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PanDrag {
    pub x0: f64,
    pub y0: f64,
    pub view0: View,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NavState {
    pub view: View,
    /// Timeline area size (px) and its top-left corner in client coordinates.
    pub w: f64,
    pub h: f64,
    pub origin: (f64, f64),
    pub pan: Option<PanDrag>,
    /// Default zoom (Ctrl+0).
    pub default_zoom: f64,
}

impl NavState {
    pub fn new(default_zoom: f64) -> Self {
        NavState { view: View::new(default_zoom), w: 1200.0, h: 400.0, origin: (0.0, 0.0), pan: None, default_zoom }
    }

    fn bounds(&self, content_secs: f64, content_h: f64) -> Bounds {
        Bounds { content_secs, content_h, viewport_w: self.w, viewport_h: self.h }
    }

    /// A wheel event at client position `client_x` over the timeline area.
    #[allow(clippy::too_many_arguments)]
    pub fn wheel(&mut self, dx: f64, dy: f64, mode: DeltaMode, ctrl: bool, shift: bool, client_x: f64, content_secs: f64, content_h: f64) {
        let v = match nav::wheel_action(dx, dy, mode, ctrl, shift, self.w) {
            WheelAction::Zoom { factor } => nav::zoom_at(self.view, client_x - self.origin.0, factor),
            WheelAction::Scroll { dx, dy } => nav::scroll_by(self.view, dx, dy),
        };
        self.view = nav::clamp_scroll(v, &self.bounds(content_secs, content_h));
    }

    pub fn start_pan(&mut self, client_x: f64, client_y: f64) {
        self.pan = Some(PanDrag { x0: client_x, y0: client_y, view0: self.view });
    }

    /// Returns false when no pan is active.
    pub fn pan_to(&mut self, client_x: f64, client_y: f64, content_secs: f64, content_h: f64) -> bool {
        let Some(p) = self.pan else { return false };
        let v = nav::pan(p.view0, client_x - p.x0, client_y - p.y0);
        self.view = nav::clamp_scroll(v, &self.bounds(content_secs, content_h));
        true
    }

    pub fn end_pan(&mut self) {
        self.pan = None;
    }

    /// Navigation keys. Returns true when `a` was a navigation action.
    pub fn key(&mut self, a: Action, content_secs: f64, content_h: f64) -> bool {
        let v = self.view;
        let v = match a {
            Action::ZoomIn => nav::zoom_at(v, self.w / 2.0, nav::ZOOM_STEP),
            Action::ZoomOut => nav::zoom_at(v, self.w / 2.0, 1.0 / nav::ZOOM_STEP),
            Action::ZoomReset => nav::zoom_at(v, self.w / 2.0, self.default_zoom / v.zoom_x),
            Action::ZoomFit => nav::fit(v, content_secs, self.w),
            Action::Home => nav::home(v),
            Action::End => nav::end(v, content_secs, self.w),
            Action::PageBack => nav::page(v, self.w, false),
            Action::PageForward => nav::page(v, self.w, true),
            _ => return false,
        };
        self.view = nav::clamp_scroll(v, &self.bounds(content_secs, content_h));
        true
    }

    /// Pixels hidden at the left edge (absolute timeline px = viewport px + this).
    pub fn x_off(&self) -> f64 {
        self.view.scroll_x * self.view.zoom_x
    }
}

/// Wheel `deltaMode` from Dioxus' typed delta.
pub fn wheel_delta(e: &dioxus::prelude::WheelEvent) -> (f64, f64, DeltaMode) {
    use dioxus::html::geometry::WheelDelta;
    match e.delta() {
        WheelDelta::Pixels(v) => (v.x, v.y, DeltaMode::Pixel),
        WheelDelta::Lines(v) => (v.x, v.y, DeltaMode::Line),
        WheelDelta::Pages(v) => (v.x, v.y, DeltaMode::Page),
    }
}

/// Indices of the audio items intersecting the visible window (with a margin in px), i.e. the
/// playlist's render list.
pub fn visible_items(items: &[AudioItem], view: &View, width_px: f64, margin_px: f64) -> Vec<usize> {
    let (t0, t1) = view.visible(width_px);
    let m = margin_px / view.zoom_x;
    nav::visible_indices(items, (t0 - m, t1 + m), |it| (to_secs(it.start_time), to_secs(it.end_time())))
}

/// Piano-roll render list: notes (start, length in ticks) intersecting the visible window.
pub fn visible_notes(spans: &[(u32, u32)], view: &View, bpm: f64, width_px: f64) -> Vec<usize> {
    let (t0, t1) = view.visible(width_px);
    let spt = 60.0 / (beatloom_core::time::clamp_bpm(bpm) * beatloom_core::time::PPQ as f64);
    nav::visible_indices(spans, (t0, t1), |(s, l)| (*s as f64 * spt, (*s + *l) as f64 * spt))
}

/// Selection click semantics shared by the editors: plain click selects only this one (unless
/// it is already part of the selection, so a drag can move the whole group); Shift+click and
/// Ctrl+click toggle it. Returns the new selection.
pub fn click_select<T: PartialEq + Copy>(sel: &[T], id: T, shift: bool, ctrl: bool) -> Vec<T> {
    let mut v = sel.to_vec();
    if shift || ctrl {
        match v.iter().position(|x| *x == id) {
            Some(i) => {
                v.remove(i);
            }
            None => v.push(id),
        }
        v
    } else if v.contains(&id) {
        v
    } else {
        vec![id]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::items::secs;

    fn thousand_items() -> Vec<AudioItem> {
        (0..1000u64).map(|i| AudioItem::new(i as u32 + 1, 1, (i % 8) as u32, i * secs(2.0), secs(1.5))).collect()
    }

    #[test]
    fn render_list_contains_only_visible_items() {
        let items = thousand_items(); // one every 2 s, 2000 s total
        let v = View { zoom_x: 50.0, scroll_x: 100.0, scroll_y: 0.0 }; // 1000 px = 20 s
        let vis = visible_items(&items, &v, 1000.0, 0.0);
        assert!(!vis.is_empty() && vis.len() <= 11, "{} items for a 20 s window", vis.len());
        for &i in &vis {
            let it = &items[i];
            assert!(to_secs(it.end_time()) >= 100.0 && to_secs(it.start_time) <= 120.0);
        }
        // Everything outside is culled.
        let culled = items.len() - vis.len();
        assert!(culled >= 989);
    }

    #[test]
    fn ten_seconds_of_rapid_zoom_and_pan_stay_far_under_100ms_per_frame() {
        // 600 frames (10 s at 60 fps) of alternating pinch zoom, wheel scroll and middle-drag pan,
        // each frame recomputing the view, the culled render list and the adaptive grid.
        let items = thousand_items();
        let mut nav = NavState::new(nav::ZOOM_DEFAULT_PLAYLIST);
        nav.w = 1600.0;
        nav.h = 600.0;
        let mut worst = std::time::Duration::ZERO;
        for f in 0..600 {
            let t = std::time::Instant::now();
            for _ in 0..10 {
                // A 10-event wheel burst per frame.
                match f % 3 {
                    0 => nav.wheel(0.0, if (f / 30) % 2 == 0 { -12.0 } else { 12.0 }, DeltaMode::Pixel, true, false, 800.0, 2000.0, 8.0 * 34.0),
                    1 => nav.wheel(0.0, 40.0, DeltaMode::Pixel, false, true, 800.0, 2000.0, 8.0 * 34.0),
                    _ => {
                        nav.start_pan(500.0, 300.0);
                        nav.pan_to(470.0, 290.0, 2000.0, 8.0 * 34.0);
                        nav.end_pan();
                    }
                }
            }
            let list = visible_items(&items, &nav.view, nav.w, 400.0);
            let grid = nav::grid_lines(&nav.view, 120.0, nav.w);
            assert!(grid.len() <= 52);
            assert!(nav.view.zoom_x.is_finite() && nav.view.scroll_x >= 0.0);
            let _ = list.len();
            worst = worst.max(t.elapsed());
        }
        assert!(worst.as_millis() < 100, "worst frame {worst:?}");
    }

    #[test]
    fn wheel_zooms_at_the_cursor_in_client_coordinates() {
        let mut n = NavState::new(50.0);
        n.origin = (300.0, 100.0); // timeline area starts 300 px into the window
        n.view.scroll_x = 10.0;
        let t = n.view.time_at(500.0);
        n.wheel(0.0, -100.0, DeltaMode::Pixel, true, false, 800.0, 3600.0, 1000.0);
        assert!((n.view.px_at(t) - 500.0).abs() < 1e-6);
        assert!((n.view.zoom_x - 62.5).abs() < 1e-9);
        // Plain wheel scrolls lanes, Shift+wheel scrolls time.
        let before = n.view;
        n.wheel(0.0, 50.0, DeltaMode::Pixel, false, false, 800.0, 3600.0, 1000.0);
        assert_eq!((n.view.scroll_x, n.view.scroll_y), (before.scroll_x, before.scroll_y + 50.0));
        n.wheel(0.0, 125.0, DeltaMode::Pixel, false, true, 800.0, 3600.0, 1000.0);
        assert!((n.view.scroll_x - (before.scroll_x + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn middle_drag_pans_both_axes() {
        let mut n = NavState::new(100.0);
        n.view = View { zoom_x: 100.0, scroll_x: 5.0, scroll_y: 100.0 };
        n.start_pan(400.0, 200.0);
        assert!(n.pan_to(300.0, 150.0, 3600.0, 2000.0));
        assert_eq!((n.view.scroll_x, n.view.scroll_y), (6.0, 150.0));
        n.end_pan();
        assert!(!n.pan_to(0.0, 0.0, 3600.0, 2000.0));
    }

    #[test]
    fn navigation_keys() {
        let mut n = NavState::new(22.0);
        n.w = 1000.0;
        n.view = View { zoom_x: 40.0, scroll_x: 30.0, scroll_y: 0.0 };
        assert!(n.key(Action::Home, 120.0, 300.0));
        assert_eq!(n.view.scroll_x, 0.0, "Home → bar 1");
        n.key(Action::ZoomFit, 120.0, 300.0);
        assert!((n.view.px_at(120.0) - 1000.0).abs() < 1e-9, "Ctrl+1: whole project fits the width");
        n.key(Action::ZoomReset, 120.0, 300.0);
        assert!((n.view.zoom_x - 22.0).abs() < 1e-9);
        for _ in 0..50 {
            n.key(Action::PageForward, 120.0, 300.0);
        }
        assert_eq!(n.view.scroll_x, 120.0, "PageDown at the end clamps");
        let z = n.view.zoom_x;
        n.key(Action::ZoomIn, 120.0, 300.0);
        assert!((n.view.zoom_x / z - nav::ZOOM_STEP).abs() < 1e-9);
        assert!(!n.key(Action::Copy, 120.0, 300.0));
    }

    #[test]
    fn click_selection_semantics() {
        assert_eq!(click_select(&[1, 2], 3, false, false), vec![3]);
        assert_eq!(click_select(&[1, 2], 2, false, false), vec![1, 2], "keep the group for dragging");
        assert_eq!(click_select(&[1, 2], 3, true, false), vec![1, 2, 3], "Shift adds");
        assert_eq!(click_select(&[1, 2], 2, true, false), vec![1], "Shift removes");
        assert_eq!(click_select(&[1, 2], 2, false, true), vec![1], "Ctrl toggles");
    }
}
