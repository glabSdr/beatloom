use std::time::Duration;

use dioxus::prelude::*;

use crate::asyncx::{background, sleep};
use crate::state::studio;
use crate::ui::*;

#[component]
pub fn StatusBar() -> Element {
    let s = studio();
    let toast = s.toast.read().clone();
    let mut visible = use_signal(|| false);
    // Auto-hide info messages after 6 s; errors stay until replaced.
    use_effect(move || {
        let t = s.toast.read().clone();
        if t.text.is_empty() {
            return;
        }
        visible.set(true);
        if !t.error {
            spawn(async move {
                sleep(Duration::from_secs(6)).await;
                if s.toast.peek().serial == t.serial {
                    visible.set(false);
                }
            });
        }
    });
    // Device list is enumerated off the UI thread (ALSA enumeration can be slow).
    let mut devices = use_signal(Vec::<String>::new);
    let mut refresh = use_signal(|| 0u32);
    use_effect(move || {
        let _ = refresh();
        spawn(async move {
            let list = background(beatloom_core::list_output_devices).await;
            devices.set(list);
        });
    });
    let current = s.settings.read().output_device.clone().unwrap_or_default();
    let mut options: Vec<(String, String)> = vec![(String::new(), "System default output".into())];
    options.extend(devices.read().iter().map(|d| (d.clone(), d.clone())));
    if !current.is_empty() && !options.iter().any(|(v, _)| *v == current) {
        options.push((current.clone(), format!("{current} (not found)")));
    }
    let (status, ok) = {
        let a = s.audio.read();
        (a.status.clone(), a.ok)
    };
    let counts = {
        let p = s.project.read();
        let notes: usize = p.patterns.iter().map(|p| p.notes.len()).sum();
        format!("{} channels · {} patterns · {} notes · {} clips", p.channels.len(), p.patterns.len(), notes, p.playlist.clips.len())
    };
    rsx! {
        footer { class: "bl-status flex items-center gap-3 border-t bg-card px-3 py-1",
            // Activity LED (signal green) + label, instead of a coloured badge.
            span { class: "flex items-center gap-1",
                span { class: if ok { "bl-led bl-led-signal" } else { "bl-led" } }
                span { if ok { "audio" } else { "no audio device" } }
            }
            Select {
                class: "h-6 max-w-64 text-xs",
                title: "Audio output device",
                value: current,
                options,
                onchange: move |v: String| s.switch_output(if v.is_empty() { None } else { Some(v) }),
            }
            button { class: "text-muted-foreground hover:text-foreground", title: "Rescan audio devices", onclick: move |_| refresh += 1, "⟳" }
            span { class: "truncate max-w-72", title: "{status}", "{status}" }
            span { "{counts}" }
            if let Some(st) = s.ui.read().import_status.clone() {
                span { class: "text-accent", "{st}" }
            }
            div { class: "flex-1" }
            if visible() && !toast.text.is_empty() {
                span {
                    class: if toast.error { "text-warning font-medium truncate max-w-[60%] select-text" } else { "text-foreground truncate max-w-[60%]" },
                    title: "{toast.text}",
                    "{toast.text}"
                }
                button { class: "text-muted-foreground hover:text-foreground", onclick: move |_| visible.set(false), "✕" }
            }
        }
    }
}
