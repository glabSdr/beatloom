//! Sample browser: user folder, audition on click, assign to channel.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use beatloom_core::engine::Command;
use beatloom_core::model::ChannelId;
use beatloom_core::sample::{decode_file, is_supported};
use dioxus::prelude::*;

use crate::asyncx::background;
use crate::settings::home_dir;
use crate::state::{studio, Studio};
use crate::ui::*;

#[derive(Clone, PartialEq)]
struct Entry {
    path: PathBuf,
    name: String,
    dir: bool,
}

fn list(dir: &Path) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut v: Vec<Entry> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let dir = path.is_dir();
            (dir || is_supported(&path)).then_some(Entry { path, name, dir })
        })
        .collect();
    v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

/// Decode (cached) off the UI thread.
pub async fn load_sample(s: Studio, path: PathBuf) -> Result<Arc<beatloom_core::sample::SampleData>, String> {
    let key = path.display().to_string();
    if let Some(x) = s.library.peek().get(&key) {
        return Ok(x);
    }
    let p2 = path.clone();
    let data = background(move || decode_file(&p2)).await.map_err(|e| e.to_string())?;
    let data = Arc::new(data);
    let mut lib = s.library;
    lib.write().insert(&key, data.clone());
    Ok(data)
}

/// Decode `path` and load it into channel `target`, or into a new sampler channel when `None`.
/// Used by the buttons, double-click and drag-and-drop onto the channel rack.
pub fn assign(s: Studio, path: PathBuf, target: Option<ChannelId>) {
    spawn(async move {
        match load_sample(s, path.clone()).await {
            Ok(_) => {
                let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Sample".into());
                let key = path.display().to_string();
                let mut sel = 0;
                s.edit(|p| sel = p.assign_sample(target, &key, &name));
                let mut ui = s.ui;
                ui.write().channel = Some(sel);
                s.notify(format!("Assigned {name}"), false);
            }
            Err(e) => s.notify(e, true),
        }
    });
}

#[component]
pub fn Browser() -> Element {
    let s = studio();
    let mut settings = s.settings;
    let folder = settings.read().browser_folder.clone().unwrap_or_else(|| home_dir().display().to_string());
    let mut typed = use_signal(|| folder.clone());
    let mut selected = use_signal(|| None::<PathBuf>);
    let mut refresh = use_signal(|| 0u32);
    let folder2 = folder.clone();
    let entries = use_memo(move || {
        let _ = refresh();
        let f = settings.read().browser_folder.clone().unwrap_or_else(|| home_dir().display().to_string());
        list(Path::new(&f))
    });
    let mut go = move |p: PathBuf| {
        let shown = p.display().to_string();
        typed.set(shown.clone());
        let mut st = settings.write();
        st.browser_folder = Some(shown);
        st.save();
    };
    let parent = Path::new(&folder2).parent().map(Path::to_path_buf);
    // Search (FL Browser › Search): words = AND, a|b = OR, -word = NOT, * = wildcard.
    let mut query = use_signal(String::new);
    let mut results = use_signal(|| None::<Vec<PathBuf>>);
    let run_search = move |_| {
        let q = query.peek().trim().to_string();
        if q.is_empty() {
            results.set(None);
            return;
        }
        let root = PathBuf::from(settings.peek().browser_folder.clone().unwrap_or_else(|| home_dir().display().to_string()));
        spawn(async move {
            let found = background(move || beatloom_core::library::search_samples(&root, &q, 500)).await;
            results.set(Some(found));
        });
    };
    let mut audition = move |p: PathBuf| {
        selected.set(Some(p.clone()));
        spawn(async move {
            match load_sample(s, p).await {
                Ok(d) => { let mut a = s.audio; a.write().send(Command::Audition(Some(d))); }
                Err(err) => s.notify(err, true),
            }
        });
    };

    rsx! {
        aside { class: "w-64 shrink-0 flex flex-col border-r bg-card/50",
            div { class: "flex flex-col gap-1.5 border-b p-2",
                div { class: "flex items-center justify-between",
                    Label { "Browser" }
                    Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Refresh", onclick: move |_| refresh += 1, "⟳" }
                }
                Input {
                    class: "h-7 text-xs font-mono",
                    value: typed(),
                    placeholder: "Sample folder path",
                    oninput: move |v: String| typed.set(v),
                    onenter: move |_| {
                        let p = PathBuf::from(typed.peek().trim());
                        if p.is_dir() { go(p) } else { s.notify(format!("Not a folder: {}", p.display()), true) }
                    },
                }
                Input {
                    class: "h-7 text-xs",
                    value: query(),
                    placeholder: "Search (Enter) — kick 808, kick|snare, -loop, h*open",
                    oninput: move |v: String| { if v.trim().is_empty() { results.set(None); } query.set(v) },
                    onenter: run_search,
                }
            }
            if let Some(found) = results() {
                div { class: "flex-1 overflow-y-auto py-1 text-sm",
                    div { class: "flex items-center justify-between px-3 pb-1 text-[11px] text-muted-foreground",
                        span { "{found.len()} result(s)" }
                        button { class: "hover:text-foreground", onclick: move |_| { results.set(None); query.set(String::new()); }, "✕ clear" }
                    }
                    for f in found {
                        {
                            let is_sel = selected.read().as_ref() == Some(&f);
                            let (p1, p2, p3) = (f.clone(), f.clone(), f.clone());
                            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let full = f.display().to_string();
                            rsx! {
                                button {
                                    key: "{full}",
                                    class: if is_sel { "flex w-full items-center gap-2 px-3 py-0.5 text-left bg-primary/20 text-foreground" } else { "flex w-full items-center gap-2 px-3 py-0.5 text-left hover:bg-secondary" },
                                    title: "{full}",
                                    draggable: "true",
                                    onclick: move |_| audition(p1.clone()),
                                    ondoubleclick: move |_| assign(s, p2.clone(), s.selected_channel()),
                                    ondragstart: move |_| { let mut ui = s.ui; ui.write().dragged_sample = Some(p3.clone()); },
                                    ondragend: move |_| { let mut ui = s.ui; ui.write().dragged_sample = None; },
                                    span { class: "text-accent", "♪" }
                                    span { class: "truncate", "{name}" }
                                }
                            }
                        }
                    }
                }
            } else {
            div { class: "flex-1 overflow-y-auto py-1 text-sm",
                if let Some(par) = parent {
                    button { class: "flex w-full items-center gap-2 px-3 py-0.5 text-left text-muted-foreground hover:bg-secondary",
                        onclick: move |_| go(par.clone()), "↰ .." }
                }
                match &*entries.read() {
                    Err(e) => rsx! { p { class: "px-3 py-2 text-xs text-destructive", "{e}" } },
                    Ok(list) if list.is_empty() => rsx! { p { class: "px-3 py-2 text-xs text-muted-foreground", "No folders or audio files (WAV, MP3, OGG, FLAC) here." } },
                    Ok(list) => rsx! {
                        for e in list.clone() {
                            {
                                let is_sel = selected.read().as_ref() == Some(&e.path);
                                let path = e.path.clone();
                                let path_dbl = e.path.clone();
                                let path_drag = e.path.clone();
                                rsx! {
                                    button {
                                        key: "{e.path.display()}",
                                        class: if is_sel { "flex w-full items-center gap-2 px-3 py-0.5 text-left bg-primary/20 text-foreground" } else { "flex w-full items-center gap-2 px-3 py-0.5 text-left hover:bg-secondary" },
                                        title: "{e.name}",
                                        onclick: move |_| {
                                            if e.dir {
                                                go(path.clone());
                                            } else {
                                                selected.set(Some(path.clone()));
                                                let p = path.clone();
                                                spawn(async move {
                                                    match load_sample(s, p).await {
                                                        Ok(d) => { let mut a = s.audio; a.write().send(Command::Audition(Some(d))); }
                                                        Err(err) => s.notify(err, true),
                                                    }
                                                });
                                            }
                                        },
                                        ondoubleclick: move |_| if !e.dir { assign(s, path_dbl.clone(), s.selected_channel()) },
                                        draggable: if e.dir { "false" } else { "true" },
                                        ondragstart: move |_| { let mut ui = s.ui; ui.write().dragged_sample = Some(path_drag.clone()); },
                                        ondragend: move |_| { let mut ui = s.ui; ui.write().dragged_sample = None; },
                                        span { class: if e.dir { "text-primary" } else { "text-accent" }, if e.dir { "▸" } else { "♪" } }
                                        span { class: "truncate", "{e.name}" }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            }
            div { class: "flex gap-1 border-t p-2",
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, class: "flex-1", disabled: selected.read().is_none(),
                    title: "Load the selected file into the selected channel (double-click a file does the same)",
                    onclick: move |_| if let Some(p) = selected.peek().clone() { assign(s, p, s.selected_channel()) }, "→ Selected" }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, class: "flex-1", disabled: selected.read().is_none(),
                    title: "Create a new sampler channel with the selected file",
                    onclick: move |_| if let Some(p) = selected.peek().clone() { assign(s, p, None) }, "+ Channel" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Stop preview",
                    onclick: move |_| { let mut a = s.audio; a.write().send(Command::Audition(None)); }, "■" }
            }
        }
    }
}
