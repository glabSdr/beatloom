//! Export dialog: offline render to WAV (44.1–96 kHz; 16/24-bit integer or 32-bit float) on a background thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use beatloom_core::compile_for_export;
use beatloom_core::render::{encode_flac, render_song_with, song_frames, write_wav, BitDepth, ExportFormat, TailMode, EXPORT_RATES, EXPORT_SAMPLE_RATE};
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
    let mut depth = use_signal(|| {
        let st = s.settings.peek();
        if st.export_float { BitDepth::Float32 } else if st.export_24bit { BitDepth::TwentyFour } else { BitDepth::Sixteen }
    });
    let mut rate = use_signal(|| s.settings.peek().export_rate.filter(|r| EXPORT_RATES.contains(r)).unwrap_or(EXPORT_SAMPLE_RATE));
    let mut format = use_signal(|| if s.settings.peek().export_flac { ExportFormat::Flac } else { ExportFormat::Wav });
    let mut stems = use_signal(|| false);
    let mut with_master = use_signal(|| true);
    let mut tail = use_signal(|| TailMode::Cut);
    let mut progress = use_signal(|| None::<f32>);
    let mut cancel = use_signal(|| Arc::new(AtomicBool::new(false)));

    let (what, secs) = {
        let p = s.project.read();
        let song = compile_for_export(&p, Some(s.current_pattern()), &s.library.read());
        let what = if p.playlist.clips.is_empty() { "current pattern (playlist is empty)".to_string() } else { format!("song, {} bars", p.song_bars()) };
        (what, song_frames(&song, EXPORT_SAMPLE_RATE) as f64 / EXPORT_SAMPLE_RATE as f64) // duration is rate-independent
    };

    let start = move |_| {
        if progress.peek().is_some() {
            return;
        }
        let fmt = format();
        let mut out = PathBuf::from(path.peek().trim());
        if out.extension().map(|e| !e.eq_ignore_ascii_case(fmt.extension())).unwrap_or(true) {
            out.set_extension(fmt.extension());
        }
        if fmt == ExportFormat::Flac && depth() == BitDepth::Float32 {
            s.notify("FLAC supports 16 or 24 bit — pick one of those", true);
            return;
        }
        if let Some(d) = out.parent() {
            if let Err(e) = std::fs::create_dir_all(d) {
                s.notify(format!("Cannot create folder {}: {e}", d.display()), true);
                return;
            }
        }
        let depth = depth();
        let sr = rate();
        {
            let mut st = s.settings;
            let mut st = st.write();
            st.export_path = Some(out.display().to_string());
            st.export_24bit = depth == BitDepth::TwentyFour;
            st.export_float = depth == BitDepth::Float32;
            st.export_rate = Some(sr);
            st.export_flac = fmt == ExportFormat::Flac;
            st.save();
        }
        // One job for a normal export; with Stems, one per audible channel (+ master), named after the file.
        let jobs: Vec<(PathBuf, beatloom_core::CompiledSong)> = if stems() {
            let dir = out.parent().map(PathBuf::from).unwrap_or_default();
            let base = out.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "export".into());
            beatloom_core::render::stem_jobs(&s.project.peek(), &dir, &base, with_master(), fmt)
                .into_iter()
                .map(|(path, p)| (path, compile_for_export(&p, Some(s.current_pattern()), &s.library.peek())))
                .collect()
        } else {
            vec![(out.clone(), compile_for_export(&s.project.peek(), Some(s.current_pattern()), &s.library.peek()))]
        };
        let pr = Arc::new(AtomicU32::new(0));
        let c = Arc::new(AtomicBool::new(false));
        cancel.set(c.clone());
        progress.set(Some(0.0));
        let pr2 = pr.clone();
        let tail_mode = tail();
        spawn(async move {
            let job = background(move || {
                let n = jobs.len().max(1) as f32;
                let mut secs = 0.0;
                let count = jobs.len();
                for (k, (path, song)) in jobs.into_iter().enumerate() {
                    let audio = render_song_with(song, sr, tail_mode, &|f| pr2.store(((k as f32 + f) / n).to_bits(), Ordering::Relaxed), Some(&c)).ok_or_else(|| "Export cancelled".to_string())?;
                    match fmt {
                        ExportFormat::Wav => write_wav(&path, &audio, sr, depth)?,
                        ExportFormat::Flac => std::fs::write(&path, encode_flac(&audio, sr, depth)?).map_err(|e| format!("cannot write {}: {e}", path.display()))?,
                    }
                    secs = audio.len() as f64 / 2.0 / sr as f64;
                }
                let shown = if count > 1 { out.parent().map(PathBuf::from).unwrap_or(out.clone()).join(format!("({count} files)")) } else { out };
                Ok::<_, String>((shown, secs))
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
        Dialog { title: "Export audio", on_close: move |_| { cancel.peek().store(true, Ordering::Relaxed); ui.write().modal = Modal::None },
            div { class: "text-sm text-muted-foreground", "Renders the {what} offline: {secs:.2} s (plus any tail), stereo." }
            div { class: "flex items-center gap-3",
                Label { "Format" }
                div { class: "flex rounded-md border overflow-hidden text-xs font-semibold",
                    for (f, label) in [(ExportFormat::Wav, "WAV"), (ExportFormat::Flac, "FLAC")] {
                        button { key: "{label}", class: if format() == f { "px-3 py-1 bg-primary text-primary-foreground" } else { "px-3 py-1 hover:bg-secondary" },
                            onclick: move |_| {
                                format.set(f);
                                if f == ExportFormat::Flac && depth() == BitDepth::Float32 { depth.set(BitDepth::TwentyFour) }
                                let mut p = PathBuf::from(path.peek().trim());
                                p.set_extension(f.extension());
                                path.set(p.display().to_string());
                            }, "{label}" }
                    }
                }
            }
            Label { "Output file" }
            Input { value: path(), oninput: move |v| path.set(v) }
            div { class: "flex items-center gap-3",
                Label { "Bit depth" }
                div { class: "flex rounded-md border overflow-hidden text-xs font-semibold",
                    for (d, label) in [(BitDepth::Sixteen, "16-bit"), (BitDepth::TwentyFour, "24-bit"), (BitDepth::Float32, "32-bit float")] {
                        button { key: "{label}", disabled: format() == ExportFormat::Flac && d == BitDepth::Float32,
                            class: if depth() == d { "px-3 py-1 bg-primary text-primary-foreground" } else { "px-3 py-1 hover:bg-secondary disabled:opacity-40" }, onclick: move |_| depth.set(d), "{label}" }
                    }
                }
            }
            div { class: "flex items-center gap-3",
                Label { "Sample rate" }
                Select {
                    class: "h-7 w-32",
                    value: rate().to_string(),
                    options: EXPORT_RATES.iter().map(|r| (r.to_string(), format!("{:.1} kHz", *r as f64 / 1000.0))).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(r) = v.parse::<u32>() { rate.set(r) },
                }
            }
            div { class: "flex items-center gap-3",
                Label { "Stems" }
                Switch { checked: stems(), title: "One file per audible channel, named after the output file (Split tracks)", onchange: move |v| stems.set(v) }
                if stems() {
                    Label { "Include master" }
                    Switch { checked: with_master(), title: "Also write the full mix", onchange: move |v| with_master.set(v) }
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
