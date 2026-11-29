//! Poly-synth patch editor: preset bar (factory + user, Save / Save As), one card per section,
//! and an audition keyboard. Every control is generated from `core::polysynth::registry()` —
//! there is no per-parameter UI code.

use beatloom_core::engine::Command;
use beatloom_core::model::{ChannelId, ChannelKind, Project};
use beatloom_core::polysynth::presets::{self, Preset};
use beatloom_core::polysynth::{is_choice, visible_params, PatchField, PatchParam, Section, SynthPatch};
use dioxus::prelude::*;

use super::fx::{slider_pos, slider_value, ParamDrag};
use crate::state::{studio, Modal};
use crate::ui::*;

/// Where user presets are stored (this machine only; projects carry their patches inline).
pub fn user_preset_dir() -> std::path::PathBuf {
    crate::settings::config_dir().join("presets")
}

/// User presets (problems are logged to stderr; the list is what could be read).
pub fn user_presets() -> Vec<Preset> {
    let (list, errors) = presets::load_user_presets(&user_preset_dir());
    for e in errors {
        eprintln!("beatloom: user {e}");
    }
    list
}

/// The channel's patch for editing. A missing or unreadable patch is replaced by INIT on the
/// first edit (the channel then stops being "missing").
pub fn patch_mut(p: &mut Project, id: ChannelId) -> Option<&mut SynthPatch> {
    let c = p.channel_mut(id)?;
    let ChannelKind::PolySynth { patch, .. } = &mut c.kind else { return None };
    if patch.patch.is_none() {
        *patch = PatchField::new(SynthPatch::init());
        c.missing = false;
    }
    match &mut c.kind {
        ChannelKind::PolySynth { patch, .. } => patch.patch.as_mut(),
        _ => None,
    }
}

/// Set one registry parameter on a channel's patch.
pub fn set_param(p: &mut Project, id: ChannelId, param: &PatchParam, v: f32) {
    if let Some(patch) = patch_mut(p, id) {
        param.apply(patch, v);
    }
}

fn format_value(v: f32, step: f32) -> String {
    if step >= 1.0 || v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// Registry index of a parameter (drag key).
fn param_index(key: &str) -> usize {
    beatloom_core::polysynth::registry().position(|p| p.key == key).unwrap_or(0)
}

/// Audition keyboard: one octave from C4.
const KEYS: [(u8, &str, bool); 13] = [
    (60, "C", false), (61, "C♯", true), (62, "D", false), (63, "D♯", true), (64, "E", false), (65, "F", false), (66, "F♯", true),
    (67, "G", false), (68, "G♯", true), (69, "A", false), (70, "A♯", true), (71, "B", false), (72, "C", false),
];

#[component]
pub fn SynthDialog(channel: ChannelId) -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut drag = use_signal(ParamDrag::default);
    let mut user = use_signal(user_presets);
    let mut save_as = use_signal(|| None::<String>);
    let (name, patch, preset_id, missing, index) = {
        let p = s.project.read();
        let Some(c) = p.channel(channel) else { return rsx! {} };
        let ChannelKind::PolySynth { patch, preset } = &c.kind else { return rsx! {} };
        let index = p.channels.iter().position(|x| x.id == channel).unwrap_or(0);
        (c.name.clone(), patch.effective(), preset.clone(), c.missing, index)
    };
    let current = preset_id.as_deref().and_then(|id| presets::find(id, &user.read()).cloned());
    let modified = current.as_ref().is_some_and(|pr| pr.patch != patch);
    let can_save = current.as_ref().is_some_and(|pr| !pr.factory);
    let mut options: Vec<(String, String)> = vec![("".into(), if current.is_none() { "— no preset —".into() } else { "Presets…".into() })];
    options.extend(presets::factory().iter().map(|p| (p.id.clone(), format!("Factory · {}", p.name))));
    options.extend(user.read().iter().map(|p| (p.id.clone(), format!("User · {}", p.name))));
    let title = format!("{name} — poly synth");

    rsx! {
        Dialog { title, style: "max-width: 1080px;", on_close: move |_| ui.write().modal = Modal::None,
            // Preset bar.
            div { class: "flex items-center gap-2",
                span { class: "bl-label", "Preset" }
                Select { class: "h-7 w-64 text-xs", value: preset_id.clone().unwrap_or_default(), options,
                    title: "Load a preset (its patch is copied into this channel)",
                    onchange: move |id: String| {
                        if let Some(pr) = presets::find(&id, &user.peek()).cloned() {
                            s.edit_step("Load preset", |p| { presets::assign(p, channel, &pr); });
                        }
                    } }
                if let Some(pr) = &current {
                    span { class: "bl-value text-muted-foreground", if modified { "{pr.name} (modified)" } else { "{pr.name}" } }
                }
                if missing {
                    Badge { variant: BadgeVariant::Destructive, "missing — playing INIT" }
                }
                div { class: "flex-1" }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, disabled: !can_save || !modified,
                    title: if can_save { "Overwrite this user preset" } else { "Factory presets are read-only: use Save As" },
                    onclick: move |_| {
                        let Some(pr) = presets::find(preset_id.as_deref().unwrap_or(""), &user.peek()).cloned() else { return };
                        let patch = s.project.peek().channel(channel).and_then(|c| c.synth_patch().cloned()).unwrap_or_default();
                        match presets::save_user_preset(&user_preset_dir(), &pr.name, &patch) {
                            Ok(_) => { user.set(user_presets()); s.notify(format!("Saved preset {}", pr.name), false); }
                            Err(e) => s.notify(e, true),
                        }
                    },
                    "Save" }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, title: "Save this patch as a new user preset",
                    onclick: move |_| save_as.set(Some(String::new())), "Save As…" }
            }
            if let Some(text) = save_as.read().clone() {
                div { class: "flex items-center gap-2",
                    span { class: "bl-label", "Name" }
                    Input { class: "h-7 w-64", value: text, placeholder: "My preset",
                        oninput: move |v: String| save_as.set(Some(v)),
                        onenter: move |_| {
                            let name = save_as.peek().clone().unwrap_or_default();
                            if name.trim().is_empty() { s.notify("Give the preset a name", true); return; }
                            let patch = s.project.peek().channel(channel).and_then(|c| c.synth_patch().cloned()).unwrap_or_default();
                            match presets::save_user_preset(&user_preset_dir(), &name, &patch) {
                                Ok(pr) => {
                                    user.set(user_presets());
                                    s.edit_step("Save preset", |p| if let Some(c) = p.channel_mut(channel) {
                                        if let ChannelKind::PolySynth { preset, .. } = &mut c.kind { *preset = Some(pr.id.clone()); }
                                    });
                                    s.notify(format!("Saved preset {}", pr.name), false);
                                    save_as.set(None);
                                }
                                Err(e) => s.notify(e, true),
                            }
                        } }
                    span { class: "text-xs text-muted-foreground", "Enter saves · user presets stay on this computer" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| save_as.set(None), "Cancel" }
                }
            }
            // Sections, generated from the registry.
            div { class: "grid gap-2 overflow-y-auto pr-1", style: "grid-template-columns: repeat(3, minmax(0, 1fr)); max-height: 58vh;",
                for sec in Section::ALL {
                    div { key: "{sec:?}", class: "rounded-lg border bg-card p-3",
                        div { class: "bl-label pb-1", "{sec.label()}" }
                        div { class: "grid gap-1", style: "grid-template-columns: 5.5rem 1fr 3.5rem; align-items: center;",
                            // String controls appear only while the slot's wave is Pluck.
                            for param in visible_params(sec, &patch) {
                                {
                                    let v = (param.get)(&patch);
                                    let spec = param.spec;
                                    let idx = param_index(param.key);
                                    rsx! {
                                        div { key: "{param.key}", style: "display: contents;",
                                            span { class: "truncate text-xs text-muted-foreground", title: "{spec.name}", "{spec.name}" }
                                            if is_choice(param) {
                                                {
                                                    let labels = match spec.kind { beatloom_core::fx::ParamKind::Choice(l) => l, _ => &[] };
                                                    rsx! {
                                                        Select { class: "h-7 text-xs", value: (v.round() as usize).to_string(),
                                                            options: labels.iter().enumerate().map(|(j, l)| (j.to_string(), l.to_string())).collect::<Vec<_>>(),
                                                            onchange: move |x: String| if let Ok(j) = x.parse::<f32>() { drag.write().release(); s.edit_step("Synth parameter", |p| set_param(p, channel, param, j)) } }
                                                        span {}
                                                    }
                                                }
                                            } else {
                                                Slider { min: 0.0, max: 1000.0, step: 1.0, value: slider_pos(&spec, v),
                                                    title: "{spec.name}: {format_value(v, param.step)} {spec.unit}",
                                                    oninput: move |pos: f64| {
                                                        let val = slider_value(&spec, pos);
                                                        if drag.write().input(idx, 0) {
                                                            s.edit_step("Synth parameter", |p| set_param(p, channel, param, val));
                                                        } else {
                                                            s.edit_silent(|p| set_param(p, channel, param, val));
                                                        }
                                                    },
                                                    onchange: move |_| drag.write().release() }
                                                span { class: "bl-value text-right", title: "{spec.unit}", "{format_value(v, param.step)} {spec.unit}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Audition keyboard (C4–C5): click and hold-free preview of the current patch.
            div { class: "flex items-center gap-2",
                span { class: "bl-label", "Audition" }
                div { class: "flex gap-1",
                    for (pitch, label, black) in KEYS {
                        button { key: "{pitch}",
                            class: if black { "bl-btn h-6 w-6 text-[10px]" } else { "bl-btn-ghost h-6 w-6 text-[10px]" },
                            title: "Play {label} ({pitch})",
                            onmousedown: move |_| { s.audio.clone().write().send(Command::NoteOn { channel: index as u16, pitch, velocity: 0.8, gate_secs: 0.5 }); },
                            "{label}"
                        }
                    }
                }
                span { class: "text-xs text-muted-foreground", "Each key plays half a second; play it properly from the piano roll." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::model::{Channel, History};
    use beatloom_core::polysynth::{param, registry};

    #[test]
    fn every_control_comes_from_the_registry_and_edits_the_channel_patch() {
        let mut p = Project::empty();
        let id = p.add_user_channel(|id| Channel::poly_synth(id, "P", SynthPatch::init(), Some("factory:init".into())));
        for prm in registry() {
            let v = if is_choice(prm) { prm.spec.max } else { slider_value(&prm.spec, 700.0) };
            set_param(&mut p, id, prm, v);
            let got = (prm.get)(p.channel(id).unwrap().synth_patch().unwrap());
            assert!((got - prm.clamp(v)).abs() <= 1e-3 * prm.spec.max.abs().max(1.0), "{}: {got} vs {v}", prm.key);
        }
        // Each section renders at least one control; no section is empty.
        for s in Section::ALL {
            assert!(visible_params(s, &SynthPatch::init()).count() >= 1);
        }
    }

    #[test]
    fn choosing_pluck_reveals_the_string_controls_for_that_slot_only() {
        let mut p = Project::empty();
        let id = p.add_user_channel(|id| Channel::poly_synth(id, "P", SynthPatch::init(), None));
        let shown = |p: &Project, s: Section| visible_params(s, p.channel(id).unwrap().synth_patch().unwrap()).filter(|x| x.key.contains(".pluck.")).count();
        assert_eq!(shown(&p, Section::Osc2), 0);
        set_param(&mut p, id, param("osc2.wave").unwrap(), 4.0); // Pluck
        assert_eq!(shown(&p, Section::Osc2), 4);
        assert_eq!((shown(&p, Section::Osc1), shown(&p, Section::Osc3)), (0, 0));
        set_param(&mut p, id, param("osc2.pluck.decay").unwrap(), 250.0);
        assert_eq!(p.channel(id).unwrap().synth_patch().unwrap().pluck[1].decay_s, 0.25);
        // Back to Saw: the controls hide, the values stay (switching back restores them).
        set_param(&mut p, id, param("osc2.wave").unwrap(), 2.0);
        assert_eq!(shown(&p, Section::Osc2), 0);
        assert_eq!(p.channel(id).unwrap().synth_patch().unwrap().pluck[1].decay_s, 0.25);
    }

    #[test]
    fn choosing_kick_reveals_the_drum_controls_for_that_slot_and_the_drum_switches() {
        let mut p = Project::empty();
        let id = p.add_user_channel(|id| Channel::poly_synth(id, "P", SynthPatch::init(), None));
        let shown = |p: &Project, s: Section| visible_params(s, p.channel(id).unwrap().synth_patch().unwrap()).filter(|x| x.key.contains("kick")).count();
        assert_eq!((shown(&p, Section::Osc1), shown(&p, Section::Voice)), (0, 0));
        set_param(&mut p, id, param("osc1.wave").unwrap(), 5.0); // Kick
        assert_eq!((shown(&p, Section::Osc1), shown(&p, Section::Osc2), shown(&p, Section::Voice)), (6, 0, 2));
        set_param(&mut p, id, param("osc1.kick.tune").unwrap(), 24.0); // C2
        set_param(&mut p, id, param("voice.kick_hold").unwrap(), 1.0);
        let patch = p.channel(id).unwrap().synth_patch().unwrap();
        assert_eq!((patch.kick[0].tune, patch.kick_hold), (36, true));
        // Back to Sine: the drum controls hide, the values stay.
        set_param(&mut p, id, param("osc1.wave").unwrap(), 0.0);
        assert_eq!((shown(&p, Section::Osc1), shown(&p, Section::Voice)), (0, 0));
        assert_eq!(p.channel(id).unwrap().synth_patch().unwrap().kick[0].tune, 36);
    }

    #[test]
    fn a_slider_drag_on_a_patch_parameter_is_one_undo_step() {
        let mut p = Project::empty();
        let id = p.add_user_channel(|id| Channel::poly_synth(id, "P", SynthPatch::init(), None));
        let before = p.clone();
        let cutoff = param("filter.cutoff").unwrap();
        let mut h: History<Project> = History::new(50);
        let mut d = ParamDrag::default();
        for n in 0..60u64 {
            if d.input(param_index(cutoff.key), 0) {
                h.push(&format!("Synth parameter ({n})"), p.clone(), n * 1000);
            }
            set_param(&mut p, id, cutoff, slider_value(&cutoff.spec, n as f64 * 10.0));
        }
        d.release();
        assert_eq!(h.labels().len(), 1);
        assert_eq!(h.undo(p).unwrap(), before);
    }

    #[test]
    fn editing_a_missing_channel_starts_from_init() {
        let mut p = Project::empty();
        let id = p.add_user_channel(|id| Channel::poly_synth(id, "P", SynthPatch::init(), Some("user:gone".into())));
        if let ChannelKind::PolySynth { patch, .. } = &mut p.channel_mut(id).unwrap().kind {
            *patch = PatchField::default();
        }
        p.channel_mut(id).unwrap().missing = true;
        set_param(&mut p, id, param("osc1.level").unwrap(), 0.5);
        let c = p.channel(id).unwrap();
        assert!(!c.missing);
        assert_eq!(c.synth_patch().unwrap().osc[0].level, 0.5);
        assert_eq!(c.synth_patch().unwrap().osc[1], SynthPatch::init().osc[1]);
    }
}
