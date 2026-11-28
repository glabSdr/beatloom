//! Badge — adapted from rust-ui `badge.rs` (MIT).
use dioxus::prelude::*;

use super::cn;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum BadgeVariant {
    #[default]
    Default,
    Secondary,
    Destructive,
    Outline,
}

#[component]
pub fn Badge(#[props(default)] variant: BadgeVariant, #[props(into, optional)] class: Option<String>, children: Element) -> Element {
    let v = match variant {
        // Never filled: accent-dim outline + accent text for emphasis, neutral otherwise.
        BadgeVariant::Default | BadgeVariant::Destructive => "border-primary/60 text-primary",
        BadgeVariant::Secondary | BadgeVariant::Outline => "border-input text-muted-foreground",
    };
    let merged = cn(&["bl-label inline-flex items-center rounded-md border px-1 whitespace-nowrap", v, class.as_deref().unwrap_or("")]);
    rsx! { span { "data-name": "Badge", class: "{merged}", {children} } }
}
