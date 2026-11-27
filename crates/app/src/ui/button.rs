//! Button — adapted from rust-ui `button.rs` (MIT).
use dioxus::prelude::*;

use super::cn;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum ButtonVariant {
    #[default]
    Default,
    Destructive,
    Outline,
    Secondary,
    Ghost,
    Accent,
}

impl ButtonVariant {
    fn class(self) -> &'static str {
        match self {
            Self::Default => "bg-primary text-primary-foreground shadow-xs hover:bg-primary/90",
            Self::Destructive => "bg-destructive text-white shadow-xs hover:bg-destructive/90",
            Self::Outline => "border bg-background shadow-xs hover:bg-secondary hover:text-secondary-foreground",
            Self::Secondary => "bg-secondary text-secondary-foreground shadow-xs hover:bg-secondary/80",
            Self::Ghost => "hover:bg-secondary hover:text-secondary-foreground",
            Self::Accent => "bg-accent text-accent-foreground shadow-xs hover:bg-accent/90",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum ButtonSize {
    #[default]
    Default,
    Sm,
    Xs,
    Icon,
}

impl ButtonSize {
    fn class(self) -> &'static str {
        match self {
            Self::Default => "h-8 px-3 py-1.5",
            Self::Sm => "h-7 px-2.5 text-xs",
            Self::Xs => "h-6 px-2 text-xs",
            Self::Icon => "size-7",
        }
    }
}

#[component]
pub fn Button(
    #[props(default)] variant: ButtonVariant,
    #[props(default)] size: ButtonSize,
    #[props(into, optional)] class: Option<String>,
    #[props(into, optional)] title: Option<String>,
    #[props(default)] disabled: bool,
    #[props(optional)] onclick: Option<EventHandler<MouseEvent>>,
    children: Element,
) -> Element {
    let merged = cn(&[
        "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-md text-sm font-medium transition-colors disabled:pointer-events-none disabled:opacity-50 outline-none focus-visible:ring-2 focus-visible:ring-ring/50 cursor-default",
        variant.class(),
        size.class(),
        class.as_deref().unwrap_or(""),
    ]);
    rsx! {
        button {
            "data-name": "Button",
            r#type: "button",
            class: "{merged}",
            title: title.unwrap_or_default(),
            disabled,
            onclick: move |e| {
                if let Some(h) = &onclick {
                    h.call(e);
                }
            },
            {children}
        }
    }
}
