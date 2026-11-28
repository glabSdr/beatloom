//! Recording controller: arm (input open, meter live, nothing kept) → record (count-in, then the
//! engine opens the capture gate and the song plays: overdub) → stop (take finalised off the UI
//! thread, resampled to the project rate if needed, placed as an item, undoable).

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use beatloom_core::engine::Command;
use beatloom_core::record::{finalize_take, take_file_name, Recorder};
use dioxus::prelude::*;

use crate::state::Studio;

/// Counting-in, recording, or neither.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Idle,
    Recording { start_tick: u32, track: u32 },
}

/// Input settings and live recorder state.
pub struct RecState {
    /// Input device name (`None` = system default).
    pub device: Option<String>,
    /// First input channel (0-based) and mono / stereo pair.
    pub first_channel: usize,
    pub stereo: bool,
    /// Count-in bars, 1–8.
    pub count_in: u8,
    /// Input monitoring (off by default; adds latency).
    pub monitoring: bool,
    /// Track the take goes to.
    pub track: u32,
    /// Armed recorder: input open, gate closed until the engine opens it.
    recorder: Option<Recorder>,
    /// The gate the recorder listens to (the engine's, or a private one without an output device).
    gate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Asset-relative path of the armed take file.
    rel_path: String,
    pub phase: Phase,
    /// Meter: last peak (linear), held clip indicator, seconds captured.
    pub meter: f32,
    pub clip: bool,
    pub elapsed: f64,
    /// Summary of the last finished take ("12.3 s · 0 xruns").
    pub last: Option<String>,
    /// Input device sample rate while armed.
    pub input_rate: u32,
    /// A take is being finalised (resampling / peaks) in the background.
    pub finishing: bool,
}

impl Default for RecState {
    fn default() -> Self {
        RecState {
            device: None,
            first_channel: 0,
            stereo: false,
            count_in: 1,
            monitoring: false,
            track: 0,
            recorder: None,
            gate: None,
            rel_path: String::new(),
            phase: Phase::Idle,
            meter: 0.0,
            clip: false,
            elapsed: 0.0,
            last: None,
            input_rate: 0,
            finishing: false,
        }
    }
}

impl RecState {
    pub fn armed(&self) -> bool {
        self.recorder.is_some()
    }
    pub fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }
}

/// Open the input with the gate closed: the meter runs, nothing is kept yet.
pub fn arm(s: Studio) -> bool {
    let mut s = s;
    if s.rec.peek().armed() {
        return true;
    }
    let (device, first, stereo, monitoring) = {
        let r = s.rec.peek();
        (r.device.clone(), r.first_channel, r.stereo, r.monitoring)
    };
    if beatloom_core::list_input_devices().is_empty() && device.is_none() {
        s.notify("No audio input device found — connect a microphone or line input to record", true);
        return false;
    }
    let source = match beatloom_core::open_input_source(device.as_deref(), first, stereo) {
        Ok(src) => src,
        Err(e) => {
            s.notify(format!("Cannot open the input: {e}"), true);
            return false;
        }
    };
    let (in_rate, in_ch) = (source.sample_rate(), source.channels());
    let root = crate::files::asset_root(s);
    let dir = root.join("assets");
    let file = take_file_name(&dir);
    let path = dir.join(&file);
    // Without an output device there is no engine to open the gate: keep everything from the start.
    let gate = s.audio.peek().capture_gate().unwrap_or_else(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    gate.store(false, Ordering::Release);
    let monitor = if monitoring {
        let out_rate = s.audio.peek().sample_rate();
        match out_rate {
            Some(out_rate) if out_rate == in_rate => {
                let (tx, rx) = beatloom_core::spsc::sample_ring(in_rate as usize * in_ch / 5);
                s.audio.write().send(Command::SetMonitor(Some((rx, in_ch as u8))));
                Some(tx)
            }
            Some(out_rate) => {
                s.notify(format!("Monitoring off: input runs at {in_rate} Hz, output at {out_rate} Hz"), true);
                None
            }
            None => None,
        }
    } else {
        None
    };
    match Recorder::start(source, &path, gate.clone(), monitor) {
        Ok(r) => {
            let mut st = s.rec.write();
            st.recorder = Some(r);
            st.gate = Some(gate);
            st.rel_path = format!("assets/{file}");
            st.input_rate = in_rate;
            st.clip = false;
            true
        }
        Err(e) => {
            s.audio.write().send(Command::SetMonitor(None));
            s.notify(format!("Cannot start recording: {e}"), true);
            false
        }
    }
}

/// Close the input (discarding the empty armed file).
pub fn disarm(s: Studio) {
    let mut s = s;
    if s.rec.peek().is_recording() {
        stop_recording(s);
    }
    let rec = s.rec.write().recorder.take();
    if let Some(r) = rec {
        let path = r_path(s);
        let _ = r.stop();
        let _ = std::fs::remove_file(path);
    }
    s.audio.write().send(Command::SetMonitor(None));
    let mut st = s.rec.write();
    st.meter = 0.0;
    st.input_rate = 0;
    st.gate = None;
}

fn r_path(s: Studio) -> PathBuf {
    crate::files::asset_root(s).join(&s.rec.peek().rel_path)
}

/// Record button / Ctrl+R: start at the edit cursor (count-in first), or stop.
pub fn toggle_record(s: Studio) {
    let mut s = s;
    if s.rec.peek().is_recording() {
        stop_recording(s);
        return;
    }
    if s.rec.peek().finishing {
        s.notify("Still saving the previous take…", false);
        return;
    }
    if !arm(s) {
        return;
    }
    let start_tick = s.cursor_tick().round().max(0.0) as u32;
    let (count_in, track) = {
        let r = s.rec.peek();
        (r.count_in.clamp(1, 8), r.track.min(s.project.peek().playlist.tracks.saturating_sub(1)))
    };
    // Recording happens on the song timeline.
    s.ui.write().song_mode = true;
    s.sync_engine();
    if s.audio.peek().ok {
        let mut a = s.audio.write();
        a.send(Command::Stop);
        a.send(Command::Seek(start_tick as f64));
        a.send(Command::Record { count_in_bars: count_in });
    } else if let Some(g) = s.rec.peek().gate.as_ref() {
        // No output device: no engine to count in or play along; keep the input from now.
        g.store(true, Ordering::Release);
    }
    {
        let mut st = s.rec.write();
        st.phase = Phase::Recording { start_tick, track };
        st.elapsed = 0.0;
        st.clip = false;
        st.last = None;
    }
    s.transport.write().1 = true;
}

/// Stop: close the gate, finalise the take off the UI thread, place it as an item at the
/// record start, then re-arm for the next take.
pub fn stop_recording(s: Studio) {
    let mut s = s;
    let Phase::Recording { start_tick, track } = s.rec.peek().phase else { return };
    {
        let mut a = s.audio.write();
        a.send(Command::Stop);
        a.send(Command::SetMonitor(None));
    }
    s.transport.write().1 = false;
    if let Some(g) = s.rec.peek().gate.as_ref() {
        g.store(false, Ordering::Release);
    }
    let (rec, rel) = {
        let mut st = s.rec.write();
        st.phase = Phase::Idle;
        st.gate = None;
        st.finishing = true;
        (st.recorder.take(), st.rel_path.clone())
    };
    let Some(rec) = rec else {
        s.rec.write().finishing = false;
        return;
    };
    let root = crate::files::asset_root(s);
    let project_rate = s.project.peek().sample_rate;
    spawn(async move {
        let full = root.join(&rel);
        let full2 = full.clone();
        let result = crate::asyncx::background(move || -> Result<beatloom_core::record::Take, String> {
            let mut take = rec.stop()?;
            if take.frames == 0 {
                let _ = std::fs::remove_file(&full2);
                return Ok(take);
            }
            finalize_take(&mut take, project_rate)?;
            Ok(take)
        })
        .await;
        s.rec.write().finishing = false;
        match result {
            Ok(take) if take.frames == 0 => s.notify("Nothing was recorded (stopped during the count-in)", false),
            Ok(take) => {
                // Load the take for playback and register its peaks.
                match crate::asyncx::background(move || beatloom_core::sample::decode_file(&full)).await {
                    Ok(data) => {
                        let data = std::sync::Arc::new(data);
                        let mut lib = s.library;
                        lib.write().insert(&rel, data);
                    }
                    Err(e) => s.notify(format!("Recorded, but the take cannot be read back: {e}"), true),
                }
                let mut peaks = s.peaks;
                peaks.write().insert(&rel, take.peaks.clone());
                let name = format!("Take {}", s.project.peek().playlist.items.len() + 1);
                let mut new_id = 0;
                s.edit(|p| {
                    let start = beatloom_core::items::ticks_to_flicks(start_tick as f64, p.bpm);
                    new_id = p.place_take(&rel, &name, take.frames, take.sample_rate, track, start);
                });
                s.ui.write().selected_items = vec![new_id];
                let mut summary = format!("Recorded {:.1} s · {} xrun{}", take.duration_secs(), take.xruns, if take.xruns == 1 { "" } else { "s" });
                if take.clipped {
                    summary.push_str(" · input clipped");
                }
                let warn = take.error.clone().or_else(|| take.source_lost.then(|| "input device disconnected — partial take kept".to_string()));
                match &warn {
                    Some(w) => s.notify(format!("{summary} — {w}"), true),
                    None => s.notify(summary.clone(), take.xruns > 0),
                }
                s.rec.write().last = Some(summary);
            }
            Err(e) => s.notify(format!("Recording failed: {e}"), true),
        }
        // Stay armed for the next take.
        arm(s);
    });
}

/// Called ~30×/s by the UI poll loop: meter, timer, and clean stops on device loss / disk errors.
pub fn poll(s: Studio) {
    let mut s = s;
    let (lost, failed, peak, elapsed) = {
        let r = s.rec.peek();
        let Some(rec) = r.recorder.as_ref() else { return };
        (rec.source_lost(), rec.write_failed(), rec.stats().take_peak(), rec.elapsed_secs())
    };
    let recording = s.rec.peek().is_recording();
    {
        let mut st = s.rec.write();
        // Meter falls ~20 dB/s, jumps up instantly.
        st.meter = peak.max(st.meter * 0.79);
        if peak >= 1.0 {
            st.clip = true;
        }
        st.elapsed = elapsed;
    }
    if recording && (lost || failed.is_some()) {
        stop_recording(s);
    } else if lost {
        disarm(s);
        s.notify("Input device disconnected", true);
    }
}
