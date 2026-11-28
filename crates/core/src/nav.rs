//! Timeline navigation as a pure state model: zoom (px per second), horizontal scroll (seconds
//! hidden at the left edge) and vertical scroll (lane pixels). The UI renders from this state;
//! every gesture is a pure function of it, so the invariants are testable headlessly.
//!
//! **Anchor law.** `t = scroll_x + cursor_px / zoom_x`. Zooming keeps `t` under the same
//! `cursor_px`: zoom goes to the cursor, never to the origin. All pixel values are CSS pixels, so
//! HiDPI (devicePixelRatio ≠ 1) needs no special case.

use crate::time::{clamp_bpm, PPQ, TICKS_PER_BAR};

/// 1 px/s: a 30-minute arrangement still fits in 1800 px, about one screen.
pub const ZOOM_MIN: f64 = 1.0;
/// 10 000 px/s: one pixel is 4.4 samples at 44.1 kHz, enough to place fades and splits by ear.
pub const ZOOM_MAX: f64 = 10_000.0;
/// ×1.25 per wheel notch or key press: 3 steps ≈ ×2, the FL Studio / REAPER feel.
pub const ZOOM_STEP: f64 = 1.25;
/// 22 px/s = the v1 playlist scale (44 px per bar at 120 BPM).
pub const ZOOM_DEFAULT_PLAYLIST: f64 = 22.0;
/// 110 px/s = the v1 piano-roll scale (22 px per 1/16 at 120 BPM).
pub const ZOOM_DEFAULT_PIANO: f64 = 110.0;
/// Pixels per `deltaMode = line` unit (the browsers' default line height for wheel lines).
pub const WHEEL_LINE_PX: f64 = 16.0;
/// Wheel pixels that make one zoom step (one mouse notch is ±100 px in Chromium and WebKit).
pub const WHEEL_NOTCH_PX: f64 = 100.0;
/// Upper bound on vertical grid lines in view: keeps the grid readable and the DOM small.
pub const MAX_GRID_LINES: f64 = 50.0;
/// Minimum spacing between ruler labels (px): a "123.4" label is about 30 px wide.
pub const LABEL_MIN_PX: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Pixels per second.
    pub zoom_x: f64,
    /// Seconds hidden at the left edge.
    pub scroll_x: f64,
    /// Lane pixels hidden at the top.
    pub scroll_y: f64,
}

impl View {
    pub fn new(zoom_x: f64) -> Self {
        View { zoom_x: clamp_zoom(zoom_x), scroll_x: 0.0, scroll_y: 0.0 }
    }

    /// Time under a viewport x (CSS px from the left edge of the timeline area).
    pub fn time_at(&self, px: f64) -> f64 {
        self.scroll_x + px / self.zoom_x
    }

    /// Viewport x of a time.
    pub fn px_at(&self, t: f64) -> f64 {
        (t - self.scroll_x) * self.zoom_x
    }

    /// Visible time window for a viewport `width_px` wide.
    pub fn visible(&self, width_px: f64) -> (f64, f64) {
        (self.scroll_x, self.scroll_x + width_px.max(0.0) / self.zoom_x)
    }
}

/// Clamp into [ZOOM_MIN, ZOOM_MAX]; non-finite or non-positive values fall back to the minimum.
pub fn clamp_zoom(z: f64) -> f64 {
    if z.is_finite() && z > 0.0 { z.clamp(ZOOM_MIN, ZOOM_MAX) } else { ZOOM_MIN }
}

/// Zoom by `factor` keeping the time under `cursor_px` fixed (anchor law). The zoom is clamped;
/// when it is already at a limit, the view does not move at all (no jitter at the edges).
pub fn zoom_at(v: View, cursor_px: f64, factor: f64) -> View {
    if !factor.is_finite() || factor <= 0.0 || !cursor_px.is_finite() {
        return v;
    }
    let z = clamp_zoom(v.zoom_x * factor);
    if z == v.zoom_x {
        return v;
    }
    let t = v.time_at(cursor_px);
    View { zoom_x: z, scroll_x: t - cursor_px / z, scroll_y: v.scroll_y }
}

/// What the view may scroll over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Content length in seconds (end of the last clip / item / note).
    pub content_secs: f64,
    /// Total lane height in px.
    pub content_h: f64,
    pub viewport_w: f64,
    pub viewport_h: f64,
}

/// Keep the view inside the content: time from 0 up to one screen past the end (empty space
/// after the last item is allowed, one screen of it), lanes from the top to the last lane.
pub fn clamp_scroll(v: View, b: &Bounds) -> View {
    // The content end may scroll up to the left edge: one screen of empty space after it.
    let max_x = if b.content_secs.is_finite() { b.content_secs.max(0.0) } else { 0.0 };
    let max_y = (b.content_h - b.viewport_h).max(0.0);
    let sx = if v.scroll_x.is_finite() { v.scroll_x.clamp(0.0, max_x) } else { 0.0 };
    let sy = if v.scroll_y.is_finite() { v.scroll_y.clamp(0.0, max_y) } else { 0.0 };
    View { scroll_x: sx, scroll_y: sy, ..v }
}

/// Pan by a pointer movement (the content follows the pointer).
pub fn pan(v: View, dx_px: f64, dy_px: f64) -> View {
    View { scroll_x: v.scroll_x - dx_px / v.zoom_x, scroll_y: v.scroll_y - dy_px, ..v }
}

/// Scroll by wheel pixels (positive = later / further down).
pub fn scroll_by(v: View, dx_px: f64, dy_px: f64) -> View {
    View { scroll_x: v.scroll_x + dx_px / v.zoom_x, scroll_y: v.scroll_y + dy_px, ..v }
}

/// Ctrl+1: the whole content fits the viewport width.
pub fn fit(v: View, content_secs: f64, viewport_w: f64) -> View {
    if content_secs <= 0.0 || viewport_w <= 0.0 {
        return View { scroll_x: 0.0, ..v };
    }
    View { zoom_x: clamp_zoom(viewport_w / content_secs), scroll_x: 0.0, scroll_y: v.scroll_y }
}

/// Home.
pub fn home(v: View) -> View {
    View { scroll_x: 0.0, ..v }
}

/// End: the content end at the right edge (or the start, if everything fits).
pub fn end(v: View, content_secs: f64, viewport_w: f64) -> View {
    View { scroll_x: (content_secs - viewport_w / v.zoom_x).max(0.0), ..v }
}

/// PageUp / PageDown: one viewport width earlier / later (clamp with [`clamp_scroll`]).
pub fn page(v: View, viewport_w: f64, forward: bool) -> View {
    let d = viewport_w / v.zoom_x;
    View { scroll_x: v.scroll_x + if forward { d } else { -d }, ..v }
}

/// `WheelEvent.deltaMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaMode {
    Pixel,
    Line,
    Page,
}

/// Wheel delta in CSS px, whatever unit the driver used.
pub fn wheel_px(delta: f64, mode: DeltaMode, page_px: f64) -> f64 {
    let d = if delta.is_finite() { delta } else { 0.0 };
    match mode {
        DeltaMode::Pixel => d,
        DeltaMode::Line => d * WHEEL_LINE_PX,
        DeltaMode::Page => d * page_px,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelAction {
    /// Scroll by px (x: time, y: lanes).
    Scroll { dx: f64, dy: f64 },
    /// Zoom by this factor at the cursor.
    Zoom { factor: f64 },
}

/// Input map for a wheel event over a timeline canvas:
/// wheel → lanes; Shift+wheel → time; Ctrl+wheel or trackpad pinch (which webviews deliver as
/// Ctrl+wheel with fractional deltas) → zoom, proportional to the delta. A horizontal trackpad
/// swipe (deltaX) scrolls time.
pub fn wheel_action(dx: f64, dy: f64, mode: DeltaMode, ctrl: bool, shift: bool, page_px: f64) -> WheelAction {
    let (dx, dy) = (wheel_px(dx, mode, page_px), wheel_px(dy, mode, page_px));
    if ctrl {
        // Wheel down / pinch in (positive dy) zooms out.
        WheelAction::Zoom { factor: ZOOM_STEP.powf(-dy / WHEEL_NOTCH_PX) }
    } else if shift {
        WheelAction::Scroll { dx: if dy != 0.0 { dy } else { dx }, dy: 0.0 }
    } else {
        WheelAction::Scroll { dx, dy }
    }
}

/// Grid granularity in ticks, finest first: 1/64 … 1/16, 1/8, beat, bar, 2, 4, 8 … 1024 bars.
fn grid_candidates() -> impl Iterator<Item = u32> {
    [6u32, 12, 24, 48, PPQ].into_iter().chain((0..11).map(|k| TICKS_PER_BAR << k))
}

/// Pixels per tick at this zoom and tempo.
pub fn px_per_tick(zoom_x: f64, bpm: f64) -> f64 {
    zoom_x * 60.0 / (clamp_bpm(bpm) * PPQ as f64)
}

/// The finest grid step (ticks) that keeps at most [`MAX_GRID_LINES`] lines across the viewport.
pub fn grid_step(zoom_x: f64, bpm: f64, viewport_w: f64) -> u32 {
    let ppt = px_per_tick(zoom_x, bpm);
    let min_px = viewport_w.max(1.0) / MAX_GRID_LINES;
    grid_candidates().find(|&s| s as f64 * ppt >= min_px).unwrap_or(TICKS_PER_BAR << 10)
}

/// Ruler label step (ticks): at least [`LABEL_MIN_PX`] apart and never finer than a beat.
pub fn label_step(zoom_x: f64, bpm: f64) -> u32 {
    let ppt = px_per_tick(zoom_x, bpm);
    grid_candidates().filter(|&s| s >= PPQ).find(|&s| s as f64 * ppt >= LABEL_MIN_PX).unwrap_or(TICKS_PER_BAR << 10)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridLevel {
    Bar,
    Beat,
    Sub,
}

/// Vertical grid lines in view: (tick, viewport px, level). At most ~[`MAX_GRID_LINES`] + 1.
pub fn grid_lines(v: &View, bpm: f64, viewport_w: f64) -> Vec<(u32, f64, GridLevel)> {
    let step = grid_step(v.zoom_x, bpm, viewport_w) as u64;
    let ppt = px_per_tick(v.zoom_x, bpm);
    let tick_of = |secs: f64| secs.max(0.0) * clamp_bpm(bpm) * PPQ as f64 / 60.0;
    let (t0, t1) = v.visible(viewport_w);
    let (k0, k1) = ((tick_of(t0) / step as f64).floor() as u64, (tick_of(t1) / step as f64).ceil() as u64);
    (k0..=k1)
        .map(|k| {
            let tick = (k * step).min(u32::MAX as u64) as u32;
            let level = if tick % TICKS_PER_BAR == 0 { GridLevel::Bar } else if tick % PPQ == 0 { GridLevel::Beat } else { GridLevel::Sub };
            (tick, tick as f64 * ppt - v.scroll_x * v.zoom_x, level)
        })
        .filter(|(_, x, _)| *x >= -1.0 && *x <= viewport_w + 1.0)
        .collect()
}

/// Ruler labels in view: (tick, viewport px, "bar.beat" text, 1-based).
pub fn ruler_labels(v: &View, bpm: f64, viewport_w: f64) -> Vec<(u32, f64, String)> {
    let step = label_step(v.zoom_x, bpm) as u64;
    let ppt = px_per_tick(v.zoom_x, bpm);
    let tick_of = |secs: f64| secs.max(0.0) * clamp_bpm(bpm) * PPQ as f64 / 60.0;
    let (t0, t1) = v.visible(viewport_w);
    let (k0, k1) = ((tick_of(t0) / step as f64).floor() as u64, (tick_of(t1) / step as f64).ceil() as u64);
    (k0..=k1)
        .map(|k| (k * step).min(u32::MAX as u64) as u32)
        .map(|tick| (tick, tick as f64 * ppt - v.scroll_x * v.zoom_x, bar_beat_label(tick)))
        .filter(|(_, x, _)| *x >= -LABEL_MIN_PX && *x <= viewport_w)
        .collect()
}

/// "bar.beat" (1-based); the beat is omitted on a downbeat: "3", "3.2".
pub fn bar_beat_label(tick: u32) -> String {
    let (bar, beat) = (tick / TICKS_PER_BAR + 1, (tick % TICKS_PER_BAR) / PPQ + 1);
    if tick % TICKS_PER_BAR == 0 { format!("{bar}") } else { format!("{bar}.{beat}") }
}

/// Indices of the spans `(start, end)` that intersect the window `[t0, t1]` (culling).
pub fn visible_indices<T>(items: &[T], window: (f64, f64), span: impl Fn(&T) -> (f64, f64)) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, it)| {
            let (a, b) = span(it);
            b >= window.0 && a <= window.1
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic PRNG (xorshift) for property tests without a dependency.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.next()
        }
        /// Log-uniform in [a, b].
        fn log(&mut self, a: f64, b: f64) -> f64 {
            (a.ln() + (b.ln() - a.ln()) * self.next()).exp()
        }
    }

    #[test]
    fn anchor_law_holds_for_random_views_cursors_and_factors() {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..20_000 {
            let v = View { zoom_x: r.log(ZOOM_MIN, ZOOM_MAX), scroll_x: r.range(0.0, 3600.0), scroll_y: r.range(0.0, 2000.0) };
            let cursor = r.range(0.0, 3840.0);
            let factor = r.log(0.05, 20.0);
            let t = v.time_at(cursor);
            let w = zoom_at(v, cursor, factor);
            assert!(w.zoom_x.is_finite() && w.scroll_x.is_finite() && w.zoom_x >= ZOOM_MIN && w.zoom_x <= ZOOM_MAX);
            // The anchored time is still under the cursor, to well under a pixel.
            assert!((w.px_at(t) - cursor).abs() < 1e-6 * cursor.max(1.0), "{v:?} {cursor} {factor} → {w:?}");
            assert_eq!(w.scroll_y, v.scroll_y);
            // Zoom is the product, clamped.
            assert!((w.zoom_x - clamp_zoom(v.zoom_x * factor)).abs() < 1e-9 * w.zoom_x);
        }
    }

    #[test]
    fn acceptance_bar_3_5_stays_under_px_500() {
        // 120 BPM: bar = 2 s, "bar 3.5" (1-based) = 2.5 bars = 5 s from the start.
        let v = View { zoom_x: 50.0, scroll_x: 5.0 - 500.0 / 50.0, scroll_y: 0.0 };
        assert!((v.time_at(500.0) - 5.0).abs() < 1e-12);
        let w = zoom_at(v, 500.0, ZOOM_STEP);
        assert!((w.px_at(5.0) - 500.0).abs() <= 1.0);
        assert!((w.zoom_x / v.zoom_x - 1.25).abs() < 1e-12);
    }

    #[test]
    fn pinch_is_proportional_and_bursts_compose() {
        let v = View { zoom_x: 100.0, scroll_x: 12.0, scroll_y: 0.0 };
        // Pinch: fractional Ctrl+wheel deltas.
        let WheelAction::Zoom { factor: f1 } = wheel_action(0.0, -3.5, DeltaMode::Pixel, true, false, 800.0) else { panic!() };
        let WheelAction::Zoom { factor: f2 } = wheel_action(0.0, -7.0, DeltaMode::Pixel, true, false, 800.0) else { panic!() };
        assert!(f1 > 1.0 && (f2.ln() / f1.ln() - 2.0).abs() < 1e-12, "twice the gesture, twice the zoom (log scale)");
        // One notch = one step; the opposite direction undoes it.
        let WheelAction::Zoom { factor: n } = wheel_action(0.0, -100.0, DeltaMode::Pixel, true, false, 800.0) else { panic!() };
        assert!((n - ZOOM_STEP).abs() < 1e-12);
        // A burst of 10 events in one frame equals one zoom by the product, same anchor.
        let mut w = v;
        for _ in 0..10 {
            w = zoom_at(w, 300.0, f1);
        }
        let once = zoom_at(v, 300.0, f1.powi(10));
        assert!((w.zoom_x - once.zoom_x).abs() < 1e-9 && (w.scroll_x - once.scroll_x).abs() < 1e-9);
    }

    #[test]
    fn zoom_limits_are_sticky_and_sane() {
        let v = View { zoom_x: ZOOM_MAX, scroll_x: 7.0, scroll_y: 3.0 };
        for _ in 0..100 {
            assert_eq!(zoom_at(v, 400.0, ZOOM_STEP), v, "no movement, no jitter at the limit");
        }
        let lo = View { zoom_x: ZOOM_MIN, ..v };
        assert_eq!(zoom_at(lo, 400.0, 1.0 / ZOOM_STEP), lo);
        // Garbage in → unchanged / clamped, never NaN or negative.
        assert_eq!(zoom_at(v, 400.0, f64::NAN), v);
        assert_eq!(zoom_at(v, 400.0, -2.0), v);
        assert_eq!(zoom_at(v, f64::INFINITY, 2.0), v);
        assert_eq!(clamp_zoom(f64::NAN), ZOOM_MIN);
        assert_eq!(clamp_zoom(1e12), ZOOM_MAX);
        let w = zoom_at(View { zoom_x: 9000.0, ..v }, 400.0, 100.0);
        assert_eq!(w.zoom_x, ZOOM_MAX);
        assert!((w.px_at(View { zoom_x: 9000.0, ..v }.time_at(400.0)) - 400.0).abs() < 1e-6, "anchor holds when clamped mid-step");
    }

    #[test]
    fn wheel_map_and_delta_modes() {
        assert_eq!(wheel_action(0.0, 120.0, DeltaMode::Pixel, false, false, 800.0), WheelAction::Scroll { dx: 0.0, dy: 120.0 });
        assert_eq!(wheel_action(0.0, 3.0, DeltaMode::Line, false, false, 800.0), WheelAction::Scroll { dx: 0.0, dy: 48.0 }, "old driver: lines → px");
        assert_eq!(wheel_action(0.0, 3.0, DeltaMode::Line, false, true, 800.0), WheelAction::Scroll { dx: 48.0, dy: 0.0 }, "Shift: horizontal");
        assert_eq!(wheel_action(25.0, 0.0, DeltaMode::Pixel, false, false, 800.0), WheelAction::Scroll { dx: 25.0, dy: 0.0 }, "trackpad swipe");
        assert_eq!(wheel_px(1.0, DeltaMode::Page, 640.0), 640.0);
        assert_eq!(wheel_px(f64::NAN, DeltaMode::Pixel, 640.0), 0.0);
        // Line-mode Ctrl+wheel still zooms by one step per notch (3 lines = 48 px ≈ half a step).
        let WheelAction::Zoom { factor } = wheel_action(0.0, -3.0, DeltaMode::Line, true, false, 800.0) else { panic!() };
        assert!(factor > 1.0 && factor < ZOOM_STEP);
    }

    #[test]
    fn scroll_clamps_with_one_screen_margin() {
        let b = Bounds { content_secs: 60.0, content_h: 8.0 * 34.0, viewport_w: 1000.0, viewport_h: 200.0 };
        let v = View { zoom_x: 10.0, scroll_x: 0.0, scroll_y: 0.0 }; // 100 s per screen
        assert_eq!(clamp_scroll(View { scroll_x: -5.0, ..v }, &b).scroll_x, 0.0);
        assert_eq!(clamp_scroll(View { scroll_x: 500.0, ..v }, &b).scroll_x, 60.0, "content end may reach the left edge");
        assert_eq!(clamp_scroll(View { scroll_y: 999.0, ..v }, &b).scroll_y, 72.0);
        assert_eq!(clamp_scroll(View { scroll_x: f64::NAN, ..v }, &b).scroll_x, 0.0);
        // PageDown at the end clamps; Home / End.
        let mut w = v;
        for _ in 0..10 {
            w = clamp_scroll(page(w, 1000.0, true), &b);
        }
        assert_eq!(w.scroll_x, 60.0);
        assert_eq!(home(w).scroll_x, 0.0);
        let z = View { zoom_x: 100.0, ..v };
        assert!((end(z, 60.0, 1000.0).px_at(60.0) - 1000.0).abs() < 1e-9, "End puts the last second at the right edge");
        assert_eq!(end(v, 60.0, 1000.0).scroll_x, 0.0, "everything fits: stay at the start");
    }

    #[test]
    fn pan_follows_the_pointer_and_fit_shows_everything() {
        let v = View { zoom_x: 20.0, scroll_x: 10.0, scroll_y: 50.0 };
        let p = pan(v, 40.0, -10.0);
        assert_eq!((p.scroll_x, p.scroll_y), (8.0, 60.0));
        let f = fit(v, 120.0, 1200.0);
        assert_eq!((f.zoom_x, f.scroll_x), (10.0, 0.0));
        assert!(f.px_at(120.0) <= 1200.0 + 1e-9);
        assert_eq!(fit(v, 0.0, 1200.0).zoom_x, v.zoom_x, "empty project: keep zoom");
    }

    #[test]
    fn grid_adapts_bars_to_sixteenths_and_stays_under_50_lines() {
        let w = 1600.0;
        let bpm = 120.0;
        let lo = View::new(ZOOM_MIN);
        let lines = grid_lines(&lo, bpm, w);
        assert!(lines.len() as f64 <= MAX_GRID_LINES + 2.0, "{} lines", lines.len());
        assert!(lines.iter().all(|l| l.2 == GridLevel::Bar), "lowest zoom: bar lines only");
        assert!(ruler_labels(&lo, bpm, w).iter().all(|l| l.0 % TICKS_PER_BAR == 0), "and bar numbers");
        let hi = View::new(2000.0);
        let lines = grid_lines(&hi, bpm, w);
        assert!(lines.iter().any(|l| l.2 == GridLevel::Sub), "high zoom: 1/16 or finer");
        assert!(grid_step(2000.0, bpm, w) <= 24);
        for z in [1.0, 3.0, 10.0, 22.0, 100.0, 1000.0, ZOOM_MAX] {
            for bpm in [20.0, 120.0, 999.0] {
                let v = View { zoom_x: z, scroll_x: 13.3, scroll_y: 0.0 };
                assert!(grid_lines(&v, bpm, w).len() as f64 <= MAX_GRID_LINES + 2.0, "zoom {z} bpm {bpm}");
            }
        }
        assert_eq!(bar_beat_label(0), "1");
        assert_eq!(bar_beat_label(TICKS_PER_BAR * 2 + PPQ), "3.2");
    }

    #[test]
    fn culling_keeps_only_intersecting_spans() {
        let items: Vec<(f64, f64)> = (0..1000).map(|i| (i as f64, i as f64 + 0.5)).collect();
        let vis = visible_indices(&items, (100.2, 109.9), |s| *s);
        assert_eq!(vis, (100..110).collect::<Vec<_>>());
        assert!(visible_indices(&items, (5000.0, 6000.0), |s| *s).is_empty());
    }
}
