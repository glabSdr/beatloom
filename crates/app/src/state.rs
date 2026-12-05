//! Application state shared through Dioxus context.

use std::path::PathBuf;

use beatloom_core::engine::Command;
use beatloom_core::model::{ChannelId, History, PatternId, Project};
use beatloom_core::{compile, AudioOutput, Controller, PlayMode, SampleLibrary};
use dioxus::prelude::*;

use crate::settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Rack,
    PianoRoll,
    Playlist,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modal {
    None,
    Open,
    SaveAs,
    Export,
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    Ai,
    Help,
    /// FX chain editor for a track or the master.
    Fx(FxTarget),
    /// Poly-synth patch editor for a channel.
    Synth(ChannelId),
}

/// Whose effect chain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxTarget {
    Track(u32),
    Master,
}

#[derive(Clone, PartialEq, Debug)]
pub struct UiState {
    pub view: View,
    pub pattern: PatternId,
    pub channel: Option<ChannelId>,
    pub song_mode: bool,
    pub metronome: bool,
    /// Piano-roll snap in ticks (24 = 1/16).
    pub snap: u32,
    pub new_note_velocity: f32,
    pub selected_clip: Option<usize>,
    /// Selected pattern clips (indices into `playlist.clips`), for multi-selection and the clipboard.
    pub selected_clips: Vec<usize>,
    /// Record control moves as automation while playing in song mode.
    pub rec_automation: bool,
    /// Channel rack display filter group.
    pub rack_group: beatloom_core::model::GroupFilter,
    /// Piano-roll clipboard (Ctrl+C / Ctrl+V), starts relative to the first note.
    pub note_clipboard: Vec<beatloom_core::model::Note>,
    /// Playlist snap grid in ticks (24 = 1/16, the default; 384 = bar).
    pub playlist_snap: u32,
    /// Status-bar progress of a file being copied into the project ("Copying x… 42%").
    pub import_status: Option<String>,
    pub modal: Modal,
    pub project_path: Option<PathBuf>,
    pub dirty: bool,
    /// Selected audio items (playlist).
    pub selected_items: Vec<beatloom_core::ItemId>,
    /// Playlist clipboard: deep copies of audio items and pattern clips.
    pub item_clipboard: beatloom_core::clipboard::ItemClipboard,
    /// The mixer panel is shown (F9 / top-bar "Mixer").
    pub mixer_open: bool,
    /// The guitar neck is shown under the piano roll when it edits a guitar channel.
    pub neck_open: bool,
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            view: View::Rack,
            pattern: 1,
            channel: None,
            song_mode: false,
            metronome: false,
            snap: 24,
            new_note_velocity: 0.8,
            selected_clip: None,
            selected_clips: Vec::new(),
            import_status: None,
            playlist_snap: beatloom_core::time::TICKS_PER_16TH,
            note_clipboard: Vec::new(),
            rack_group: Default::default(),
            rec_automation: false,
            modal: Modal::None,
            project_path: None,
            dirty: false,
            selected_items: Vec::new(),
            item_clipboard: Default::default(),
            mixer_open: false,
            neck_open: true,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Toast {
    pub text: String,
    pub error: bool,
    pub serial: u64,
}

/// Audio connection: real device or none ("no audio device"). UI always works.
pub struct AudioBridge {
    output: Option<AudioOutput>,
    pub status: String,
    pub ok: bool,
}

impl AudioBridge {
    /// Open `device` (or the system default). If the named device is gone, fall back to the default.
    pub fn open(device: Option<String>) -> Self {
        let named = device.as_deref().map(|d| (d, beatloom_core::open_audio_output_named(Some(d))));
        let (result, note) = match named {
            Some((_, Ok(o))) => (Ok(o), String::new()),
            Some((d, Err(e))) => {
                eprintln!("audio: {e}");
                (beatloom_core::open_audio_output(), format!(" (\"{d}\" unavailable, using default)"))
            }
            None => (beatloom_core::open_audio_output(), String::new()),
        };
        match result {
            Ok(o) => {
                let status = format!("{} · {} Hz{note}", o.device_name, o.sample_rate);
                AudioBridge { output: Some(o), status, ok: true }
            }
            Err(e) => {
                eprintln!("audio: {e}");
                AudioBridge { output: None, status: "playback unavailable — editing and WAV export still work".into(), ok: false }
            }
        }
    }

    /// Close the current stream (releases the device).
    pub fn close(&mut self) {
        self.output = None;
    }

    fn ctrl(&mut self) -> Option<&mut Controller> {
        self.output.as_mut().map(|o| &mut o.controller)
    }

    pub fn send(&mut self, cmd: Command) {
        if let Some(c) = self.ctrl() {
            c.send(cmd);
        }
    }

    pub fn collect_garbage(&mut self) {
        if let Some(c) = self.ctrl() {
            c.collect_garbage();
        }
    }

    /// The engine's capture gate (opened after the count-in), when a device is open.
    pub fn capture_gate(&self) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
        self.output.as_ref().map(|o| o.controller.shared.capture_gate.clone())
    }

    /// Output device sample rate.
    pub fn sample_rate(&self) -> Option<u32> {
        self.output.as_ref().map(|o| o.sample_rate)
    }

    /// The engine's telemetry and meters, when a device is open.
    pub fn shared(&self) -> Option<std::sync::Arc<beatloom_core::engine::Shared>> {
        self.output.as_ref().map(|o| o.controller.shared.clone())
    }

    /// Effect meter (e.g. compressor gain reduction, dB) of `slot` on `bus`.
    pub fn fx_meter(&self, bus: usize, slot: usize) -> f32 {
        self.output.as_ref().map_or(0.0, |o| o.controller.shared.fx_meter(bus, slot))
    }

    /// A recording count-in is running.
    pub fn counting_in(&self) -> bool {
        self.output.as_ref().is_some_and(|o| o.controller.shared.counting_in.load(std::sync::atomic::Ordering::Relaxed))
    }

    pub fn playhead(&self) -> Option<(f64, bool)> {
        self.output.as_ref().map(|o| {
            let s = &o.controller.shared;
            (s.playhead(), s.playing.load(std::sync::atomic::Ordering::Relaxed))
        })
    }
}

/// All app-wide signals (Copy handle).
#[derive(Clone, Copy)]
pub struct Studio {
    pub project: Signal<Project>,
    pub ui: Signal<UiState>,
    pub audio: Signal<AudioBridge>,
    pub library: Signal<SampleLibrary>,
    pub settings: Signal<Settings>,
    pub toast: Signal<Toast>,
    /// (playhead ticks, playing) — updated ~30 Hz.
    pub transport: Signal<(f64, bool)>,
    /// Undo / redo snapshots of the project.
    pub history: Signal<History<Project>>,
    /// Recording: input settings, armed recorder, meter.
    pub rec: Signal<crate::recording::RecState>,
    /// Waveform peaks per asset path (session cache, computed in the background).
    pub peaks: Signal<crate::peaks::PeakCache>,
    /// Browser → playlist / rack drag state machine.
    pub dnd: Signal<crate::dnd::DndState>,
    /// Playlist and piano-roll viewports (zoom / scroll state model).
    pub nav_pl: Signal<crate::viewport::NavState>,
    pub nav_pr: Signal<crate::viewport::NavState>,
    /// Piano-roll note selection (indices into the pattern's notes) and its paste position (ticks).
    pub note_sel: Signal<Vec<usize>>,
    pub note_cursor: Signal<u32>,
    /// The edit cursor (song timeline, seconds): splits, pastes and recordings happen here; Play
    /// starts here and Stop returns here. Session state, never saved.
    pub cursor: Signal<beatloom_core::cursor::EditCursor>,
}

/// Undo points kept in memory.
pub const UNDO_LEVELS: usize = 200;

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// History label for an edit made at `loc`: the view it came from plus the source line,
/// so rapid edits from one control coalesce but different controls stay separate.
fn edit_label(loc: &std::panic::Location) -> String {
    let stem = std::path::Path::new(loc.file()).file_stem().and_then(|s| s.to_str()).unwrap_or("edit");
    let area = match stem {
        "rack" => "Channel rack",
        "piano_roll" => "Piano roll",
        "playlist" => "Playlist",
        "channel_settings" => "Channel settings",
        "tabs" => "Pattern",
        "topbar" => "Transport",
        "browser" => "Browser",
        "ai" => "AI arrangement",
        other => other,
    };
    format!("{area} · line {}", loc.line())
}

pub fn studio() -> Studio {
    use_context::<Studio>()
}

impl Studio {
    pub fn notify(mut self, text: impl Into<String>, error: bool) {
        let serial = self.toast.peek().serial + 1;
        self.toast.set(Toast { text: text.into(), error, serial });
    }

    /// Mutate the project, record an undo point and mark it dirty.
    #[track_caller]
    pub fn edit(mut self, f: impl FnOnce(&mut Project)) {
        let label = edit_label(std::panic::Location::caller());
        let before = self.project.peek().clone();
        self.history.write().push(&label, before, now_ms());
        f(&mut self.project.write());
        if !self.ui.peek().dirty {
            self.ui.write().dirty = true;
        }
    }

    /// Like [`Self::edit`], but always a separate undo step (no coalescing with the previous
    /// edit): clipboard operations, deletes. `label` names it in the history list.
    pub fn edit_step(mut self, label: &str, f: impl FnOnce(&mut Project)) {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let before = self.project.peek().clone();
        self.history.write().push(&format!("{label} ({n})"), before, now_ms());
        f(&mut self.project.write());
        if !self.ui.peek().dirty {
            self.ui.write().dirty = true;
        }
    }

    /// One step of a continuous gesture (mixer fader / pan drag): the first change of the
    /// gesture records an undo point, the rest are silent, so a whole drag is ONE undo step.
    pub fn edit_gesture(mut self, g: &mut crate::mixer::Gesture, label: &str, f: impl FnOnce(&mut Project)) {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let label = if g.recorded { String::new() } else { format!("{label} ({})", SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) };
        {
            let mut h = self.history.write();
            let mut p = self.project.write();
            g.apply(&mut h, &mut p, &label, now_ms(), f);
        }
        if !self.ui.peek().dirty {
            self.ui.write().dirty = true;
        }
    }

    /// Change the project without an undo point (the rest of a slider drag whose first
    /// change already recorded one).
    pub fn edit_silent(mut self, f: impl FnOnce(&mut Project)) {
        f(&mut self.project.write());
        if !self.ui.peek().dirty {
            self.ui.write().dirty = true;
        }
    }

    /// If automation recording is armed and the song is playing, record `value` (0..1) for
    /// `target` at the playhead (FL "Recording automation").
    #[track_caller]
    pub fn record_move(self, target: beatloom_core::model::AutoTarget, value: f32) {
        let (rec, song) = { let u = self.ui.peek(); (u.rec_automation, u.song_mode) };
        let (tick, playing) = *self.transport.peek();
        if rec && song && playing {
            self.edit(|p| p.record_automation(target, tick.max(0.0) as u32, value));
        }
    }

    /// The edit cursor in ticks at the current tempo.
    pub fn cursor_tick(&self) -> f64 {
        let bpm = self.project.peek().bpm;
        self.cursor.peek().ticks(bpm)
    }

    /// Move the edit cursor (already snapped / clamped). While playing, playback seeks there too
    /// (FL Studio convention); stopped, the engine's playhead follows the cursor anyway.
    pub fn set_cursor(mut self, c: beatloom_core::cursor::EditCursor, seek: bool) {
        self.cursor.set(c);
        let tick = c.ticks(self.project.peek().bpm);
        let playing = self.transport.peek().1;
        if seek && playing {
            self.audio.write().send(Command::Seek(tick));
        }
    }

    /// Ctrl+Z.
    pub fn undo(mut self) {
        let cur = self.project.peek().clone();
        let prev = self.history.write().undo(cur);
        match prev {
            Some(p) => { self.project.set(p); self.ui.write().dirty = true; }
            None => self.notify("Nothing to undo", false),
        }
    }

    /// Ctrl+Shift+Z / Ctrl+Y.
    pub fn redo(mut self) {
        let cur = self.project.peek().clone();
        let next = self.history.write().redo(cur);
        match next {
            Some(p) => { self.project.set(p); self.ui.write().dirty = true; }
            None => self.notify("Nothing to redo", false),
        }
    }

    /// Jump back `steps` undo points (history list).
    pub fn undo_steps(mut self, steps: usize) {
        let cur = self.project.peek().clone();
        let prev = self.history.write().jump_back(steps, cur);
        if let Some(p) = prev {
            self.project.set(p);
            self.ui.write().dirty = true;
        }
    }

    pub fn play_mode(&self) -> PlayMode {
        let ui = self.ui.peek();
        if ui.song_mode {
            PlayMode::Song
        } else {
            PlayMode::Pattern(ui.pattern)
        }
    }

    /// Recompile and push the song to the audio thread.
    pub fn sync_engine(mut self) {
        let song = compile(&self.project.read(), self.play_mode(), &self.library.read());
        self.audio.write().send(Command::SetSong(Box::new(song)));
    }

    /// Switch the output device (`None` = system default) and restore the engine state.
    pub fn switch_output(mut self, device: Option<String>) {
        self.stop();
        self.audio.write().close();
        let bridge = AudioBridge::open(device.clone());
        let ok = bridge.ok;
        let status = bridge.status.clone();
        self.audio.set(bridge);
        {
            let mut st = self.settings.write();
            st.output_device = device;
            st.save();
        }
        self.sync_engine();
        let metronome = self.ui.peek().metronome;
        self.audio.write().send(Command::SetMetronome(metronome));
        self.transport.set((0.0, false));
        self.notify(if ok { format!("Audio output: {status}") } else { "Could not open the audio output".to_string() }, !ok);
    }

    pub fn toggle_play(mut self) {
        if self.rec.peek().is_recording() {
            crate::recording::stop_recording(self);
            return;
        }
        let playing = self.transport.peek().1;
        let mut a = self.audio.write();
        if playing {
            a.send(Command::Stop);
        } else {
            a.send(Command::Play);
        }
        drop(a);
        let mut t = self.transport.write();
        t.1 = !playing;
    }

    pub fn stop(mut self) {
        if self.rec.peek().is_recording() {
            crate::recording::stop_recording(self);
            return;
        }
        self.audio.write().send(Command::Stop);
        self.transport.write().1 = false;
    }

    /// Short preview of a channel note (step click, piano key).
    pub fn preview_note(mut self, channel: ChannelId, pitch: u8) {
        let idx = self.project.peek().channels.iter().position(|c| c.id == channel);
        if let Some(i) = idx {
            if !self.transport.peek().1 {
                self.audio.write().send(Command::NoteOn { channel: i as u16, pitch, velocity: 0.8, gate_secs: 0.25 });
            }
        }
    }

    pub fn selected_channel(&self) -> Option<ChannelId> {
        let ui = self.ui.read();
        let p = self.project.read();
        ui.channel.filter(|id| p.channel(*id).is_some()).or(p.channels.first().map(|c| c.id))
    }

    pub fn current_pattern(&self) -> PatternId {
        let ui = self.ui.read();
        let p = self.project.read();
        if p.pattern(ui.pattern).is_some() {
            ui.pattern
        } else {
            p.patterns.first().map(|p| p.id).unwrap_or(1)
        }
    }
}
