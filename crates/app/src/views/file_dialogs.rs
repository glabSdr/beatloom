//! Open / Save-as dialogs (path text fields; no native picker — see docs/assumptions.md).

use std::path::PathBuf;

use dioxus::prelude::*;

use crate::files::{default_project_path, open_project, save_to};
use crate::state::{studio, Modal};
use crate::ui::*;

#[component]
pub fn OpenDialog() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let initial = s.settings.peek().last_project.clone().unwrap_or_else(|| default_project_path("Untitled").display().to_string());
    let mut path = use_signal(|| initial);
    let mut submit = move || {
        let p = PathBuf::from(path.peek().trim());
        if open_project(s, &p) {
            ui.write().modal = Modal::None;
        }
    };
    rsx! {
        Dialog { title: "Open project", on_close: move |_| ui.write().modal = Modal::None,
            Label { "Project file (.json)" }
            Input { value: path(), oninput: move |v| path.set(v), onenter: move |_| submit() }
            if s.ui.peek().dirty {
                p { class: "text-xs text-warning", "Unsaved changes in the current project will be lost." }
            }
            div { class: "flex justify-end gap-2",
                Button { variant: ButtonVariant::Ghost, onclick: move |_| ui.write().modal = Modal::None, "Cancel" }
                Button { onclick: move |_| submit(), "Open" }
            }
        }
    }
}

#[component]
pub fn SaveAsDialog() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let initial = s
        .ui
        .peek()
        .project_path
        .clone()
        .unwrap_or_else(|| default_project_path(&s.project.peek().name))
        .display()
        .to_string();
    let mut path = use_signal(|| initial);
    let mut submit = move || {
        let mut p = PathBuf::from(path.peek().trim());
        if p.extension().is_none() {
            p.set_extension("json");
        }
        if save_to(s, &p) {
            ui.write().modal = Modal::None;
        }
    };
    rsx! {
        Dialog { title: "Save project as", on_close: move |_| ui.write().modal = Modal::None,
            Label { "File path" }
            Input { value: path(), oninput: move |v| path.set(v), onenter: move |_| submit() }
            p { class: "text-xs text-muted-foreground", "Sample paths inside the project folder are stored relative, so the folder can be moved as a whole." }
            div { class: "flex justify-end gap-2",
                Button { variant: ButtonVariant::Ghost, onclick: move |_| ui.write().modal = Modal::None, "Cancel" }
                Button { onclick: move |_| submit(), "Save" }
            }
        }
    }
}
