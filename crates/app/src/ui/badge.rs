//! Badge — adapted from rust-ui `badge.rs` (MIT).
use dioxus::prelude::*;

use super::cn;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum BadgeVariant {
    #[default]
    Default,
    Secondary,
    Destructive,
    Success,
    Outline,
}

#[component]
pub fn Badge(#[props(default)] variant: BadgeVariant, #[props(into, optional)] class: Option<String>, children: Element) -> Element {
    let v = match variant {
        BadgeVariant::Default => "border-transparent bg-primary text-primary-foreground",
        BadgeVariant::Secondary => "border-transparent bg-secondary text-secondary-foreground",
        BadgeVariant::Destructive => "border-transparent bg-destructive text-white",
        BadgeVariant::Success => "border-transparent bg-success/20 text-success",
        BadgeVariant::Outline => "text-foreground",
    };
    let merged = cn(&["inline-flex items-center rounded-md border px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide whitespace-nowrap", v, class.as_deref().unwrap_or("")]);
    rsx! { span { "data-name": "Badge", class: "{merged}", {children} } }
}
