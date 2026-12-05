//! String-model (guitar) channels in the app: creating one, editing its patch, and the
//! registry-driven controls shown in the channel settings and the fretboard panel. Every control
//! comes from `core::stringmodel::registry()` — there is no per-parameter UI code.

use beatloom_core::model::{Channel, ChannelId, ChannelKind, Project};
use beatloom_core::stringmodel::{registry, StringField, StringParam, StringPatch};
use dioxus::prelude::*;

use super::fx::{slider_pos, slider_value, ParamDrag};
use crate::state::studio;
use crate::ui::*;

/// Add a string-model channel named "Guitar" (made unique) with the console's defaults.
pub fn create_guitar_channel(p: &mut Project) -> ChannelId {
    let name = p.unique_channel_name("Guitar");
    p.add_user_channel(|id| Channel::string_model(id, name, StringPatch::default()))
}

/// Rack "+ Guitar": add a guitar channel (one undo step), select it and open the piano roll,
/// where its fretboard sits under the note grid.
pub fn add_guitar(s: crate::state::Studio) {
    let mut id = 0;
    s.edit_step("Add guitar channel", |p| id = create_guitar_channel(p));
    open_neck(s, id);
}

/// Select `id` and show it in the piano roll with the neck open.
pub fn open_neck(s: crate::state::Studio, id: ChannelId) {
    let mut ui = s.ui;
    let mut u = ui.write();
    u.channel = Some(id);
    u.view = crate::state::View::PianoRoll;
    u.neck_open = true;
}

/// The channel's patch for editing. An unreadable (missing) patch is replaced by the default on
/// the first edit, and the channel stops being missing.
pub fn patch_mut(p: &mut Project, id: ChannelId) -> Option<&mut StringPatch> {
    let c = p.channel_mut(id)?;
    let ChannelKind::StringModel { patch } = &mut c.kind else { return None };
    if patch.patch.is_none() {
        *patch = StringField::new(StringPatch::default());
        c.missing = false;
    }
    c.string_patch_mut()
}

/// Set one registry parameter on a channel's patch.
pub fn set_param(p: &mut Project, id: ChannelId, param: &StringParam, v: f32) {
    if let Some(patch) = patch_mut(p, id) {
        param.apply(patch, v);
    }
}

fn format_value(v: f32, step: f32) -> String {
    if step >= 1.0 || v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else if v.abs() >= 0.1 || v == 0.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

/// The string-model parameters of `channel` (sliders and the tuning select).
#[component]
pub fn StringControls(channel: ChannelId) -> Element {
    let s = studio();
    let mut drag = use_signal(ParamDrag::default);
    let Some(patch) = s.project.read().channel(channel).and_then(|c| match &c.kind {
        ChannelKind::StringModel { patch } => Some(patch.effective()),
        _ => None,
    }) else {
        return rsx! {};
    };
    rsx! {
        div { class: "grid gap-1", style: "grid-template-columns: 4.5rem minmax(0, 1fr) 3rem; align-items: center;",
            for (idx, param) in registry().enumerate() {
                {
                    let v = (param.get)(&patch);
                    let spec = param.spec;
                    rsx! {
                        div { key: "{param.key}", style: "display: contents;",
                            span { class: "bl-label truncate", title: "{spec.name}", "{spec.name}" }
                            if param.is_choice() {
                                {
                                    let labels = match spec.kind { beatloom_core::fx::ParamKind::Choice(l) => l, _ => &[] };
                                    rsx! {
                                        Select { class: "h-7 text-xs", value: (v.round() as usize).to_string(),
                                            options: labels.iter().enumerate().map(|(j, l)| (j.to_string(), l.to_string())).collect::<Vec<_>>(),
                                            onchange: move |x: String| if let Ok(j) = x.parse::<f32>() { drag.write().release(); s.edit_step("Guitar parameter", |p| set_param(p, channel, param, j)) } }
                                        span {}
                                    }
                                }
                            } else {
                                Slider { min: 0.0, max: 1000.0, step: 1.0, value: slider_pos(&spec, v),
                                    title: "{spec.name}: {format_value(v, param.step)} {spec.unit}",
                                    oninput: move |pos: f64| {
                                        let val = slider_value(&spec, pos);
                                        if drag.write().input(idx, 0) {
                                            s.edit_step("Guitar parameter", |p| set_param(p, channel, param, val));
                                        } else {
                                            s.edit_silent(|p| set_param(p, channel, param, val));
                                        }
                                    },
                                    onchange: move |_| drag.write().release() }
                                span { class: "bl-value text-right", "{format_value(v, param.step)} {spec.unit}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beatloom_core::stringmodel::{param, Tuning};

    #[test]
    fn create_guitar_channel_adds_a_default_string_model_channel_with_unique_names() {
        let mut p = Project::empty();
        let a = create_guitar_channel(&mut p);
        let b = create_guitar_channel(&mut p);
        let (ca, cb) = (p.channel(a).unwrap(), p.channel(b).unwrap());
        assert_eq!(ca.string_patch(), Some(&StringPatch::default()));
        assert_ne!(ca.name, cb.name);
        assert!(ca.name.starts_with("Guitar"));
    }

    #[test]
    fn every_control_comes_from_the_registry_and_edits_the_channel_patch() {
        let mut p = Project::empty();
        let id = create_guitar_channel(&mut p);
        for prm in registry() {
            let v = if prm.is_choice() { prm.spec.max } else { slider_value(&prm.spec, 700.0) };
            set_param(&mut p, id, prm, v);
            let got = (prm.get)(p.channel(id).unwrap().string_patch().unwrap());
            assert!((got - prm.clamp(v)).abs() <= 1e-3 * prm.spec.max.abs().max(1.0), "{}: {got} vs {v}", prm.key);
        }
        assert_eq!(p.channel(id).unwrap().string_patch().unwrap().tuning, Tuning::Bass5);
    }

    #[test]
    fn editing_a_missing_guitar_starts_from_the_default_patch() {
        let mut p = Project::empty();
        let id = create_guitar_channel(&mut p);
        let c = p.channel_mut(id).unwrap();
        c.kind = ChannelKind::StringModel { patch: StringField { patch: None, raw: Some(serde_json::json!({"engine": "string-model", "tuning": "open_g"})) } };
        c.missing = true;
        set_param(&mut p, id, param("string.decay").unwrap(), 5.0);
        let c = p.channel(id).unwrap();
        assert!(!c.missing);
        assert_eq!(c.string_patch().unwrap().decay, 5.0);
    }
}
