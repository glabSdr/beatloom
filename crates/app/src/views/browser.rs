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
    // Tags (FL Browser › Tags): chips filter the list, Any / All.
    let mut tag_filter = use_signal(Vec::<String>::new);
    let mut tag_all = use_signal(|| false);
    let all_tags = settings.read().tags.all_tags();
    let mut apply_tags = move || {
        let tags = tag_filter.peek().clone();
        if tags.is_empty() {
            results.set(None);
            return;
        }
        let how = if *tag_all.peek() { beatloom_core::library::TagMatch::All } else { beatloom_core::library::TagMatch::Any };
        let found: Vec<PathBuf> = settings.peek().tags.files_with(&tags, how).into_iter().map(PathBuf::from).filter(|p| p.exists()).collect();
        results.set(Some(found));
    };
    let sel_tags = selected.read().as_ref().map(|p| settings.read().tags.tags_of(&p.display().to_string()).join(", "));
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
                if !all_tags.is_empty() {
                    div { class: "flex flex-wrap items-center gap-1",
                        for t in all_tags {
                            {
                                let on = tag_filter.read().iter().any(|x| x.eq_ignore_ascii_case(&t));
                                let t2 = t.clone();
                                rsx! {
                                    button { key: "{t}", class: if on { "rounded-full bg-primary px-2 text-[10px] text-primary-foreground" } else { "rounded-full bg-secondary px-2 text-[10px] text-muted-foreground hover:text-foreground" },
                                        onclick: move |_| {
                                            let mut v = tag_filter.peek().clone();
                                            if let Some(i) = v.iter().position(|x| x.eq_ignore_ascii_case(&t2)) { v.remove(i); } else { v.push(t2.clone()); }
                                            tag_filter.set(v);
                                            apply_tags();
                                        }, "#{t}" }
                                }
                            }
                        }
                        button { class: "text-[10px] text-muted-foreground hover:text-foreground", title: "Match any / all selected tags",
                            onclick: move |_| { let v = !tag_all(); tag_all.set(v); apply_tags(); }, if tag_all() { "all" } else { "any" } }
                    }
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
                                    onmousedown: move |e: MouseEvent| if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
                                        let cc = e.client_coordinates();
                                        let mut d = s.dnd;
                                        d.write().press(p3.clone(), cc.x, cc.y);
                                    },
                                    onclick: move |_| { let mut d = s.dnd; if d.write().take_click() { audition(p1.clone()) } },
                                    ondoubleclick: move |_| assign(s, p2.clone(), s.selected_channel()),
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
                                        onmousedown: move |ev: MouseEvent| if !e.dir && ev.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
                                            let cc = ev.client_coordinates();
                                            let mut d = s.dnd;
                                            d.write().press(path_drag.clone(), cc.x, cc.y);
                                        },
                                        onclick: move |_| {
                                            // A click right after a drag is swallowed (no audition).
                                            let mut d = s.dnd;
                                            let click = d.write().take_click();
                                            if e.dir {
                                                go(path.clone());
                                            } else if click {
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
            if let (Some(p), Some(tags)) = (selected.read().clone(), sel_tags) {
                div { class: "border-t px-2 pt-2",
                    Input { class: "h-7 text-xs", value: tags, placeholder: "Tags, comma-separated (e.g. Kick, 808)",
                        onchange: move |v: String| {
                            let mut st = settings.write();
                            st.tags.set_tags(&p.display().to_string(), &v);
                            st.save();
                        } }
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
