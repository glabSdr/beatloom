//! Project → `CompiledSong`: a flat, sorted event list plus per-channel runtime data
//! that the realtime engine can play without touching the project model.

use crate::envelope::Adsr;
use crate::instrument::{InstrumentSlot, Sampler};
use crate::library::SampleLibrary;
use crate::model::{ChannelKind, Pattern, PatternId, Project};
use crate::synth::SynthInstrument;
use crate::time::{clamp_bpm, swing_offset, ROOT_PITCH, TICKS_PER_16TH, TICKS_PER_BAR};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayMode {
    /// Loop one pattern.
    Pattern(PatternId),
    /// Play the playlist arrangement (looping the loop region or the whole song).
    Song,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// Absolute position in ticks (fractional because of swing).
    pub tick: f64,
    /// Index into `CompiledSong::channels`.
    pub channel: u16,
    pub pitch: u8,
    pub velocity: f32,
    /// Gate length in ticks; `<= 0` means one-shot (play until the sound ends).
    pub gate: f32,
    /// Per-event pan -1..=1 (multiplies the channel pan law).
    pub pan: f32,
    /// Fine pitch in semitones (step fine pitch: cents / 100).
    pub detune: f32,
    /// Release velocity 0..=1 (0.5 = channel release unchanged).
    pub release: f32,
    /// Slide note: bend sounding voices to `pitch` over `gate` ticks instead of triggering.
    pub slide: bool,
    /// Porta note: glide from the channel's previous pitch.
    pub porta: bool,
    /// Playlist track the event's clip sits on ([`NO_TRACK`] in pattern mode): its voice is
    /// mixed into that track's bus and through the track's effect chain.
    pub track: u16,
}

/// Events and voices that belong to no playlist track (pattern mode, previews).
pub const NO_TRACK: u16 = u16::MAX;

impl Event {
    /// A plain note event with neutral pan, pitch and release.
    pub fn note(tick: f64, channel: u16, pitch: u8, velocity: f32, gate: f32) -> Self {
        Event { tick, channel, pitch, velocity, gate, pan: 0.0, detune: 0.0, release: crate::model::NEUTRAL_RELEASE, slide: false, porta: false, track: NO_TRACK }
    }
}

#[derive(Clone, Debug)]
pub struct ChannelRt {
    pub instrument: InstrumentSlot,
    pub gain_l: f32,
    pub gain_r: f32,
    pub choke_group: u8,
    pub polyphony: u8,
    pub adsr: Adsr,
    pub transpose: f32,
    pub mono: bool,
    pub porta: bool,
    pub slide_secs: f32,
    pub filter: crate::model::FilterOpts,
    pub lfo: crate::model::LfoOpts,
    /// Current pitch bend in semitones (pitch lane), applied to every voice of the channel.
    pub bend: f32,
    /// Static volume / pan / audibility (automation recomputes the gains from these).
    pub volume: f32,
    pub pan: f32,
    pub audible: bool,
    /// Mono legato (poly-synth): a note while another is held glides / re-pitches that voice
    /// instead of starting a new one.
    pub legato: bool,
    /// Kick patch (poly-synth with a `Kick` slot): never glides — porta and per-note porta are
    /// ignored (a pitch sweep plus glide is mud).
    pub no_glide: bool,
    /// Kick patch with SELF-CHOKE on: a new note fades this channel's sounding voices out.
    pub self_choke: bool,
    /// Project channel id: the engine carries smoothing state across recompiles by id.
    pub id: crate::model::ChannelId,
    /// Smoothed left/right gains actually applied (heading for `gain_l` / `gain_r`). A fresh
    /// compile starts settled at the targets; the engine ramps them over [`crate::fx::RAMP_SECS`]
    /// when a song replaces another during playback. Automation sets them directly.
    pub smooth: [crate::fx::Ramp; 2],
}

/// A compiled automation target (channel index into `CompiledSong::channels`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaneTarget {
    Volume(u16),
    Pan(u16),
    Cutoff(u16),
    /// Channel pitch bend in semitones (event-editor pitch lane).
    Pitch(u16),
    Master,
}

/// Automation for one target: absolute (tick, parameter value) breakpoints, linear in between,
/// holding the last value afterwards; nothing applies before the first point.
#[derive(Clone, Debug)]
pub struct AutoLane {
    pub target: LaneTarget,
    pub points: Vec<(f64, f32)>,
}

impl AutoLane {
    pub fn value_at(&self, tick: f64) -> Option<f32> {
        let p = &self.points;
        let i = p.partition_point(|(t, _)| *t <= tick);
        if i == 0 {
            return None;
        }
        if i == p.len() {
            return Some(p[i - 1].1);
        }
        let ((t0, v0), (t1, v1)) = (p[i - 1], p[i]);
        Some(if t1 > t0 { v0 + (v1 - v0) * ((tick - t0) / (t1 - t0)) as f32 } else { v1 })
    }
}

#[derive(Clone, Debug)]
pub struct CompiledSong {
    pub events: Vec<Event>,
    pub bpm: f64,
    pub channels: Vec<ChannelRt>,
    pub master: f32,
    /// Where `Play` starts.
    pub start_tick: f64,
    pub loop_start: f64,
    pub loop_end: f64,
    pub looping: bool,
    /// Total length (end of arrangement / pattern) in ticks.
    pub length_ticks: f64,
    /// Automation lanes (song mode only).
    pub automation: Vec<AutoLane>,
    /// Audio items on audible tracks, sorted by start (song mode only).
    pub items: Vec<crate::items::ItemRt>,
    /// Effect chain per playlist track (index = track; song mode, audible tracks only).
    pub track_fx: Vec<Option<crate::fx::ChainRt>>,
    /// Master-bus chain (every mode).
    pub master_fx: Option<crate::fx::ChainRt>,
    /// Track fader gains (left, right) per playlist track, applied after the track's chain
    /// (song mode; index = track). Missing entries are unity.
    pub track_gain: Vec<(f32, f32)>,
}

impl CompiledSong {
    pub fn silent(bpm: f64) -> Self {
        CompiledSong {
            events: Vec::new(),
            bpm: clamp_bpm(bpm),
            channels: Vec::new(),
            master: 1.0,
            start_tick: 0.0,
            loop_start: 0.0,
            loop_end: TICKS_PER_BAR as f64,
            looping: true,
            length_ticks: TICKS_PER_BAR as f64,
            automation: Vec::new(),
            items: Vec::new(),
            track_fx: Vec::new(),
            master_fx: None,
            track_gain: Vec::new(),
        }
    }
}

/// Simple balance law: centre = unity on both sides.
pub fn pan_gains(volume: f32, pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    (volume * (1.0 - p).min(1.0), volume * (1.0 + p).min(1.0))
}

fn channel_runtime(project: &Project, lib: &SampleLibrary) -> Vec<ChannelRt> {
    let any_solo = project.channels.iter().any(|c| c.solo);
    project
        .channels
        .iter()
        .map(|c| {
            let instrument = match &c.kind {
                ChannelKind::Synth { preset, params } => InstrumentSlot::Synth(SynthInstrument { preset: *preset, params: *params }),
                ChannelKind::Layer { .. } => InstrumentSlot::Silent,
                // A missing / unreadable patch plays INIT (documented).
                ChannelKind::PolySynth { patch, .. } => InstrumentSlot::Poly(crate::polysynth::dsp::PolySynth::new(patch.effective())),
                // An unreadable string-model patch plays the default patch (documented).
                ChannelKind::StringModel { patch } => InstrumentSlot::String(crate::stringmodel::dsp::StringModel::new(patch.effective())),
                ChannelKind::Sampler { path } => match (c.missing, lib.get(path)) {
                    (false, Some(sample)) => {
                        // Tempo sync: fit the sample to N beats at the project tempo.
                        let speed = if c.sample.stretch_beats > 0.0 {
                            sample.duration_secs() / (c.sample.stretch_beats as f64 * 60.0 / clamp_bpm(project.bpm))
                        } else {
                            1.0
                        };
                        let peak = if c.sample.normalize { sample.peak() } else { 0.0 };
                        let gain = if peak > 1e-9 { 1.0 / peak } else { 1.0 };
                        InstrumentSlot::Sampler(Sampler { sample, declick: c.declick, opts: c.sample.clone(), root: c.root_note, speed, gain })
                    }
                    _ => InstrumentSlot::Silent,
                },
            };
            let audible = !c.mute && (!any_solo || c.solo);
            let (gain_l, gain_r) = if audible { pan_gains(c.volume, c.pan) } else { (0.0, 0.0) };
            // Notes are played relative to the channel's root key: the root plays at native pitch.
            let transpose = c.pitch + (ROOT_PITCH as f32 - c.root_note as f32);
            // Poly-synth voice settings come from its patch (the legacy channel fields otherwise).
            let poly = match &c.kind {
                ChannelKind::PolySynth { patch, .. } => Some(patch.effective().sanitized()),
                _ => None,
            };
            let string = match &c.kind {
                ChannelKind::StringModel { patch } => Some(patch.effective().sanitized()),
                _ => None,
            };
            let (polyphony, mono, porta, slide_secs, legato) = match (&poly, &string) {
                (Some(p), _) => (p.voices(), p.mono, c.porta || (p.mono && p.glide_ms > 0.0), if p.mono && p.glide_ms > 0.0 { p.glide_ms / 1000.0 } else { c.slide_time }, p.mono && p.legato),
                // String-model voices: polyphonic, fixed pitch per note (no glide, no legato).
                (None, Some(sp)) => (sp.voices(), false, false, c.slide_time, false),
                (None, None) => (c.polyphony.max(1), c.mono, c.porta, c.slide_time, false),
            };
            let no_glide = poly.as_ref().is_some_and(|p| p.has_kick()) || string.is_some();
            let porta = porta && !no_glide;
            let self_choke = poly.as_ref().is_some_and(|p| p.self_choke());
            ChannelRt {
                instrument,
                gain_l,
                gain_r,
                choke_group: c.choke_group,
                polyphony,
                adsr: c.adsr,
                transpose,
                mono,
                porta,
                slide_secs,
                legato,
                no_glide,
                self_choke,
                filter: c.filter,
                lfo: c.lfo,
                bend: 0.0,
                volume: c.volume,
                pan: c.pan,
                audible,
                id: c.id,
                smooth: [crate::fx::Ramp::at(gain_l), crate::fx::Ramp::at(gain_r)],
            }
        })
        .collect()
}

/// Events of one pattern relative to its start (unsorted).
fn pattern_events(project: &Project, pat: &Pattern, out: &mut Vec<Event>) {
    let step_ticks = pat.step_ticks();
    for (idx, ch) in project.channels.iter().enumerate() {
        let one_shot = is_one_shot(ch);
        let gate = if one_shot { 0.0 } else { step_ticks as f32 };
        if let Some(steps) = pat.steps.get(&ch.id) {
            for (i, s) in steps.iter().enumerate().take(pat.length_steps as usize) {
                if s.on && s.velocity > 0.0 {
                    let t = i as u32 * step_ticks;
                    // Shift: 100 % = 99 % of a 16th (FL Graph Editor). Rep: retrigger within the step.
                    let start = t as f64 + swing_offset(t, project.swing * ch.swing_mix) + s.shift as f64 * 0.99 * TICKS_PER_16TH as f64;
                    let rep = s.rep.max(1) as u32;
                    let sub = step_ticks as f64 / rep as f64;
                    for k in 0..rep {
                        out.push(Event {
                            tick: start + k as f64 * sub,
                            channel: idx as u16,
                            pitch: ROOT_PITCH,
                            velocity: s.velocity,
                            gate: if one_shot { 0.0 } else { (gate as f64 / rep as f64) as f32 },
                            pan: s.pan,
                            detune: s.fine_pitch / 100.0,
                            release: s.release,
                            slide: false,
                            porta: false,
                            track: NO_TRACK,
                        });
                    }
                }
            }
        }
    }
    let index_of = |id| project.channels.iter().position(|c| c.id == id);
    for (idx, ch) in project.channels.iter().enumerate().filter(|(_, c)| c.arp.enabled) {
        arp_events(project, pat, idx, ch, out);
    }
    for n in pat.notes.iter().filter(|n| !n.muted) {
        if let Some(idx) = index_of(n.channel).filter(|&i| !project.channels[i].arp.enabled) {
            if n.velocity > 0.0 {
                let mix = project.channels[idx].swing_mix;
                let e = Event::note(n.start as f64 + swing_offset(n.start, project.swing * mix), idx as u16, n.pitch, n.velocity, n.length.max(1) as f32);
                out.push(Event { pan: n.pan, release: n.release, slide: n.slide, porta: n.porta, ..e });
            }
        }
    }
}

/// Arpeggiator: at every arp step, the channel's held notes (expanded over the octave range,
/// ordered by direction) produce one note; the sequence restarts whenever the held chord changes.
fn arp_events(project: &Project, pat: &Pattern, idx: usize, ch: &crate::model::Channel, out: &mut Vec<Event>) {
    use crate::model::ArpDirection;
    let a = ch.arp;
    let notes: Vec<&crate::model::Note> = pat.notes.iter().filter(|n| n.channel == ch.id && !n.muted && !n.slide).collect();
    let (Some(t0), Some(t1)) = (notes.iter().map(|n| n.start).min(), notes.iter().map(|n| n.start + n.length).max()) else { return };
    let step = a.time.max(1);
    let (mut prev, mut k, mut rng) = (Vec::<u8>::new(), 0u32, 0x2545_F491u32 ^ ch.id);
    let mut t = t0;
    while t < t1 {
        let held_notes: Vec<&&crate::model::Note> = notes.iter().filter(|n| n.start <= t && t < n.start + n.length).collect();
        let mut held: Vec<u8> = held_notes.iter().map(|n| n.pitch).collect();
        held.sort_unstable();
        held.dedup();
        if held.is_empty() {
            prev.clear();
            t += step;
            continue;
        }
        if held != prev {
            k = 0;
            prev = held.clone();
        }
        let seq: Vec<u8> = (0..a.range as u32).flat_map(|o| held.iter().map(move |p| *p as u32 + 12 * o)).filter(|p| *p <= crate::time::PITCH_MAX as u32).map(|p| p as u8).collect();
        let order: Vec<u8> = match a.direction {
            ArpDirection::Up | ArpDirection::Random => seq.clone(),
            ArpDirection::Down => seq.iter().rev().copied().collect(),
            ArpDirection::UpDown if seq.len() > 2 => seq.iter().copied().chain(seq[1..seq.len() - 1].iter().rev().copied()).collect(),
            ArpDirection::UpDown => seq.clone(),
        };
        let i = (k / a.repeat.max(1) as u32) as usize % order.len();
        let pitch = if a.direction == ArpDirection::Random {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            order[(rng >> 16) as usize % order.len()]
        } else {
            order[i]
        };
        let vel = held_notes.iter().map(|n| n.velocity).fold(0.0f32, f32::max);
        let tick = t as f64 + swing_offset(t, project.swing * ch.swing_mix);
        out.push(Event::note(tick, idx as u16, pitch, vel, (step as f32 * a.gate).max(1.0)));
        k += 1;
        t += step;
    }
}

fn sort_events(ev: &mut [Event]) {
    ev.sort_by(|a, b| a.tick.total_cmp(&b.tick).then(a.channel.cmp(&b.channel)).then(a.pitch.cmp(&b.pitch)));
}

/// Compile for live playback.
pub fn compile(project: &Project, mode: PlayMode, lib: &SampleLibrary) -> CompiledSong {
    let channels = channel_runtime(project, lib);
    let mut song = CompiledSong { channels, master: project.master_volume, master_fx: project.master_fx.compile(), ..CompiledSong::silent(project.bpm) };
    match mode {
        PlayMode::Pattern(id) => {
            let Some(pat) = project.pattern(id).or(project.patterns.first()) else { return song };
            pattern_events(project, pat, &mut song.events);
            song.automation = ctrl_lanes(project, &[(pat, 0.0, 0.0, f64::INFINITY)]);
            // Exact length, so odd lengths (e.g. 12 steps) loop where they end.
            let len = pat.length_ticks() as f64;
            song.loop_end = len;
            song.length_ticks = len;
        }
        PlayMode::Song => {
            arrangement_events(project, &mut song.events);
            song.items = item_runtime(project, lib);
            // Track chains: only audible tracks are processed (a muted track's chain never runs).
            song.track_fx = (0..project.playlist.tracks.min(crate::engine::MAX_TRACKS as u32))
                .map(|t| project.playlist.fx.get(&t).filter(|_| project.playlist.track_audible(t)).and_then(|fx| fx.compile()))
                .collect();
            // Track faders: the same balance law as channels (frozen; see docs/decisions.md).
            song.track_gain = (0..project.playlist.tracks.min(crate::engine::MAX_TRACKS as u32))
                .map(|t| {
                    let m = project.playlist.track_mix(t);
                    pan_gains(m.volume, m.pan)
                })
                .collect();
            song.automation = automation_lanes(project);
            // Event-editor controller lanes of every audible clip, placed like its notes.
            let placements: Vec<(&Pattern, f64, f64, f64)> = project
                .playlist
                .clips
                .iter()
                .filter(|c| project.playlist.track_audible(c.track))
                .filter_map(|c| project.pattern(c.pattern).map(|p| (p, c.start_tick() as f64, c.slip as f64, c.len_ticks(p.bars()) as f64)))
                .collect();
            song.automation.extend(ctrl_lanes(project, &placements));
            let bars = project.song_bars().max(1);
            song.length_ticks = (bars * TICKS_PER_BAR) as f64;
            song.loop_end = song.length_ticks;
            if let Some(r) = project.playlist.loop_region {
                if r.end_bar > r.start_bar {
                    song.loop_start = (r.start_bar * TICKS_PER_BAR) as f64;
                    song.loop_end = (r.end_bar * TICKS_PER_BAR) as f64;
                    song.start_tick = song.loop_start;
                }
            }
        }
    }
    sort_events(&mut song.events);
    expand_layers(project, &mut song.events);
    sort_events(&mut song.events);
    song
}

/// Whether a channel's sound plays out by itself (step triggers are one-shot).
fn is_one_shot(c: &crate::model::Channel) -> bool {
    match &c.kind {
        ChannelKind::Sampler { .. } => !c.sample.loops(),
        ChannelKind::Synth { preset, .. } => preset.is_drum(),
        ChannelKind::Layer { .. } => false,
        // Gated by note / step length like any keyboard instrument.
        ChannelKind::PolySynth { .. } => false,
        // The string rings on its own, but the note length still owns the note-off.
        ChannelKind::StringModel { .. } => false,
    }
}

/// Replace events on layer channels with events on their children (FL Layer: All / Sequential / Random).
fn expand_layers(project: &Project, events: &mut Vec<Event>) {
    use crate::model::LayerMode;
    if !project.channels.iter().any(|c| c.layer_children().is_some()) {
        return;
    }
    let index_of = |id| project.channels.iter().position(|c| c.id == id);
    let mut turn: std::collections::HashMap<u16, usize> = std::collections::HashMap::new();
    let mut rng = 0x9E37_79B9u32;
    let mut out = Vec::with_capacity(events.len());
    for e in events.drain(..) {
        let Some(ChannelKind::Layer { children, mode }) = project.channels.get(e.channel as usize).map(|c| &c.kind) else {
            out.push(e);
            continue;
        };
        let kids: Vec<usize> = children.iter().filter_map(|&c| index_of(c)).collect();
        if kids.is_empty() {
            continue;
        }
        let chosen: Vec<usize> = match mode {
            LayerMode::All => kids.clone(),
            LayerMode::Sequential => {
                let t = turn.entry(e.channel).or_insert(0);
                let k = kids[*t % kids.len()];
                *t += 1;
                vec![k]
            }
            LayerMode::Random => {
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                vec![kids[(rng >> 16) as usize % kids.len()]]
            }
        };
        for k in chosen {
            let gate = if is_one_shot(&project.channels[k]) { 0.0 } else { e.gate };
            out.push(Event { channel: k as u16, gate, ..e });
        }
    }
    *events = out;
}

/// Pattern controller lanes → automation lanes. Each placement is (pattern, start tick, slip,
/// length): the pattern loops inside its clip, as its notes do (pattern mode: start 0, no end).
fn ctrl_lanes(project: &Project, placements: &[(&Pattern, f64, f64, f64)]) -> Vec<AutoLane> {
    use crate::model::CtrlParam;
    let mut lanes: Vec<AutoLane> = Vec::new();
    for &(pat, start, slip, len) in placements {
        if pat.ctrl.is_empty() {
            continue;
        }
        let plen = (pat.bars() * TICKS_PER_BAR) as f64;
        let (k0, k1) = if len.is_finite() { ((slip / plen).floor() as u64, ((slip + len) / plen).ceil() as u64) } else { (0, 1) };
        for c in &pat.ctrl {
            let Some(idx) = project.channels.iter().position(|ch| ch.id == c.channel) else { continue };
            let target = match c.param {
                CtrlParam::Pitch => LaneTarget::Pitch(idx as u16),
                CtrlParam::Cutoff => LaneTarget::Cutoff(idx as u16),
            };
            let lane = match lanes.iter().position(|l| l.target == target) {
                Some(i) => &mut lanes[i],
                None => {
                    lanes.push(AutoLane { target, points: Vec::new() });
                    lanes.last_mut().expect("just pushed")
                }
            };
            for k in k0..k1 {
                let at = k as f64 * plen + c.tick as f64;
                if at >= slip && at < slip + len {
                    lane.points.push((start + at - slip, c.param.map(c.value)));
                }
            }
        }
    }
    for l in &mut lanes {
        l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    lanes
}

/// Automation clips on audible tracks → one lane per target. Between clips of the same target
/// the previous clip's last value holds until the next clip starts.
fn automation_lanes(project: &Project) -> Vec<AutoLane> {
    use crate::model::AutoTarget;
    let index_of = |id| project.channels.iter().position(|c| c.id == id).map(|i| i as u16);
    let mut lanes: Vec<AutoLane> = Vec::new();
    let mut clips: Vec<&crate::model::AutomationClip> = project.playlist.automation.iter().filter(|a| project.playlist.track_audible(a.track)).collect();
    clips.sort_by_key(|a| a.start);
    for a in clips {
        let target = match a.target {
            AutoTarget::Volume(c) => index_of(c).map(LaneTarget::Volume),
            AutoTarget::Pan(c) => index_of(c).map(LaneTarget::Pan),
            AutoTarget::Cutoff(c) => index_of(c).map(LaneTarget::Cutoff),
            AutoTarget::MasterVolume => Some(LaneTarget::Master),
        };
        let (Some(target), Some(first)) = (target, a.points.first()) else { continue };
        let lane = match lanes.iter_mut().position(|l| l.target == target) {
            Some(i) => &mut lanes[i],
            None => {
                lanes.push(AutoLane { target, points: Vec::new() });
                lanes.last_mut().expect("just pushed")
            }
        };
        let start = a.start as f64;
        if let Some(&(_, held)) = lane.points.last() {
            lane.points.push((start, held)); // hold until this clip starts
        }
        lane.points.push((start, a.target.map(first.value)));
        lane.points.extend(a.points.iter().map(|p| (start + p.tick as f64, a.target.map(p.value))));
    }
    lanes
}

/// Audio items on audible tracks whose source is loaded, sorted by start time.
fn item_runtime(project: &Project, lib: &SampleLibrary) -> Vec<crate::items::ItemRt> {
    let mut v: Vec<crate::items::ItemRt> = project
        .playlist
        .items
        .iter()
        .filter(|i| project.playlist.track_audible(i.track))
        .filter_map(|i| {
            let a = project.asset(i.source_id).filter(|a| !a.missing)?;
            lib.get(&a.path).map(|src| crate::items::ItemRt::new(i, src))
        })
        .collect();
    v.sort_by_key(|i| i.start);
    v
}

fn arrangement_events(project: &Project, out: &mut Vec<Event>) {
    let mut scratch = Vec::new();
    for clip in project.playlist.clips.iter().filter(|c| project.playlist.track_audible(c.track)) {
        let Some(pat) = project.pattern(clip.pattern) else { continue };
        scratch.clear();
        pattern_events(project, pat, &mut scratch);
        // The pattern loops inside the clip; the clip shows `len` ticks of it from `slip` on.
        let plen = (pat.bars() * TICKS_PER_BAR) as f64;
        let (slip, len) = (clip.slip as f64, clip.len_ticks(pat.bars()) as f64);
        let start = clip.start_tick() as f64;
        let (k0, k1) = ((slip / plen).floor() as u64, ((slip + len) / plen).ceil() as u64);
        for k in k0..k1 {
            for e in &scratch {
                let c = k as f64 * plen + e.tick;
                if c >= slip && c < slip + len {
                    out.push(Event { tick: start + c - slip, track: clip.track.min(NO_TRACK as u32 - 1) as u16, ..*e });
                }
            }
        }
    }
}

/// Compile for offline export: never loops.
///
/// * playlist has clips → whole arrangement,
/// * else → `fallback_pattern` (or the first pattern) once,
/// * a pattern with nothing in it still yields one bar of silence.
pub fn compile_for_export(project: &Project, fallback_pattern: Option<PatternId>, lib: &SampleLibrary) -> CompiledSong {
    let mut song = if project.playlist.is_empty() {
        compile(project, PlayMode::Pattern(fallback_pattern.unwrap_or(0)), lib)
    } else {
        let mut s = compile(project, PlayMode::Song, lib);
        s.start_tick = 0.0;
        s.loop_start = 0.0;
        s.loop_end = s.length_ticks;
        s
    };
    song.looping = false;
    song
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Clip, Note, Step, SynthPreset};

    fn proj() -> Project {
        let mut p = Project::empty();
        let k = p.add_channel(|id| Channel::synth(id, "k", SynthPreset::Kick));
        let b = p.add_channel(|id| Channel::synth(id, "b", SynthPreset::Bass));
        let pat = &mut p.patterns[0];
        pat.set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
        pat.set_step(k, 1, Step { on: true, velocity: 1.0, ..Step::default() });
        pat.notes.push(Note { channel: b, pitch: 40, start: 0, length: 48, velocity: 0.5, ..Note::default() });
        p
    }

    #[test]
    fn pattern_mode_events_sorted_with_gates() {
        let p = proj();
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.events.len(), 3);
        assert_eq!(s.loop_end, 384.0);
        assert!(s.looping);
        assert_eq!(s.events[0].tick, 0.0);
        assert_eq!(s.events[0].gate, 0.0, "kick is one-shot");
        assert_eq!(s.events[1].gate, 48.0, "bass note gate = length");
        assert_eq!(s.events[2].tick, 24.0);
    }

    #[test]
    fn swing_delays_offbeat_steps() {
        let mut p = proj();
        p.swing = 1.0;
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.events[2].tick, 36.0);
    }

    #[test]
    fn song_mode_repeats_clips_and_loop_region() {
        let mut p = proj();
        p.playlist.clips.push(Clip { pattern: 1, track: 0, start_bar: 2, offset: 0, repeat: 3, ..Clip::default() });
        let s = compile(&p, PlayMode::Song, &SampleLibrary::default());
        assert_eq!(s.events.len(), 9);
        assert_eq!(s.length_ticks, 5.0 * 384.0);
        assert_eq!(s.events[0].tick, 768.0);
        p.playlist.loop_region = Some(crate::model::LoopRegion { start_bar: 3, end_bar: 4 });
        let s = compile(&p, PlayMode::Song, &SampleLibrary::default());
        assert_eq!((s.loop_start, s.loop_end, s.start_tick), (1152.0, 1536.0, 1152.0));
    }

    #[test]
    fn mute_solo_and_missing() {
        let mut p = proj();
        p.add_channel(|id| Channel::sampler(id, "s", "nowhere.wav"));
        p.channels[0].solo = true;
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert!(s.channels[0].gain_l > 0.0);
        assert_eq!(s.channels[1].gain_l, 0.0, "non-solo silenced");
        assert!(s.channels[2].instrument.is_silent());
    }

    /// gap-12: odd pattern lengths loop at their exact length in pattern mode.
    #[test]
    fn odd_pattern_length_loops_exactly() {
        let mut p = proj();
        p.patterns[0].set_length_steps(12);
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.loop_end, 12.0 * 24.0, "12 steps of 1/16");
        assert_eq!(s.length_ticks, 288.0);
        p.patterns[0].set_steps_per_bar(32);
        p.patterns[0].set_length_steps(7);
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.loop_end, 7.0 * 12.0, "7 steps of 1/32");
        // A note running past the steps still extends the loop to whole bars.
        p.patterns[0].notes.push(Note { channel: 2, pitch: 40, start: 300, length: 200, velocity: 0.5, ..Note::default() });
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.loop_end, 768.0);
    }

    /// gap-48: clips can start between bar lines (beat / step / free positions).
    #[test]
    fn clip_sub_bar_offset_positions_events() {
        let mut p = proj();
        p.playlist.clips.push(Clip { pattern: 1, track: 0, start_bar: 1, offset: 96, repeat: 2, ..Clip::default() });
        let s = compile(&p, PlayMode::Song, &SampleLibrary::default());
        assert_eq!(s.events[0].tick, 384.0 + 96.0, "bar 2, beat 2");
        assert_eq!(s.events[3].tick, 384.0 + 96.0 + 384.0, "second repeat one pattern-length later");
        // Ends at tick 480 + 2·384 = 1248 → song spans 4 whole bars.
        assert_eq!(p.song_bars(), 4);
        assert_eq!(s.length_ticks, 4.0 * 384.0);
    }

    /// gap-2: graph-editor step parameters reach the events.
    #[test]
    fn step_graph_params_compile_to_events() {
        let mut p = proj();
        let k = p.channels[0].id;
        p.patterns[0].notes.clear();
        p.patterns[0].steps.clear();
        p.patterns[0].set_step(k, 0, Step { on: true, velocity: 0.9, pan: -0.5, release: 0.8, fine_pitch: 50.0, shift: 0.0, rep: 1 });
        p.patterns[0].set_step(k, 4, Step { on: true, velocity: 1.0, shift: 1.0, ..Step::default() });
        p.patterns[0].set_step(k, 8, Step { on: true, velocity: 1.0, rep: 3, ..Step::default() });
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        let e0 = s.events[0];
        assert_eq!((e0.pan, e0.release, e0.detune), (-0.5, 0.8, 0.5), "pan, release, fine pitch (50 cents = 0.5 st)");
        // Shift 100 % = 99 % of a 16th (FL Channel Rack › Graph Editor › Shift).
        assert!((s.events[1].tick - (96.0 + 0.99 * 24.0)).abs() < 1e-9, "shifted tick {}", s.events[1].tick);
        // Rep 3 retriggers the step three times within its length.
        let reps: Vec<f64> = s.events.iter().skip(2).map(|e| e.tick).collect();
        assert_eq!(reps, vec![192.0, 200.0, 208.0]);
        // Defaults are neutral.
        assert_eq!((s.events[1].pan, s.events[1].release, s.events[1].detune), (0.0, 0.5, 0.0));
    }

    /// gap-30: piano-roll note pan and release velocity reach the events.
    #[test]
    fn note_properties_compile_to_events() {
        let mut p = proj();
        p.patterns[0].steps.clear();
        p.patterns[0].notes[0].pan = 0.7;
        p.patterns[0].notes[0].release = 0.9;
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!((s.events[0].pan, s.events[0].release, s.events[0].detune), (0.7, 0.9, 0.0));
    }

    /// gap-47: playlist track mute / solo (FL Playlist › Track Mute/Solo).
    #[test]
    fn playlist_track_mute_and_solo() {
        let mut p = proj();
        p.playlist.clips.push(Clip { pattern: 1, track: 0, start_bar: 0, offset: 0, repeat: 1, ..Clip::default() });
        p.playlist.clips.push(Clip { pattern: 1, track: 1, start_bar: 1, offset: 0, repeat: 1, ..Clip::default() });
        p.playlist.clips.push(Clip { pattern: 1, track: 2, start_bar: 2, offset: 0, repeat: 1, ..Clip::default() });
        let bars = |p: &Project| {
            let s = compile(p, PlayMode::Song, &SampleLibrary::default());
            let mut b: Vec<u32> = s.events.iter().map(|e| e.tick as u32 / 384).collect();
            b.dedup();
            b
        };
        assert_eq!(bars(&p), vec![0, 1, 2]);
        p.playlist.toggle_track_mute(1);
        assert_eq!(bars(&p), vec![0, 2], "muted track 2 is silent");
        p.playlist.toggle_track_solo(2);
        assert_eq!(bars(&p), vec![2], "solo plays only soloed tracks");
        p.playlist.toggle_track_solo(1);
        assert_eq!(bars(&p), vec![2], "solo of a muted track: mute still wins");
        assert!(p.playlist.track_muted(1) && p.playlist.track_soloed(2));
        // Survives save/load.
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(bars(&q), vec![2]);
    }

    /// gap-49: clip resize (custom length), slip-edit, slice and chop (FL Playlist › Universal Clip Editing).
    #[test]
    fn clip_length_slip_slice_and_chop() {
        // One-bar pattern with a kick on every beat.
        let mut p = Project::empty();
        let k = p.add_channel(|id| Channel::synth(id, "k", SynthPreset::Kick));
        for i in [0, 4, 8, 12] {
            p.patterns[0].set_step(k, i, Step { on: true, velocity: 1.0, ..Step::default() });
        }
        let ticks = |p: &Project| compile(p, PlayMode::Song, &SampleLibrary::default()).events.iter().map(|e| e.tick as u32).collect::<Vec<_>>();
        // Resized to 1.5 bars: the pattern loops inside the clip and is cut at the clip end.
        p.playlist.clips = vec![Clip { pattern: 1, length: Some(576), ..Clip::default() }];
        assert_eq!(ticks(&p), vec![0, 96, 192, 288, 384, 480]);
        assert_eq!(p.song_bars(), 2);
        // Slip-edit: content starts one beat in (left edge dragged right keeps the content in place).
        p.playlist.clips = vec![Clip { pattern: 1, start_bar: 1, length: Some(288), slip: 96, ..Clip::default() }];
        assert_eq!(ticks(&p), vec![384, 480, 576], "beats 2-4 of the pattern from bar 2");
        // Slice at tick 192: two clips that together play exactly what the original played.
        p.playlist.clips = vec![Clip { pattern: 1, repeat: 2, ..Clip::default() }];
        let before = ticks(&p);
        let right = p.playlist_slice_clip(0, 192).unwrap();
        assert_eq!(p.playlist.clips.len(), 2);
        assert_eq!((p.playlist.clips[0].length, p.playlist.clips[right].start_tick(), p.playlist.clips[right].slip), (Some(192), 192, 192));
        assert_eq!(ticks(&p), before);
        assert!(p.playlist_slice_clip(0, 0).is_none() && p.playlist_slice_clip(0, 5000).is_none(), "slice must be inside the clip");
        // Chop into beats: four clips per bar, same events.
        p.playlist.clips = vec![Clip { pattern: 1, ..Clip::default() }];
        assert_eq!(p.playlist_chop_clip(0, 96), 4);
        assert_eq!(p.playlist.clips.len(), 4);
        assert_eq!(ticks(&p), vec![0, 96, 192, 288]);
        // Old files: no length → bars × repeat.
        let q = Project::from_json(r#"{"bpm":120,"patterns":[{"id":1,"name":"P"}],"playlist":{"clips":[{"pattern":1,"track":0,"start_bar":0,"repeat":3}]}}"#).unwrap();
        assert_eq!((q.playlist.clips[0].length, q.song_bars()), (None, 3));
    }

    /// gap-4: per-channel swing mix scales the global swing (FL Misc › Time › Swing mix).
    #[test]
    fn per_channel_swing_mix() {
        let mut p = proj();
        p.swing = 1.0;
        let k = p.channels[0].id;
        let tick_of_step1 = |p: &Project| compile(p, PlayMode::Pattern(1), &SampleLibrary::default()).events.iter().filter(|e| e.channel == 0).map(|e| e.tick).nth(1).unwrap();
        assert_eq!(tick_of_step1(&p), 36.0, "default mix 100 %: full swing");
        p.channel_mut(k).unwrap().swing_mix = 0.5;
        assert_eq!(tick_of_step1(&p), 30.0, "50 % mix: half the swing");
        p.channel_mut(k).unwrap().swing_mix = 0.0;
        assert_eq!(tick_of_step1(&p), 24.0, "0 %: straight");
        let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"synth","preset":"kick"},"swing_mix":7}]}"#;
        assert_eq!(Project::from_json(j).unwrap().channels[0].swing_mix, 1.0, "clamped; old files default to 100 %");
    }

    /// gap-40: muted notes stay in the pattern but are not played (FL Piano roll › Mute tool).
    #[test]
    fn muted_notes_are_silent() {
        let mut p = proj();
        p.patterns[0].steps.clear();
        p.patterns[0].notes.push(Note { channel: 2, pitch: 45, start: 96, length: 24, ..Note::default() });
        p.patterns[0].notes[0].muted = true;
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert_eq!(s.events.iter().map(|e| e.pitch).collect::<Vec<_>>(), vec![45]);
        p.patterns[0].toggle_mute(&[0, 1]);
        assert!(!p.patterns[0].notes[0].muted && p.patterns[0].notes[1].muted);
        assert!(Project::from_json(&p.to_json()).unwrap().patterns[0].notes[1].muted, "saved");
    }

    /// gap-16: channel arpeggiator (FL Misc › Arpeggiator): direction, time, gate, range, repeat.
    #[test]
    fn arpeggiator_directions_range_gate_repeat() {
        use crate::model::{ArpDirection, ArpOpts};
        let mk = |arp: ArpOpts| {
            let mut p = Project::empty();
            let k = p.add_channel(|id| Channel::synth(id, "keys", SynthPreset::Keys));
            p.channel_mut(k).unwrap().arp = arp;
            // C–E–G held for a quarter bar (96 ticks).
            for pitch in [60u8, 64, 67] {
                p.patterns[0].notes.push(Note { channel: k, pitch, start: 0, length: 96, velocity: 0.9, ..Note::default() });
            }
            let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
            s.events.iter().map(|e| (e.tick as u32, e.pitch, e.gate as u32)).collect::<Vec<_>>()
        };
        let on = |f: fn(&mut ArpOpts)| { let mut a = ArpOpts { enabled: true, ..ArpOpts::default() }; f(&mut a); a };
        let pitches = |v: &[(u32, u8, u32)]| v.iter().map(|e| e.1).collect::<Vec<_>>();
        // Up, 1/32 steps (12 ticks): 8 steps across the chord.
        let up = mk(on(|a| { a.time = 12; }));
        assert_eq!(pitches(&up), vec![60, 64, 67, 60, 64, 67, 60, 64]);
        assert_eq!(up.iter().map(|e| e.0).collect::<Vec<_>>(), (0..8).map(|i| i * 12).collect::<Vec<_>>());
        assert_eq!(pitches(&mk(on(|a| { a.time = 12; a.direction = ArpDirection::Down; }))), vec![67, 64, 60, 67, 64, 60, 67, 64]);
        assert_eq!(pitches(&mk(on(|a| { a.time = 12; a.direction = ArpDirection::UpDown; }))), vec![60, 64, 67, 64, 60, 64, 67, 64]);
        // Range 2 octaves; gate 50 %; repeat 2.
        assert_eq!(pitches(&mk(on(|a| { a.time = 12; a.range = 2; }))), vec![60, 64, 67, 72, 76, 79, 60, 64]);
        assert!(mk(on(|a| { a.time = 24; a.gate = 0.5; })).iter().all(|e| e.2 == 12), "gate = half a step");
        assert_eq!(pitches(&mk(on(|a| { a.time = 12; a.repeat = 2; }))), vec![60, 60, 64, 64, 67, 67, 60, 60]);
        // Random is deterministic and only uses held pitches.
        let r1 = mk(on(|a| { a.time = 12; a.direction = ArpDirection::Random; }));
        assert_eq!(r1, mk(on(|a| { a.time = 12; a.direction = ArpDirection::Random; })));
        assert!(pitches(&r1).iter().all(|p| [60, 64, 67].contains(p)));
        // Off: the chord plays as written.
        assert_eq!(mk(ArpOpts::default()).len(), 3);
    }

    /// gap-15: layer channels pass their notes to child channels (FL Layer Settings).
    #[test]
    fn layer_channels_fan_out_to_children() {
        use crate::model::LayerMode;
        let mk = |mode: LayerMode| {
            let mut p = Project::empty();
            let kick = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
            let bass = p.add_channel(|id| Channel::synth(id, "bass", SynthPreset::Bass));
            let layer = p.add_channel(|id| Channel::layer(id, "layer", vec![kick, bass], mode));
            for i in [0, 4, 8, 12] {
                p.patterns[0].set_step(layer, i, Step { on: true, velocity: 1.0, ..Step::default() });
            }
            let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
            assert!(s.channels[2].instrument.is_silent(), "the layer itself makes no sound");
            (p, s.events.iter().map(|e| (e.tick as u32, e.channel, e.gate as u32)).collect::<Vec<_>>())
        };
        let (_, all) = mk(LayerMode::All);
        assert_eq!(all.len(), 8, "every step reaches both children");
        assert!(all.iter().all(|e| e.1 != 2));
        assert!(all.iter().filter(|e| e.1 == 0).all(|e| e.2 == 0), "kick child stays one-shot");
        assert!(all.iter().filter(|e| e.1 == 1).all(|e| e.2 == 24), "bass child is gated for a step");
        let (_, seq) = mk(LayerMode::Sequential);
        assert_eq!(seq.iter().map(|e| e.1).collect::<Vec<_>>(), vec![0, 1, 0, 1], "round robin");
        let (_, rnd) = mk(LayerMode::Random);
        assert_eq!(rnd.len(), 4);
        assert_eq!(rnd, mk(LayerMode::Random).1, "deterministic");
        // Deleting a child removes it from the layer; nested layers are ignored.
        let (mut p, _) = mk(LayerMode::All);
        p.remove_channel(1);
        assert_eq!(p.channel(3).unwrap().layer_children(), Some(&[2u32][..]));
        let inner = p.add_channel(|id| Channel::layer(id, "inner", vec![2], LayerMode::All));
        if let ChannelKind::Layer { children, .. } = &mut p.channel_mut(3).unwrap().kind { children.push(inner); }
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(q.channel(3).unwrap().layer_children(), Some(&[2u32][..]), "layers can't contain layers");
    }

    #[test]
    fn empty_project_compiles() {
        let p = Project::empty();
        let s = compile_for_export(&p, None, &SampleLibrary::default());
        assert!(s.events.is_empty());
        assert_eq!(s.length_ticks, 384.0);
        let mut p = Project::empty();
        p.patterns.clear();
        let s = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
        assert!(s.events.is_empty());
    }
}
