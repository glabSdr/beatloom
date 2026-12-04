//! Right-hand panel: settings of the selected channel.

use beatloom_core::model::{ArpDirection, ChannelId, ChannelKind, LayerMode, DeclickMode, LfoShape, LoopMode, StretchMode, SynthParams, SynthPreset, MAX_CHOKE_GROUP, MAX_POLYPHONY};
use beatloom_core::time::{note_name, PITCH_MAX, PITCH_MIN};
use dioxus::prelude::*;

use crate::state::studio;
use crate::ui::*;

#[component]
fn Param(label: String, value: f64, min: f64, max: f64, step: f64, unit: String, oninput: EventHandler<f64>) -> Element {
    let shown = if step < 1.0 { format!("{value:.2}") } else { format!("{value:.0}") };
    rsx! {
        div { class: "flex flex-col gap-1",
            div { class: "flex justify-between",
                Label { "{label}" }
                span { class: "font-mono text-[11px] text-muted-foreground", "{shown}{unit}" }
            }
            Slider { min, max, step, value, oninput: move |v| oninput.call(v) }
        }
    }
}

#[component]
pub fn ChannelSettings() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let Some(id) = s.selected_channel() else {
        return rsx! { aside { class: "w-64 border-l bg-card p-3 text-sm text-muted-foreground", "No channel selected." } };
    };
    let Some(ch) = s.project.read().channel(id).cloned() else { return rsx! {} };
    let edit = move |f: Box<dyn FnOnce(&mut beatloom_core::Channel)>| s.edit(move |p| if let Some(c) = p.channel_mut(id) { f(c) });

    let kind_block = match ch.kind.clone() {
        ChannelKind::Synth { preset, params } => {
            let options: Vec<(String, String)> = SynthPreset::ALL.iter().map(|p| (p.id().to_string(), p.label().to_string())).collect();
            let set_params = move |f: Box<dyn FnOnce(&mut SynthParams)>| {
                s.edit(move |p| if let Some(c) = p.channel_mut(id) { if let ChannelKind::Synth { params, .. } = &mut c.kind { f(params) } })
            };
            rsx! {
                Label { "Synth preset" }
                Select { value: preset.id().to_string(), options,
                    onchange: move |v: String| if let Some(np) = SynthPreset::from_id(&v) {
                        edit(Box::new(move |c| { c.kind = ChannelKind::Synth { preset: np, params: SynthParams::default() }; c.adsr = np.default_adsr(); }))
                    } }
                Param { label: "Tune", value: params.tune as f64, min: -24.0, max: 24.0, step: 1.0, unit: " st",
                    oninput: move |v: f64| set_params(Box::new(move |p| p.tune = v as f32)) }
                Param { label: "Decay", value: params.decay as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                    oninput: move |v: f64| set_params(Box::new(move |p| p.decay = v as f32)) }
                Param { label: "Tone", value: params.tone as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                    oninput: move |v: f64| set_params(Box::new(move |p| p.tone = v as f32)) }
            }
        }
        ChannelKind::Layer { children, mode } => {
            let others: Vec<(ChannelId, String, bool)> = s
                .project
                .read()
                .channels
                .iter()
                .filter(|c| c.id != id && c.layer_children().is_none())
                .map(|c| (c.id, c.name.clone(), children.contains(&c.id)))
                .collect();
            rsx! {
                Label { "Layer" }
                div { class: "flex items-center justify-between gap-2",
                    span { class: "text-xs text-muted-foreground", "Mode" }
                    Select { class: "h-7 w-32", value: format!("{mode:?}"),
                        options: [("All", "All children"), ("Sequential", "Sequential"), ("Random", "Random")].iter().map(|(k, l)| (k.to_string(), l.to_string())).collect::<Vec<_>>(),
                        onchange: move |v: String| {
                            let m = match v.as_str() { "Sequential" => LayerMode::Sequential, "Random" => LayerMode::Random, _ => LayerMode::All };
                            edit(Box::new(move |c| if let ChannelKind::Layer { mode, .. } = &mut c.kind { *mode = m }))
                        } }
                }
                span { class: "text-[11px] text-muted-foreground", "Children (this channel's steps and notes play on them):" }
                for (cid, name, on) in others {
                    div { key: "{cid}", class: "flex items-center justify-between gap-2",
                        span { class: "truncate text-xs", "{name}" }
                        Switch { checked: on, onchange: move |v: bool| edit(Box::new(move |c| if let ChannelKind::Layer { children, .. } = &mut c.kind {
                            children.retain(|x| *x != cid);
                            if v { children.push(cid) }
                        })) }
                    }
                }
            }
        }
        ChannelKind::PolySynth { .. } => rsx! {
            Label { "Poly synth" }
            p { class: "text-xs text-muted-foreground", "Subtractive synth: 3 oscillators, noise, filter, two envelopes, LFO." }
            Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Open the patch editor",
                onclick: move |_| { let mut ui = s.ui; ui.write().modal = crate::state::Modal::Synth(id); }, "Edit patch…" }
        },
        ChannelKind::StringModel { .. } => rsx! {
            Label { "Guitar (string model)" }
            p { class: "text-xs text-muted-foreground", "12-partial plucked string: per-partial decay, pick noise, body, vibrato." }
            if ch.missing { Badge { variant: BadgeVariant::Destructive, "missing — playing the default patch" } }
            crate::views::guitar::StringControls { channel: id }
        },
        ChannelKind::Sampler { path } => {
            let shown = if path.is_empty() { "— no sample —".to_string() } else { path.clone() };
            let path2 = path.clone();
            rsx! {
                Label { "Sample" }
                div { class: "flex items-center gap-1",
                    span { class: "truncate text-xs font-mono select-text", title: "{shown}", "{shown}" }
                    if ch.missing { Badge { variant: BadgeVariant::Destructive, "missing" } }
                }
                if !path.is_empty() {
                    Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Try loading the file again",
                        onclick: move |_| {
                            let mut lib = s.library;
                            lib.write().forget(&path2);
                            let mut p = s.project.peek().clone();
                            let w = lib.write().resolve_project(&mut p);
                            let mut proj = s.project;
                            proj.set(p);
                            if w.is_empty() { s.notify("Samples reloaded", false) } else { s.notify(w.join("; "), true) }
                        },
                        "Reload"
                    }
                }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Reverse" }
                    Switch { checked: ch.sample.reverse, title: "Play the sample backwards", onchange: move |v: bool| edit(Box::new(move |c| c.sample.reverse = v)) }
                }
                Param { label: "Start offset", value: (ch.sample.start * 100.0) as f64, min: 0.0, max: 99.9, step: 0.1, unit: " %",
                    oninput: move |v: f64| edit(Box::new(move |c| c.sample.start = (v / 100.0) as f32)) }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Time / pitch" }
                    Select {
                        class: "h-7 w-32",
                        value: format!("{:?}", ch.sample.stretch),
                        options: vec![("Resample".to_string(), "Resample".to_string()), ("Stretch".to_string(), "Stretch".to_string())],
                        onchange: move |v: String| {
                            let m = if v == "Stretch" { StretchMode::Stretch } else { StretchMode::Resample };
                            edit(Box::new(move |c| c.sample.stretch = m))
                        },
                    }
                }
                Param { label: "Fit to beats (0 = off)", value: ch.sample.stretch_beats as f64, min: 0.0, max: 32.0, step: 0.25, unit: "",
                    oninput: move |v: f64| edit(Box::new(move |c| c.sample.stretch_beats = v as f32)) }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Loop" }
                    Select {
                        class: "h-7 w-32",
                        value: format!("{:?}", ch.sample.loop_mode),
                        options: [(LoopMode::Off, "Off"), (LoopMode::Forward, "Forward"), (LoopMode::PingPong, "Ping-pong")]
                            .iter().map(|(m, l)| (format!("{m:?}"), l.to_string())).collect::<Vec<_>>(),
                        onchange: move |v: String| {
                            let m = match v.as_str() { "Forward" => LoopMode::Forward, "PingPong" => LoopMode::PingPong, _ => LoopMode::Off };
                            edit(Box::new(move |c| c.sample.loop_mode = m))
                        },
                    }
                }
                {
                    let n_slices = ch.sample.slices.len();
                    let path3 = path.clone();
                    let path4 = path.clone();
                    rsx! {
                        div { class: "flex items-center justify-between gap-1",
                            Label { "Slices" }
                            span { class: "font-mono text-[11px] text-muted-foreground", if n_slices == 0 { "none" } else { "{n_slices}" } }
                        }
                        div { class: "flex flex-wrap gap-1",
                            Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Slice at transients (drum hits)",
                                onclick: move |_| {
                                    match s.library.peek().get(&path3) {
                                        Some(data) => { let sl = data.detect_slices(0.5); edit(Box::new(move |c| c.sample.slices = sl)) }
                                        None => s.notify("Load the sample first", true),
                                    }
                                }, "Auto" }
                            for n in [4usize, 8, 16] {
                                Button { key: "{n}", variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Slice into {n} equal parts",
                                    onclick: move |_| edit(Box::new(move |c| c.sample.slices = beatloom_core::sample::SampleData::equal_slices(n))), "÷{n}" }
                            }
                            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| edit(Box::new(move |c| { c.sample.slices.clear(); c.sample.slice_map = false; })), "Clear" }
                        }
                        if n_slices > 0 {
                            div { class: "flex items-center justify-between gap-2",
                                Label { "Slice map" }
                                Switch { checked: ch.sample.slice_map, title: "Root key plays slice 1, the next key slice 2, …",
                                    onchange: move |v: bool| edit(Box::new(move |c| c.sample.slice_map = v)) }
                            }
                            Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Write one note per slice into the current pattern, at the slices' original timing",
                                onclick: move |_| {
                                    let Some(secs) = s.library.peek().get(&path4).map(|d| d.duration_secs()) else { s.notify("Load the sample first", true); return };
                                    let pat = s.current_pattern();
                                    let mut n = None;
                                    s.edit(|p| n = p.chop_slices_to_pattern(pat, id, secs));
                                    if let Some(n) = n { s.notify(format!("Chopped into {n} notes"), false) }
                                }, "Chop → pattern" }
                        }
                    }
                }
                if ch.sample.loops() {
                    Param { label: "Loop start", value: (ch.sample.loop_start * 100.0) as f64, min: 0.0, max: 99.0, step: 0.1, unit: " %",
                        oninput: move |v: f64| edit(Box::new(move |c| { c.sample.loop_start = (v / 100.0) as f32; c.sample.loop_end = c.sample.loop_end.max(c.sample.loop_start + 0.01); })) }
                    Param { label: "Loop end", value: (ch.sample.loop_end * 100.0) as f64, min: 1.0, max: 100.0, step: 0.1, unit: " %",
                        oninput: move |v: f64| edit(Box::new(move |c| { c.sample.loop_end = (v / 100.0) as f32; c.sample.loop_start = c.sample.loop_start.min(c.sample.loop_end - 0.01); })) }
                }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Normalize" }
                    Switch { checked: ch.sample.normalize, title: "Raise the sample so its loudest point reaches full scale", onchange: move |v: bool| edit(Box::new(move |c| c.sample.normalize = v)) }
                }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Declick" }
                    Select {
                        class: "h-7 w-36",
                        value: ch.declick.id().to_string(),
                        options: DeclickMode::ALL.iter().map(|m| (m.id().to_string(), m.label().to_string())).collect::<Vec<_>>(),
                        onchange: move |v: String| if let Some(m) = DeclickMode::ALL.iter().copied().find(|m| m.id() == v) { edit(Box::new(move |c| c.declick = m)) },
                    }
                }
                p { class: "text-[11px] text-muted-foreground", "Pick a file in the browser and press “→ Selected” to assign it." }
            }
        }
    };

    rsx! {
        aside { class: "w-64 shrink-0 overflow-y-auto border-l bg-card p-3 flex flex-col gap-3",
            div { class: "flex flex-col gap-1",
                Label { "Channel" }
                Input { value: ch.name.clone(), onchange: move |v: String| { let v = v.trim().to_string(); if !v.is_empty() { edit(Box::new(move |c| c.name = v)) } } }
            }
            div { class: "flex flex-col gap-1",
                Label { "Group" }
                Input { value: ch.group.clone(), placeholder: "e.g. Drums (empty = Unsorted)", onchange: move |v: String| { let v = v.trim().to_string(); edit(Box::new(move |c| c.group = v)) } }
            }
            div { class: "flex flex-col gap-2 rounded-lg border p-3", {kind_block} }
            div { class: "flex flex-col gap-2 rounded-lg border p-3",
                Param { label: "Pitch", value: ch.pitch as f64, min: -48.0, max: 48.0, step: 1.0, unit: " st",
                    oninput: move |v: f64| edit(Box::new(move |c| c.pitch = v as f32)) }
                div { class: "flex items-center justify-between gap-2",
                    Label { "Root note" }
                    Select {
                        class: "h-7 w-24",
                        value: ch.root_note.to_string(),
                        options: (PITCH_MIN..=PITCH_MAX).rev().map(|n| (n.to_string(), note_name(n))).collect::<Vec<_>>(),
                        onchange: move |v: String| if let Ok(n) = v.parse::<u8>() { edit(Box::new(move |c| c.root_note = n)) },
                    }
                }
                Param { label: "Attack", value: ch.adsr.attack as f64, min: 0.0, max: 2.0, step: 0.001, unit: " s",
                    oninput: move |v: f64| edit(Box::new(move |c| c.adsr.attack = v as f32)) }
                Param { label: "Decay", value: ch.adsr.decay as f64, min: 0.0, max: 2.0, step: 0.001, unit: " s",
                    oninput: move |v: f64| edit(Box::new(move |c| c.adsr.decay = v as f32)) }
                Param { label: "Sustain", value: ch.adsr.sustain as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                    oninput: move |v: f64| edit(Box::new(move |c| c.adsr.sustain = v as f32)) }
                Param { label: "Release", value: ch.adsr.release as f64, min: 0.0, max: 4.0, step: 0.001, unit: " s",
                    oninput: move |v: f64| edit(Box::new(move |c| c.adsr.release = v as f32)) }
            }
            div { class: "grid grid-cols-2 gap-2",
                div { class: "flex flex-col gap-1",
                    Label { "Choke group" }
                    Select {
                        value: ch.choke_group.to_string(),
                        options: (0..=MAX_CHOKE_GROUP).map(|g| (g.to_string(), if g == 0 { "None".to_string() } else { format!("Group {g}") })).collect::<Vec<_>>(),
                        onchange: move |v: String| if let Ok(g) = v.parse::<u8>() { edit(Box::new(move |c| c.choke_group = g)) },
                    }
                }
                div { class: "flex flex-col gap-1",
                    Label { "Polyphony" }
                    Select {
                        value: ch.polyphony.to_string(),
                        options: [1u8, 2, 4, 6, 8, 12, 16, 24, 32, MAX_POLYPHONY].iter().map(|g| (g.to_string(), g.to_string())).collect::<Vec<_>>(),
                        onchange: move |v: String| if let Ok(g) = v.parse::<u8>() { edit(Box::new(move |c| c.polyphony = g)) },
                    }
                }
            }
            div { class: "flex flex-col gap-2 rounded-lg border p-3",
                div { class: "flex items-center justify-between gap-2",
                    Label { "Filter" }
                    Switch { checked: ch.filter.enabled, title: "Low-pass filter with envelope", onchange: move |v: bool| edit(Box::new(move |c| c.filter.enabled = v)) }
                }
                if ch.filter.enabled {
                    Param { label: "Cutoff", value: ch.filter.cutoff_hz(0.0).round() as f64, min: 20.0, max: 20000.0, step: 1.0, unit: " Hz",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.cutoff = ((v.max(20.0) / 20.0).ln() / 1000f64.ln()) as f32)) }
                    Param { label: "Resonance", value: ch.filter.resonance as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.resonance = v as f32)) }
                    Param { label: "Env amount", value: ch.filter.env_amount as f64, min: -1.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.env_amount = v as f32)) }
                    Param { label: "Env attack", value: ch.filter.env.attack as f64, min: 0.0, max: 2.0, step: 0.001, unit: " s",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.env.attack = v as f32)) }
                    Param { label: "Env decay", value: ch.filter.env.decay as f64, min: 0.0, max: 2.0, step: 0.001, unit: " s",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.env.decay = v as f32)) }
                    Param { label: "Env sustain", value: ch.filter.env.sustain as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.env.sustain = v as f32)) }
                    Param { label: "Env release", value: ch.filter.env.release as f64, min: 0.0, max: 4.0, step: 0.001, unit: " s",
                        oninput: move |v: f64| edit(Box::new(move |c| c.filter.env.release = v as f32)) }
                }
            }
            div { class: "flex flex-col gap-2 rounded-lg border p-3",
                div { class: "flex items-center justify-between gap-2",
                    Label { "Arpeggiator" }
                    Switch { checked: ch.arp.enabled, title: "Play held piano-roll notes as an arpeggio", onchange: move |v: bool| edit(Box::new(move |c| c.arp.enabled = v)) }
                }
                if ch.arp.enabled {
                    div { class: "grid grid-cols-2 gap-2",
                        Select { class: "h-7", value: format!("{:?}", ch.arp.direction),
                            options: [("Up", "Up"), ("Down", "Down"), ("UpDown", "Up & down"), ("Random", "Random")].iter().map(|(k, l)| (k.to_string(), l.to_string())).collect::<Vec<_>>(),
                            onchange: move |v: String| {
                                let d = match v.as_str() { "Down" => ArpDirection::Down, "UpDown" => ArpDirection::UpDown, "Random" => ArpDirection::Random, _ => ArpDirection::Up };
                                edit(Box::new(move |c| c.arp.direction = d))
                            } }
                        Select { class: "h-7", value: ch.arp.time.to_string(), title: "Step length",
                            options: [(96u32, "1/4"), (48, "1/8"), (24, "1/16"), (12, "1/32")].iter().map(|(t, l)| (t.to_string(), l.to_string())).collect::<Vec<_>>(),
                            onchange: move |v: String| if let Ok(t) = v.parse::<u32>() { edit(Box::new(move |c| c.arp.time = t)) } }
                        Select { class: "h-7", value: ch.arp.range.to_string(), title: "Octave range",
                            options: (1u8..=4).map(|r| (r.to_string(), format!("{r} oct"))).collect::<Vec<_>>(),
                            onchange: move |v: String| if let Ok(r) = v.parse::<u8>() { edit(Box::new(move |c| c.arp.range = r)) } }
                        Select { class: "h-7", value: ch.arp.repeat.to_string(), title: "Repeat each note",
                            options: (1u8..=4).map(|r| (r.to_string(), format!("×{r}"))).collect::<Vec<_>>(),
                            onchange: move |v: String| if let Ok(r) = v.parse::<u8>() { edit(Box::new(move |c| c.arp.repeat = r)) } }
                    }
                    Param { label: "Gate", value: (ch.arp.gate * 100.0) as f64, min: 5.0, max: 100.0, step: 1.0, unit: " %",
                        oninput: move |v: f64| edit(Box::new(move |c| c.arp.gate = (v / 100.0) as f32)) }
                }
            }
            div { class: "flex flex-col gap-2 rounded-lg border p-3",
                div { class: "flex items-center justify-between gap-2",
                    Label { "LFO" }
                    Switch { checked: ch.lfo.enabled, title: "Low-frequency oscillator", onchange: move |v: bool| edit(Box::new(move |c| c.lfo.enabled = v)) }
                }
                if ch.lfo.enabled {
                    div { class: "flex items-center justify-between gap-2",
                        Label { "Shape" }
                        Select { class: "h-7 w-28", value: format!("{:?}", ch.lfo.shape),
                            options: vec![("Sine".to_string(), "Sine".to_string()), ("Triangle".to_string(), "Triangle".to_string()), ("Square".to_string(), "Square".to_string())],
                            onchange: move |v: String| {
                                let sh = match v.as_str() { "Triangle" => LfoShape::Triangle, "Square" => LfoShape::Square, _ => LfoShape::Sine };
                                edit(Box::new(move |c| c.lfo.shape = sh))
                            } }
                    }
                    Param { label: "Rate", value: ch.lfo.rate_hz as f64, min: 0.05, max: 20.0, step: 0.05, unit: " Hz",
                        oninput: move |v: f64| edit(Box::new(move |c| c.lfo.rate_hz = v as f32)) }
                    Param { label: "→ Volume", value: ch.lfo.volume as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.lfo.volume = v as f32)) }
                    Param { label: "→ Pan", value: ch.lfo.pan as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.lfo.pan = v as f32)) }
                    Param { label: "→ Cutoff", value: ch.lfo.cutoff as f64, min: 0.0, max: 1.0, step: 0.01, unit: "",
                        oninput: move |v: f64| edit(Box::new(move |c| c.lfo.cutoff = v as f32)) }
                    Param { label: "→ Pitch", value: ch.lfo.pitch as f64, min: 0.0, max: 12.0, step: 0.05, unit: " st",
                        oninput: move |v: f64| edit(Box::new(move |c| c.lfo.pitch = v as f32)) }
                }
            }
            div { class: "flex flex-col gap-2 rounded-lg border p-3",
                div { class: "flex items-center justify-between gap-2",
                    Label { "Mono" }
                    Switch { checked: ch.mono, title: "One note at a time", onchange: move |v: bool| edit(Box::new(move |c| c.mono = v)) }
                    Label { "Porta" }
                    Switch { checked: ch.porta, title: "Glide from the previous note's pitch", onchange: move |v: bool| edit(Box::new(move |c| c.porta = v)) }
                }
                Param { label: "Swing mix", value: (ch.swing_mix * 100.0) as f64, min: 0.0, max: 100.0, step: 1.0, unit: " %",
                    oninput: move |v: f64| edit(Box::new(move |c| c.swing_mix = (v / 100.0) as f32)) }
                Param { label: "Slide time", value: ch.slide_time as f64, min: 0.0, max: 2.0, step: 0.01, unit: " s",
                    oninput: move |v: f64| edit(Box::new(move |c| c.slide_time = v as f32)) }
            }
            div { class: "flex gap-2 pt-1",
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Preview C4",
                    onclick: move |_| s.preview_note(id, 60), "▶ Preview" }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, title: "Duplicate channel",
                    onclick: move |_| {
                        let mut nid = 0;
                        s.edit(|p| if let Some(c) = p.channel(id).cloned() {
                            let name = p.unique_channel_name(&c.name);
                            nid = p.add_channel(|_| beatloom_core::Channel { name, ..c });
                        });
                        ui.write().channel = Some(nid);
                    }, "Duplicate" }
                Button { variant: ButtonVariant::Destructive, size: ButtonSize::Xs, title: "Delete channel and its steps/notes",
                    onclick: move |_| { s.edit(|p| p.remove_channel(id)); ui.write().channel = None; }, "Delete" }
            }
        }
    }
}
