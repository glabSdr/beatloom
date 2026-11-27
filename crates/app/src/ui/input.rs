//! Input — adapted from rust-ui `input.rs` (MIT). Key events don't bubble to global shortcuts.
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Input(
    #[props(into)] value: String,
    #[props(into, default = "text".to_string())] r#type: String,
    #[props(into, optional)] placeholder: Option<String>,
    #[props(into, optional)] class: Option<String>,
    #[props(into, optional)] min: Option<String>,
    #[props(into, optional)] max: Option<String>,
    #[props(into, optional)] step: Option<String>,
    #[props(optional)] oninput: Option<EventHandler<String>>,
    #[props(optional)] onchange: Option<EventHandler<String>>,
    #[props(optional)] onenter: Option<EventHandler<()>>,
) -> Element {
    // Without tw_merge, only add the default width when the caller sets none.
    let custom_w = class.as_deref().is_some_and(|c| c.split_whitespace().any(|t| t.starts_with("w-")));
    let merged = cn(&[
        if custom_w { "" } else { "w-full" },
        "h-8 min-w-0 rounded-md border border-input bg-background/60 px-2.5 py-1 text-sm shadow-xs outline-none transition-colors placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/40 select-text",
        class.as_deref().unwrap_or(""),
    ]);
    rsx! {
        input {
            "data-name": "Input",
            r#type: "{r#type}",
            class: "{merged}",
            value: "{value}",
            placeholder: placeholder.unwrap_or_default(),
            min: min.unwrap_or_default(),
            max: max.unwrap_or_default(),
            step: step.unwrap_or_default(),
            spellcheck: false,
            onkeydown: move |e: KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Enter {
                    if let Some(h) = &onenter {
                        h.call(());
                    }
                }
            },
            oninput: move |e: FormEvent| {
                if let Some(h) = &oninput {
                    h.call(e.value());
                }
            },
            onchange: move |e: FormEvent| {
                if let Some(h) = &onchange {
                    h.call(e.value());
                }
            },
        }
    }
}
