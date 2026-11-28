//! Track FX: the chain editor dialog (REAPER "FX chain" window) and the track-header FX button +
//! power toggle. Parameter controls are generated from the effect registry (`ParamSpec`), no
//! per-effect UI code.

use beatloom_core::fx::{lookup, registry, EffectInstance, ParamKind, ParamSpec, TrackFx, MAX_SLOTS};
use beatloom_core::model::Project;
use dioxus::prelude::*;

use crate::state::{studio, FxTarget, Modal, Studio};
use crate::ui::*;

/// The chain a target refers to (default when there is none yet).
pub fn chain_of(p: &Project, t: FxTarget) -> TrackFx {
    match t {
        FxTarget::Track(i) => p.playlist.fx.get(&i).cloned().unwrap_or_default(),
        FxTarget::Master => p.master_fx.clone(),
    }
}

/// Mutable chain for a target (created on first use).
pub fn chain_mut(p: &mut Project, t: FxTarget) -> &mut TrackFx {
    match t {
        FxTarget::Track(i) => p.playlist.fx.entry(i).or_default(),
        FxTarget::Master => &mut p.master_fx,
    }
}

fn target_label(t: FxTarget) -> String {
    match t {
        FxTarget::Track(i) => format!("Track {} FX chain", i + 1),
        FxTarget::Master => "Master FX chain".to_string(),
    }
}

/// Engine bus of a target (meters).
fn bus(t: FxTarget) -> usize {
    match t {
        FxTarget::Track(i) => i as usize,
        FxTarget::Master => beatloom_core::engine::MAX_TRACKS,
    }
}

/// One undo step per slider drag: the first change of a drag records an undo point, the
/// rest of the drag edits silently, and letting go (or touching another control) ends it.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParamDrag {
    key: Option<(usize, usize)>,
}

impl ParamDrag {
    /// A slider moved: returns true when this change must record an undo point.
    pub fn input(&mut self, slot: usize, param: usize) -> bool {
        let k = Some((slot, param));
        if self.key == k {
            false
        } else {
            self.key = k;
            true
        }
    }
    pub fn release(&mut self) {
        self.key = None;
    }
}

/// Slider position 0..=1000 ↔ parameter value (log sliders for frequencies, times, ratios).
pub fn slider_pos(spec: &ParamSpec, v: f32) -> f64 {
    let t = match spec.kind {
        ParamKind::Log if spec.min > 0.0 => (v / spec.min).ln() / (spec.max / spec.min).ln(),
        _ => (v - spec.min) / (spec.max - spec.min).max(1e-9),
    };
    (t.clamp(0.0, 1.0) * 1000.0) as f64
}

pub fn slider_value(spec: &ParamSpec, pos: f64) -> f32 {
    let t = (pos / 1000.0).clamp(0.0, 1.0) as f32;
    let v = match spec.kind {
        ParamKind::Log if spec.min > 0.0 => spec.min * (spec.max / spec.min).powf(t),
        _ => spec.min + (spec.max - spec.min) * t,
    };
    spec.clamp(v)
}

fn format_value(v: f32) -> String {
    if v.abs() >= 100.0 { format!("{v:.0}") } else if v.abs() >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") }
}

/// Track-header pair: "FX" (lit when the chain has effects) opens the editor; ⏻ bypasses the
/// whole chain with one click.
pub fn header_buttons(s: Studio, t: FxTarget, fx: &TrackFx) -> Element {
    let has = !fx.chain.is_empty();
    let on = fx.enabled;
    let fx_style = if has { "background: oklch(0.72 0.12 195); color: oklch(0.18 0.03 195);" } else { "background: oklch(0.25 0.012 265); color: oklch(0.68 0.015 265);" };
    let pw_style = if !has {
        "color: oklch(0.45 0.015 265);"
    } else if on {
        "color: oklch(0.72 0.17 150);"
    } else {
        "color: oklch(0.63 0.21 25);"
    };
    rsx! {
        button { class: "rounded px-1 text-[9px] font-bold", style: "{fx_style} height: 16px;",
            title: if has { "Open the FX chain ({fx.chain.len()} effect(s))" } else { "Open the FX chain (empty)" },
            onclick: move |e: MouseEvent| { e.stop_propagation(); let mut ui = s.ui; ui.write().modal = Modal::Fx(t); },
            "FX"
        }
        button { class: "rounded", style: "{pw_style} width: 16px; height: 16px; font-size: 11px; line-height: 1;",
            title: if on { "FX chain on — click to bypass the whole chain" } else { "FX chain bypassed — click to apply it" },
            onclick: move |e: MouseEvent| { e.stop_propagation(); s.edit_step("FX chain power", |p| { let c = chain_mut(p, t); c.enabled = !c.enabled; }); },
            "⏻"
        }
    }
}

#[component]
pub fn FxDialog(target: FxTarget) -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut drag = use_signal(ParamDrag::default);
    let fx = chain_of(&s.project.read(), target);
    // Meter refresh (~15 Hz) while the dialog is open.
    let mut tick = use_signal(|| 0u64);
    use_future(move || async move {
        loop {
            crate::asyncx::sleep(std::time::Duration::from_millis(66)).await;
            tick += 1;
        }
    });
    let _ = tick();
    let full = fx.chain.len() >= MAX_SLOTS;
    rsx! {
        Dialog { title: target_label(target), style: "max-width: 980px;", on_close: move |_| ui.write().modal = Modal::None,
            div { class: "flex items-center gap-2 text-xs",
                span { class: "text-muted-foreground", "Chain" }
                Switch { checked: fx.enabled, title: "Apply the whole chain (same as ⏻ on the track header)",
                    onchange: move |v: bool| s.edit_step("FX chain power", |p| chain_mut(p, target).enabled = v) }
                span { class: if fx.enabled { "text-foreground" } else { "text-destructive" }, if fx.enabled { "on" } else { "bypassed" } }
                div { class: "flex-1" }
                span { class: "text-muted-foreground", "Built-in effects · signal flows top to bottom, before the track output" }
            }
            div { class: "flex gap-3", style: "height: 62vh;",
                // Library
                div { class: "flex shrink-0 flex-col gap-1 overflow-y-auto rounded-md border bg-card p-2", style: "width: 190px;",
                    span { class: "px-1 text-xs text-muted-foreground", style: "padding-bottom: 4px;", "Add effect" }
                    for def in registry() {
                        button { key: "{def.id}", class: "rounded px-2 text-left text-sm hover:bg-secondary", style: "padding-top: 3px; padding-bottom: 3px;",
                            disabled: full,
                            title: if full { "A chain holds at most 16 effects".to_string() } else { format!("Add {} to the end of the chain", def.name) },
                            onclick: move |_| s.edit_step("Add effect", |p| { let c = chain_mut(p, target); if c.chain.len() < MAX_SLOTS { c.chain.push(EffectInstance::new(def)); } }),
                            "+ {def.name}"
                        }
                    }
                }
                // Chain
                div { class: "flex min-w-0 flex-1 flex-col gap-2 overflow-y-auto pr-1",
                    if fx.chain.is_empty() {
                        div { class: "rounded-md border p-3 text-sm text-muted-foreground", "The chain is empty. Pick an effect on the left to add it." }
                    }
                    for (i, e) in fx.chain.iter().cloned().enumerate() {
                        {
                            let def = lookup(&e.effect_id);
                            let n = fx.chain.len();
                            let gr = (e.effect_id == "compressor").then(|| s.audio.read().fx_meter(bus(target), i));
                            rsx! {
                                div { key: "{i}-{e.effect_id}", class: "rounded-md border bg-card p-2",
                                    style: if e.enabled && !e.missing && fx.enabled { "" } else { "opacity: 0.6;" },
                                    div { class: "flex items-center gap-2",
                                        span { class: "font-mono text-xs text-muted-foreground", "{i + 1}." }
                                        span { class: "min-w-0 flex-1 truncate text-sm font-medium",
                                            match def { Some(d) => d.name.to_string(), None => format!("{} (missing)", e.effect_id) } }
                                        if e.missing {
                                            Badge { variant: BadgeVariant::Destructive, "missing" }
                                        } else {
                                            Switch { checked: e.enabled, title: "Bypass this effect",
                                                onchange: move |v: bool| s.edit_step("Bypass effect", |p| if let Some(x) = chain_mut(p, target).chain.get_mut(i) { x.enabled = v }) }
                                        }
                                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Move up", disabled: i == 0,
                                            onclick: move |_| s.edit_step("Reorder effect", |p| { let c = &mut chain_mut(p, target).chain; if i > 0 && i < c.len() { c.swap(i - 1, i) } }), "↑" }
                                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Move down", disabled: i + 1 >= n,
                                            onclick: move |_| s.edit_step("Reorder effect", |p| { let c = &mut chain_mut(p, target).chain; if i + 1 < c.len() { c.swap(i, i + 1) } }), "↓" }
                                        Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Remove",
                                            onclick: move |_| s.edit_step("Remove effect", |p| { let c = &mut chain_mut(p, target).chain; if i < c.len() { c.remove(i); } }), "✕" }
                                    }
                                    if let Some(g) = gr {
                                        div { class: "flex items-center gap-2 pt-1 text-xs text-muted-foreground",
                                            span { "GR" }
                                            div { class: "relative h-2 flex-1 overflow-hidden rounded bg-black/40",
                                                div { class: "absolute right-0 top-0 h-full", style: "width: {(g / 24.0 * 100.0).clamp(0.0, 100.0)}%; background: oklch(0.8 0.15 85);" }
                                            }
                                            span { class: "font-mono", style: "width: 4rem; text-align: right;", "−{g:.1} dB" }
                                        }
                                    }
                                    if let Some(d) = def {
                                        div { class: "grid gap-1 pt-1", style: "grid-template-columns: 7rem 1fr 5rem 2.5rem; align-items: center;",
                                            for (k, spec) in d.params.iter().enumerate() {
                                                {
                                                    let v = e.params.get(k).copied().unwrap_or(spec.default);
                                                    let spec = *spec;
                                                    rsx! {
                                                      div { key: "row{k}", style: "display: contents;",
                                                        span { class: "truncate text-xs text-muted-foreground", "{spec.name}" }
                                                        match spec.kind {
                                                            ParamKind::Choice(labels) => rsx! {
                                                                Select { class: "h-7 text-xs", value: (v as usize).to_string(),
                                                                    options: labels.iter().enumerate().map(|(j, l)| (j.to_string(), l.to_string())).collect::<Vec<_>>(),
                                                                    onchange: move |x: String| if let Ok(j) = x.parse::<f32>() { s.edit_step("Effect parameter", |p| set_param(p, target, i, k, j)) } }
                                                                span {}
                                                                span {}
                                                            },
                                                            _ => rsx! {
                                                                Slider { min: 0.0, max: 1000.0, step: 1.0, value: slider_pos(&spec, v),
                                                                    title: "{spec.name}: {format_value(v)} {spec.unit}",
                                                                    oninput: move |pos: f64| {
                                                                        let val = slider_value(&spec, pos);
                                                                        if drag.write().input(i, k) {
                                                                            s.edit_step("Effect parameter", |p| set_param(p, target, i, k, val));
                                                                        } else {
                                                                            s.edit_silent(|p| set_param(p, target, i, k, val));
                                                                        }
                                                                    },
                                                                    onchange: move |_| drag.write().release() }
                                                                Input { class: "h-7 w-20 font-mono text-xs", value: format_value(v),
                                                                    onchange: move |x: String| match x.trim().parse::<f32>() {
                                                                        Ok(val) => { drag.write().release(); s.edit_step("Effect parameter", |p| set_param(p, target, i, k, spec.clamp(val))) }
                                                                        Err(_) => s.notify(format!("{} must be a number ({} … {} {})", spec.name, spec.min, spec.max, spec.unit), true),
                                                                    } }
                                                                span { class: "text-xs text-muted-foreground", "{spec.unit}" }
                                                            },
                                                        }
                                                      }
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        p { class: "pt-1 text-xs text-muted-foreground", "This effect is not available in this version of Beatloom. It is kept in the project but not processed." }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn set_param(p: &mut Project, t: FxTarget, slot: usize, k: usize, v: f32) {
    if let Some(e) = chain_mut(p, t).chain.get_mut(slot) {
        if let Some(spec) = lookup(&e.effect_id).and_then(|d| d.params.get(k)) {
            if e.params.len() <= k {
                e.params.resize(k + 1, spec.default);
            }
            e.params[k] = spec.clamp(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::model::History;

    #[test]
    fn a_slider_drag_is_exactly_one_undo_step() {
        let mut p = Project::empty();
        chain_mut(&mut p, FxTarget::Track(0)).chain.push(EffectInstance::new(lookup("delay").unwrap()));
        let before = p.to_json();
        let mut h: History<Project> = History::new(100);
        let mut d = ParamDrag::default();
        // 100 slider events, spread over several seconds (no time-based coalescing involved).
        for n in 0..100 {
            if d.input(0, 3) {
                h.push(&format!("Effect parameter ({n})"), p.clone(), n * 1000);
            }
            set_param(&mut p, FxTarget::Track(0), 0, 3, n as f32 / 100.0);
        }
        d.release();
        assert_eq!(h.labels().len(), 1, "one drag, one undo point");
        assert!(d.input(0, 3), "the next drag starts a new step");
        let p = h.undo(p).unwrap();
        assert_eq!(p.to_json(), before);
    }

    #[test]
    fn add_effect_then_undo_restores_the_chain() {
        let mut p = Project::empty();
        let mut h: History<Project> = History::new(100);
        let before = chain_of(&p, FxTarget::Master);
        h.push("Add effect", p.clone(), 0);
        chain_mut(&mut p, FxTarget::Master).chain.push(EffectInstance::new(lookup("reverb").unwrap()));
        assert_eq!(chain_of(&p, FxTarget::Master).chain.len(), 1);
        let p = h.undo(p).unwrap();
        assert_eq!(chain_of(&p, FxTarget::Master), before);
    }

    #[test]
    fn slider_mapping_round_trips_and_is_logarithmic_for_frequencies() {
        let cutoff = lookup("filter").unwrap().params[1];
        assert_eq!(slider_value(&cutoff, 0.0), 20.0);
        assert!((slider_value(&cutoff, 1000.0) - 20_000.0).abs() < 1.0);
        assert!((slider_value(&cutoff, 500.0) - 632.5).abs() < 1.0, "geometric middle of 20 Hz … 20 kHz");
        for v in [20.0, 100.0, 1000.0, 12_345.0] {
            assert!((slider_value(&cutoff, slider_pos(&cutoff, v)) / v - 1.0).abs() < 0.01);
        }
        let gain = lookup("gain_pan").unwrap().params[0];
        assert_eq!(slider_value(&gain, slider_pos(&gain, -6.0)), -6.0);
    }
}
