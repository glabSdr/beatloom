//! Top bar: file actions + transport.

use beatloom_core::time::{bar_beat, clamp_bpm};
use dioxus::prelude::*;

use crate::files;
use crate::state::{studio, Modal};
use crate::ui::*;

#[component]
pub fn TopBar() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let (bpm, swing, master) = {
        let p = s.project.read();
        (p.bpm, p.swing, p.master_volume)
    };
    let song_mode = ui.read().song_mode;
    let metronome = ui.read().metronome;
    let dirty = ui.read().dirty;
    let title = {
        let ui = ui.read();
        let name = ui
            .project_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        format!("{name}{}", if dirty { " •" } else { "" })
    };
    let mut bpm_text = use_signal(|| format!("{bpm}"));
    // Keep the text box in sync when the project changes elsewhere (load, AI).
    use_effect(move || {
        let b = s.project.read().bpm;
        if bpm_text.peek().parse::<f64>().ok() != Some(b) {
            bpm_text.set(format!("{b}"));
        }
    });
    let commit_bpm = move |v: String| {
        match v.trim().parse::<f64>() {
            Ok(b) if b.is_finite() => {
                let c = clamp_bpm(b);
                s.edit(|p| p.bpm = c);
                bpm_text.set(format!("{c}"));
                if (c - b).abs() > f64::EPSILON {
                    s.notify("BPM must be between 20 and 999", true);
                }
            }
            _ => {
                bpm_text.set(format!("{}", s.project.peek().bpm));
                s.notify("BPM must be a number between 20 and 999", true);
            }
        }
    };

    rsx! {
        header { class: "flex items-center gap-3 border-b bg-card px-3 py-2",
            div { class: "flex items-center gap-2 pr-2",
                div { class: "size-6 rounded-md border border-primary/60" }
                span { class: "font-semibold tracking-tight", "Beatloom" }
                span { class: "text-xs text-muted-foreground max-w-48 truncate", title: "{title}", "{title}" }
            }
            div { class: "flex items-center gap-1",
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "New project (Ctrl+N)", onclick: move |_| files::new_project(s), "New" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Open project (Ctrl+O)", onclick: move |_| ui.write().modal = Modal::Open, "Open" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Save (Ctrl+S)", onclick: move |_| files::save(s), "Save" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Save as (Ctrl+Shift+S)", onclick: move |_| ui.write().modal = Modal::SaveAs, "Save as" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Save the project with all its samples as one .zip (open it with Open)", onclick: move |_| files::save_zip(s), "Save .zip" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Undo (Ctrl+Z)", disabled: !s.history.read().can_undo(), onclick: move |_| s.undo(), "↶" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, title: "Redo (Ctrl+Shift+Z / Ctrl+Y)", disabled: !s.history.read().can_redo(), onclick: move |_| s.redo(), "↷" }
                Button { variant: if ui.read().mixer_open { ButtonVariant::Active } else { ButtonVariant::Ghost }, size: ButtonSize::Sm, title: "Mixer (F9)",
                    onclick: move |_| { let o = ui.peek().mixer_open; ui.write().mixer_open = !o; }, "Mixer" }
                Button { variant: if ui.read().fretboard_open { ButtonVariant::Active } else { ButtonVariant::Ghost }, size: ButtonSize::Sm, title: "Fretboard (F10): play a guitar channel on a neck",
                    onclick: move |_| { let o = ui.peek().fretboard_open; ui.write().fretboard_open = !o; }, "Fretboard" }
                {
                    let labels: Vec<String> = s.history.read().labels().iter().map(|l| l.to_string()).collect();
                    let n = labels.len();
                    rsx! {
                        Select {
                            class: "h-7 w-36 text-xs",
                            title: "History: pick an earlier point to go back to it",
                            value: "now",
                            options: std::iter::once(("now".to_string(), format!("History ({n})")))
                                .chain(labels.iter().enumerate().rev().map(|(i, l)| ((n - i).to_string(), format!("{}. before {l}", i + 1))))
                                .collect::<Vec<_>>(),
                            onchange: move |v: String| if let Ok(steps) = v.parse::<usize>() { s.undo_steps(steps) },
                        }
                    }
                }
                Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, title: "Export WAV / FLAC (Ctrl+E)", onclick: move |_| ui.write().modal = Modal::Export, "Export" }
                Button { variant: ButtonVariant::Accent, size: ButtonSize::Sm, title: "Generate an arrangement with AI", onclick: move |_| ui.write().modal = Modal::Ai, "✦ AI" }
            }
            div { class: "flex-1" }
            // Transport
            div { class: "flex items-center gap-3 rounded-lg border bg-background/50 px-3 py-1",
                PlayButton {}
                super::recording::RecordControls {}
                div { class: "flex rounded-md border overflow-hidden text-xs font-semibold",
                    button {
                        class: if !song_mode { "px-2 py-1 bl-tab-active" } else { "px-2 py-1 bl-tab" },
                        title: "Pattern mode: loop the current pattern (L)",
                        onclick: move |_| ui.write().song_mode = false,
                        "PAT"
                    }
                    button {
                        class: if song_mode { "px-2 py-1 bl-tab-active" } else { "px-2 py-1 bl-tab" },
                        title: "Song mode: play the playlist (L)",
                        onclick: move |_| ui.write().song_mode = true,
                        "SONG"
                    }
                }
                Position {}
                div { class: "flex items-center gap-2",
                    Label { "BPM" }
                    Input {
                        class: "w-20 h-7 font-mono",
                        r#type: "number",
                        min: "20",
                        max: "999",
                        step: "1",
                        value: bpm_text(),
                        oninput: move |v: String| bpm_text.set(v),
                        onchange: commit_bpm,
                    }
                }
                div { class: "flex items-center gap-2 w-36",
                    Label { "Swing" }
                    Slider { min: 0.0, max: 100.0, step: 1.0, value: (swing * 100.0).round() as f64, title: "Swing {(swing * 100.0).round()}%",
                        oninput: move |v: f64| s.edit(|p| p.swing = (v / 100.0) as f32) }
                    span { class: "w-8 text-right font-mono text-xs text-muted-foreground", "{(swing * 100.0).round()}%" }
                }
                div { class: "flex items-center gap-2",
                    button {
                        class: if ui.read().rec_automation { "bl-btn-recording h-6 px-2 text-xs" } else { "bl-btn-ghost h-6 px-2 text-xs" },
                        title: "Record automation: while playing in SONG mode, moving volume / pan / main sliders writes automation clips",
                        onclick: move |_| { let v = !ui.peek().rec_automation; ui.write().rec_automation = v; },
                        "● Auto"
                    }
                    Label { "Click" }
                    Switch { checked: metronome, title: "Metronome (M)", onchange: move |v| ui.write().metronome = v }
                }
                div { class: "flex items-center gap-2 w-28",
                    Label { "Main" }
                    Slider { min: 0.0, max: 150.0, step: 1.0, value: (master * 100.0).round() as f64, title: "Main volume",
                        oninput: move |v: f64| {
                            s.edit(|p| p.master_volume = (v / 100.0) as f32);
                            s.record_move(beatloom_core::model::AutoTarget::MasterVolume, (v / 150.0) as f32);
                        } }
                }
            }
            Button { variant: ButtonVariant::Ghost, size: ButtonSize::Icon, title: "Shortcuts & help (F1)", onclick: move |_| ui.write().modal = Modal::Help, "?" }
        }
    }
}

#[component]
fn PlayButton() -> Element {
    let s = studio();
    let playing = s.transport.read().1;
    rsx! {
        Button {
            variant: ButtonVariant::Play,
            size: ButtonSize::Sm,
            class: "w-16 font-semibold",
            title: "Play / stop (Space)",
            onclick: move |_| s.toggle_play(),
            if playing { "■ Stop" } else { "▶ Play" }
        }
    }
}

/// Transport position: the playhead while playing, the edit cursor while stopped. Click it to type
/// a position ("5", "5.3", "5:3:02" or "12.5s"); Enter jumps there (snapped), Escape cancels.
/// Invalid input changes nothing.
#[component]
fn Position() -> Element {
    let s = studio();
    let (tick, playing) = *s.transport.read();
    let bpm = s.project.read().bpm;
    let shown = if playing { tick } else { s.cursor.read().ticks(bpm) };
    let (bar, beat, six) = bar_beat(shown);
    let mut editing = use_signal(|| None::<String>);
    let mut apply = move |text: String| {
        editing.set(None);
        let bpm = s.project.peek().bpm;
        if let Some(t) = beatloom_core::cursor::parse_position(&text, bpm) {
            let (end, _) = crate::commands::playlist_content(s);
            let snap = s.ui.peek().playlist_snap;
            s.set_cursor(beatloom_core::cursor::EditCursor::place(t, snap, bpm, end), true);
        }
    };
    rsx! {
        if let Some(text) = editing() {
            input {
                class: "w-20 rounded bg-black/40 px-2 py-1 font-mono text-sm text-primary outline-none",
                value: "{text}",
                autofocus: true,
                title: "Bar, bar.beat, bar:beat:step or seconds (e.g. 12.5s) — Enter: go · Esc: cancel",
                onmounted: move |e: MountedEvent| { spawn(async move { let _ = e.data().set_focus(true).await; }); },
                oninput: move |e: FormEvent| editing.set(Some(e.value())),
                onkeydown: move |e: KeyboardEvent| {
                    e.stop_propagation();
                    match e.key() {
                        Key::Enter => apply(editing.peek().clone().unwrap_or_default()),
                        Key::Escape => editing.set(None),
                        _ => {}
                    }
                },
                onblur: move |_| editing.set(None),
            }
        } else {
            div { class: "font-mono text-sm tabular-nums rounded bg-black/40 px-2 py-1 text-primary", style: "cursor: text;",
                title: "bar : beat : step — click to type a position for the edit cursor",
                onclick: move |_| editing.set(Some(format!("{bar}.{beat}"))),
                "{bar:>3}:{beat}:{six:02}"
            }
        }
    }
}
