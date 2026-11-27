//! Switch — adapted from rust-ui `switch.rs` (MIT). Upstream keeps internal state
//! only; this version is controlled (`checked` + `onchange`).
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Switch(checked: bool, #[props(into, optional)] title: Option<String>, #[props(into, optional)] class: Option<String>, onchange: EventHandler<bool>) -> Element {
    let state = if checked { "checked" } else { "unchecked" };
    let track = cn(&[
        "peer inline-flex h-5 w-9 shrink-0 items-center rounded-full border-2 border-transparent shadow-xs transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=checked]:bg-primary data-[state=unchecked]:bg-input",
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
                class: "pointer-events-none block size-4 rounded-full bg-background shadow-lg ring-0 transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0",
            }
        }
    }
}
