pub mod browser;
pub mod channel_settings;
pub mod export;
pub mod file_dialogs;
pub mod fretboard;
pub mod fx;
pub mod guitar;
pub mod help;
pub mod items;
pub mod mixer;
pub mod piano_roll;
pub mod playlist;
pub mod rack;
pub mod recording;
pub mod statusbar;
pub mod synth;
pub mod tabs;
pub mod topbar;

#[cfg(feature = "ai")]
pub mod ai;

use dioxus::prelude::*;

/// AI dialog, or a hint when the feature is not compiled in.
pub fn ai_panel() -> Element {
    #[cfg(feature = "ai")]
    {
        rsx! { ai::AiDialog {} }
    }
    #[cfg(not(feature = "ai"))]
    {
        rsx! { help::AiUnavailable {} }
    }
}
