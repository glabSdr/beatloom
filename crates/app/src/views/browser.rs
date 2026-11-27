//! Sample browser: user folder, audition on click, assign to channel.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use beatloom_core::engine::Command;
use beatloom_core::model::{Channel, ChannelKind};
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
async fn load_sample(s: Studio, path: PathBuf) -> Result<Arc<beatloom_core::sample::SampleData>, String> {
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

fn assign(s: Studio, path: PathBuf, new_channel: bool) {
    spawn(async move {
        match load_sample(s, path.clone()).await {
            Ok(_) => {
                let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Sample".into());
                let key = path.display().to_string();
                let target = if new_channel { None } else { s.selected_channel() };
                let mut sel = None;
                s.edit(|p| match target.and_then(|id| p.channel_mut(id)) {
                    Some(c) => {
                        c.kind = ChannelKind::Sampler { path: key.clone() };
                        c.missing = false;
                        if c.name.starts_with("Sampler") {
                            c.name = name.clone();
                        }
                        sel = Some(c.id);
                    }
                    None => {
                        let n = p.unique_channel_name(&name);
                        sel = Some(p.add_channel(|id| Channel::sampler(id, n, key.clone())));
                    }
                });
                let mut ui = s.ui;
                ui.write().channel = sel;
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
            }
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
                                        ondoubleclick: move |_| if !e.dir { assign(s, path_dbl.clone(), false) },
                                        span { class: if e.dir { "text-primary" } else { "text-accent" }, if e.dir { "▸" } else { "♪" } }
                                        span { class: "truncate", "{e.name}" }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            div { class: "flex gap-1 border-t p-2",
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, class: "flex-1", disabled: selected.read().is_none(),
                    title: "Load the selected file into the selected channel (double-click a file does the same)",
                    onclick: move |_| if let Some(p) = selected.peek().clone() { assign(s, p, false) }, "→ Selected" }
                Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, class: "flex-1", disabled: selected.read().is_none(),
                    title: "Create a new sampler channel with the selected file",
                    onclick: move |_| if let Some(p) = selected.peek().clone() { assign(s, p, true) }, "+ Channel" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Stop preview",
                    onclick: move |_| { let mut a = s.audio; a.write().send(Command::Audition(None)); }, "■" }
            }
        }
    }
}
