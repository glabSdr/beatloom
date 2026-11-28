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
        "h-8 shrink-0 rounded-md border border-input bg-background/60 px-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/40",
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
