//! Modal dialog — adapted from rust-ui `dialog.rs` (MIT), controlled by the parent.
use dioxus::prelude::*;

use super::cn;

#[component]
pub fn Dialog(title: String, #[props(into, optional)] class: Option<String>, #[props(into, optional)] style: Option<String>, on_close: EventHandler<()>, children: Element) -> Element {
    let merged = cn(&["relative w-full max-w-lg rounded-lg border bg-popover text-popover-foreground p-5 shadow-2xl flex flex-col gap-4", class.as_deref().unwrap_or("")]);
    rsx! {
        div {
            "data-name": "Dialog",
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6",
            onkeydown: move |e: KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Escape {
                    on_close.call(());
                }
            },
            div { class: "{merged}", style: style.unwrap_or_default(), role: "dialog",
                div { class: "flex items-center justify-between",
                    h2 { class: "text-base font-semibold", "{title}" }
                    button {
                        class: "size-7 rounded-md hover:bg-secondary text-muted-foreground",
                        title: "Close",
                        onclick: move |_| on_close.call(()),
                        "✕"
                    }
                }
                {children}
            }
        }
    }
}
