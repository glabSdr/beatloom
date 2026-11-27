//! Label — adapted from rust-ui `label.rs` (MIT).
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Label(#[props(into, optional)] class: Option<String>, children: Element) -> Element {
    let merged = cn(&["text-[11px] font-medium uppercase tracking-wide text-muted-foreground", class.as_deref().unwrap_or("")]);
    rsx! { label { "data-name": "Label", class: "{merged}", {children} } }
}
