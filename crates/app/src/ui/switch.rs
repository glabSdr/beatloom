//! Switch — adapted from rust-ui `switch.rs` (MIT). Upstream keeps internal state
//! only; this version is controlled (`checked` + `onchange`).
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Switch(checked: bool, #[props(into, optional)] title: Option<String>, #[props(into, optional)] class: Option<String>, onchange: EventHandler<bool>) -> Element {
    let state = if checked { "checked" } else { "unchecked" };
    let track = cn(&[
        "bl-switch peer inline-flex h-5 w-9 shrink-0 items-center px-1 outline-none",
        class.as_deref().unwrap_or(""),
    ]);
    rsx! {
        button {
            "data-name": "Switch",
            r#type: "button",
            role: "switch",
            aria_checked: "{checked}",
            "data-state": "{state}",
            class: "{track}",
            title: title.unwrap_or_default(),
            onclick: move |_| onchange.call(!checked),
            span {
                "data-state": "{state}",
                class: "bl-switch-knob pointer-events-none block transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0",
                style: "width: 12px; height: 12px;",
            }
        }
    }
}
