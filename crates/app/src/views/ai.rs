//! AI arrangement dialog (feature `ai`): provider settings + prompt + generate.

use std::path::{Path, PathBuf};

use beatloom_ai::{apply_arrangement, generate_arrangement, AiSettings, Provider, UreqTransport};
use beatloom_core::sample::is_supported;
use dioxus::prelude::*;

use crate::asyncx::background;
use crate::state::{studio, Modal};
use crate::ui::*;

fn load_settings(raw: &serde_json::Value) -> AiSettings {
    serde_json::from_value(raw.clone()).unwrap_or_default()
}

/// Relative audio paths under `dir` (depth ≤ 2), offered to the model.
fn list_samples(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 2 {
                stack.push((p, depth + 1));
            } else if is_supported(&p) {
                if let Ok(rel) = p.strip_prefix(dir) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
            if out.len() >= 200 {
                return out;
            }
        }
    }
    out.sort();
    out
}

#[component]
pub fn AiDialog() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let mut cfg = use_signal(|| load_settings(&s.settings.peek().ai));
    let mut prompt = use_signal(|| "A 16-bar house track at 124 BPM: four-on-the-floor kick, offbeat hats, clap on 2 and 4, a rolling bass line in A minor and a pad, with an intro and a breakdown.".to_string());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let c = cfg();
    let key_hint = if c.api_key.trim().is_empty() && c.effective_key().is_some() { format!("using ${}", c.provider.env_key()) } else { String::new() };

    let persist = move || {
        let mut st = s.settings;
        let mut w = st.write();
        w.ai = serde_json::to_value(&*cfg.peek()).unwrap_or_default();
        w.save();
    };

    let run = move |_| {
        if busy() {
            return;
        }
        persist();
        error.set(None);
        busy.set(true);
        let project_dir = s.ui.peek().project_path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        let browser_dir = s.settings.peek().browser_folder.clone().map(PathBuf::from);
        let mut settings = cfg.peek().clone();
        let sample_root = browser_dir.clone().or(project_dir.clone());
        let user_prompt = prompt.peek().clone();
        spawn(async move {
            let result = background(move || {
                if let Some(root) = &sample_root {
                    settings.available_samples = list_samples(root);
                }
                generate_arrangement(&settings, &user_prompt, &UreqTransport::default())
            })
            .await;
            busy.set(false);
            let arr = match result {
                Ok(a) => a,
                Err(e) => {
                    error.set(Some(e));
                    return;
                }
            };
            // Resolve sampler files: project folder, then browser folder, else keep as given (→ "missing").
            let resolve = |f: &str| -> String {
                for base in [&browser_dir, &project_dir].into_iter().flatten() {
                    let cand = base.join(f);
                    if cand.is_file() {
                        return cand.display().to_string();
                    }
                }
                f.to_string()
            };
            let current = s.project.peek().clone();
            match apply_arrangement(&current, &arr, &resolve) {
                Ok(mut new_project) => {
                    let mut lib = s.library;
                    let warnings = lib.write().resolve_project(&mut new_project);
                    s.edit(|p| *p = new_project);
                    {
                        let mut u = ui.write();
                        u.song_mode = true;
                        u.view = crate::state::View::Playlist;
                        u.modal = Modal::None;
                    }
                    let msg = format!("AI arrangement added: {} patterns, {} instruments", arr.patterns.len(), arr.instruments.len());
                    if warnings.is_empty() { s.notify(msg, false) } else { s.notify(format!("{msg} — missing samples: {}", warnings.join("; ")), true) }
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        Dialog { title: "Generate arrangement with AI", class: "max-w-2xl", on_close: move |_| { persist(); ui.write().modal = Modal::None },
            div { class: "grid grid-cols-2 gap-3",
                div { class: "flex flex-col gap-1",
                    Label { "Provider" }
                    Select {
                        value: if c.provider == Provider::Anthropic { "anthropic" } else { "openai" },
                        options: vec![("anthropic".to_string(), "Anthropic".to_string()), ("openai".to_string(), "OpenAI-compatible".to_string())],
                        onchange: move |v: String| {
                            let p = if v == "anthropic" { Provider::Anthropic } else { Provider::OpenaiCompatible };
                            let mut w = cfg.write();
                            if w.provider != p {
                                w.provider = p;
                                w.base_url = p.default_base_url().into();
                                w.model = p.default_model().into();
                            }
                        },
                    }
                }
                div { class: "flex flex-col gap-1",
                    Label { "Model" }
                    Input { value: c.model.clone(), placeholder: "model name", oninput: move |v: String| cfg.write().model = v }
                }
                div { class: "flex flex-col gap-1",
                    Label { "Base URL" }
                    Input { value: c.base_url.clone(), oninput: move |v: String| cfg.write().base_url = v }
                }
                div { class: "flex flex-col gap-1",
                    Label { "API key {key_hint}" }
                    Input { r#type: "password", value: c.api_key.clone(), placeholder: "stored in your settings file", oninput: move |v: String| cfg.write().api_key = v }
                }
            }
            div { class: "flex flex-col gap-1",
                Label { "Describe the song" }
                textarea {
                    class: "min-h-28 w-full rounded-md border border-input bg-background px-2.5 py-2 text-sm outline-none focus-visible:border-ring select-text",
                    value: "{prompt}",
                    onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
                    oninput: move |e: FormEvent| prompt.set(e.value()),
                }
            }
            p { class: "text-xs text-muted-foreground",
                "The model returns structured patterns only (no audio). The result is validated in full and added as new channels, patterns and playlist clips; if anything is invalid, nothing changes."
            }
            if let Some(e) = error() {
                div { class: "max-h-40 overflow-y-auto whitespace-pre-wrap rounded-md border border-destructive/60 bg-destructive/10 p-2 text-xs text-destructive select-text", "{e}" }
            }
            div { class: "flex justify-end gap-2",
                Button { variant: ButtonVariant::Ghost, onclick: move |_| { persist(); ui.write().modal = Modal::None }, "Close" }
                Button { variant: ButtonVariant::Accent, disabled: busy(), onclick: run, if busy() { "Generating…" } else { "✦ Generate" } }
            }
        }
    }
}
