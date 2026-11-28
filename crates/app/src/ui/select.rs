//! Native select styled like rust-ui `select` (MIT). Options are (value, label) pairs.
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Select(
    #[props(into)] value: String,
    options: Vec<(String, String)>,
    #[props(into, optional)] class: Option<String>,
    #[props(into, optional)] title: Option<String>,
    #[props(optional)] disabled: Option<bool>,
    onchange: EventHandler<String>,
) -> Element {
    let merged = cn(&[
        "bl-value h-6 shrink-0 rounded-md border border-input bg-secondary px-2 outline-none focus-visible:border-ring",
        class.as_deref().unwrap_or(""),
    ]);
    rsx! {
        select {
            "data-name": "Select",
            class: "{merged}",
            title: title.unwrap_or_default(),
            disabled: disabled.unwrap_or(false),
            onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
            onchange: move |e: FormEvent| onchange.call(e.value()),
            for (v, l) in options {
                option { key: "{v}", value: "{v}", selected: v == value, "{l}" }
            }
        }
    }
}
