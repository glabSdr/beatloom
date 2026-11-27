//! UI primitives adapted from the rust-ui registry (https://rust-ui.com,
//! https://github.com/rust-ui/ui, MIT). Upstream merges classes with the
//! `tw_merge` crate; we use the small [`cn`] helper instead (see docs/decisions.md).

pub mod badge;
pub mod button;
pub mod card;
pub mod dialog;
pub mod input;
pub mod label;
pub mod select;
pub mod slider;
pub mod switch;

pub use badge::{Badge, BadgeVariant};
pub use button::{Button, ButtonSize, ButtonVariant};
#[allow(unused_imports)]
pub use card::Card;
pub use dialog::Dialog;
pub use input::Input;
pub use label::Label;
pub use select::Select;
pub use slider::Slider;
pub use switch::Switch;

/// Join class lists, later entries appended (callers put overrides last).
pub fn cn(parts: &[&str]) -> String {
    parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ")
}
