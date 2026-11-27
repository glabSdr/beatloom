//! Export dialog: offline render to WAV (44.1 kHz, 16/24 bit) on a background thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use beatloom_core::compile_for_export;
use beatloom_core::render::{render_song_with, song_frames, write_wav, BitDepth, TailMode, EXPORT_SAMPLE_RATE};
use dioxus::prelude::*;

use crate::asyncx::{background, sleep};
use crate::settings::documents_dir;
use crate::state::{studio, Modal};
use crate::ui::*;

#[component]
pub fn ExportDialog() -> Element {
    let s = studio();
    let mut ui = s.ui;
    let initial = s.settings.peek().export_path.clone().unwrap_or_else(|| {
        let stem = s.ui.peek().project_path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().replace(".beatloom", "")).unwrap_or_else(|| "beatloom-export".into());
        documents_dir().join(format!("{stem}.wav")).display().to_string()
    });
    let mut path = use_signal(|| initial);
    let mut bits24 = use_signal(|| s.settings.peek().export_24bit);
    let mut tail = use_signal(|| TailMode::Cut);
    let mut progress = use_signal(|| None::<f32>);
    let mut cancel = use_signal(|| Arc::new(AtomicBool::new(false)));

    let (what, secs) = {
        let p = s.project.read();
        let song = compile_for_export(&p, Some(s.current_pattern()), &s.library.read());
        let what = if p.playlist.clips.is_empty() { "current pattern (playlist is empty)".to_string() } else { format!("song, {} bars", p.song_bars()) };
        (what, song_frames(&song, EXPORT_SAMPLE_RATE) as f64 / EXPORT_SAMPLE_RATE as f64)
    };

    let start = move |_| {
        if progress.peek().is_some() {
            return;
        }
        let mut out = PathBuf::from(path.peek().trim());
        if out.extension().map(|e| !e.eq_ignore_ascii_case("wav")).unwrap_or(true) {
            out.set_extension("wav");
        }
        if let Some(d) = out.parent() {
            if let Err(e) = std::fs::create_dir_all(d) {
                s.notify(format!("Cannot create folder {}: {e}", d.display()), true);
                return;
            }
        }
        let depth = if bits24() { BitDepth::TwentyFour } else { BitDepth::Sixteen };
        {
            let mut st = s.settings;
            let mut st = st.write();
            st.export_path = Some(out.display().to_string());
            st.export_24bit = bits24();
            st.save();
        }
        let song = compile_for_export(&s.project.peek(), Some(s.current_pattern()), &s.library.peek());
        let pr = Arc::new(AtomicU32::new(0));
        let c = Arc::new(AtomicBool::new(false));
        cancel.set(c.clone());
        progress.set(Some(0.0));
        let pr2 = pr.clone();
        let tail_mode = tail();
        spawn(async move {
            let job = background(move || {
                let audio = render_song_with(song, EXPORT_SAMPLE_RATE, tail_mode, &|f| pr2.store(f.to_bits(), Ordering::Relaxed), Some(&c)).ok_or_else(|| "Export cancelled".to_string())?;
                write_wav(&out, &audio, EXPORT_SAMPLE_RATE, depth)?;
                Ok::<_, String>((out, audio.len() as f64 / 2.0 / EXPORT_SAMPLE_RATE as f64))
            });
            // Poll progress while the render runs.
            let poll = async {
                loop {
                    sleep(Duration::from_millis(80)).await;
                    progress.set(Some(f32::from_bits(pr.load(Ordering::Relaxed))));
                }
            };
            let result = futures_select(job, poll).await;
            progress.set(None);
            match result {
                Ok((p, secs)) => {
                    s.notify(format!("Exported {:.2} s to {}", secs, p.display()), false);
                    ui.write().modal = Modal::None;
                }
                Err(e) => s.notify(e, true),
            }
        });
    };

    let busy = progress().is_some();
    rsx! {
        Dialog { title: "Export WAV", on_close: move |_| { cancel.peek().store(true, Ordering::Relaxed); ui.write().modal = Modal::None },
            div { class: "text-sm text-muted-foreground", "Renders the {what} offline: {secs:.2} s (plus any tail), 44.1 kHz stereo." }
            Label { "Output file" }
            Input { value: path(), oninput: move |v| path.set(v) }
            div { class: "flex items-center gap-3",
                Label { "Bit depth" }
                div { class: "flex rounded-md border overflow-hidden text-xs font-semibold",
                    button { class: if !bits24() { "px-3 py-1 bg-primary text-primary-foreground" } else { "px-3 py-1 hover:bg-secondary" }, onclick: move |_| bits24.set(false), "16-bit" }
                    button { class: if bits24() { "px-3 py-1 bg-primary text-primary-foreground" } else { "px-3 py-1 hover:bg-secondary" }, onclick: move |_| bits24.set(true), "24-bit" }
                }
            }
            div { class: "flex items-center gap-3",
                Label { "Tail" }
                div { class: "flex rounded-md border overflow-hidden text-xs font-semibold",
                    for (mode, label, tip) in [(TailMode::Cut, "Cut", "Stop exactly at the song end"), (TailMode::Leave, "Leave", "Let notes and releases ring out after the end (up to 30 s)"), (TailMode::Wrap, "Wrap", "Mix the ring-out into the start, for seamless loops")] {
                        button { key: "{label}", title: tip, class: if tail() == mode { "px-3 py-1 bg-primary text-primary-foreground" } else { "px-3 py-1 hover:bg-secondary" }, onclick: move |_| tail.set(mode), "{label}" }
                    }
                }
            }
            if let Some(f) = progress() {
                div { class: "h-2 w-full overflow-hidden rounded bg-secondary",
                    div { class: "h-full bg-primary transition-all", style: "width: {(f * 100.0).clamp(0.0, 100.0)}%" }
                }
            }
            div { class: "flex justify-end gap-2",
                if busy {
                    Button { variant: ButtonVariant::Ghost, onclick: move |_| cancel.peek().store(true, Ordering::Relaxed), "Cancel render" }
                } else {
                    Button { variant: ButtonVariant::Ghost, onclick: move |_| ui.write().modal = Modal::None, "Close" }
                }
                Button { disabled: busy, onclick: start, if busy { "Rendering…" } else { "Export" } }
            }
        }
    }
}

/// Await `main`, driving `side` (an endless poll loop) concurrently.
async fn futures_select<T>(main: impl std::future::Future<Output = T>, side: impl std::future::Future<Output = ()>) -> T {
    use std::pin::pin;
    use std::task::Poll;
    let mut main = pin!(main);
    let mut side = pin!(side);
    std::future::poll_fn(move |cx| {
        if let Poll::Ready(v) = main.as_mut().poll(cx) {
            return Poll::Ready(v);
        }
        let _ = side.as_mut().poll(cx);
        Poll::Pending
    })
    .await
}
