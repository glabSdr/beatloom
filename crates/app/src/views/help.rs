use dioxus::prelude::*;

use crate::state::{studio, Modal};
use crate::ui::*;

const SHORTCUTS: &[(&str, &str)] = &[
    ("Space", "Play / stop"),
    ("Esc", "Stop"),
    ("L", "Toggle pattern / song mode"),
    ("M", "Toggle metronome"),
    ("1 / 2 / 3", "Channel rack / piano roll / playlist"),
    ("Ctrl+N", "New project"),
    ("Ctrl+O", "Open project"),
    ("Ctrl+S / Ctrl+Shift+S", "Save / save as"),
    ("Ctrl+E", "Export audio (WAV / FLAC)"),
    ("F1 or ?", "This help"),
    ("Step: click / Shift+click / wheel / right-click", "Toggle / cycle velocity / fine velocity / clear"),
    ("Piano roll: click / drag / edge-drag / right-click", "Add / move / resize / delete note (Alt = no snap)"),
    ("Playlist: click / drag / right- or Shift+click / double-click", "Place pattern / move / delete / edit"),
    ("Playlist ruler: click / Shift+click", "Set loop start / loop end"),
];

#[component]
pub fn HelpDialog() -> Element {
    let s = studio();
    let mut ui = s.ui;
    rsx! {
        Dialog { title: "Shortcuts", class: "max-w-2xl", on_close: move |_| ui.write().modal = Modal::None,
            table { class: "w-full text-sm",
                for (k, v) in SHORTCUTS {
                    tr { class: "border-b border-border/50",
                        td { class: "py-1 pr-4 font-mono text-xs text-primary", "{k}" }
                        td { class: "py-1 text-muted-foreground", "{v}" }
                    }
                }
            }
        }
    }
}

#[cfg(not(feature = "ai"))]
#[component]
pub fn AiUnavailable() -> Element {
    let s = studio();
    let mut ui = s.ui;
    rsx! {
        Dialog { title: "AI arrangement", on_close: move |_| ui.write().modal = Modal::None,
            p { class: "text-sm text-muted-foreground",
                "This build was compiled without the optional AI module. Rebuild with "
                code { class: "font-mono text-primary", "cargo run --release -p beatloom --features ai" }
                " to enable it."
            }
        }
    }
}
