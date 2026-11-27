//! Card — adapted from rust-ui `card.rs` (MIT).
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Card(#[props(into, optional)] class: Option<String>, children: Element) -> Element {
    let merged = cn(&["flex flex-col rounded-lg border bg-card text-card-foreground shadow-sm", class.as_deref().unwrap_or("")]);
    rsx! { div { "data-name": "Card", class: "{merged}", {children} } }
}
