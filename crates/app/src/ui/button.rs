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
    /// Toggled-on state: accent-dim border + accent text (never a filled block).
    Active,
    /// The transport Play / Stop button: the only filled-accent control in the app.
    Play,
}

impl ButtonVariant {
    fn class(self) -> &'static str {
        match self {
            // Flat raised + border (tokens.css `.bl-btn*`). Default / Destructive / Outline / Secondary
            // share one look; destructive actions are not coloured (red is reserved for recording).
            Self::Default | Self::Destructive | Self::Outline | Self::Secondary => "bl-btn",
            Self::Ghost => "bl-btn-ghost",
            Self::Accent | Self::Active => "bl-btn-active",
            Self::Play => "bl-btn-play",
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
            // One control height (24 px) for every button; sizes differ only in padding.
            Self::Default | Self::Sm => "h-6 px-3 text-xs",
            Self::Xs => "h-6 px-2 text-xs",
            Self::Icon => "size-6",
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
        "inline-flex items-center justify-center gap-1 whitespace-nowrap text-xs font-medium disabled:pointer-events-none disabled:text-muted-foreground outline-none cursor-default",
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
