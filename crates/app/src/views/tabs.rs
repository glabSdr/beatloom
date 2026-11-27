use beatloom_core::model::{ALLOWED_STEP_RES, MAX_PATTERN_STEPS};
use dioxus::prelude::*;

use crate::state::{studio, View};
use crate::ui::*;

/// View switcher + pattern selector (shared by all editors).
#[component]
pub fn Tabs() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let view = ui.read().view;
    let pat_id = s.current_pattern();
    let patterns: Vec<(String, String)> = s.project.read().patterns.iter().map(|p| (p.id.to_string(), p.name.clone())).collect();
    let (res, bars, name, len) = {
        let p = s.project.read();
        let pat = p.pattern(pat_id);
        (
            pat.map(|p| p.steps_per_bar).unwrap_or(16),
            pat.map(|p| p.bars()).unwrap_or(1),
            pat.map(|p| p.name.clone()).unwrap_or_default(),
            pat.map(|p| p.length_steps).unwrap_or(16),
        )
    };
    let tab = |v: View, label: &'static str, key: &'static str| {
        let active = view == v;
        rsx! {
            button {
                class: if active { "px-3 py-1.5 whitespace-nowrap text-sm font-medium border-b-2 border-primary text-foreground" } else { "px-3 py-1.5 whitespace-nowrap text-sm text-muted-foreground border-b-2 border-transparent hover:text-foreground" },
                title: "Shortcut: {key}",
                onclick: move |_| ui.write().view = v,
                "{label}"
            }
        }
    };
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-2 gap-y-1 border-b bg-card/60 px-2 py-0.5",
            {tab(View::Rack, "Channel Rack", "1")}
            {tab(View::PianoRoll, "Piano Roll", "2")}
            {tab(View::Playlist, "Playlist", "3")}
            div { class: "ml-auto flex items-center gap-2",
            Label { "Pattern" }
            Select {
                class: "h-7 w-40",
                value: pat_id.to_string(),
                options: patterns,
                onchange: move |v: String| if let Ok(id) = v.parse() { ui.write().pattern = id },
            }
            Input {
                class: "h-7 w-32 shrink-0",
                value: name,
                placeholder: "Pattern name",
                onchange: move |v: String| {
                    let v = v.trim().to_string();
                    if !v.is_empty() {
                        s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.name = v });
                    }
                },
            }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "New empty pattern",
                onclick: move |_| { let mut id = 0; s.edit(|p| id = p.add_pattern()); ui.write().pattern = id; }, "+ New" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Clone this pattern",
                onclick: move |_| { let mut id = None; s.edit(|p| id = p.clone_pattern(pat_id)); if let Some(id) = id { ui.write().pattern = id; } }, "Clone" }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Delete this pattern (and its clips)",
                onclick: move |_| { s.edit(|p| p.remove_pattern(pat_id)); let first = s.project.peek().patterns[0].id; ui.write().pattern = first; }, "Delete" }
            }
            div { class: "flex items-center gap-2",
            Label { class: "ml-2", "Steps/bar" }
            Select {
                class: "h-7 w-20",
                value: res.to_string(),
                options: ALLOWED_STEP_RES.iter().map(|r| (r.to_string(), r.to_string())).collect::<Vec<_>>(),
                onchange: move |v: String| if let Ok(r) = v.parse() { s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.set_steps_per_bar(r) }) },
            }
            Label { "Bars" }
            Select {
                class: "h-7 w-20",
                value: bars.to_string(),
                options: (1..=8u32).chain((bars > 8).then_some(bars)).map(|b| (b.to_string(), b.to_string())).collect::<Vec<_>>(),
                onchange: move |v: String| if let Ok(b) = v.parse::<u32>() {
                    s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                        let res = pt.steps_per_bar;
                        pt.set_length_steps(b * res);
                        let max_tick = b * beatloom_core::time::TICKS_PER_BAR;
                        pt.notes.retain(|n| n.start < max_tick);
                        for n in &mut pt.notes { n.length = n.length.min(max_tick - n.start); }
                    })
                },
            }
            Label { "Steps" }
            Input {
                class: "h-7 w-16",
                r#type: "number",
                min: "1",
                max: MAX_PATTERN_STEPS.to_string(),
                step: "1",
                value: len.to_string(),
                onchange: move |v: String| match v.trim().parse::<u32>() {
                    Ok(n) if (1..=MAX_PATTERN_STEPS).contains(&n) => s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) {
                        pt.set_length_steps(n);
                        // Notes past the new end would stretch the pattern back to whole bars: trim them.
                        let max_tick = n * pt.step_ticks();
                        pt.notes.retain(|x| x.start < max_tick);
                        for x in &mut pt.notes { x.length = x.length.min(max_tick - x.start); }
                    }),
                    _ => s.notify(format!("Pattern length must be 1–{MAX_PATTERN_STEPS} steps"), true),
                },
            }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Auto length: fit the pattern to its content (whole bars)",
                onclick: move |_| s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.auto_length() }), "Auto" }
            }
        }
    }
}
