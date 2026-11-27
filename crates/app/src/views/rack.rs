//! Channel rack: one row per channel with mute/solo/volume/pan and the step grid.

use beatloom_core::model::{Channel, ChannelId, ChannelKind, Step, SynthPreset};
use dioxus::prelude::*;

use crate::state::{studio, View};
use crate::ui::*;

#[component]
pub fn Rack() -> Element {
    let s = studio();
    let pat_id = s.current_pattern();
    let ids: Vec<ChannelId> = s.project.read().channels.iter().map(|c| c.id).collect();
    let presets: Vec<(String, String)> = std::iter::once(("".to_string(), "+ Synth…".to_string()))
        .chain(SynthPreset::ALL.iter().map(|p| (p.id().to_string(), p.label().to_string())))
        .collect();
    // Drop a browser file on empty rack space → new sampler channel.
    let drop_new = move |e: DragEvent| {
        e.prevent_default();
        let mut ui = s.ui;
        let dragged = ui.write().dragged_sample.take();
        if let Some(path) = dragged {
            crate::views::browser::assign(s, path, None);
        }
    };
    rsx! {
        div { class: "h-full overflow-auto p-3",
            ondragover: move |e: DragEvent| e.prevent_default(),
            ondrop: drop_new,
            div { class: "flex flex-col gap-1 min-w-max",
                if ids.is_empty() {
                    div { class: "rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground",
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
                            if let Some(preset) = SynthPreset::from_id(&v) {
                                let mut id = 0;
                                s.edit(|p| {
                                    let name = p.unique_channel_name(preset.label());
                                    id = p.add_channel(|id| Channel::synth(id, name, preset));
                                });
                                let mut ui = s.ui;
                                ui.write().channel = Some(id);
                            }
                        },
                    }
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Add an empty sampler channel (assign a file from the browser)",
                        onclick: move |_| {
                            let mut id = 0;
                            s.edit(|p| { let n = p.unique_channel_name("Sampler"); id = p.add_channel(|id| Channel::sampler(id, n, "")); });
                            let mut ui = s.ui;
                            ui.write().channel = Some(id);
                        },
                        "+ Sampler"
                    }
                    span { class: "text-xs text-muted-foreground pl-2",
                        "Click: toggle step · Shift+click: cycle velocity · Wheel: fine velocity · Right-click: clear"
                    }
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
    };
    let beat_len = (res / 4).max(1);
    let set = move |i: u32, st: Step| s.edit(|p| if let Some(pt) = p.pattern_mut(pattern) { pt.set_step(id, i, st) });

    rsx! {
        div {
            class: if selected { "flex items-center gap-2 rounded-md bg-secondary/70 px-2 py-1 ring-1 ring-primary/40" } else { "flex items-center gap-2 rounded-md bg-card px-2 py-1" },
            title: "Drop a sample from the browser here to load it into {ch.name}",
            ondragover: move |e: DragEvent| e.prevent_default(),
            // Drop a browser file on a row → load it into that channel.
            ondrop: move |e: DragEvent| {
                e.prevent_default();
                e.stop_propagation();
                let dragged = ui.write().dragged_sample.take();
                if let Some(path) = dragged {
                    crate::views::browser::assign(s, path, Some(id));
                }
            },
            button {
                class: if ch.mute { "size-3.5 rounded-full bg-muted border" } else { "size-3.5 rounded-full bg-success shadow-[0_0_6px_var(--success)]" },
                title: if ch.mute { "Unmute" } else { "Mute" },
                onclick: move |_| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.mute = !c.mute }),
            }
            button {
                class: if ch.solo { "h-5 w-5 rounded text-[10px] font-bold bg-warning text-black" } else { "h-5 w-5 rounded text-[10px] font-bold bg-muted text-muted-foreground hover:text-foreground" },
                title: "Solo",
                onclick: move |_| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.solo = !c.solo }),
                "S"
            }
            div { class: "w-20", title: "Volume {(ch.volume * 100.0).round()}%",
                Slider { min: 0.0, max: 200.0, step: 1.0, value: (ch.volume * 100.0).round() as f64,
                    oninput: move |v: f64| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.volume = (v / 100.0) as f32 }) }
            }
            div { class: "w-14", title: "Pan {(ch.pan * 100.0).round()}",
                Slider { min: -100.0, max: 100.0, step: 1.0, value: (ch.pan * 100.0).round() as f64,
                    oninput: move |v: f64| s.edit(|p| if let Some(c) = p.channel_mut(id) { c.pan = (v / 100.0) as f32 }) }
            }
            button {
                class: "w-36 truncate rounded-md border bg-background/60 px-2 py-1 text-left text-sm hover:border-primary",
                title: "{ch.name} — {kind}. Click to select, double-click for piano roll",
                onclick: move |_| { ui.write().channel = Some(id); },
                ondoubleclick: move |_| { let mut u = ui.write(); u.channel = Some(id); u.view = View::PianoRoll; },
                div { class: "flex items-center gap-1",
                    span { class: "truncate", "{ch.name}" }
                    if ch.missing { Badge { variant: BadgeVariant::Destructive, "missing" } }
                    if ch.choke_group > 0 { Badge { variant: BadgeVariant::Secondary, "C{ch.choke_group}" } }
                }
            }
            div { class: "flex gap-[3px] pl-1",
                for i in 0..len {
                    {
                        let st = steps[i as usize];
                        let beat_alt = (i / beat_len) % 2 == 1;
                        let bar_start = i > 0 && i % res == 0;
                        let base = if st.on {
                            "bg-primary border-primary"
                        } else if beat_alt {
                            "bg-muted/60 hover:bg-muted"
                        } else {
                            "bg-secondary hover:bg-muted"
                        };
                        let fill = (st.velocity * 100.0).round();
                        rsx! {
                            button {
                                key: "{i}",
                                class: "relative h-7 w-5 overflow-hidden rounded-[3px] border border-transparent {base}",
                                style: if bar_start { "margin-left: 8px" } else { "" },
                                title: "Step {i + 1} · velocity {fill}%",
                                onclick: move |e: MouseEvent| {
                                    if e.modifiers().shift() {
                                        let v = if !st.on { 1.0 } else if st.velocity > 0.8 { 0.75 } else if st.velocity > 0.55 { 0.5 } else if st.velocity > 0.3 { 0.25 } else { 1.0 };
                                        set(i, Step { on: true, velocity: v });
                                    } else {
                                        set(i, Step { on: !st.on, velocity: if st.on { st.velocity } else { st.velocity.max(0.25) } });
                                        if !st.on { s.preview_note(id, 60); }
                                    }
                                    ui.write().channel = Some(id);
                                },
                                oncontextmenu: move |e: MouseEvent| { e.prevent_default(); set(i, Step { on: false, velocity: st.velocity }); },
                                onwheel: move |e: WheelEvent| {
                                    if st.on {
                                        let dy = e.delta().strip_units().y;
                                        let v = (st.velocity - (dy.signum() as f32) * 0.05).clamp(0.05, 1.0);
                                        set(i, Step { on: true, velocity: v });
                                    }
                                },
                                if st.on {
                                    span { class: "absolute bottom-0 left-0 right-0 bg-black/35", style: "height: {100.0 - fill}%; top: 0" }
                                }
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
