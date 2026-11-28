//! Slider — adapted from rust-ui `slider.rs` (MIT): native range input, parent-controlled.
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Slider(
    #[props(into, optional)] class: Option<String>,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    value: f64,
    #[props(into, optional)] title: Option<String>,
    #[props(default)] disabled: bool,
    oninput: EventHandler<f64>,
    /// Fires when the user lets go (native `change`): ends a drag.
    #[props(optional)] onchange: Option<EventHandler<f64>>,
) -> Element {
    let merged = cn(&["h-4 w-full cursor-default accent-[var(--primary)] disabled:opacity-50", class.as_deref().unwrap_or("")]);
    rsx! {
        input {
            "data-name": "Slider",
            r#type: "range",
            class: "{merged}",
            min: "{min}",
            max: "{max}",
            step: "{step}",
            value: "{value}",
            title: title.unwrap_or_default(),
            disabled,
            onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
            oninput: move |e: FormEvent| {
                if let Ok(v) = e.value().parse::<f64>() {
                    oninput.call(v);
                }
            },
            onchange: move |e: FormEvent| {
                if let (Some(h), Ok(v)) = (&onchange, e.value().parse::<f64>()) {
                    h.call(v);
                }
            },
        }
    }
}
