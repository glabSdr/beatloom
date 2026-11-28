//! Beatloom desktop app.

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod asyncx;
mod dnd;
mod files;
mod peaks;
mod recording;
mod settings;
mod state;
mod ui;
mod views;

use std::time::Duration;

use beatloom_core::engine::Command;
use beatloom_core::{Project, SampleLibrary};
use dioxus::prelude::*;

use state::{AudioBridge, Modal, Studio, Toast, UiState, View};

const CSS: &str = include_str!("../assets/tailwind.css");

fn main() {
    let cfg = dioxus::desktop::Config::new()
        .with_window(
            dioxus::desktop::WindowBuilder::new()
                .with_title("Beatloom")
                .with_inner_size(dioxus::desktop::LogicalSize::new(1440.0, 900.0))
                .with_min_inner_size(dioxus::desktop::LogicalSize::new(960.0, 600.0)),
        )
        .with_menu(None)
        // HTML drag-and-drop (browser → channel rack) needs the native file-drop handler off.
        .with_disable_drag_drop_handler(true)
        .with_background_color((24, 26, 33, 255))
        .with_custom_head(format!("<style>{CSS}</style>"));
    dioxus::LaunchBuilder::desktop().with_cfg(cfg).launch(App);
}

#[component]
fn App() -> Element {
    let settings = use_signal(settings::Settings::load);
    let library = use_signal(|| SampleLibrary::new(Some(files::session_dir())));
    let ui = use_signal(UiState::default);
    let project = use_signal(Project::starter);
    let audio = use_signal(|| AudioBridge::open(settings.peek().output_device.clone()));
    let toast = use_signal(Toast::default);
    let transport = use_signal(|| (0.0f64, false));
    let history = use_signal(|| beatloom_core::model::History::new(state::UNDO_LEVELS));
    let rec = use_signal(recording::RecState::default);
    let peaks = use_signal(peaks::PeakCache::default);
    let dnd = use_signal(dnd::DndState::default);
    let s = use_context_provider(|| Studio { project, ui, audio, library, settings, toast, transport, history, rec, peaks, dnd });

    // Waveform peaks for newly loaded assets (background threads).
    use_effect(move || {
        let _ = project.read();
        let _ = library.read();
        peaks::ensure(s);
    });

    // Reopen the last project once (missing files are reported, never fatal).
    use_hook(move || {
        // Bind first: a `peek()` guard in the `if let` scrutinee would live through the body.
        let last = settings.peek().last_project.clone();
        if let Some(path) = last {
            let p = std::path::PathBuf::from(path);
            if p.exists() {
                files::open_project(s, &p);
            }
        }
    });

    // Any change to the project, mode or selected pattern → recompile for the audio thread.
    let mode = use_memo(move || {
        let u = ui.read();
        (u.song_mode, u.pattern)
    });
    use_effect(move || {
        let _ = project.read();
        let _ = mode();
        let _ = library.read();
        s.sync_engine();
    });

    let metronome = use_memo(move || ui.read().metronome);
    use_effect(move || {
        let on = metronome();
        let mut a = s.audio;
        a.write().send(Command::SetMetronome(on));
    });

    // Telemetry poll (~30 Hz) and garbage collection of buffers returned by the audio thread.
    use_future(move || async move {
        let audio = s.audio;
        let mut transport = s.transport;
        loop {
            asyncx::sleep(Duration::from_millis(33)).await;
            let ph = audio.peek().playhead();
            audio.write_unchecked().collect_garbage();
            recording::poll(s);
            if let Some(v) = ph {
                if *transport.peek() != v {
                    transport.set(v);
                }
            }
        }
    });

    let modal = ui.read().modal;
    let view = ui.read().view;

    rsx! {
        div {
            class: "dark h-screen w-screen flex flex-col bg-background text-foreground outline-none",
            tabindex: 0,
            autofocus: true,
            onkeydown: move |e: KeyboardEvent| handle_key(s, e),
            // Drag state machine: the root sees every pointer move / release (they bubble here
            // after the drop zones, which handle a release first).
            onmousemove: move |e: MouseEvent| {
                let mut d = s.dnd;
                if !d.peek().is_active() { return; }
                let cc = e.client_coordinates();
                let started = d.write().moved(cc.x, cc.y, !e.held_buttons().is_empty());
                if started {
                    if let Some(path) = d.peek().dragging().map(|p| p.to_path_buf()) {
                        spawn(async move {
                            let p2 = path.clone();
                            let dur = asyncx::background(move || beatloom_core::sample::probe_duration(&p2)).await;
                            if d.peek().dragging() == Some(path.as_path()) { d.write().duration = dur; }
                        });
                    }
                }
            },
            onmouseup: move |_| {
                let mut d = s.dnd;
                if d.peek().is_active() { d.write().cancel(); }
            },
            views::topbar::TopBar {}
            div { class: "flex flex-1 min-h-0",
                views::browser::Browser {}
                div { class: "flex flex-1 min-w-0 flex-col",
                    views::tabs::Tabs {}
                    div { class: "flex-1 min-h-0 overflow-hidden",
                        match view {
                            View::Rack => rsx! { views::rack::Rack {} },
                            View::PianoRoll => rsx! { views::piano_roll::PianoRoll {} },
                            View::Playlist => rsx! { views::playlist::Playlist {} },
                        }
                    }
                }
                views::channel_settings::ChannelSettings {}
            }
            views::statusbar::StatusBar {}
            DragGhost {}
            match modal {
                Modal::None => rsx! {},
                Modal::Open => rsx! { views::file_dialogs::OpenDialog {} },
                Modal::SaveAs => rsx! { views::file_dialogs::SaveAsDialog {} },
                Modal::Export => rsx! { views::export::ExportDialog {} },
                Modal::Help => rsx! { views::help::HelpDialog {} },
                Modal::Ai => views::ai_panel(),
            }
        }
    }
}

/// Chip that follows the pointer while dragging a Browser file: name + duration, red when the
/// drop is not possible here.
#[component]
fn DragGhost() -> Element {
    let s = studio_ctx();
    let d = s.dnd.read();
    let Some(path) = d.dragging() else { return rsx! {} };
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let ok = d.can_drop();
    let audio = beatloom_core::sample::is_supported(path);
    let (x, y) = d.pointer;
    let dur = d.duration.map(|t| if t < 60.0 { format!("{t:.2} s") } else { format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0) });
    let style = if ok {
        "background: oklch(0.28 0.05 230); border: 1px solid oklch(0.72 0.12 195); color: oklch(0.95 0.005 265);"
    } else {
        "background: oklch(0.25 0.012 265); border: 1px dashed oklch(0.63 0.21 25); color: oklch(0.68 0.015 265); opacity: 0.85;"
    };
    rsx! {
        div { class: "pointer-events-none fixed z-50 flex items-center gap-1.5 rounded-md px-2 py-1 text-xs shadow-lg",
            style: "left: {x + 14.0}px; top: {y + 10.0}px; {style}",
            span { class: "text-accent", "♪" }
            span { class: "truncate", style: "max-width: 16rem;", "{name}" }
            if let Some(t) = dur { span { class: "font-mono text-muted-foreground", "{t}" } }
            if !audio { span { class: "text-destructive", "not an audio file" } }
            else if !ok { span { class: "text-destructive", "drop on a track lane" } }
        }
    }
}

fn studio_ctx() -> Studio {
    state::studio()
}

fn handle_key(s: Studio, e: KeyboardEvent) {
    let mods = e.modifiers();
    if e.key() == Key::Escape && s.dnd.peek().is_active() {
        let mut d = s.dnd;
        d.write().cancel();
        return;
    }
    let ctrl = mods.ctrl() || mods.meta();
    let mut ui = s.ui;
    if ui.peek().modal != Modal::None {
        return;
    }
    match e.key() {
        Key::Character(c) if c == " " => {
            e.prevent_default();
            s.toggle_play();
        }
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("s") => {
            e.prevent_default();
            if mods.shift() {
                ui.write().modal = Modal::SaveAs;
            } else {
                files::save(s);
            }
        }
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("z") => {
            e.prevent_default();
            if mods.shift() { s.redo() } else { s.undo() }
        }
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("y") => {
            e.prevent_default();
            s.redo();
        }
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("r") => {
            e.prevent_default();
            recording::toggle_record(s);
        }
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("o") => ui.write().modal = Modal::Open,
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("e") => ui.write().modal = Modal::Export,
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("n") => files::new_project(s),
        Key::Character(c) if !ctrl && c == "1" => ui.write().view = View::Rack,
        Key::Character(c) if !ctrl && c == "2" => ui.write().view = View::PianoRoll,
        Key::Character(c) if !ctrl && c == "3" => ui.write().view = View::Playlist,
        Key::Character(c) if !ctrl && c.eq_ignore_ascii_case("l") => {
            let m = !ui.peek().song_mode;
            ui.write().song_mode = m;
        }
        Key::Character(c) if !ctrl && c.eq_ignore_ascii_case("m") => {
            let m = !ui.peek().metronome;
            ui.write().metronome = m;
        }
        Key::Character(c) if !ctrl && c == "?" => ui.write().modal = Modal::Help,
        Key::F1 => ui.write().modal = Modal::Help,
        Key::Escape => s.stop(),
        _ => {}
    }
}
