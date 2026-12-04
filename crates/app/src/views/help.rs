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
    ("F9", "Show / hide the mixer"),
    ("F10", "Show / hide the fretboard (click: play · drag across strings: strum)"),
    ("Mixer fader: drag / Shift+drag / wheel / double-click", "Level / fine / ±0.5 dB / back to 0 dB"),
    ("Mixer fader focused: ↑ ↓ / PageUp PageDown", "±0.5 dB / ±6 dB"),
    ("Mixer readout: click, type dB, Enter (Esc cancels)", "Set an exact level (-6, +2.5, -inf)"),
    ("Mixer pan knob: drag / wheel / double-click", "Pan / ±1 % / centre"),
    ("Mixer clip LED / Reset clips", "Clear one strip's clip indicator / all of them"),
    ("Step: click / Shift+click / wheel / right-click", "Toggle / cycle velocity / fine velocity / clear"),
    ("Piano roll: click / drag / edge-drag / right-click", "Add / move / resize / delete note (Alt = no snap)"),
    ("Playlist: click / drag / right-click / double-click", "Place pattern / move / delete / edit"),
    ("Shift+click / Ctrl+click (clips, items, notes)", "Add to or remove from the selection"),
    ("Wheel / Shift+wheel / Ctrl+wheel or pinch", "Scroll tracks / scroll time / zoom at the pointer"),
    ("Middle-button drag", "Pan the playlist or piano roll"),
    ("Track header: FX / ⏻", "Open the track's effect chain / bypass the whole chain"),
    ("Ctrl+= / Ctrl+− / Ctrl+0 / Ctrl+1", "Zoom in / out / default / fit everything"),
    ("Home / End / PageUp / PageDown", "Start / end / one screen back / forward"),
    ("Ctrl+C / Ctrl+X / Ctrl+V / Ctrl+D / Ctrl+A", "Copy / cut / paste at the playhead / duplicate after / select all"),
    ("Playlist ruler: click or drag", "Place the edit cursor (seeks while playing)"),
    ("Playlist ruler: Ctrl+click / Shift+click / Alt+click", "Loop start / loop end / marker"),
    ("← / → · Ctrl+← / Ctrl+→", "Edit cursor by snap step · by bar"),
    ("Click the position readout", "Type a position (5, 5.3, 5:3:02, 12.5s)"),
    ("Ctrl+R", "Record at the edit cursor (count-in) / stop recording"),
    ("Drop audio on a track", "Import WAV / MP3 / OGG / FLAC as an item (copied into assets/)"),
    ("Item: drag / edges / top corners", "Move (snap; Alt = free) / trim / fade in & out"),
    ("Item: gain label drag · Ctrl+click fade handle", "Gain (Shift = fine) · switch linear / equal-power"),
    ("Item: click · Shift/Ctrl+click · right-drag on empty space", "Select · add to selection · rubber-band select"),
    ("S / G", "Split at the edit cursor (selection, or everything crossing it) / items at grid lines"),
    ("Del / Esc", "Delete the selection / deselect (Esc again stops)"),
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
