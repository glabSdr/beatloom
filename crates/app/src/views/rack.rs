//! Channel rack: one row per channel with mute/solo/volume/pan and the step grid.

use beatloom_core::model::{Channel, ChannelId, ChannelKind, GraphParam, GroupFilter, Step, SynthPreset};
use dioxus::prelude::*;

use crate::state::{studio, View};
use crate::ui::*;

#[component]
pub fn Rack() -> Element {
    let s = studio();
    let pat_id = s.current_pattern();
    let filter = s.ui.read().rack_group.clone();
    let ids: Vec<ChannelId> = s.project.read().filtered_channels(&filter).iter().map(|c| c.id).collect();
    let groups = s.project.read().channel_groups();
    let encode = |f: &GroupFilter| match f { GroupFilter::All => "*".to_string(), GroupFilter::Unsorted => "".to_string(), GroupFilter::Group(g) => format!("g:{g}") };
    let group_options: Vec<(String, String)> = [("*".to_string(), "All channels".to_string()), ("".to_string(), "Unsorted".to_string())]
        .into_iter()
        .chain(groups.iter().map(|g| (format!("g:{g}"), g.clone())))
        .collect();
    let filter_value = encode(&filter);
    // Page Up / Page Down step through the filter groups (FL Channel Filter Groups).
    let all_filters: Vec<GroupFilter> = [GroupFilter::All, GroupFilter::Unsorted].into_iter().chain(groups.iter().cloned().map(GroupFilter::Group)).collect();
    let cur = all_filters.iter().position(|f| *f == filter).unwrap_or(0);
    let presets: Vec<(String, String)> = std::iter::once(("".to_string(), "+ Synth…".to_string()))
        .chain(std::iter::once(("poly-synth".to_string(), "Poly synth (programmable)".to_string())))
        .chain(SynthPreset::ALL.iter().map(|p| (p.id().to_string(), p.label().to_string())))
        .collect();
    // Drop a browser file on empty rack space → new sampler channel (pointer drag, see dnd.rs).
    let drop_new = move |_e: MouseEvent| {
        let mut d = s.dnd;
        let dropped = if d.peek().dragging().is_some() { d.write().release_on_rack() } else { None };
        if let Some(path) = dropped {
            crate::views::browser::assign(s, path, None);
        }
    };
    rsx! {
        div { class: "h-full overflow-auto p-3 outline-none",
            tabindex: 0,
            onkeydown: move |e: KeyboardEvent| {
                let n = all_filters.len();
                let next = match e.key() { Key::PageDown => Some((cur + 1) % n), Key::PageUp => Some((cur + n - 1) % n), _ => None };
                if let Some(i) = next {
                    e.prevent_default();
                    let mut ui = s.ui;
                    ui.write().rack_group = all_filters[i].clone();
                }
            },
            onmouseup: drop_new,
            div { class: "flex items-center gap-2 pb-2 text-xs",
                Label { "Show" }
                Select { class: "h-7 w-40", value: filter_value, options: group_options,
                    onchange: move |v: String| {
                        let f = if v == "*" { GroupFilter::All } else if v.is_empty() { GroupFilter::Unsorted } else { GroupFilter::Group(v.trim_start_matches("g:").to_string()) };
                        let mut ui = s.ui;
                        ui.write().rack_group = f;
                    } }
                span { class: "text-muted-foreground", "Page Up / Page Down: switch group · set a channel's group in its settings" }
            }
            div { class: "flex flex-col gap-1 min-w-max",
                if ids.is_empty() {
                    div { class: "rounded-lg border border-dashed p-3 text-center text-sm text-muted-foreground",
                        "No channels yet. Add a synth below, drag a sample here from the browser, or pick one and press “+ Channel”."
                    }
                }
                for id in ids {
                    RackRow { key: "{id}", id, pattern: pat_id }
                }
                div { class: "flex items-center gap-2 pt-2",
                    Select {
                        class: "h-7 w-40",
                        value: "",
                        options: presets,
                        onchange: move |v: String| {
                            if v == "poly-synth" {
                                let mut id = 0;
                                s.edit(|p| {
                                    let name = p.unique_channel_name("Poly synth");
                                    let init = beatloom_core::polysynth::presets::find("factory:init", &[]).map(|p| p.patch.clone()).unwrap_or_default();
                                    id = p.add_user_channel(|id| Channel::poly_synth(id, name, init, Some("factory:init".into())));
                                });
                                let mut ui = s.ui;
                                ui.write().channel = Some(id);
                                ui.write().modal = crate::state::Modal::Synth(id);
                            } else if let Some(preset) = SynthPreset::from_id(&v) {
                                let mut id = 0;
                                s.edit(|p| {
                                    let name = p.unique_channel_name(preset.label());
                                    id = p.add_user_channel(|id| Channel::synth(id, name, preset));
                                });
                                let mut ui = s.ui;
                                ui.write().channel = Some(id);
                            }
                        },
                    }
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Add a guitar channel (string model) and open it in the piano roll with its fretboard",
                        onclick: move |_| crate::views::guitar::add_guitar(s),
                        "+ Guitar"
                    }
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Add an empty sampler channel (assign a file from the browser)",
                        onclick: move |_| {
                            let mut id = 0;
                            s.edit(|p| { let n = p.unique_channel_name("Sampler"); id = p.add_user_channel(|id| Channel::sampler(id, n, "")); });
                            let mut ui = s.ui;
                            ui.write().channel = Some(id);
                        },
                        "+ Sampler"
                    }
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Add a layer channel: it plays its steps/notes on the child channels you pick in its settings",
                        onclick: move |_| {
                            let mut id = 0;
                            s.edit(|p| { let n = p.unique_channel_name("Layer"); id = p.add_user_channel(|id| Channel::layer(id, n, Vec::new(), Default::default())); });
                            let mut ui = s.ui;
                            ui.write().channel = Some(id);
                        },
                        "+ Layer"
                    }
                    if let Some(sel) = s.selected_channel() {
                        span { class: "text-xs text-muted-foreground pl-2", "Fill each" }
                        for n in [2u32, 4, 8] {
                            Button { key: "{n}", variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Turn on every {n}th step of the selected channel (others off)",
                                onclick: move |_| s.edit(|p| if let Some(pt) = p.pattern_mut(pat_id) { pt.fill_each(sel, n) }), "{n}" }
                        }
                    }
                    span { class: "text-xs text-muted-foreground pl-2",
                        "Click: toggle step · Shift+click: cycle velocity · Wheel: fine velocity · Right-click: clear"
                    }
                }
                if let Some(ch) = s.selected_channel() {
                    GraphEditor { channel: ch, pattern: pat_id }
                }
            }
        }
    }
}

#[component]
fn RackRow(id: ChannelId, pattern: u32) -> Element {
    let s = studio();
    let mut ui = s.ui;
    let Some(ch) = s.project.read().channel(id).cloned() else { return rsx! {} };
    let (len, res, steps) = {
        let p = s.project.read();
        match p.pattern(pattern) {
            Some(pt) => (pt.length_steps, pt.steps_per_bar, (0..pt.length_steps).map(|i| pt.step(id, i)).collect::<Vec<_>>()),
            None => (16, 16, vec![Step::default(); 16]),
        }
    };
    let has_notes = s.project.read().pattern(pattern).map(|p| p.notes.iter().any(|n| n.channel == id)).unwrap_or(false);
    let selected = s.selected_channel() == Some(id);
    let kind = match &ch.kind {
        ChannelKind::Synth { preset, .. } => preset.label().to_string(),
        ChannelKind::Sampler { path } if path.is_empty() => "empty sampler".into(),
        ChannelKind::Sampler { .. } => "sampler".into(),
        ChannelKind::Layer { children, .. } => format!("layer → {} channel(s)", children.len()),
        ChannelKind::PolySynth { .. } => "poly synth".into(),
        ChannelKind::StringModel { .. } => "guitar (string model)".into(),
    };
    let beat_len = (res / 4).max(1);
    let set = move |i: u32, st: Step| s.edit(|p| if let Some(pt) = p.pattern_mut(pattern) { pt.set_step(id, i, st) });

    rsx! {
        div {
            class: if selected { "bl-row bl-row-selected flex items-center gap-2 px-2 py-1" } else { "bl-row flex items-center gap-2 px-2 py-1" },
            title: "Drop a sample from the browser here to load it into {ch.name}",
            onmouseup: move |e: MouseEvent| {
                let mut d = s.dnd;
                if d.peek().dragging().is_none() { return; }
                e.stop_propagation();
                let dropped = d.write().release_on_rack();
                if let Some(path) = dropped {
                    crate::views::browser::assign(s, path, Some(id));
                }
            },
            button {
                class: "flex size-4 items-center justify-center",
                title: if ch.mute { "Unmute" } else { "Mute" },
                onclick: move |_| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.mute = !c.mute }),
                // Activity LED (8 px): signal green while the channel plays.
                span { class: if ch.mute { "bl-led" } else { "bl-led bl-led-signal" } }
            }
            button {
                class: if ch.solo { "bl-btn-active h-5 w-5 text-[10px] font-medium" } else { "bl-btn-ghost h-5 w-5 text-[10px] font-medium" },
                title: "Solo",
                onclick: move |_| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.solo = !c.solo }),
                "S"
            }
            div { class: "w-20", title: "Volume {(ch.volume * 100.0).round()}%",
                Slider { min: 0.0, max: 200.0, step: 1.0, value: (ch.volume * 100.0).round() as f64,
                    oninput: move |v: f64| {
                        s.edit(|p| if let Some(c) = p.channel_mut(id) { c.volume = (v / 100.0) as f32 });
                        s.record_move(beatloom_core::model::AutoTarget::Volume(id), (v / 200.0) as f32);
                    } }
            }
            div { class: "w-14", title: "Pan {(ch.pan * 100.0).round()}",
                Slider { min: -100.0, max: 100.0, step: 1.0, value: (ch.pan * 100.0).round() as f64,
                    oninput: move |v: f64| {
                        s.edit(|p| if let Some(c) = p.channel_mut(id) { c.pan = (v / 100.0) as f32 });
                        s.record_move(beatloom_core::model::AutoTarget::Pan(id), ((v / 100.0 + 1.0) / 2.0) as f32);
                    } }
            }
            button {
                class: "bl-btn w-36 truncate px-2 py-1 text-left text-sm",
                title: "{ch.name} — {kind}. Click to select, double-click for piano roll",
                onclick: move |_| { ui.write().channel = Some(id); },
                ondoubleclick: move |_| { let mut u = ui.write(); u.channel = Some(id); u.view = View::PianoRoll; },
                div { class: "flex items-center gap-1",
                    span { class: "truncate", "{ch.name}" }
                    if ch.missing { Badge { variant: BadgeVariant::Destructive, "missing" } }
                    if ch.choke_group > 0 { Badge { variant: BadgeVariant::Secondary, "C{ch.choke_group}" } }
                }
            }
            if matches!(ch.kind, ChannelKind::PolySynth { .. }) {
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Edit the {ch.name} patch (oscillators, filter, envelopes, LFO, presets)",
                    onclick: move |_| { ui.write().modal = crate::state::Modal::Synth(id); }, "Edit" }
            }
            if ch.is_string_model() {
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Open {ch.name} in the piano roll with its fretboard",
                    onclick: move |_| crate::views::guitar::open_neck(s, id), "Neck" }
            }
            div { class: "flex gap-1 pl-1",
                for i in 0..len {
                    {
                        let st = steps[i as usize];
                        let beat_alt = (i / beat_len) % 2 == 1;
                        let bar_start = i > 0 && i % res == 0;
                        let base = if st.on {
                            "bl-step-on"
                        } else if beat_alt {
                            "bl-step-off-alt"
                        } else {
                            "bl-step-off"
                        };
                        // On steps: accent at 70–100 % opacity by velocity.
                        let step_opacity = if st.on { 0.7 + 0.3 * st.velocity.clamp(0.0, 1.0) } else { 1.0 };
                        let fill = (st.velocity * 100.0).round();
                        rsx! {
                            button {
                                key: "{i}",
                                class: "relative h-7 w-5 overflow-hidden rounded-md {base}",
                                style: if bar_start { "margin-left: 8px; opacity: {step_opacity};" } else { "opacity: {step_opacity};" },
                                title: "Step {i + 1} · velocity {fill}%",
                                onclick: move |e: MouseEvent| {
                                    if e.modifiers().shift() {
                                        let v = if !st.on { 1.0 } else if st.velocity > 0.8 { 0.75 } else if st.velocity > 0.55 { 0.5 } else if st.velocity > 0.3 { 0.25 } else { 1.0 };
                                        set(i, Step { on: true, velocity: v, ..st });
                                    } else {
                                        set(i, Step { on: !st.on, velocity: if st.on { st.velocity } else { st.velocity.max(0.25) }, ..st });
                                        if !st.on { s.preview_note(id, 60); }
                                    }
                                    ui.write().channel = Some(id);
                                },
                                oncontextmenu: move |e: MouseEvent| { e.prevent_default(); set(i, Step { on: false, ..st }); },
                                onwheel: move |e: WheelEvent| {
                                    if st.on {
                                        let dy = e.delta().strip_units().y;
                                        let v = (st.velocity - (dy.signum() as f32) * 0.05).clamp(0.05, 1.0);
                                        set(i, Step { on: true, velocity: v, ..st });
                                    }
                                },
                            }
                        }
                    }
                }
            }
            if has_notes {
                Badge { variant: BadgeVariant::Outline, class: "ml-1", "notes" }
            }
        }
    }
}

/// Graph editor lane for the selected channel: one bar per step for the chosen
/// parameter (FL Studio "Channel Rack" › Graph Editor). Click or drag to draw values.
#[component]
fn GraphEditor(channel: ChannelId, pattern: u32) -> Element {
    let s = studio();
    let mut param = use_signal(|| GraphParam::Velocity);
    const H: f64 = 64.0;
    let Some(name) = s.project.read().channel(channel).map(|c| c.name.clone()) else { return rsx! {} };
    let (len, res, steps) = {
        let p = s.project.read();
        match p.pattern(pattern) {
            Some(pt) => (pt.length_steps, pt.steps_per_bar, (0..pt.length_steps).map(|i| pt.step(channel, i)).collect::<Vec<_>>()),
            None => return rsx! {},
        }
    };
    let pm = param();
    let draw = move |i: u32, y: f64| {
        let norm = (1.0 - y / H).clamp(0.0, 1.0) as f32;
        s.edit(|p| {
            if let Some(pt) = p.pattern_mut(pattern) {
                let mut st = pt.step(channel, i);
                st.set_graph(pm, norm);
                pt.set_step(channel, i, st);
            }
        });
    };
    rsx! {
        div { class: "mt-3 rounded-lg border bg-card p-3",
            div { class: "flex items-center gap-2 pb-2 text-xs",
                Label { "Graph editor" }
                span { class: "text-muted-foreground", "{name}" }
                div { class: "flex overflow-hidden font-medium",
                    for gp in GraphParam::ALL {
                        button {
                            key: "{gp.label()}",
                            class: if gp == pm { "px-2 py-1 bl-tab-active" } else { "px-2 py-1 bl-tab" },
                            onclick: move |_| param.set(gp),
                            "{gp.label()}"
                        }
                    }
                }
                span { class: "text-muted-foreground", "Click or drag on the bars to draw values" }
            }
            // Aligned with the step grid: a fixed-width spacer stands for the row's padding, the
            // mute/solo/volume/pan/name columns and their gaps (minus this flex row's own gap).
            div { class: "flex gap-1",
                div { class: "shrink-0", style: "width: 22.125rem;" }
                for i in 0..len {
                    {
                        let st = steps[i as usize];
                        let v = st.graph(pm) as f64;
                        let (top, height) = if pm.bipolar() {
                            if v >= 0.5 { ((1.0 - v) * H, (v - 0.5) * H) } else { (H / 2.0, (0.5 - v) * H) }
                        } else {
                            ((1.0 - v) * H, v * H)
                        };
                        let bar_start = i > 0 && i % res == 0;
                        let shade = if st.on { "bl-bar-on" } else { "bl-bar-off" };
                        rsx! {
                            div {
                                key: "{i}",
                                class: "relative w-5 shrink-0 cursor-crosshair rounded-[3px] bg-secondary",
                                style: if bar_start { "height: {H}px; margin-left: 8px" } else { "height: {H}px" },
                                title: "Step {i + 1} · {pm.label()} {pm.format(&st)}",
                                onmousedown: move |e: MouseEvent| draw(i, e.element_coordinates().y),
                                onmousemove: move |e: MouseEvent| {
                                    if e.held_buttons().contains(dioxus::html::input_data::MouseButton::Primary) {
                                        draw(i, e.element_coordinates().y);
                                    }
                                },
                                if pm.bipolar() {
                                    div { class: "pointer-events-none absolute left-0 right-0 h-px bg-foreground/30", style: "top: {H / 2.0}px" }
                                }
                                div { class: "pointer-events-none absolute left-0 right-0 rounded-md {shade}", style: "top: {top}px; height: {height.max(1.0)}px" }
                            }
                        }
                    }
                }
            }
        }
    }
}
