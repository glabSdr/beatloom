//! Realtime engine: transport clock, sequencer cursor, voice allocation, mixer.
//!
//! `Engine::render` is the audio callback body. It never allocates, locks or blocks:
//! * commands arrive on a bounded SPSC queue,
//! * replaced songs / samples leave on a second SPSC queue to be freed by the UI thread,
//! * telemetry (playhead, voice count) is published through atomics.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::compile::{CompiledSong, Event};
use crate::envelope::{Adsr, EnvState};
use crate::instrument::{Instrument, NoteCtx, Sampler, VoiceState};
use crate::sample::SampleData;
use crate::spsc::{self, Consumer, Producer, SampleConsumer};
use crate::synth::sin01;
use crate::time::{samples_per_tick, PPQ, TICKS_PER_BAR};

pub const MAX_VOICES: usize = 128;
/// Playlist tracks with their own bus and effect chain.
pub const MAX_TRACKS: usize = 64;
/// Track buses plus one for audio that belongs to no track (pattern mode, previews).
const BUSES: usize = MAX_TRACKS + 1;
/// Meter slots published per bus (track buses, then the master).
pub const METER_BUSES: usize = MAX_TRACKS + 1;
/// Channels with a mixer meter (rack positions beyond this are not metered).
pub const MAX_METER_CHANNELS: usize = 1024;
/// Mixer meter slots: channels, then tracks, then the master.
pub const METER_SLOTS: usize = MAX_METER_CHANNELS + MAX_TRACKS + 1;
const KILL_FADE: u16 = 64;

/// A mixer meter tap point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterSlot {
    /// Rack position (post channel gain / pan, summed over the channel's voices).
    Channel(usize),
    /// Playlist track (post chain, post track fader).
    Track(usize),
    /// Post master fader (before the output soft clipper).
    Master,
}

impl MeterSlot {
    pub fn index(self) -> usize {
        match self {
            MeterSlot::Channel(i) => i.min(MAX_METER_CHANNELS - 1),
            MeterSlot::Track(t) => MAX_METER_CHANNELS + t.min(MAX_TRACKS - 1),
            MeterSlot::Master => MAX_METER_CHANNELS + MAX_TRACKS,
        }
    }
}
const COMMAND_CAPACITY: usize = 256;

/// UI → audio messages.
pub enum Command {
    SetSong(Box<CompiledSong>),
    Play,
    Stop,
    /// Move the playhead (ticks).
    Seek(f64),
    SetMetronome(bool),
    /// Preview a channel note for `gate_secs` seconds (piano-roll keys, step clicks).
    NoteOn { channel: u16, pitch: u8, velocity: f32, gate_secs: f32 },
    /// Fretboard audition: a channel note on playlist `track` (its FX chain; `compile::NO_TRACK`
    /// = master only), starting `delay_secs` from now (sample-accurate strum stagger).
    PlayNote { channel: u16, pitch: u8, velocity: f32, gate_secs: f32, delay_secs: f32, track: u16 },
    /// Browser audition (None stops the preview).
    Audition(Option<Arc<SampleData>>),
    AllNotesOff,
    /// Start recording at the current playhead: count in `count_in_bars` bars of metronome (0 = none),
    /// then play the song and open [`Shared::capture_gate`]. Looping is suspended until `Stop`.
    Record { count_in_bars: u8 },
    /// Edit cursor in ticks (song mode): Play starts here and Stop returns here. `None` = the
    /// song's own start (pattern mode, or the loop start).
    SetCursor(Option<f64>),
    /// Input monitoring: interleaved input samples (`channels` = 1 or 2) mixed into the output.
    /// `None` switches monitoring off.
    SetMonitor(Option<(SampleConsumer, u8)>),
}

/// Audio → UI: objects to be dropped off the audio thread.
pub enum Garbage {
    Song(Box<CompiledSong>),
    Sample(Arc<SampleData>),
    Monitor(SampleConsumer),
}

/// Lock-free telemetry readable from any thread.
pub struct Shared {
    playhead_bits: AtomicU64,
    pub playing: AtomicBool,
    pub active_voices: AtomicUsize,
    /// Commands that could not be applied (queue overflow on the UI side).
    pub dropped_commands: AtomicUsize,
    /// Opened by the engine when recorded audio should be kept (after the count-in), closed on stop.
    /// The recorder's capture sink reads it.
    pub capture_gate: Arc<AtomicBool>,
    /// A recording count-in is running.
    pub counting_in: AtomicBool,
    /// Effect meters (f32 bits, e.g. compressor gain reduction in dB): index
    /// `bus * fx::MAX_SLOTS + slot`, bus `MAX_TRACKS` = master.
    pub fx_meters: Box<[std::sync::atomic::AtomicU32]>,
    /// Mixer meters: highest |sample| since the UI last took it (f32 bits; non-negative floats
    /// order like their bits, so the audio thread publishes with one `fetch_max` per strip and
    /// block and the UI's 30 Hz poll never misses a peak between polls). Index: [`MeterSlot`].
    pub meter_peaks: Box<[AtomicU32]>,
    /// Clip latches: set by the audio thread when a strip reaches |x| ≥ 1.0, cleared only by the UI.
    pub meter_clips: Box<[AtomicBool]>,
    /// Sounding-note snapshot of one watched channel (the fretboard's target): rack index
    /// (`u32::MAX` = none) and a 128-bit pitch mask published once per block.
    pub watch_channel: AtomicU32,
    watch_notes: [AtomicU64; 2],
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            playhead_bits: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            active_voices: AtomicUsize::new(0),
            dropped_commands: AtomicUsize::new(0),
            capture_gate: Arc::new(AtomicBool::new(false)),
            counting_in: AtomicBool::new(false),
            fx_meters: (0..METER_BUSES * crate::fx::MAX_SLOTS).map(|_| std::sync::atomic::AtomicU32::new(0)).collect(),
            meter_peaks: (0..METER_SLOTS).map(|_| AtomicU32::new(0)).collect(),
            meter_clips: (0..METER_SLOTS).map(|_| AtomicBool::new(false)).collect(),
            watch_channel: AtomicU32::new(u32::MAX),
            watch_notes: [AtomicU64::new(0), AtomicU64::new(0)],
        }
    }
}

impl Shared {
    /// Watch the sounding notes of the channel at rack index `channel` (`None` = stop).
    pub fn set_watch(&self, channel: Option<u16>) {
        self.watch_channel.store(channel.map_or(u32::MAX, u32::from), Ordering::Relaxed);
    }

    /// Pitches the watched channel was sounding at the end of the last block (bit p = MIDI p).
    pub fn sounding(&self) -> u128 {
        (self.watch_notes[0].load(Ordering::Relaxed) as u128) | ((self.watch_notes[1].load(Ordering::Relaxed) as u128) << 64)
    }

    /// Meter value of effect `slot` on `bus` (`MAX_TRACKS` = master).
    pub fn fx_meter(&self, bus: usize, slot: usize) -> f32 {
        self.fx_meters.get(bus * crate::fx::MAX_SLOTS + slot).map_or(0.0, |a| f32::from_bits(a.load(Ordering::Relaxed)))
    }

    /// Take the peak (linear) a strip reached since the last call (UI side; resets it).
    pub fn take_peak(&self, slot: MeterSlot) -> f32 {
        f32::from_bits(self.meter_peaks[slot.index()].swap(0, Ordering::Relaxed))
    }

    /// Whether a strip has clipped since its latch was last reset.
    pub fn clipped(&self, slot: MeterSlot) -> bool {
        self.meter_clips[slot.index()].load(Ordering::Relaxed)
    }

    pub fn reset_clip(&self, slot: MeterSlot) {
        self.meter_clips[slot.index()].store(false, Ordering::Relaxed);
    }

    /// "Reset all" clip indicators.
    pub fn reset_all_clips(&self) {
        for c in self.meter_clips.iter() {
            c.store(false, Ordering::Relaxed);
        }
    }

    pub fn playhead(&self) -> f64 {
        f64::from_bits(self.playhead_bits.load(Ordering::Relaxed))
    }
    fn set_playhead(&self, t: f64) {
        self.playhead_bits.store(t.to_bits(), Ordering::Relaxed);
    }
}

/// UI-side handle.
pub struct Controller {
    tx: Producer<Command>,
    garbage: Consumer<Garbage>,
    pub shared: Arc<Shared>,
}

impl Controller {
    /// Queue a command. Returns `false` if the queue is full (e.g. no audio device is draining it).
    pub fn send(&mut self, cmd: Command) -> bool {
        self.collect_garbage();
        match self.tx.push(cmd) {
            Ok(()) => true,
            Err(_) => {
                self.shared.dropped_commands.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    /// Free objects the audio thread handed back.
    pub fn collect_garbage(&mut self) -> usize {
        let mut n = 0;
        while let Some(g) = self.garbage.pop() {
            drop(g);
            n += 1;
        }
        n
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    active: bool,
    channel: u16,
    age: u64,
    /// Samples until release; negative = no gate (one-shot).
    gate: i64,
    /// Remaining fade-out samples when being killed (0 = not killing).
    kill: u16,
    /// Per-voice pan gains (event pan), multiplied with the channel gains.
    pan_l: f32,
    pan_r: f32,
    /// Remaining glide in semitones (porta / slides) and its per-sample step towards 0.
    glide: f32,
    glide_step: f32,
    /// Filter envelope and state-variable filter integrators (L ic1, ic2, R ic1, ic2).
    fenv: EnvState,
    svf: [f32; 4],
    /// Event pan (for the LFO auto-pan) and LFO phase 0..1.
    pan: f32,
    lfo_phase: f32,
    /// Note pitch, and the held slide bend (semitones) moving towards its target.
    pitch: u8,
    bend: f32,
    bend_target: f32,
    bend_step: f32,
    /// Bus index (playlist track, or `MAX_TRACKS` for none).
    bus: u16,
    state: VoiceState,
}

/// Strum notes waiting for their start (fixed capacity: a strum is at most a few strings).
const MAX_PENDING: usize = 32;

#[derive(Default, Clone, Copy)]
struct PendingNote {
    frames: u32,
    channel: u16,
    pitch: u8,
    velocity: f32,
    gate: i64,
    track: u16,
}

#[derive(Default)]
struct Preview {
    sampler: Option<Sampler>,
    state: VoiceState,
    active: bool,
}

#[derive(Default, Clone, Copy)]
struct Click {
    phase: f32,
    freq: f32,
    amp: f32,
}

pub struct Engine {
    sr: f32,
    song: Box<CompiledSong>,
    voices: Box<[Voice]>,
    playing: bool,
    tick: f64,
    cursor: usize,
    age: u64,
    seed: u32,
    /// Frames rendered since Play / record start (plucked-string excitation seeds).
    clock: u64,
    metronome: bool,
    last_beat: i64,
    click: Click,
    preview: Preview,
    rx: Option<Consumer<Command>>,
    garbage: Option<Producer<Garbage>>,
    shared: Arc<Shared>,
    /// Last pitch played per channel (porta), -1 = none. Allocated once.
    last_pitch: Box<[i16]>,
    /// Frames until automation is evaluated again.
    auto_countdown: u32,
    /// Set while firing a porta note: glide even if the channel's porta is off.
    porta_note: bool,
    /// Timeline position in whole frames (drives audio items with exact integer addressing).
    frame_pos: i64,
    /// Next item (by start) not yet activated, and the active item indices (fixed capacity).
    item_cursor: usize,
    active_items: Box<[u32]>,
    n_active: usize,
    /// Recording: count-in frames left (0 = none), total count-in frames, recording flag.
    countin_left: u64,
    countin_total: u64,
    recording: bool,
    /// Input monitoring ring and its channel count.
    monitor: Option<(SampleConsumer, u8)>,
    /// Per-track mix buses for the current frame (fixed size, no allocation).
    buses: [[f32; 2]; BUSES],
    /// Track of the event being fired (voices inherit it).
    event_track: u16,
    /// Delayed fretboard notes (strum stagger).
    pending: [PendingNote; MAX_PENDING],
    n_pending: usize,
    /// Edit cursor (ticks): where Play starts and Stop returns.
    edit_cursor: Option<f64>,
    /// Smoothed track-fader (left, right) and master gains; ramp length in frames.
    track_ramp: [[Ramp; 2]; MAX_TRACKS],
    master_ramp: Ramp,
    ramp_len: u32,
    /// Some channel's smoothed gain is still moving.
    chan_ramping: bool,
    /// Meters: this frame's per-channel sums, the channels touched this frame, and the block
    /// peaks per [`MeterSlot`] (all preallocated).
    chan_frame: Box<[[f32; 2]]>,
    touched: Box<[u16]>,
    n_touched: usize,
    block_peaks: Box<[f32]>,
}

use crate::fx::Ramp;

/// Most audio items that can sound at the same instant (further overlapping items are skipped).
pub const MAX_ACTIVE_ITEMS: usize = 512;

/// Automation is evaluated every this many frames.
const AUTOMATION_INTERVAL: u32 = 16;

/// Channels tracked for porta (indices beyond this never glide).
const MAX_TRACKED_CHANNELS: usize = 1024;

impl Engine {
    /// Engine plus its UI-side controller.
    pub fn new(sample_rate: u32) -> (Engine, Controller) {
        let (tx, rx) = spsc::channel(COMMAND_CAPACITY);
        let (gtx, grx) = spsc::channel(COMMAND_CAPACITY * 2);
        let shared = Arc::new(Shared::default());
        let mut e = Engine::offline(sample_rate, CompiledSong::silent(120.0));
        e.rx = Some(rx);
        e.garbage = Some(gtx);
        e.shared = shared.clone();
        (e, Controller { tx, garbage: grx, shared })
    }

    /// Queue-less engine for offline rendering and tests.
    pub fn offline(sample_rate: u32, song: CompiledSong) -> Engine {
        let mut e = Engine {
            sr: sample_rate.max(1) as f32,
            song: Box::new(song),
            voices: vec![Voice::default(); MAX_VOICES].into_boxed_slice(),
            playing: false,
            tick: 0.0,
            cursor: 0,
            age: 0,
            seed: 0x9E37_79B9,
            clock: 0,
            metronome: false,
            last_beat: -1,
            click: Click::default(),
            preview: Preview::default(),
            rx: None,
            garbage: None,
            shared: Arc::new(Shared::default()),
            last_pitch: vec![-1i16; MAX_TRACKED_CHANNELS].into_boxed_slice(),
            auto_countdown: 0,
            porta_note: false,
            frame_pos: 0,
            item_cursor: 0,
            active_items: vec![0u32; MAX_ACTIVE_ITEMS].into_boxed_slice(),
            n_active: 0,
            countin_left: 0,
            countin_total: 0,
            recording: false,
            monitor: None,
            buses: [[0.0; 2]; BUSES],
            event_track: crate::compile::NO_TRACK,
            pending: [PendingNote::default(); MAX_PENDING],
            n_pending: 0,
            edit_cursor: None,
            track_ramp: [[Ramp::at(1.0); 2]; MAX_TRACKS],
            master_ramp: Ramp::at(1.0),
            ramp_len: (crate::fx::RAMP_SECS * sample_rate.max(1) as f32).round() as u32,
            chan_ramping: false,
            chan_frame: vec![[0.0f32; 2]; MAX_METER_CHANNELS].into_boxed_slice(),
            touched: vec![0u16; MAX_VOICES].into_boxed_slice(),
            n_touched: 0,
            block_peaks: vec![0.0f32; METER_SLOTS].into_boxed_slice(),
        };
        e.prepare_all_fx();
        e.adopt_gains(None, false);
        e
    }

    /// Prepare every effect chain of the current song (offline start; no fades).
    fn prepare_all_fx(&mut self) {
        let (sr, bpm) = (self.sr as u32, self.song.bpm);
        for c in self.song.track_fx.iter_mut().flatten() {
            c.prepare(sr, bpm);
        }
        if let Some(c) = self.song.master_fx.as_mut() {
            c.prepare(sr, bpm);
        }
    }

    /// Carry running effect state from the current song into `new` (no allocation), prepare the
    /// instances that are new, and fade in chains that did not exist before.
    fn adopt_fx(&mut self, new: &mut CompiledSong) {
        let (sr, bpm) = (self.sr as u32, new.bpm);
        let adopt = |nc: &mut crate::fx::ChainRt, old: Option<&mut crate::fx::ChainRt>| match old {
            Some(oc) => {
                let fresh = nc.adopt(oc);
                nc.prepare_slots(fresh, sr, bpm);
            }
            None => {
                nc.prepare(sr, bpm);
                nc.fade_in();
            }
        };
        for (t, slot) in new.track_fx.iter_mut().enumerate() {
            if let Some(nc) = slot.as_mut() {
                adopt(nc, self.song.track_fx.get_mut(t).and_then(|c| c.as_mut()));
            }
        }
        if let Some(nc) = new.master_fx.as_mut() {
            adopt(nc, self.song.master_fx.as_mut());
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sr as u32
    }
    pub fn is_playing(&self) -> bool {
        self.playing
    }
    pub fn tick(&self) -> f64 {
        self.tick
    }
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count() + self.preview.active as usize
    }
    /// Pitches of the sounding (not fading-out) voices of `channel`, oldest first. For tests and
    /// diagnostics; allocates, never called from the audio callback.
    pub fn voice_pitches(&self, channel: u16) -> Vec<u8> {
        let mut v: Vec<(u64, u8)> = self.voices.iter().filter(|v| v.active && v.kill == 0 && v.channel == channel).map(|v| (v.age, v.pitch)).collect();
        v.sort();
        v.into_iter().map(|(_, p)| p).collect()
    }

    /// Telemetry and meters (the controller's `shared` for a live engine).
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
        pub fn song(&self) -> &CompiledSong {
        &self.song
    }

    fn dispose(&mut self, g: Garbage) {
        if let Some(q) = &mut self.garbage {
            if let Err(g) = q.push(g) {
                // Never free on the audio thread: leak instead (only if the UI stops collecting).
                std::mem::forget(g);
            }
        } else {
            // Offline engine: no realtime constraints.
            drop(g);
        }
    }

    // ---------- control (also callable directly in offline mode) ----------

    /// Point the channel, track and master gain smoothers at the current song's targets: a
    /// ramp over [`crate::fx::RAMP_SECS`] from where they are when `ramp` (a song replaced
    /// during playback), otherwise a jump. Channel smoothers follow their channel by id, so
    /// deleting or reordering channels never hands one channel's gain to another.
    fn adopt_gains(&mut self, old: Option<&CompiledSong>, ramp: bool) {
        let n = if ramp { self.ramp_len } else { 0 };
        let mut moving = false;
        if let Some(old) = old {
            for (i, c) in self.song.channels.iter_mut().enumerate() {
                let prev = match old.channels.get(i) {
                    Some(o) if o.id == c.id => Some(o),
                    _ => old.channels.iter().find(|o| o.id == c.id),
                };
                if let (Some(o), true) = (prev, ramp) {
                    for k in 0..2 {
                        c.smooth[k] = Ramp::at(o.smooth[k].cur);
                    }
                    c.smooth[0].set(c.gain_l, n);
                    c.smooth[1].set(c.gain_r, n);
                    moving |= !c.smooth[0].settled() || !c.smooth[1].settled();
                }
            }
        }
        self.chan_ramping = moving;
        for t in 0..MAX_TRACKS {
            let (l, r) = self.song.track_gain.get(t).copied().unwrap_or((1.0, 1.0));
            self.track_ramp[t][0].set(l, n);
            self.track_ramp[t][1].set(r, n);
        }
        self.master_ramp.set(self.song.master, n);
    }

    pub fn set_song(&mut self, mut song: Box<CompiledSong>) {
        self.adopt_fx(&mut song);
        let old = std::mem::replace(&mut self.song, song);
        let ramp = self.playing || self.countin_left > 0;
        self.adopt_gains(Some(&old), ramp);
        // Voices follow their channel by id: when channels were deleted or reordered, a sounding
        // voice keeps its own channel (and is dropped if that channel is gone), never inheriting
        // another channel's instrument.
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let ci = v.channel as usize;
            let id = old.channels.get(ci).map(|c| c.id);
            match id {
                Some(id) if self.song.channels.get(ci).is_some_and(|c| c.id == id) => {}
                Some(id) => match self.song.channels.iter().position(|c| c.id == id) {
                    Some(j) => v.channel = j as u16,
                    None => v.active = false,
                },
                None => v.active = false,
            }
        }
        self.dispose(Garbage::Song(old));
        if self.playing && self.song.looping && !self.recording && (self.tick >= self.song.loop_end || self.tick < 0.0) {
            self.tick = self.song.loop_start;
        }
        self.reseek_cursor();
        self.sync_frame_pos();
    }

    /// Frame clock from the tick position, and the active item list rebuilt for it.
    fn sync_frame_pos(&mut self) {
        self.frame_pos = (self.tick * samples_per_tick(self.song.bpm, self.sr as f64)).round() as i64;
        self.reseek_items();
    }

    /// Timeline time (flicks) of the current frame.
    #[inline]
    fn time_now(&self) -> u64 {
        (self.frame_pos.max(0) as u128 * crate::items::TIME_BASE as u128 / self.sr as u128) as u64
    }

    /// Rebuild the active item list for the current time (no allocation: fixed-capacity slice).
    fn reseek_items(&mut self) {
        let t = self.time_now();
        let items = &self.song.items;
        self.item_cursor = items.partition_point(|i| i.start <= t);
        self.n_active = 0;
        for (k, it) in items.iter().enumerate().take(self.item_cursor) {
            if it.end > t && self.n_active < MAX_ACTIVE_ITEMS {
                self.active_items[self.n_active] = k as u32;
                self.n_active += 1;
            }
        }
    }

    /// Mix every audio item sounding at the current frame into its track's bus.
    #[inline]
    fn mix_items(&mut self) {
        let t = self.time_now();
        let items = &self.song.items;
        while let Some(it) = items.get(self.item_cursor) {
            if it.start > t {
                break;
            }
            if it.end > t && self.n_active < MAX_ACTIVE_ITEMS {
                self.active_items[self.n_active] = self.item_cursor as u32;
                self.n_active += 1;
            }
            self.item_cursor += 1;
        }
        let mut i = 0;
        while i < self.n_active {
            let Some(it) = items.get(self.active_items[i] as usize) else {
                self.n_active -= 1;
                self.active_items[i] = self.active_items[self.n_active];
                continue;
            };
            if t >= it.end {
                self.n_active -= 1;
                self.active_items[i] = self.active_items[self.n_active];
                continue;
            }
            let [l, r] = it.sample_at(t);
            let b = &mut self.buses[(it.track as usize).min(MAX_TRACKS)];
            b[0] += l;
            b[1] += r;
            i += 1;
        }
    }

    /// Recording starts now (count-in finished or none): play from the playhead and open the gate.
    fn begin_recording(&mut self) {
        self.reseek_cursor_inclusive();
        self.sync_frame_pos();
        self.last_beat = -1;
        self.seed = 0x9E37_79B9;
        self.clock = 0;
        self.last_pitch.fill(-1);
        self.auto_countdown = 0;
        self.playing = true;
        self.shared.counting_in.store(false, Ordering::Relaxed);
        self.shared.capture_gate.store(true, Ordering::Release);
    }

    /// Start a recording at the current playhead with an optional count-in.
    pub fn record(&mut self, count_in_bars: u8) {
        self.release_all(true);
        self.recording = true;
        self.playing = false;
        let frames = (count_in_bars.min(8) as f64 * TICKS_PER_BAR as f64 * samples_per_tick(self.song.bpm, self.sr as f64)).round() as u64;
        self.countin_left = frames;
        self.countin_total = frames;
        if frames == 0 {
            self.begin_recording();
        } else {
            self.shared.counting_in.store(true, Ordering::Relaxed);
        }
    }

    /// Where Play starts and Stop returns: the edit cursor, else the song's start.
    fn start_position(&self) -> f64 {
        self.edit_cursor.filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(self.song.start_tick)
    }

    /// Set the edit cursor (ticks). While stopped, the playhead moves with it.
    pub fn set_cursor(&mut self, tick: Option<f64>) {
        self.edit_cursor = tick;
        if !self.playing && !self.recording {
            self.tick = self.start_position();
            self.reseek_cursor_inclusive();
            self.sync_frame_pos();
        }
    }

    pub fn play(&mut self) {
        self.tick = self.start_position();
        self.reseek_cursor_inclusive();
        self.sync_frame_pos();
        self.last_beat = -1;
        self.seed = 0x9E37_79B9;
        self.clock = 0;
        self.last_pitch.fill(-1);
        self.auto_countdown = 0;
        self.playing = true;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.shared.capture_gate.store(false, Ordering::Release);
        self.shared.counting_in.store(false, Ordering::Relaxed);
        self.recording = false;
        self.countin_left = 0;
        // Stop returns the playhead to the edit cursor (REAPER §12.15).
        self.tick = self.start_position();
        self.release_all(true);
        self.sync_frame_pos();
    }

    pub fn seek(&mut self, tick: f64) {
        self.tick = if tick.is_finite() { tick.max(0.0) } else { 0.0 };
        self.reseek_cursor_inclusive();
        self.sync_frame_pos();
    }

    pub fn set_metronome(&mut self, on: bool) {
        self.metronome = on;
    }

    /// Fade out every voice (`kill`) or just send release.
    pub fn release_all(&mut self, kill: bool) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if kill {
                if v.kill == 0 {
                    v.kill = KILL_FADE;
                }
            } else {
                v.state.env.release();
                v.fenv.release();
            }
        }
    }

    /// Cursor = first event strictly after the playhead.
    fn reseek_cursor(&mut self) {
        let t = self.tick;
        self.cursor = self.song.events.partition_point(|e| e.tick <= t);
    }
    /// Cursor = first event at/after the playhead (used when starting at a position).
    fn reseek_cursor_inclusive(&mut self) {
        let t = self.tick;
        self.cursor = self.song.events.partition_point(|e| e.tick < t);
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::SetSong(s) => self.set_song(s),
            Command::Play => self.play(),
            Command::Stop => self.stop(),
            Command::Seek(t) => self.seek(t),
            Command::SetMetronome(on) => self.set_metronome(on),
            Command::NoteOn { channel, pitch, velocity, gate_secs } => {
                let gate = (gate_secs.max(0.0) * self.sr) as i64;
                self.trigger(channel, pitch, velocity, if gate_secs > 0.0 { gate } else { -1 });
            }
            Command::PlayNote { channel, pitch, velocity, gate_secs, delay_secs, track } => {
                let gate = if gate_secs > 0.0 { (gate_secs * self.sr) as i64 } else { -1 };
                let frames = if delay_secs.is_finite() { (delay_secs.clamp(0.0, 1.0) * self.sr) as u32 } else { 0 };
                let n = PendingNote { frames, channel, pitch, velocity, gate, track };
                if frames == 0 || self.n_pending == MAX_PENDING {
                    self.play_pending(n);
                } else {
                    self.pending[self.n_pending] = n;
                    self.n_pending += 1;
                }
            }
            Command::Audition(s) => self.audition(s),
            Command::AllNotesOff => {
                self.release_all(true);
                self.preview.active = false;
                self.n_pending = 0;
            }
            Command::Record { count_in_bars } => self.record(count_in_bars),
            Command::SetCursor(t) => self.set_cursor(t),
            Command::SetMonitor(m) => {
                if let Some((old, _)) = std::mem::replace(&mut self.monitor, m) {
                    self.dispose(Garbage::Monitor(old));
                }
            }
        }
    }

    fn play_pending(&mut self, n: PendingNote) {
        self.event_track = n.track;
        self.trigger(n.channel, n.pitch, n.velocity, n.gate);
        self.event_track = crate::compile::NO_TRACK;
    }

    /// Start the delayed notes that are due (in arrival order).
    fn tick_pending(&mut self) {
        let mut i = 0;
        while i < self.n_pending {
            if self.pending[i].frames == 0 {
                let n = self.pending[i];
                self.pending.copy_within(i + 1..self.n_pending, i);
                self.n_pending -= 1;
                self.play_pending(n);
            } else {
                self.pending[i].frames -= 1;
                i += 1;
            }
        }
    }

    fn audition(&mut self, s: Option<Arc<SampleData>>) {
        let old = std::mem::replace(&mut self.preview.sampler, s.map(|sample| Sampler::new(sample, crate::model::DeclickMode::OutOnly)));
        if let Some(old) = old {
            self.dispose(Garbage::Sample(old.sample));
        }
        self.preview.active = false;
        if let Some(sampler) = &self.preview.sampler {
            let ctx = NoteCtx { pitch: 60, velocity: 0.9, sample_rate: self.sr, transpose: 0.0, adsr: Adsr::default(), seed: 1, excite_seed: 1 };
            sampler.start(&mut self.preview.state, &ctx);
            self.preview.active = true;
        }
    }

    /// Start a note on `channel`. `gate` in samples, negative = one-shot.
    pub fn trigger(&mut self, channel: u16, pitch: u8, velocity: f32, gate: i64) {
        self.trigger_with(channel, pitch, velocity, gate, 0.0, 0.0, crate::model::NEUTRAL_RELEASE);
    }

    /// [`Self::trigger`] with per-note pan (-1..=1), fine pitch (semitones) and release velocity
    /// (0..=1, 0.5 neutral; scales the envelope release by 4^(2·release − 1), i.e. ¼× … 4×).
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_with(&mut self, channel: u16, pitch: u8, velocity: f32, gate: i64, pan: f32, detune: f32, release: f32) {
        let Some(ch) = self.song.channels.get(channel as usize) else { return };
        if ch.instrument.is_silent() {
            return;
        }
        // Choke group: everything else in the group stops instantly.
        if ch.choke_group != 0 {
            let group = ch.choke_group;
            for v in self.voices.iter_mut().filter(|v| v.active) {
                if self.song.channels.get(v.channel as usize).map(|c| c.choke_group) == Some(group) {
                    v.active = false;
                }
            }
        }
        // Kick self-choke: the channel's sounding voices fade out (KILL_FADE samples, well inside
        // one block) as the new hit starts.
        if ch.self_choke {
            for v in self.voices.iter_mut().filter(|v| v.active && v.channel == channel && v.kill == 0) {
                v.kill = KILL_FADE;
            }
        }
        // Mono legato: a held voice of this channel takes the new pitch (gliding from where it
        // is) without retriggering its envelopes.
        if ch.legato {
            let held = self.voices.iter().position(|v| {
                v.active && v.kill == 0 && v.channel == channel && matches!(v.state.env.stage, crate::envelope::Stage::Attack | crate::envelope::Stage::Decay | crate::envelope::Stage::Sustain)
            });
            if let Some(i) = held {
                let (porta, slide, transpose) = ((ch.porta || self.porta_note) && !ch.no_glide, ch.slide_secs, ch.transpose);
                let sr = self.sr;
                let v = &mut self.voices[i];
                let from = v.pitch as f32 + v.glide;
                v.glide = if porta { from - pitch as f32 } else { 0.0 };
                v.glide_step = if v.glide != 0.0 { v.glide / (slide.max(0.0) * sr).max(1.0) } else { 0.0 };
                v.pitch = pitch;
                v.gate = gate;
                v.bend = 0.0;
                v.bend_target = 0.0;
                v.bend_step = 0.0;
                self.song.channels[channel as usize].instrument.legato(&mut v.state, pitch, transpose);
                if let Some(lp) = self.last_pitch.get_mut(channel as usize) {
                    *lp = pitch as i16;
                }
                return;
            }
        }
        // Per-channel polyphony limit: fade the oldest voices of this channel.
        let limit = ch.polyphony.max(1) as usize;
        loop {
            let mut count = 0;
            let mut oldest: Option<usize> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && v.kill == 0 && v.channel == channel {
                    count += 1;
                    if oldest.is_none_or(|o| self.voices[o].age > v.age) {
                        oldest = Some(i);
                    }
                }
            }
            if count < limit {
                break;
            }
            if let Some(o) = oldest {
                self.voices[o].kill = KILL_FADE;
            }
        }
        // Find a slot: free → oldest killing → oldest overall.
        let slot = self.voices.iter().position(|v| !v.active).unwrap_or_else(|| {
            let key = |v: &Voice| (v.kill == 0, v.age);
            (0..MAX_VOICES).min_by_key(|&i| key(&self.voices[i])).unwrap_or(0)
        });
        self.age += 1;
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut adsr = ch.adsr;
        if release != crate::model::NEUTRAL_RELEASE && release.is_finite() {
            adsr.release *= 4f32.powf(2.0 * release.clamp(0.0, 1.0) - 1.0);
        }
        let ctx = NoteCtx {
            pitch,
            velocity: velocity.clamp(0.0, 1.0),
            sample_rate: self.sr,
            transpose: ch.transpose + if detune.is_finite() { detune } else { 0.0 },
            adsr,
            seed: self.seed,
            excite_seed: crate::polysynth::string::excite_seed(self.clock, pitch, ch.id),
        };
        let (pan_l, pan_r) = crate::compile::pan_gains(1.0, if pan.is_finite() { pan } else { 0.0 });
        // Porta: start at the channel's previous pitch and glide over the slide time.
        let (mono, porta, slide) = (ch.mono, (ch.porta || self.porta_note) && !ch.no_glide, ch.slide_secs);
        let last = self.last_pitch.get(channel as usize).copied().unwrap_or(-1);
        let glide = if porta && last >= 0 { last as f32 - pitch as f32 } else { 0.0 };
        let glide_step = if glide != 0.0 { glide / (slide.max(0.0) * self.sr).max(1.0) } else { 0.0 };
        if let Some(lp) = self.last_pitch.get_mut(channel as usize) {
            *lp = pitch as i16;
        }
        if mono {
            for v in self.voices.iter_mut().filter(|v| v.active && v.channel == channel && v.kill == 0) {
                v.kill = KILL_FADE;
            }
        }
        let v = &mut self.voices[slot];
        let filter = ch.filter;
        let mut fenv = EnvState::default();
        if filter.enabled {
            fenv.start(&filter.env, self.sr);
        }
        let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        let bus = if (self.event_track as usize) < MAX_TRACKS { self.event_track } else { MAX_TRACKS as u16 };
        *v = Voice { active: true, channel, age: self.age, gate, kill: 0, pan_l, pan_r, glide, glide_step, fenv, svf: [0.0; 4], pan, lfo_phase: 0.0, pitch, bend: 0.0, bend_target: 0.0, bend_step: 0.0, bus, state: VoiceState::default() };
        self.song.channels[channel as usize].instrument.start(&mut v.state, &ctx);
    }

    /// Slide: bend every sounding voice of `channel` to `pitch` over `samples` (held afterwards).
    fn slide_to(&mut self, channel: u16, pitch: u8, samples: i64) {
        let n = samples.max(1) as f32;
        for v in self.voices.iter_mut().filter(|v| v.active && v.kill == 0 && v.channel == channel) {
            v.bend_target = pitch as f32 - v.pitch as f32;
            v.bend_step = (v.bend_target - v.bend) / n;
        }
    }

    fn fire(&mut self, e: Event) {
        let gate = if e.gate > 0.0 {
            (e.gate as f64 * samples_per_tick(self.song.bpm, self.sr as f64)).round().max(1.0) as i64
        } else {
            -1
        };
        if e.slide {
            return self.slide_to(e.channel, e.pitch, gate);
        }
        self.porta_note = e.porta;
        self.event_track = e.track;
        self.trigger_with(e.channel, e.pitch, e.velocity, gate, e.pan, e.detune, e.release);
        self.event_track = crate::compile::NO_TRACK;
        self.porta_note = false;
    }

    fn poll_commands(&mut self) {
        // Bounded per block so a flood cannot stall the callback.
        for _ in 0..COMMAND_CAPACITY {
            let Some(rx) = self.rx.as_mut() else { return };
            let Some(cmd) = rx.pop() else { return };
            self.handle(cmd);
        }
    }

    /// Render into an interleaved buffer with `channels` channels (any count ≥ 1).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        self.poll_commands();
        let ch = channels.max(1);
        let tpsample = 1.0 / samples_per_tick(self.song.bpm, self.sr as f64);
        for frame in out.chunks_exact_mut(ch) {
            let [l, r] = self.next_frame(tpsample);
            match ch {
                1 => frame[0] = 0.5 * (l + r),
                _ => {
                    frame[0] = l;
                    frame[1] = r;
                    for x in frame.iter_mut().skip(2) {
                        *x = 0.0;
                    }
                }
            }
        }
        self.publish_meters();
        self.publish_mixer_meters();
        self.publish_watch();
        self.shared.set_playhead(self.tick);
        self.shared.playing.store(self.playing, Ordering::Relaxed);
        self.shared.active_voices.store(self.active_voices(), Ordering::Relaxed);
    }

    /// Publish the watched channel's sounding pitches (fretboard highlight) once per block.
    fn publish_watch(&self) {
        let w = self.shared.watch_channel.load(Ordering::Relaxed);
        let mut mask = 0u128;
        if w != u32::MAX {
            for v in self.voices.iter().filter(|v| v.active && v.kill == 0 && v.channel as u32 == w) {
                mask |= 1u128 << (v.pitch & 127);
            }
        }
        self.shared.watch_notes[0].store(mask as u64, Ordering::Relaxed);
        self.shared.watch_notes[1].store((mask >> 64) as u64, Ordering::Relaxed);
    }

    /// Publish effect meters (gain reduction …) once per block.
    fn publish_meters(&self) {
        let slots = crate::fx::MAX_SLOTS;
        let chains = self.song.track_fx.iter().enumerate().take(MAX_TRACKS).map(|(t, c)| (t, c.as_ref())).chain(std::iter::once((MAX_TRACKS, self.song.master_fx.as_ref())));
        for (bus, chain) in chains {
            let Some(c) = chain else { continue };
            for i in 0..c.slots.len().min(slots) {
                if let Some(m) = c.meter(i) {
                    self.shared.fx_meters[bus * slots + i].store(m.to_bits(), Ordering::Relaxed);
                }
            }
        }
    }

    /// Publish this block's mixer peaks: one atomic `fetch_max` per strip that had signal, and a
    /// latched clip flag at |x| ≥ 1.0. Fixed indices, no locks, no allocation.
    fn publish_mixer_meters(&mut self) {
        let nch = self.song.channels.len().min(MAX_METER_CHANNELS);
        let slots = (0..nch).chain(MAX_METER_CHANNELS..METER_SLOTS);
        for i in slots {
            let p = self.block_peaks[i];
            if p > 0.0 {
                let p = if p.is_finite() { p } else { f32::MAX };
                self.shared.meter_peaks[i].fetch_max(p.to_bits(), Ordering::Relaxed);
                if p >= 1.0 {
                    self.shared.meter_clips[i].store(true, Ordering::Relaxed);
                }
                self.block_peaks[i] = 0.0;
            }
        }
    }

    /// Apply automation lanes at the current tick (no allocation).
    fn apply_automation(&mut self) {
        use crate::compile::{pan_gains, LaneTarget};
        let tick = self.tick;
        let song = &mut *self.song;
        for lane in &song.automation {
            let Some(v) = lane.value_at(tick) else { continue };
            match lane.target {
                LaneTarget::Master => {
                    song.master = v;
                    self.master_ramp = Ramp::at(v);
                }
                LaneTarget::Pitch(i) => {
                    if let Some(c) = song.channels.get_mut(i as usize) {
                        c.bend = v;
                    }
                }
                LaneTarget::Volume(i) | LaneTarget::Pan(i) | LaneTarget::Cutoff(i) => {
                    let Some(c) = song.channels.get_mut(i as usize) else { continue };
                    match lane.target {
                        LaneTarget::Volume(_) => c.volume = v,
                        LaneTarget::Pan(_) => c.pan = v,
                        _ => c.filter.cutoff = v,
                    }
                    let (l, r) = if c.audible { pan_gains(c.volume, c.pan) } else { (0.0, 0.0) };
                    c.gain_l = l;
                    c.gain_r = r;
                    c.smooth = [Ramp::at(l), Ramp::at(r)];
                }
            }
        }
    }

    #[inline]
    fn next_frame(&mut self, tpsample: f64) -> [f32; 2] {
        self.clock = self.clock.wrapping_add(1);
        if self.n_pending > 0 {
            self.tick_pending();
        }
        if self.countin_left > 0 {
            // Count-in: metronome only, the song waits at the playhead.
            let per_beat = (PPQ as f64 * samples_per_tick(self.song.bpm, self.sr as f64)).max(1.0);
            let done = self.countin_total - self.countin_left;
            let beat = (done as f64 / per_beat).floor() as i64;
            if beat != self.last_beat {
                self.last_beat = beat;
                self.click = Click { phase: 0.0, freq: if beat % 4 == 0 { 1760.0 } else { 1320.0 }, amp: 0.35 };
            }
            self.countin_left -= 1;
            if self.countin_left == 0 {
                self.begin_recording();
            }
            let mut acc = [0.0f32; 2];
            self.add_click_and_monitor(&mut acc);
            return acc;
        }
        if self.playing && !self.song.automation.is_empty() {
            if self.auto_countdown == 0 {
                self.apply_automation();
                self.auto_countdown = AUTOMATION_INTERVAL;
            }
            self.auto_countdown -= 1;
        }
        if self.playing {
            while let Some(&e) = self.song.events.get(self.cursor) {
                if e.tick > self.tick {
                    break;
                }
                self.cursor += 1;
                self.fire(e);
            }
            if self.metronome {
                let beat = (self.tick / PPQ as f64).floor() as i64;
                if beat != self.last_beat {
                    self.last_beat = beat;
                    let downbeat = (beat * PPQ as i64) % TICKS_PER_BAR as i64 == 0;
                    self.click = Click { phase: 0.0, freq: if downbeat { 1760.0 } else { 1320.0 }, amp: 0.35 };
                }
            }
        }
        self.buses = [[0.0; 2]; BUSES];
        if self.playing {
            if !self.song.items.is_empty() {
                self.mix_items();
            }
            self.tick += tpsample;
            self.frame_pos += 1;
            if self.song.looping && !self.recording && self.tick >= self.song.loop_end {
                let span = (self.song.loop_end - self.song.loop_start).max(1.0);
                self.tick = self.song.loop_start + (self.tick - self.song.loop_end) % span;
                let ls = self.song.loop_start;
                self.cursor = self.song.events.partition_point(|e| e.tick < ls);
                self.last_beat = -1;
                self.sync_frame_pos();
            }
        }

        if self.chan_ramping {
            let mut moving = false;
            for c in self.song.channels.iter_mut() {
                c.smooth[0].tick();
                c.smooth[1].tick();
                moving |= !c.smooth[0].settled() || !c.smooth[1].settled();
            }
            self.chan_ramping = moving;
        }
        let channels = &self.song.channels;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let Some(c) = channels.get(v.channel as usize) else {
                v.active = false;
                continue;
            };
            if v.gate >= 0 {
                if v.gate == 0 {
                    v.state.env.release();
                    v.fenv.release();
                }
                v.gate -= 1;
            }
            if v.glide != 0.0 {
                v.state.pitch_mod = v.glide;
                let next = v.glide - v.glide_step;
                v.glide = if next.signum() != v.glide.signum() { 0.0 } else { next };
            } else {
                v.state.pitch_mod = 0.0;
            }
            if v.bend_step != 0.0 {
                v.bend += v.bend_step;
                if (v.bend_step > 0.0 && v.bend >= v.bend_target) || (v.bend_step < 0.0 && v.bend <= v.bend_target) {
                    v.bend = v.bend_target;
                    v.bend_step = 0.0;
                }
            }
            v.state.pitch_mod += v.bend + c.bend;
            // LFO: one value per frame, phase restarted at each note.
            let lfo = if c.lfo.enabled {
                let l = lfo_value(c.lfo.shape, v.lfo_phase);
                v.lfo_phase += c.lfo.rate_hz / self.sr;
                if v.lfo_phase >= 1.0 {
                    v.lfo_phase -= 1.0;
                }
                v.state.pitch_mod += c.lfo.pitch * l;
                l
            } else {
                0.0
            };
            let mut f = [0.0f32; 2];
            if !c.instrument.next(&mut v.state, &mut f) {
                v.active = false;
                continue;
            }
            if c.filter.enabled {
                let level = v.fenv.next();
                let fc = (c.filter.cutoff_hz(level) * (c.lfo.cutoff * 4.0 * lfo).exp2()).clamp(20.0, 0.45 * self.sr);
                svf_lowpass(&mut v.svf, &mut f, fc / self.sr, c.filter.resonance);
            }
            let mut g = 1.0;
            if v.kill > 0 {
                g = v.kill as f32 / KILL_FADE as f32;
                v.kill -= 1;
                if v.kill == 0 {
                    v.active = false;
                }
            }
            let (mut pl, mut pr) = (v.pan_l, v.pan_r);
            if c.lfo.enabled {
                g *= 1.0 - c.lfo.volume * (0.5 - 0.5 * lfo);
                if c.lfo.pan != 0.0 {
                    (pl, pr) = crate::compile::pan_gains(1.0, (v.pan + c.lfo.pan * lfo).clamp(-1.0, 1.0));
                }
            }
            let (a, b2) = (f[0] * c.smooth[0].cur * pl * g, f[1] * c.smooth[1].cur * pr * g);
            let b = &mut self.buses[v.bus as usize];
            b[0] += a;
            b[1] += b2;
            // Channel meter tap: this voice's post-gain/pan contribution (read-only).
            let ci = v.channel as usize;
            if ci < MAX_METER_CHANNELS {
                let cf = &mut self.chan_frame[ci];
                cf[0] += a;
                cf[1] += b2;
                if self.n_touched < self.touched.len() {
                    self.touched[self.n_touched] = v.channel;
                    self.n_touched += 1;
                }
            }
        }
        for k in 0..self.n_touched {
            let ci = self.touched[k] as usize;
            let [l, r] = self.chan_frame[ci];
            let pk = &mut self.block_peaks[ci];
            *pk = pk.max(l.abs()).max(r.abs());
            self.chan_frame[ci] = [0.0; 2];
        }
        self.n_touched = 0;
        // Track chains (pre-fader), then the track fader (volume / pan), then sum the buses.
        let ntracks = self.song.track_gain.len().min(MAX_TRACKS);
        for (t, chain) in self.song.track_fx.iter_mut().enumerate().take(MAX_TRACKS) {
            if let Some(c) = chain {
                c.process(&mut self.buses[t]);
            }
        }
        for t in 0..ntracks {
            let [gl, gr] = &mut self.track_ramp[t];
            gl.tick();
            gr.tick();
            let b = &mut self.buses[t];
            if gl.cur != 1.0 || gr.cur != 1.0 {
                b[0] *= gl.cur;
                b[1] *= gr.cur;
            }
            let pk = &mut self.block_peaks[MAX_METER_CHANNELS + t];
            *pk = pk.max(b[0].abs()).max(b[1].abs());
        }
        let mut acc = [0.0f32; 2];
        for b in &self.buses {
            acc[0] += b[0];
            acc[1] += b[1];
        }
        if let Some(c) = self.song.master_fx.as_mut() {
            c.process(&mut acc);
        }
        self.master_ramp.tick();
        let m = self.master_ramp.cur;
        acc[0] *= m;
        acc[1] *= m;
        let pk = &mut self.block_peaks[MAX_METER_CHANNELS + MAX_TRACKS];
        *pk = pk.max(acc[0].abs()).max(acc[1].abs());
        acc[0] = soft_clip(acc[0]);
        acc[1] = soft_clip(acc[1]);

        if self.preview.active {
            if let Some(s) = &self.preview.sampler {
                let mut f = [0.0f32; 2];
                if s.next(&mut self.preview.state, &mut f) {
                    acc[0] += f[0];
                    acc[1] += f[1];
                } else {
                    self.preview.active = false;
                }
            }
        }
        self.add_click_and_monitor(&mut acc);
        acc
    }

    /// Metronome click and input monitoring (after the master: neither is ever exported).
    #[inline]
    fn add_click_and_monitor(&mut self, acc: &mut [f32; 2]) {
        if self.click.amp > 1e-4 {
            let s = sin01(self.click.phase) * self.click.amp;
            self.click.phase += self.click.freq / self.sr;
            if self.click.phase >= 1.0 {
                self.click.phase -= 1.0;
            }
            self.click.amp *= 0.9985;
            acc[0] += s;
            acc[1] += s;
        }
        if let Some((rx, ch)) = &mut self.monitor {
            let mut f = [0.0f32; 2];
            let n = (*ch).clamp(1, 2) as usize;
            if rx.available() >= n && rx.pop_into(&mut f[..n]) == n {
                if n == 1 {
                    f[1] = f[0];
                }
                acc[0] += f[0];
                acc[1] += f[1];
            }
        }
    }
}

/// LFO waveform value in -1..1 at phase 0..1 (all shapes start at 0 going up, except square).
#[inline]
fn lfo_value(shape: crate::model::LfoShape, phase: f32) -> f32 {
    use crate::model::LfoShape;
    match shape {
        LfoShape::Sine => sin01(phase),
        LfoShape::Triangle => 1.0 - 4.0 * (((phase + 0.25) % 1.0) - 0.5).abs(),
        LfoShape::Square => if phase < 0.5 { 1.0 } else { -1.0 },
    }
}

/// Topology-preserving state-variable low-pass (one stereo frame, in place).
/// `fc` is the cutoff as a fraction of the sample rate.
#[inline]
fn svf_lowpass(s: &mut [f32; 4], f: &mut [f32; 2], fc: f32, resonance: f32) {
    let g = (std::f32::consts::PI * fc).tan();
    let k = 2.0 - 1.95 * resonance.clamp(0.0, 1.0);
    let a1 = 1.0 / (1.0 + g * (g + k));
    let (a2, a3) = (g * a1, g * g * a1);
    for ch in 0..2 {
        let (ic1, ic2) = (s[2 * ch], s[2 * ch + 1]);
        let v3 = f[ch] - ic2;
        let v1 = a1 * ic1 + a2 * v3;
        let v2 = ic2 + a2 * ic1 + a3 * v3;
        s[2 * ch] = 2.0 * v1 - ic1;
        s[2 * ch + 1] = 2.0 * v2 - ic2;
        f[ch] = v2;
    }
}

/// Transparent below 0.8; smoothly saturates towards ±1 above it.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE || !a.is_finite() {
        return if a.is_finite() { x } else { 0.0 };
    }
    let over = (a - KNEE) / (1.0 - KNEE);
    // rational tanh-like curve: pure arithmetic, deterministic everywhere
    let y = KNEE + (1.0 - KNEE) * over / (1.0 + over);
    y.copysign(x)
}

#[cfg(test)]
mod tests {
    use super::soft_clip;

    #[test]
    fn soft_clip_is_bounded_and_transparent() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.8), -0.8);
        assert!(soft_clip(100.0) < 1.0);
        assert!(soft_clip(-100.0) > -1.0);
        assert_eq!(soft_clip(f32::NAN), 0.0);
        let mut prev = 0.0;
        for i in 0..1000 {
            let y = soft_clip(i as f32 * 0.01);
            assert!(y >= prev);
            prev = y;
        }
    }
}
