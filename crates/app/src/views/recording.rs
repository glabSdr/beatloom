//! Record controls in the top bar: record button, input meter with clip indicator, timer, and
//! the input panel (device, channels, count-in, monitoring, target track).

use dioxus::prelude::*;

use crate::recording;
use crate::state::studio;
use crate::ui::*;

/// Meter scale: −60 dBFS … 0 dBFS.
fn meter_fraction(peak: f32) -> f64 {
    match beatloom_core::record::peak_dbfs(peak) {
        Some(db) => ((db as f64 + 60.0) / 60.0).clamp(0.0, 1.0),
        None => 0.0,
    }
}

#[component]
pub fn RecordControls() -> Element {
    let s = studio();
    let mut panel = use_signal(|| false);
    let counting_in = s.audio.read().counting_in();
    let (armed, recording, finishing, meter, clip, elapsed, last) = {
        let r = s.rec.read();
        (r.armed(), r.is_recording(), r.finishing, r.meter, r.clip, r.elapsed, r.last.clone())
    };
    let db_text = beatloom_core::record::peak_dbfs(meter).map_or("-inf".to_string(), |d| format!("{d:.1}"));
    let frac = meter_fraction(meter);
    // Level meter: accent fill; record red only once the input clips.
    let bar_color = if meter >= 1.0 { "var(--bl-record)" } else { "var(--bl-accent)" };
    let (mins, secs) = ((elapsed / 60.0).floor() as u32, elapsed % 60.0);
    rsx! {
        div { class: "relative flex items-center gap-2",
            button {
                class: if recording { "bl-btn-recording h-6 px-2 text-xs font-medium" } else { "bl-btn-record h-6 px-2 text-xs font-medium" },
                title: "Record at the edit cursor with a count-in (Ctrl+R); press again or Space to stop",
                disabled: finishing,
                onclick: move |_| recording::toggle_record(s),
                if recording { if counting_in { "● Count-in" } else { "■ Stop rec" } } else if finishing { "Saving…" } else { "● Rec" }
            }
            // Input meter (peak dBFS) with a held clip indicator.
            div { class: "flex items-center gap-1",
                title: if armed { "Input level (peak dBFS). Red = clipping; click the red box to reset." } else { "Arm the input to see its level" },
                div { class: "relative h-2 w-20 overflow-hidden rounded bg-black/40",
                    div { class: "absolute left-0 top-0 h-full", style: "width: {frac * 100.0}%; background: {bar_color};" }
                }
                span { class: "text-right font-mono text-[10px] text-muted-foreground", style: "width: 2.5rem;", if armed { "{db_text}" } else { "—" } }
                button {
                    class: "rounded border border-black/40", 
                    style: if clip { "width: 8px; height: 8px; border-radius: var(--bl-radius-round); background: var(--bl-record);" } else { "width: 8px; height: 8px; border-radius: var(--bl-radius-round); background: var(--bl-bg-hover);" },
                    title: "Clip indicator (click to reset)",
                    onclick: move |_| { let mut r = s.rec; r.write().clip = false; },
                }
            }
            if recording && !counting_in {
                span { class: "font-mono text-xs tabular-nums text-destructive", "{mins}:{secs:04.1}" }
            } else if let Some(l) = last {
                span { class: "max-w-48 truncate text-[10px] text-muted-foreground", title: "{l}", "{l}" }
            }
            Button { variant: if panel() { ButtonVariant::Active } else { ButtonVariant::Ghost }, size: ButtonSize::Xs,
                title: "Input settings: device, channels, count-in, monitoring",
                onclick: move |_| { let v = !panel(); panel.set(v) },
                if armed { "Input ●" } else { "Input" }
            }
            if panel() { InputPanel { onclose: move |_| panel.set(false) } }
        }
    }
}

#[component]
fn InputPanel(onclose: EventHandler<()>) -> Element {
    let s = studio();
    let mut rec = s.rec;
    let mut devices = use_signal(beatloom_core::list_input_devices);
    let (device, first, stereo, count_in, monitoring, track, armed, recording, input_rate) = {
        let r = rec.read();
        (r.device.clone(), r.first_channel, r.stereo, r.count_in, r.monitoring, r.track, r.armed(), r.is_recording(), r.input_rate)
    };
    let tracks = s.project.read().playlist.tracks;
    let out_rate = s.audio.read().sample_rate();
    let project_rate = s.project.read().sample_rate;
    let dev_channels = devices
        .read()
        .iter()
        .find(|d| Some(&d.name) == device.as_ref() || (device.is_none() && d.is_default))
        .map(|d| d.channels)
        .unwrap_or(2)
        .max(1) as usize;
    // Channel choices: "m:<n>" mono input n, "s:<n>" stereo pair n/n+1.
    let mut chan_opts: Vec<(String, String)> = (0..dev_channels).map(|c| (format!("m:{c}"), format!("Mono · input {}", c + 1))).collect();
    chan_opts.extend((0..dev_channels.saturating_sub(1)).step_by(2).map(|c| (format!("s:{c}"), format!("Stereo · inputs {}/{}", c + 1, c + 2))));
    let chan_val = format!("{}:{first}", if stereo { "s" } else { "m" });
    let mut dev_opts = vec![(String::new(), "System default input".to_string())];
    dev_opts.extend(devices.read().iter().map(|d| (d.name.clone(), format!("{} ({} ch, {} Hz)", d.name, d.channels, d.sample_rate))));
    // Changing the input re-opens it if it was armed.
    let reopen = move || {
        if rec.peek().armed() && !rec.peek().is_recording() {
            recording::disarm(s);
            recording::arm(s);
        }
    };
    rsx! {
        div { class: "absolute right-0 z-30 flex flex-col gap-2 rounded-lg border bg-card p-3 text-xs", style: "top: 100%; margin-top: 4px; width: 20rem;",
            div { class: "flex items-center justify-between",
                span { class: "font-semibold", "Recording input" }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, onclick: move |_| onclose.call(()), "✕" }
            }
            if devices.read().is_empty() {
                div { class: "rounded-md border border-primary/60 px-2 py-1 text-warning", "No input device found. Connect a microphone or line input, then refresh." }
            }
            div { class: "flex items-center gap-2",
                Select { class: "h-7 flex-1", value: device.clone().unwrap_or_default(), options: dev_opts, disabled: recording,
                    onchange: move |v: String| { { let mut r = rec.write(); r.device = (!v.is_empty()).then_some(v); r.first_channel = 0; } reopen(); } }
                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Xs, title: "Refresh the device list", onclick: move |_| devices.set(beatloom_core::list_input_devices()), "↻" }
            }
            div { class: "flex items-center gap-2",
                Label { "Channels" }
                Select { class: "h-7 flex-1", value: chan_val, options: chan_opts, disabled: recording,
                    onchange: move |v: String| {
                        let (kind, n) = v.split_once(':').unwrap_or(("m", "0"));
                        { let mut r = rec.write(); r.stereo = kind == "s"; r.first_channel = n.parse().unwrap_or(0); }
                        reopen();
                    } }
            }
            div { class: "flex items-center gap-2",
                Label { "Count-in" }
                Select { class: "h-7 w-24", value: count_in.to_string(), disabled: recording,
                    options: (1..=8u8).map(|b| (b.to_string(), format!("{b} bar{}", if b == 1 { "" } else { "s" }))).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(b) = v.parse::<u8>() { rec.write().count_in = b.clamp(1, 8) } }
                Label { "Track" }
                Select { class: "h-7 w-20", value: track.min(tracks.saturating_sub(1)).to_string(), disabled: recording,
                    options: (0..tracks).map(|t| (t.to_string(), format!("{}", t + 1))).collect::<Vec<_>>(),
                    onchange: move |v: String| if let Ok(t) = v.parse::<u32>() { rec.write().track = t } }
            }
            div { class: "flex items-center gap-2",
                Label { "Monitor input" }
                Switch { checked: monitoring, title: "Hear the input through the output while armed",
                    onchange: move |v: bool| { rec.write().monitoring = v; reopen(); } }
            }
            if monitoring {
                div { class: "rounded border px-2 py-1 text-warning", style: "border-color: color-mix(in srgb, var(--bl-accent) 60%, transparent);",
                    "Software monitoring adds latency (input + output buffers, typically 10–50 ms). Use headphones to avoid feedback; turn it off if you monitor through your audio interface."
                }
            }
            div { class: "flex items-center gap-2",
                Label { "Armed" }
                Switch { checked: armed, title: "Open the input now (shows its level; nothing is recorded until you press Rec)",
                    onchange: move |v: bool| if v { recording::arm(s); } else { recording::disarm(s); } }
                if armed && input_rate > 0 {
                    span { class: "text-muted-foreground", "{input_rate} Hz" }
                }
            }
            div { class: "text-[10px] text-muted-foreground", style: "line-height: 1.35;",
                "Takes are saved as 32-bit float WAV at the project rate ({project_rate} Hz) in the project's assets folder"
                if input_rate > 0 && input_rate != project_rate { ", converted from {input_rate} Hz after you stop" }
                ". Recording starts at the edit cursor (click the playlist ruler to place it)."
                if out_rate.is_none() { " No audio output: recording starts immediately, without count-in or playback." }
            }
        }
    }
}
