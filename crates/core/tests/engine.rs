//! M1 headless engine tests: voices, choke, polyphony, pitch, transport.

use std::sync::Arc;

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::{Command, Engine, MAX_VOICES};
use beatloom_core::model::*;
use beatloom_core::sample::SampleData;
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn sine_sample(freq: f32, secs: f32) -> Arc<SampleData> {
    let n = (SR as f32 * secs) as usize;
    Arc::new(SampleData::mono((0..n).map(|i| (std::f32::consts::TAU * freq * i as f32 / SR as f32).sin() * 0.5).collect(), SR))
}

fn lib_with(path: &str, s: Arc<SampleData>) -> SampleLibrary {
    let mut lib = SampleLibrary::default();
    lib.insert(path, s);
    lib
}

fn render(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    for c in out.chunks_mut(512) {
        e.render(c, 2);
    }
    out
}

fn left(v: &[f32]) -> Vec<f32> {
    v.iter().step_by(2).copied().collect()
}

fn zero_crossings(x: &[f32]) -> usize {
    x.windows(2).filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0)).count()
}

fn last_nonzero(x: &[f32]) -> usize {
    x.iter().rposition(|v| v.abs() > 1e-6).unwrap_or(0)
}

fn sampler_project(path: &str, pitch: f32) -> Project {
    let mut p = Project::empty();
    let id = p.add_channel(|id| {
        let mut c = Channel::sampler(id, "s", path);
        c.pitch = pitch;
        c.volume = 1.0;
        c.adsr = beatloom_core::envelope::Adsr { attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.0 };
        c
    });
    p.patterns[0].set_step(id, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.bpm = 60.0; // one bar = 4 s, longer than the sample
    p
}

#[test]
fn pitch_plus_12_is_octave_up_and_twice_as_fast() {
    let s = sine_sample(441.0, 1.0);
    let base_p = sampler_project("a.wav", 0.0);
    let up_p = sampler_project("a.wav", 12.0);
    let lib = lib_with("a.wav", s);
    let mut base = Engine::offline(SR, compile(&base_p, PlayMode::Pattern(1), &lib));
    let mut up = Engine::offline(SR, compile(&up_p, PlayMode::Pattern(1), &lib));
    base.play();
    up.play();
    let b = left(&render(&mut base, SR as usize * 2));
    let u = left(&render(&mut up, SR as usize * 2));
    let (lb, lu) = (last_nonzero(&b), last_nonzero(&u));
    assert!((lb as i64 - 44_100).abs() < 50, "base length {lb}");
    assert!((lu as i64 - 22_050).abs() < 50, "octave-up length {lu}");
    // Same number of cycles in half the time → double frequency.
    let zb = zero_crossings(&b[..lb]);
    let zu = zero_crossings(&u[..lu]);
    assert!((zb as i64 - zu as i64).abs() <= 4, "{zb} vs {zu}");
    let fb = zb as f32 / 2.0 / (lb as f32 / SR as f32);
    let fu = zu as f32 / 2.0 / (lu as f32 / SR as f32);
    assert!((fu / fb - 2.0).abs() < 0.02, "ratio {}", fu / fb);
}

#[test]
fn choke_group_stops_first_channel_instantly() {
    let mut p = Project::empty();
    let a = p.add_channel(|id| Channel::sampler(id, "open", "long.wav"));
    let b = p.add_channel(|id| Channel::sampler(id, "closed", "long.wav"));
    for c in &mut p.channels {
        c.choke_group = 1;
        c.adsr.release = 0.5;
    }
    p.channels[1].mute = true; // isolate channel A in the output
    p.patterns[0].set_step(a, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.patterns[0].set_step(b, 4, Step { on: true, velocity: 1.0, ..Step::default() });
    p.bpm = 120.0;
    let lib = lib_with("long.wav", sine_sample(200.0, 3.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let out = left(&render(&mut e, SR as usize));
    // step 4 at 120 BPM = 0.5 s = 22 050 samples
    let choke_at = 22_050;
    assert!(out[choke_at - 200..choke_at - 10].iter().any(|v| v.abs() > 0.1), "A sounding before choke");
    assert!(out[choke_at + 2..].iter().all(|v| v.abs() < 1e-6), "A silent right after choke");
}

#[test]
fn polyphony_limit_respected() {
    let mut p = Project::empty();
    let a = p.add_channel(|id| {
        let mut c = Channel::sampler(id, "s", "x.wav");
        c.polyphony = 3;
        c
    });
    for i in 0..16 {
        p.patterns[0].set_step(a, i, Step { on: true, velocity: 1.0, ..Step::default() });
    }
    let lib = lib_with("x.wav", sine_sample(100.0, 10.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    for _ in 0..200 {
        render(&mut e, 512);
        assert!(e.active_voices() <= 4, "3 + one fading: {}", e.active_voices());
    }
}

#[test]
fn two_notes_on_same_step_both_play() {
    let mut p = Project::empty();
    let k = p.add_channel(|id| Channel::synth(id, "keys", SynthPreset::Keys));
    p.patterns[0].notes.push(Note { channel: k, pitch: 60, start: 0, length: 96, velocity: 1.0, ..Note::default() });
    p.patterns[0].notes.push(Note { channel: k, pitch: 64, start: 0, length: 96, velocity: 1.0, ..Note::default() });
    p.patterns[0].notes.push(Note { channel: k, pitch: 60, start: 0, length: 96, velocity: 1.0, ..Note::default() }); // exact duplicate
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    render(&mut e, 64);
    assert_eq!(e.active_voices(), 3);
}

#[test]
fn voice_pool_overflow_steals_without_panic() {
    let mut p = Project::empty();
    let k = p.add_channel(|id| {
        let mut c = Channel::synth(id, "pad", SynthPreset::Pad);
        c.polyphony = MAX_POLYPHONY;
        c
    });
    let k2 = p.add_channel(|id| {
        let mut c = Channel::synth(id, "pad2", SynthPreset::Pad);
        c.polyphony = MAX_POLYPHONY;
        c
    });
    let k3 = p.add_channel(|id| {
        let mut c = Channel::synth(id, "pad3", SynthPreset::Pad);
        c.polyphony = MAX_POLYPHONY;
        c
    });
    for ch in [k, k2, k3] {
        for pitch in 30..90 {
            p.patterns[0].notes.push(Note { channel: ch, pitch, start: 0, length: 384, velocity: 0.1, ..Note::default() });
        }
    }
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    render(&mut e, 1024);
    assert!(e.active_voices() <= MAX_VOICES);
}

#[test]
fn rapid_play_stop_no_leak_no_deadlock() {
    let (mut engine, mut ctrl) = Engine::new(SR);
    let p = Project::starter();
    let song = compile(&p, PlayMode::Song, &SampleLibrary::default());
    assert!(ctrl.send(Command::SetSong(Box::new(song))));
    let audio = std::thread::spawn(move || {
        let mut buf = vec![0.0f32; 256 * 2];
        for _ in 0..4000 {
            engine.render(&mut buf, 2);
        }
        engine
    });
    for i in 0..2000 {
        ctrl.send(if i % 2 == 0 { Command::Play } else { Command::Stop });
        if i % 100 == 0 {
            let song = compile(&p, PlayMode::Song, &SampleLibrary::default());
            ctrl.send(Command::SetSong(Box::new(song)));
        }
    }
    let mut engine = audio.join().unwrap();
    let mut buf = vec![0.0f32; 256 * 2];
    // The flood above can fill the bounded queue once the audio thread has stopped
    // draining it; `send` then reports `false`. Keep rendering until the final Stop
    // is actually accepted, otherwise the last delivered command may be a Play.
    while !ctrl.send(Command::Stop) {
        engine.render(&mut buf, 2);
    }
    for _ in 0..1000 {
        engine.render(&mut buf, 2);
    }
    assert_eq!(engine.active_voices(), 0, "all voices released after stop");
    ctrl.collect_garbage();
}

#[test]
fn ten_thousand_notes() {
    let mut p = Project::empty();
    let ch = p.add_channel(|id| Channel::synth(id, "hat", SynthPreset::ClosedHat));
    let pat = &mut p.patterns[0];
    for i in 0..10_000u32 {
        pat.notes.push(Note { channel: ch, pitch: 60 + (i % 12) as u8, start: i * 12, length: 12, velocity: 0.5, ..Note::default() });
    }
    let t = std::time::Instant::now();
    let song = compile(&p, PlayMode::Pattern(1), &SampleLibrary::default());
    assert_eq!(song.events.len(), 10_000);
    let mut e = Engine::offline(SR, song);
    e.play();
    render(&mut e, SR as usize * 5);
    assert!(e.active_voices() <= ch as usize * 8 + 8);
    assert!(t.elapsed().as_secs() < 30);
}

#[test]
fn loop_wraps_in_pattern_mode() {
    let mut p = Project::empty();
    let k = p.add_channel(|id| Channel::synth(id, "k", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.bpm = 240.0; // bar = 1 s
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    let out = left(&render(&mut e, SR as usize * 3));
    for bar in 0..3 {
        let at = bar * SR as usize;
        assert!(out[at..at + 2000].iter().any(|v| v.abs() > 0.3), "kick at bar {bar}");
    }
}

#[test]
fn metronome_and_audition_and_preview_note() {
    let (mut e, mut c) = Engine::new(SR);
    c.send(Command::SetMetronome(true));
    c.send(Command::Play);
    let out = render(&mut e, 1000);
    assert!(out.iter().any(|v| v.abs() > 0.1), "click audible");
    c.send(Command::Stop);
    c.send(Command::SetMetronome(false));
    c.send(Command::Audition(Some(sine_sample(300.0, 0.5))));
    render(&mut e, 64);
    assert_eq!(e.active_voices(), 1);
    c.send(Command::Audition(None));
    render(&mut e, 64);
    assert_eq!(e.active_voices(), 0);
    assert_eq!(c.collect_garbage(), 1, "replaced sample returned to the UI thread");
    // NoteOn on a channel index that does not exist is ignored.
    c.send(Command::NoteOn { channel: 99, pitch: 60, velocity: 1.0, gate_secs: 0.1 });
    render(&mut e, 64);
}

fn right(v: &[f32]) -> Vec<f32> {
    v.iter().skip(1).step_by(2).copied().collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// gap-5: channel pan places the sound in the stereo field.
#[test]
fn channel_pan_hard_left_and_right() {
    for (pan, silent_side) in [(-1.0f32, "right"), (1.0, "left")] {
        let mut p = sampler_project("s.wav", 0.0);
        p.channels[0].pan = pan;
        p.channels[0].volume = 0.5; // stay below the soft-clip knee
        let lib = lib_with("s.wav", sine_sample(441.0, 0.5));
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        let out = render(&mut e, SR as usize / 4);
        let (l, r) = (peak(&left(&out)), peak(&right(&out)));
        let (loud, quiet) = if silent_side == "right" { (l, r) } else { (r, l) };
        assert!(loud > 0.1, "pan {pan}: audible side peak {loud}");
        assert!(quiet < 1e-6, "pan {pan}: {silent_side} side must be silent, got {quiet}");
    }
    // Centre: both sides equal.
    let mut p = sampler_project("s.wav", 0.0);
    p.channels[0].volume = 0.5;
    let lib = lib_with("s.wav", sine_sample(441.0, 0.5));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let out = render(&mut e, SR as usize / 4);
    assert_eq!(left(&out), right(&out));
}

/// gap-5: channel volume reaches 200 % (FL: Miscellaneous Channel Settings › Levels Adjustment).
#[test]
fn channel_volume_up_to_200_percent() {
    let json = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"synth","preset":"kick"},"volume":2.0}]}"#;
    let p = Project::from_json(json).unwrap();
    assert_eq!(p.channels[0].volume, 2.0, "200 % is kept");
    let p = Project::from_json(&json.replace("2.0", "9.0")).unwrap();
    assert_eq!(p.channels[0].volume, 2.0, "clamped to 200 %");
    // 200 % is twice as loud as 100 % below the master soft-clip knee.
    let render_at = |vol: f32| {
        let mut p = sampler_project("s.wav", 0.0);
        p.channels[0].volume = vol;
        p.master_volume = 0.5;
        let lib = lib_with("s.wav", Arc::new(SampleData::mono(vec![0.3; 4410], SR)));
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        peak(&left(&render(&mut e, 2000)))
    };
    let (a, b) = (render_at(1.0), render_at(2.0));
    assert!((b / a - 2.0).abs() < 1e-3, "{a} → {b}");
}

/// gap-11: per-channel root note. The root key plays the sample at its native speed.
#[test]
fn root_note_maps_sample_native_pitch() {
    let len_at = |root: u8, note: Option<u8>| {
        let mut p = sampler_project("s.wav", 0.0);
        p.channels[0].root_note = root;
        if let Some(pitch) = note {
            p.patterns[0].steps.clear();
            p.patterns[0].notes.push(Note { channel: p.channels[0].id, pitch, start: 0, length: 384, velocity: 1.0, ..Note::default() });
        }
        let lib = lib_with("s.wav", sine_sample(441.0, 1.0));
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        last_nonzero(&left(&render(&mut e, SR as usize * 3)))
    };
    let native = len_at(60, Some(60)) as i64;
    assert!((native - 44_100).abs() < 50, "root C4 + note C4 = native, got {native}");
    // Root C3 (48): C4 is an octave above the root → twice as fast.
    assert!((len_at(48, Some(60)) as i64 - 22_050).abs() < 50);
    // Root C5 (72): C4 is an octave below → half speed.
    assert!((len_at(72, Some(60)) as i64 - 88_200).abs() < 100);
    // Playing the root note itself is always native speed.
    assert!((len_at(48, Some(48)) as i64 - 44_100).abs() < 50);
    // Step triggers play C4, like FL's default step note, so they follow the root too.
    assert!((len_at(48, None) as i64 - 22_050).abs() < 50);
    // Old project files without the field default to C4, and the value is clamped.
    let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"sampler","path":"x.wav"}}]}"#;
    assert_eq!(Project::from_json(j).unwrap().channels[0].root_note, 60);
    let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"sampler","path":"x.wav"},"root_note":200}]}"#;
    assert_eq!(Project::from_json(j).unwrap().channels[0].root_note, beatloom_core::time::PITCH_MAX);
}

/// gap-2: per-step pan, fine pitch and release are audible in the engine.
#[test]
fn step_pan_fine_pitch_and_release_in_engine() {
    // Pan: a hard-left step on a centred channel is silent on the right.
    let mut p = sampler_project("s.wav", 0.0);
    let id = p.channels[0].id;
    p.channels[0].volume = 0.5;
    p.patterns[0].set_step(id, 0, Step { on: true, velocity: 1.0, pan: -1.0, ..Step::default() });
    let lib = lib_with("s.wav", sine_sample(441.0, 0.5));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let out = render(&mut e, SR as usize / 4);
    assert!(peak(&left(&out)) > 0.1 && peak(&right(&out)) < 1e-6, "step pan");

    // Fine pitch: +100 cents = +1 semitone → the sample is 2^(1/12) times shorter.
    let len_at = |cents: f32| {
        let mut p = sampler_project("s.wav", 0.0);
        let id = p.channels[0].id;
        p.patterns[0].set_step(id, 0, Step { on: true, velocity: 1.0, fine_pitch: cents, ..Step::default() });
        let lib = lib_with("s.wav", sine_sample(441.0, 1.0));
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        last_nonzero(&left(&render(&mut e, SR as usize * 2))) as f64
    };
    let r = len_at(0.0) / len_at(100.0);
    assert!((r - 2f64.powf(1.0 / 12.0)).abs() < 1e-3, "fine pitch ratio {r}");

    // Release velocity scales the envelope release: higher = longer ring-out.
    let ring = |release: f32| {
        let mut p = Project::empty();
        let k = p.add_channel(|id| Channel::synth(id, "keys", SynthPreset::Pad));
        p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, release, ..Step::default() });
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
        e.play();
        last_nonzero(&left(&render(&mut e, SR as usize * 4)))
    };
    let (short, mid, long) = (ring(0.0), ring(0.5), ring(1.0));
    assert!(short < mid && mid < long, "release 0/0.5/1 → {short}/{mid}/{long}");
}

/// gap-30: note pan and release velocity are audible in the engine.
#[test]
fn note_pan_and_release_in_engine() {
    let render_note = |pan: f32, release: f32| {
        let mut p = Project::empty();
        let k = p.add_channel(|id| {
            let mut c = Channel::synth(id, "pad", SynthPreset::Pad);
            c.volume = 0.5;
            c
        });
        p.patterns[0].notes.push(Note { channel: k, pitch: 60, start: 0, length: 48, velocity: 1.0, pan, release, ..Note::default() });
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
        e.play();
        render(&mut e, SR as usize * 4)
    };
    let hard_right = render_note(1.0, 0.5);
    assert!(peak(&left(&hard_right)) < 1e-6 && peak(&right(&hard_right)) > 0.05, "note pan");
    let (short, long) = (render_note(0.0, 0.0), render_note(0.0, 1.0));
    assert!(last_nonzero(&left(&short)) < last_nonzero(&left(&long)), "note release velocity lengthens the release");
}

/// gap-26: a sampler channel's declick mode reaches the engine (default: Out only).
#[test]
fn sampler_channel_declick_end_to_end() {
    let tail = |mode: Option<DeclickMode>| {
        let mut p = sampler_project("s.wav", 0.0);
        if let Some(m) = mode {
            p.channels[0].declick = m;
        }
        let lib = lib_with("s.wav", Arc::new(SampleData::mono(vec![0.5; 4410], SR)));
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        let l = left(&render(&mut e, 6000));
        (l[0], l[4409])
    };
    let (first, last) = tail(None);
    assert!(first > 0.3 && last.abs() < 0.01, "default Out only: attack kept, end faded ({first}, {last})");
    let (_, last) = tail(Some(DeclickMode::None));
    assert!(last > 0.3, "None: hard end ({last})");
    let (first, _) = tail(Some(DeclickMode::Generic));
    assert!(first.abs() < 0.01, "Generic: faded attack ({first})");
    let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"sampler","path":"x.wav"}}]}"#;
    assert_eq!(Project::from_json(j).unwrap().channels[0].declick, DeclickMode::OutOnly, "old files → Out only");
}

/// Ramp 0 → 1 over one second (left = right), for direction / offset tests.
fn ramp_sample() -> Arc<SampleData> {
    Arc::new(SampleData::mono((0..SR).map(|i| i as f32 / SR as f32).collect(), SR))
}

fn render_sampler(p: &Project, sample: Arc<SampleData>, frames: usize) -> Vec<f32> {
    let lib = lib_with("s.wav", sample);
    let mut e = Engine::offline(SR, compile(p, PlayMode::Pattern(1), &lib));
    e.play();
    left(&render(&mut e, frames))
}

fn plain_sampler() -> Project {
    let mut p = sampler_project("s.wav", 0.0);
    p.channels[0].declick = DeclickMode::None;
    p.master_volume = 1.0;
    p
}

/// gap-21: reverse plays the sample backwards (FL Sampler › Precomputed Processes › Reverse).
#[test]
fn sampler_reverse_plays_backwards() {
    let mut p = plain_sampler();
    p.channels[0].sample.reverse = true;
    let out = render_sampler(&p, ramp_sample(), SR as usize * 2);
    let end = last_nonzero(&out);
    assert!((end as i64 - SR as i64).abs() <= 2, "same length as forward: {end}");
    assert!(out[0] > 0.69, "starts at the loud end: {}", out[0]); // 1.0 × volume 1 × master… ≈ soft-clipped peak
    assert!(out[SR as usize / 2] < out[100], "falling ramp");
    assert!(out.windows(2).take(SR as usize - 2).all(|w| w[1] <= w[0] + 1e-6), "monotonic decreasing");
    // Forward stays forward.
    p.channels[0].sample.reverse = false;
    let fwd = render_sampler(&p, ramp_sample(), SR as usize * 2);
    assert!(fwd[0] < 0.01 && fwd[SR as usize - 10] > 0.69);
}

/// gap-23: start offset skips into the sample (FL Sampler › Playback › Start Offset).
#[test]
fn sampler_start_offset() {
    let mut p = plain_sampler();
    p.master_volume = 0.5; // ramp × 0.5 stays below the soft-clip knee → exact values
    p.channels[0].sample.start = 0.5;
    let out = render_sampler(&p, ramp_sample(), SR as usize * 2);
    assert!((out[0] - 0.25).abs() < 1e-3, "starts half-way: {}", out[0]);
    assert!((last_nonzero(&out) as i64 - SR as i64 / 2).abs() <= 2, "half the length");
    // Offset applies along the playback direction: reversed + 50 % starts mid-way, going down.
    p.channels[0].sample.reverse = true;
    let out = render_sampler(&p, ramp_sample(), SR as usize * 2);
    assert!((out[0] - 0.25).abs() < 1e-3 && out[1000] < out[0], "reverse from the middle");
    assert!((last_nonzero(&out) as i64 - SR as i64 / 2).abs() <= 2);
    // Out-of-range values are clamped on load.
    let j = r#"{"bpm":120,"channels":[{"id":1,"name":"a","kind":{"type":"sampler","path":"x"},"sample":{"start":3}}]}"#;
    assert!(Project::from_json(j).unwrap().channels[0].sample.start < 1.0);
}

/// gap-22: loop points let a short sample sustain a long note (FL Sampler › Playback).
#[test]
fn sampler_loop_forward_and_ping_pong() {
    let short = || sine_sample(441.0, 0.1); // 0.1 s
    let with_note = |mode: LoopMode| {
        let mut p = plain_sampler();
        p.patterns[0].steps.clear();
        let id = p.channels[0].id;
        // 1 beat at 60 BPM = 1 s.
        p.patterns[0].notes.push(Note { channel: id, pitch: 60, start: 0, length: 96, ..Note::default() });
        p.channels[0].sample.loop_mode = mode;
        p.channels[0].sample.loop_start = 0.25;
        p.channels[0].sample.loop_end = 0.75;
        p
    };
    let off = render_sampler(&with_note(LoopMode::Off), short(), SR as usize * 2);
    assert!((last_nonzero(&off) as i64 - 4410).abs() < 10, "no loop: ends with the sample");
    let fwd = render_sampler(&with_note(LoopMode::Forward), short(), SR as usize * 2);
    let end = last_nonzero(&fwd);
    // Sustains for the whole 1 s note (this test channel has release 0), i.e. 10× the sample.
    assert!(end + 2 >= SR as usize && end < SR as usize + 2000, "forward loop sustains the note: {end}");
    assert!(peak(&fwd[SR as usize / 2..SR as usize / 2 + 2000]) > 0.3, "still sounding mid-note");
    // Ping-pong on a ramp: after reaching the loop end, the read position travels back.
    let mut p = with_note(LoopMode::PingPong);
    p.master_volume = 0.5;
    let pp = render_sampler(&p, ramp_sample(), SR as usize * 2);
    let i_end = (0.75 * SR as f32) as usize;
    assert!(pp[i_end + 1000] < pp[i_end - 10], "direction reversed at loop end");
    assert!(pp[i_end + 1000] > 0.25 * 0.5, "…but stays inside the loop");
    assert!(pp.iter().take(SR as usize).all(|v| *v <= 0.75 * 0.5 + 1e-3), "never passes the loop end while held");
    // A looping sampler step is gated for one step (otherwise it would ring forever).
    let mut p = plain_sampler();
    p.channels[0].sample.loop_mode = LoopMode::Forward;
    let out = render_sampler(&p, short(), SR as usize * 4);
    let step = SR as usize / 4; // one 16th at 60 BPM = 0.25 s
    let end = last_nonzero(&out);
    assert!(end + 2 >= step && end < step + 2000, "step gate ends the loop: {end}");
}

/// Four 0.25 s segments: a short burst at each segment start, then silence.
fn four_hits() -> Arc<SampleData> {
    let seg = SR as usize / 4;
    Arc::new(SampleData::mono(
        (0..SR as usize).map(|i| if i % seg < 2000 { (std::f32::consts::TAU * 441.0 * i as f32 / SR as f32).sin() * 0.8 } else { 0.0 }).collect(),
        SR,
    ))
}

/// gap-25: transient detection and equal division find the slice points.
#[test]
fn slice_detection_and_equal_division() {
    let s = four_hits();
    let found = s.detect_slices(0.5);
    assert_eq!(found.len(), 4, "{found:?}");
    for (f, want) in found.iter().zip([0.0, 0.25, 0.5, 0.75]) {
        assert!((f - want).abs() < 0.01, "{found:?}");
    }
    assert_eq!(SampleData::equal_slices(4), vec![0.0, 0.25, 0.5, 0.75]);
    // Silence has nothing to slice beyond the start.
    assert_eq!(SampleData::mono(vec![0.0; 44_100], SR).detect_slices(0.5), vec![0.0]);
}

/// gap-25: slice map — note root + n plays slice n only, at native speed.
#[test]
fn slice_map_plays_one_slice_per_key() {
    let seg = SR as usize / 4;
    // Four flat segments 0.1 / 0.2 / 0.3 / 0.4.
    let steps = Arc::new(SampleData::mono((0..SR as usize).map(|i| 0.1 * (1 + i / seg) as f32).collect(), SR));
    let play = |pitch: u8| {
        let mut p = plain_sampler();
        p.master_volume = 1.0;
        p.channels[0].volume = 1.0;
        p.channels[0].root_note = 48;
        p.channels[0].sample.slices = SampleData::equal_slices(4);
        p.channels[0].sample.slice_map = true;
        p.patterns[0].steps.clear();
        let id = p.channels[0].id;
        p.patterns[0].notes.push(Note { channel: id, pitch, start: 0, length: 384, velocity: 1.0, ..Note::default() });
        render_sampler(&p, steps.clone(), SR as usize * 2)
    };
    let third = play(50); // root C3 + 2 → slice 3 (value 0.3)
    assert!((third[100] - 0.3).abs() < 1e-3, "slice 3 value {}", third[100]);
    assert!((last_nonzero(&third) as i64 - seg as i64).abs() <= 2, "plays one slice only: {}", last_nonzero(&third));
    assert!((play(48)[100] - 0.1).abs() < 1e-3, "root plays slice 1");
    assert!(play(60).iter().all(|v| *v == 0.0), "keys beyond the last slice are silent");
}

/// gap-25: chop to pattern — one note per slice at its original position in time.
#[test]
fn chop_slices_into_pattern_notes() {
    let mut p = Project::empty();
    p.bpm = 120.0; // 1 s = 2 beats = 192 ticks
    let id = p.add_channel(|id| {
        let mut c = Channel::sampler(id, "break", "b.wav");
        c.root_note = 48;
        c.sample.slices = vec![0.0, 0.25, 0.5, 0.75];
        c
    });
    let n = p.chop_slices_to_pattern(1, id, 1.0).unwrap();
    assert_eq!(n, 4);
    let notes: Vec<(u32, u8, u32)> = p.patterns[0].notes.iter().map(|n| (n.start, n.pitch, n.length)).collect();
    assert_eq!(notes, vec![(0, 48, 48), (48, 49, 48), (96, 50, 48), (144, 51, 48)]);
    assert!(p.channel(id).unwrap().sample.slice_map, "chopping turns slice map on");
    assert!(p.chop_slices_to_pattern(1, 999, 1.0).is_none());
}

fn zc_rate(x: &[f32]) -> f64 {
    zero_crossings(x) as f64 / 2.0 / (x.len() as f64 / SR as f64)
}

/// gap-10: mono plays one note at a time; porta glides from the previous note (FL Misc › Polyphony).
#[test]
fn mono_and_porta_glide() {
    let mk = |mono: bool, porta: bool| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        let id = p.channels[0].id;
        p.patterns[0].steps.clear();
        p.channels[0].mono = mono;
        p.channels[0].porta = porta;
        p.channels[0].slide_time = 0.2;
        // 60 BPM: one beat = 1 s. C4 for a beat, then C5 overlapping it.
        p.patterns[0].notes.push(Note { channel: id, pitch: 60, start: 0, length: 192, velocity: 1.0, ..Note::default() });
        p.patterns[0].notes.push(Note { channel: id, pitch: 72, start: 96, length: 96, velocity: 1.0, ..Note::default() });
        p
    };
    let lib = || lib_with("s.wav", sine_sample(441.0, 4.0));
    // Poly: both notes sound together during the overlap.
    let mut e = Engine::offline(SR, compile(&mk(false, false), PlayMode::Pattern(1), &lib()));
    e.play();
    render(&mut e, SR as usize + 4410);
    assert_eq!(e.active_voices(), 2, "poly keeps both");
    // Mono: the second note replaces the first.
    let mut e = Engine::offline(SR, compile(&mk(true, false), PlayMode::Pattern(1), &lib()));
    e.play();
    render(&mut e, SR as usize + 4410);
    assert_eq!(e.active_voices(), 1, "mono keeps one");
    // Porta: the C5 note starts near C4's pitch and arrives at C5 after the slide time.
    let mut e = Engine::offline(SR, compile(&mk(true, true), PlayMode::Pattern(1), &lib()));
    e.play();
    let out = left(&render(&mut e, SR as usize * 2));
    let s = SR as usize;
    let early = zc_rate(&out[s + 200..s + 2400]); // first ~50 ms of the second note
    let late = zc_rate(&out[s + 22050..s + 33075]); // 0.5–0.75 s in
    assert!(early < 700.0, "starts gliding from ~441 Hz: {early}");
    assert!((late - 882.0).abs() < 20.0, "arrives at the octave: {late}");
    // Without porta the octave is there immediately.
    let mut e = Engine::offline(SR, compile(&mk(true, false), PlayMode::Pattern(1), &lib()));
    e.play();
    let out = left(&render(&mut e, SR as usize * 2));
    assert!((zc_rate(&out[s + 200..s + 2400]) - 882.0).abs() < 40.0);
}

/// Deterministic white noise, 2 s.
fn noise_sample() -> Arc<SampleData> {
    let mut x = 0x1234_5678u32;
    Arc::new(SampleData::mono((0..SR as usize * 2).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x as f32 / u32::MAX as f32) * 0.6 - 0.3 }).collect(), SR))
}

fn brightness(x: &[f32]) -> f32 {
    let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
    d / x.iter().map(|v| v.abs()).sum::<f32>().max(1e-9)
}

/// gap-19: per-channel low-pass filter with resonance and a filter envelope (FL Instrument › Filter).
#[test]
fn channel_filter_cutoff_resonance_envelope() {
    let run = |f: Option<FilterOpts>, sample: Arc<SampleData>| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        if let Some(f) = f {
            p.channels[0].filter = f;
        }
        render_sampler(&p, sample, SR as usize)
    };
    let open = run(None, noise_sample());
    let dark = run(Some(FilterOpts { enabled: true, cutoff: 0.3, ..FilterOpts::default() }), noise_sample());
    assert!(brightness(&dark) < brightness(&open) * 0.5, "low cutoff darkens: {} vs {}", brightness(&dark), brightness(&open));
    // Resonance boosts a sine sitting at the cutoff frequency.
    let at_441 = (441.0f32 / 20.0).ln() / 1000f32.ln(); // normalised cutoff for 441 Hz
    let flat = run(Some(FilterOpts { enabled: true, cutoff: at_441, resonance: 0.0, ..FilterOpts::default() }), sine_sample(441.0, 1.0));
    let peaky = run(Some(FilterOpts { enabled: true, cutoff: at_441, resonance: 0.9, ..FilterOpts::default() }), sine_sample(441.0, 1.0));
    assert!(peak(&peaky[10_000..]) > peak(&flat[10_000..]) * 2.0, "resonance: {} vs {}", peak(&peaky[10_000..]), peak(&flat[10_000..]));
    // Filter envelope: a positive amount opens the filter at the attack and closes as it decays.
    let env = FilterOpts {
        enabled: true,
        cutoff: 0.2,
        env_amount: 1.0,
        env: beatloom_core::envelope::Adsr { attack: 0.0, decay: 0.15, sustain: 0.0, release: 0.05 },
        ..FilterOpts::default()
    };
    let swept = run(Some(env), noise_sample());
    assert!(brightness(&swept[200..2400]) > brightness(&swept[20_000..22_200]) * 1.5, "envelope sweeps the cutoff down");
    // Disabled = bit-identical to no filter.
    assert_eq!(run(Some(FilterOpts { enabled: false, cutoff: 0.1, ..FilterOpts::default() }), noise_sample()), open);
}

/// gap-24: time stretching decouples pitch and length; samples can be fitted to N beats.
#[test]
fn time_stretch_and_tempo_sync() {
    let run = |mode: StretchMode, beats: f32, note: u8, bpm: f64| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        p.bpm = bpm;
        p.channels[0].sample.stretch = mode;
        p.channels[0].sample.stretch_beats = beats;
        p.patterns[0].steps.clear();
        let id = p.channels[0].id;
        p.patterns[0].notes.push(Note { channel: id, pitch: note, start: 0, length: 384 * 4, velocity: 1.0, ..Note::default() });
        p.patterns[0].set_length_steps(64);
        render_sampler(&p, sine_sample(441.0, 1.0), SR as usize * 4)
    };
    let mid = |x: &[f32]| { let e = last_nonzero(x); zc_rate(&x[e / 4..e * 3 / 4]) };
    // Resample (default): +12 → twice as fast, half as long.
    let r = run(StretchMode::Resample, 0.0, 72, 120.0);
    assert!((last_nonzero(&r) as i64 - 22_050).abs() < 50 && (mid(&r) - 882.0).abs() < 15.0);
    // Stretch: +12 → octave up, length unchanged.
    let s = run(StretchMode::Stretch, 0.0, 72, 120.0);
    assert!((last_nonzero(&s) as i64 - 44_100).abs() < 2_500, "stretch keeps the length: {}", last_nonzero(&s));
    assert!((mid(&s) - 882.0).abs() < 25.0, "stretch pitch: {}", mid(&s));
    // Fit to 4 beats at 120 BPM (= 2 s). Resample: slower and lower.
    let r = run(StretchMode::Resample, 4.0, 60, 120.0);
    assert!((last_nonzero(&r) as i64 - 88_200).abs() < 100 && (mid(&r) - 220.5).abs() < 10.0);
    // Stretch: 2 s long, pitch unchanged.
    let s = run(StretchMode::Stretch, 4.0, 60, 120.0);
    assert!((last_nonzero(&s) as i64 - 88_200).abs() < 2_500, "fitted length: {}", last_nonzero(&s));
    assert!((mid(&s) - 441.0).abs() < 15.0, "pitch kept: {}", mid(&s));
    // Tempo sync follows the project tempo: at 60 BPM, 4 beats = 4 s.
    let s = run(StretchMode::Stretch, 4.0, 60, 60.0);
    assert!((last_nonzero(&s) as i64 - 176_400).abs() < 3_000, "follows BPM: {}", last_nonzero(&s));
    // The stretched signal stays clean (no dropouts): steady amplitude in the middle.
    let body = &s[SR as usize..SR as usize * 3];
    let lo = body.chunks(2205).map(peak).fold(f32::MAX, f32::min);
    // Nominal level = sine 0.5 × master 0.5 = 0.25; grains must not dip below 80 % of it.
    assert!(lo > 0.2, "no gaps between grains: min chunk peak {lo}");
}

/// gap-50 (now audio items): a dropped sample plays straight from the playlist at native pitch.
#[test]
fn audio_clips_on_the_playlist() {
    let mut p = Project::empty();
    p.bpm = 120.0; // bar = 2 s
    p.master_volume = 0.5;
    // Dropping a file registers an asset and places an item at bar 2, 1 s (= 192 ticks) long.
    let a = p.add_audio_clip("loop.wav", "loop", 0, 384, 192);
    // A second drop of the same file reuses the asset.
    let b = p.add_audio_clip("loop.wav", "loop", 1, 768, 96);
    assert_ne!(a, b);
    assert_eq!(p.assets.len(), 1);
    assert!(p.channels.is_empty(), "items need no channel");
    assert_eq!(p.song_bars(), 3, "song covers the audio items");
    let lib = lib_with("loop.wav", sine_sample(441.0, 3.0));
    let song = compile(&p, PlayMode::Song, &lib);
    assert_eq!(song.items.len(), 2);
    let mut e = Engine::offline(SR, song);
    e.play();
    let out = left(&render(&mut e, SR as usize * 5));
    let s = SR as usize;
    assert!(peak(&out[..2 * s - 1]) < 1e-6, "silent before bar 2");
    assert!((zc_rate(&out[2 * s + 2000..3 * s - 2000]) - 441.0).abs() < 5.0, "native pitch");
    assert!(peak(&out[3 * s + 1..4 * s - 1]) < 1e-6, "stops exactly at the item end");
    // Track mute applies to items too; the data survives save/load.
    p.playlist.toggle_track_mute(0);
    let song = compile(&Project::from_json(&p.to_json()).unwrap(), PlayMode::Song, &lib);
    assert_eq!(song.items.len(), 1);
}

/// gap-50: a song made only of audio items exports as a song, not as the current pattern.
#[test]
fn export_song_with_only_audio_clips() {
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.add_audio_clip("loop.wav", "loop", 0, 768, 384);
    let s = beatloom_core::compile_for_export(&p, None, &lib_with("loop.wav", sine_sample(441.0, 3.0)));
    assert_eq!(s.length_ticks, 3.0 * 384.0, "song length covers the audio item");
    assert_eq!(s.items.len(), 1);
}

/// gap-51: automation clips drive channel volume / pan / cutoff and master volume (FL Automation Clips).
#[test]
fn automation_clips_drive_parameters() {
    let base = || {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        p.channels[0].volume = 1.0;
        p.bpm = 60.0; // bar = 4 s
        p.playlist.clips = vec![Clip { pattern: 1, ..Clip::default() }];
        p
    };
    let constant = || Arc::new(SampleData::mono(vec![0.4; SR as usize * 4], SR));
    let render_song = |p: &Project, s: Arc<SampleData>| {
        let mut e = Engine::offline(SR, compile(p, PlayMode::Song, &lib_with("s.wav", s)));
        e.play();
        render(&mut e, SR as usize * 4)
    };
    let id = |p: &Project| p.channels[0].id;
    // Volume ramp 0 → 1 over the first 2 s (192 ticks at 60 BPM), then held at 1.
    let mut p = base();
    p.playlist.automation.push(AutomationClip {
        target: AutoTarget::Volume(id(&p)),
        track: 1,
        start: 0,
        length: 192,
        points: vec![AutoPoint { tick: 0, value: 0.0 }, AutoPoint { tick: 192, value: 0.5 }],
    });
    let out = left(&render_song(&p, constant()));
    let at = |t: f32| out[(t * SR as f32) as usize];
    // value 0.5 maps to volume 1.0 (the automation range is the knob's 0–200 %).
    assert!(at(0.01) < 0.01, "starts silent: {}", at(0.01));
    assert!((at(1.0) - 0.4 * 0.5 * 0.5).abs() < 0.01, "half-way at 1 s: {}", at(1.0));
    assert!((at(3.0) - 0.4 * 0.5).abs() < 0.005, "held after the clip ends: {}", at(3.0));
    // Pan automation: hard left → hard right.
    let mut p = base();
    p.playlist.automation.push(AutomationClip {
        target: AutoTarget::Pan(id(&p)),
        track: 1,
        start: 0,
        length: 384,
        points: vec![AutoPoint { tick: 0, value: 0.0 }, AutoPoint { tick: 384, value: 1.0 }],
    });
    let st = render_song(&p, constant());
    let i0 = 2 * 1000;
    assert!(st[i0 + 1].abs() < 0.01 && st[i0] > 0.15, "starts hard left");
    let i1 = 2 * (SR as usize * 4 - 1000);
    assert!(st[i1].abs() < 0.01 && st[i1 + 1] > 0.15, "ends hard right");
    // Cutoff automation (filter on): closing the filter darkens noise.
    let mut p = base();
    p.channels[0].filter.enabled = true;
    p.playlist.automation.push(AutomationClip {
        target: AutoTarget::Cutoff(id(&p)),
        track: 1,
        start: 0,
        length: 384,
        points: vec![AutoPoint { tick: 0, value: 1.0 }, AutoPoint { tick: 384, value: 0.2 }],
    });
    let out = left(&render_song(&p, noise_sample()));
    assert!(brightness(&out[1000..12_000]) > brightness(&out[60_000..71_000]) * 2.0, "cutoff sweeps down");
    // Master volume automation, and the default (no automation) is untouched.
    let mut p = base();
    p.playlist.automation.push(AutomationClip { target: AutoTarget::MasterVolume, track: 1, start: 0, length: 384, points: vec![AutoPoint { tick: 0, value: 0.0 }, AutoPoint { tick: 384, value: 0.0 }] });
    assert!(peak(&left(&render_song(&p, constant()))) < 1e-6, "master automated to 0");
    // Deleting the channel drops its lanes; data survives save/load.
    let mut p = base();
    p.playlist.automation.push(AutomationClip { target: AutoTarget::Volume(id(&p)), track: 1, start: 0, length: 96, points: vec![AutoPoint { tick: 0, value: 0.3 }] });
    assert_eq!(Project::from_json(&p.to_json()).unwrap().playlist.automation, p.playlist.automation);
    let ch = id(&p);
    p.remove_channel(ch);
    assert!(p.playlist.automation.is_empty());
}

/// gap-27: normalize raises the sample so its peak reaches full scale (FL Sampler › Tools › Normalize).
#[test]
fn sampler_normalize() {
    let quiet = || Arc::new(SampleData::mono((0..SR as usize).map(|i| (i as f32 * 0.05).sin() * 0.2).collect(), SR));
    assert!((quiet().peak() - 0.2).abs() < 1e-3);
    let run = |norm: bool| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        p.channels[0].volume = 1.0;
        p.channels[0].sample.normalize = norm;
        peak(&render_sampler(&p, quiet(), SR as usize))
    };
    let (off, on) = (run(false), run(true));
    assert!((off - 0.1).abs() < 2e-3, "unnormalized: {off}");
    assert!((on - 0.5).abs() < 5e-3, "peak raised to full scale (× master 0.5): {on}");
    // Silence stays silent (no division by zero).
    assert_eq!(SampleData::mono(vec![0.0; 10], SR).peak(), 0.0);
}

/// gap-20: per-channel LFO on volume, pan, cutoff and pitch (FL Instrument › LFO Section).
#[test]
fn channel_lfo_targets() {
    let run = |lfo: Option<LfoOpts>, sample: Arc<SampleData>, filter: bool| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        p.channels[0].filter.enabled = filter;
        p.channels[0].filter.cutoff = 0.6;
        if let Some(l) = lfo {
            p.channels[0].lfo = l;
        }
        let lib = lib_with("s.wav", sample);
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
        e.play();
        render(&mut e, SR as usize * 2)
    };
    let flat = || Arc::new(SampleData::mono(vec![0.4; SR as usize * 2], SR));
    let lfo = |f: fn(&mut LfoOpts)| { let mut l = LfoOpts { enabled: true, shape: LfoShape::Sine, rate_hz: 2.0, ..LfoOpts::default() }; f(&mut l); Some(l) };
    // Volume (tremolo): the level swings between quiet and full.
    let st = run(lfo(|l| l.volume = 1.0), flat(), false);
    let l = left(&st);
    let (lo, hi) = (l[1000..].iter().cloned().fold(f32::MAX, f32::min), peak(&l[1000..]));
    assert!(hi > 0.19 && lo < 0.02, "tremolo range {lo}..{hi}");
    // Pan: alternates left and right at the LFO rate (2 Hz → quarter-period at 0.125 s).
    let st = run(lfo(|l| l.pan = 1.0), flat(), false);
    let at = |t: f32| { let i = 2 * (t * SR as f32) as usize; (st[i], st[i + 1]) };
    let (l1, r1) = at(0.125);
    let (l2, r2) = at(0.375);
    assert!(r1 > 0.15 && l1 < 0.01 && l2 > 0.15 && r2 < 0.01, "auto-pan: ({l1},{r1}) then ({l2},{r2})");
    // Pitch (vibrato): the local frequency of a sine rises and falls around 441 Hz.
    let st = left(&run(lfo(|l| { l.pitch = 2.0; l.rate_hz = 1.0; }), sine_sample(441.0, 2.0), false));
    let up = zc_rate(&st[(0.2 * SR as f32) as usize..(0.3 * SR as f32) as usize]);
    let down = zc_rate(&st[(0.7 * SR as f32) as usize..(0.8 * SR as f32) as usize]);
    assert!(up > 470.0 && down < 415.0, "vibrato: {up} Hz then {down} Hz");
    // Cutoff (filter on): brightness swings.
    let st = left(&run(lfo(|l| { l.cutoff = 1.0; l.rate_hz = 1.0; }), noise_sample(), true));
    let b_open = brightness(&st[(0.2 * SR as f32) as usize..(0.3 * SR as f32) as usize]);
    let b_closed = brightness(&st[(0.7 * SR as f32) as usize..(0.8 * SR as f32) as usize]);
    assert!(b_open > b_closed * 1.5, "cutoff LFO: {b_open} vs {b_closed}");
    // Square shape and disabled LFO.
    let sq = left(&run(lfo(|l| { l.volume = 1.0; l.shape = LfoShape::Square; }), flat(), false));
    assert!(sq[(0.1 * SR as f32) as usize] > 0.19 && sq[(0.35 * SR as f32) as usize] < 0.01, "square switches hard");
    let off = run(Some(LfoOpts { enabled: false, volume: 1.0, ..LfoOpts::default() }), flat(), false);
    assert_eq!(off, run(None, flat(), false), "disabled = untouched");
}

/// gap-32: slide notes bend the sounding note to their pitch without retriggering (FL Piano roll › slides).
#[test]
fn slide_notes_bend_without_retrigger() {
    let mut p = plain_sampler();
    p.master_volume = 0.5;
    let id = p.channels[0].id;
    p.patterns[0].steps.clear();
    // 60 BPM: beat = 1 s. C4 for two beats; a C5 slide note at beat 1 lasting half a beat.
    p.patterns[0].notes.push(Note { channel: id, pitch: 60, start: 0, length: 192, velocity: 1.0, ..Note::default() });
    p.patterns[0].notes.push(Note { channel: id, pitch: 72, start: 96, length: 48, velocity: 1.0, slide: true, ..Note::default() });
    let lib = lib_with("s.wav", sine_sample(441.0, 4.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let out = left(&render(&mut e, SR as usize * 1 + 30_000));
    assert_eq!(e.active_voices(), 1, "the slide note does not start a voice");
    let s = SR as usize;
    assert!((zc_rate(&out[s / 2..s - 2000]) - 441.0).abs() < 5.0, "before the slide");
    assert!((zc_rate(&out[s + 24_000..s + 29_000]) - 882.0).abs() < 15.0, "after the slide: held at C5");
    let mid = zc_rate(&out[s + 9_000..s + 13_000]);
    assert!(mid > 500.0 && mid < 840.0, "gliding in between: {mid}");
    // A slide note alone does nothing.
    let mut q = plain_sampler();
    let id = q.channels[0].id;
    q.patterns[0].steps.clear();
    q.patterns[0].notes.push(Note { channel: id, pitch: 72, start: 0, length: 48, velocity: 1.0, slide: true, ..Note::default() });
    let mut e = Engine::offline(SR, compile(&q, PlayMode::Pattern(1), &lib));
    e.play();
    assert!(peak(&left(&render(&mut e, SR as usize))) < 1e-6);
}

/// gap-33: a porta note glides from the previous note even with channel porta off.
#[test]
fn porta_notes_glide_individually() {
    let run = |porta_note: bool| {
        let mut p = plain_sampler();
        p.master_volume = 0.5;
        let id = p.channels[0].id;
        p.channels[0].slide_time = 0.3;
        p.patterns[0].steps.clear();
        p.patterns[0].notes.push(Note { channel: id, pitch: 60, start: 0, length: 96, velocity: 1.0, ..Note::default() });
        p.patterns[0].notes.push(Note { channel: id, pitch: 72, start: 96, length: 96, velocity: 1.0, porta: porta_note, ..Note::default() });
        let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib_with("s.wav", sine_sample(441.0, 4.0))));
        e.play();
        left(&render(&mut e, SR as usize * 2))
    };
    let s = SR as usize;
    let early = |o: &[f32]| zc_rate(&o[s + 200..s + 2400]);
    assert!(early(&run(true)) < 700.0, "porta note starts near the previous pitch: {}", early(&run(true)));
    assert!((early(&run(false)) - 882.0).abs() < 40.0, "plain note jumps straight to its pitch");
    assert!((zc_rate(&run(true)[s + 22050..s + 33075]) - 882.0).abs() < 20.0, "arrives after the slide time");
}

/// gap-39: event editor — note-property lanes and pattern controller lanes (pitch, cutoff).
#[test]
fn event_editor_lanes() {
    // Note-property lane: a click at a tick edits the note under it.
    let mut pat = Pattern::new(1, "x");
    pat.notes = vec![Note { channel: 1, start: 0, length: 96, ..Note::default() }, Note { channel: 1, start: 192, length: 96, ..Note::default() }];
    assert_eq!(pat.note_at_tick(1, 50), Some(0));
    assert_eq!(pat.note_at_tick(1, 150), Some(0), "between notes: the nearest earlier start");
    assert_eq!(pat.note_at_tick(1, 200), Some(1));
    assert_eq!(pat.note_at_tick(2, 50), None);
    // Pitch lane: +1.0 = +2 semitones, bending the sounding note.
    let mut p = plain_sampler();
    p.master_volume = 0.5;
    let id = p.channels[0].id;
    p.patterns[0].steps.clear();
    p.patterns[0].notes.push(Note { channel: id, pitch: 60, start: 0, length: 384, velocity: 1.0, ..Note::default() });
    p.patterns[0].ctrl.push(CtrlPoint { channel: id, param: CtrlParam::Pitch, tick: 0, value: 0.5 });
    p.patterns[0].ctrl.push(CtrlPoint { channel: id, param: CtrlParam::Pitch, tick: 96, value: 1.0 });
    let lib = lib_with("s.wav", sine_sample(441.0, 4.0));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &lib));
    e.play();
    let out = left(&render(&mut e, SR as usize * 2));
    assert!((zc_rate(&out[2000..10_000]) - 441.0).abs() < 8.0, "centre = no bend");
    assert!((zc_rate(&out[SR as usize + 2000..SR as usize + 20_000]) - 495.0).abs() < 8.0, "+2 semitones after the ramp");
    // Song mode: controller points move with each clip.
    let mut q = p.clone();
    q.playlist.clips = vec![Clip { pattern: 1, start_bar: 2, ..Clip::default() }];
    let s = compile(&q, PlayMode::Song, &lib);
    let lane = s.automation.iter().find(|l| l.target == beatloom_core::compile::LaneTarget::Pitch(0)).expect("pitch lane");
    assert_eq!(lane.points.first().unwrap().0, 768.0, "offset to the clip at bar 3");
    // Cutoff lane drives the filter like an automation clip.
    let mut c = plain_sampler();
    let id = c.channels[0].id;
    c.channels[0].filter.enabled = true;
    c.patterns[0].ctrl.push(CtrlPoint { channel: id, param: CtrlParam::Cutoff, tick: 0, value: 1.0 });
    c.patterns[0].ctrl.push(CtrlPoint { channel: id, param: CtrlParam::Cutoff, tick: 384, value: 0.2 });
    let mut e = Engine::offline(SR, compile(&c, PlayMode::Pattern(1), &lib_with("s.wav", noise_sample())));
    e.play();
    let out = left(&render(&mut e, SR as usize * 4));
    assert!(brightness(&out[1000..12_000]) > brightness(&out[150_000..161_000]) * 2.0, "cutoff lane closes the filter");
}

/// Two-cursor model: Play starts at the edit cursor, Stop returns to it, a seek while playing
/// moves the playhead (the UI also moves the edit cursor), and the cursor never moves by itself.
#[test]
fn play_from_edit_cursor_and_stop_returns_there() {
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.playlist.clips.push(Clip { pattern: 1, repeat: 8, ..Clip::default() });
    let (mut e, mut ctrl) = Engine::new(SR);
    ctrl.send(Command::SetSong(Box::new(compile(&p, PlayMode::Song, &SampleLibrary::default()))));
    ctrl.send(Command::SetCursor(Some(384.0))); // bar 2
    let mut buf = vec![0.0f32; 1024];
    e.render(&mut buf, 2);
    assert_eq!(e.tick(), 384.0, "stopped: the playhead sits on the cursor");
    ctrl.send(Command::Play);
    for _ in 0..(SR as usize * 11 / 512) {
        e.render(&mut buf, 2); // ~11 s = 5.5 bars later: past bar 7
    }
    assert!(e.tick() > 6.0 * 384.0, "played on to bar 7+: {}", e.tick());
    ctrl.send(Command::Stop);
    e.render(&mut buf, 2);
    assert_eq!(e.tick(), 384.0, "Stop returns to the edit cursor (bar 2)");
    // Seek during playback: playback jumps to bar 3.
    ctrl.send(Command::Play);
    e.render(&mut buf, 2);
    ctrl.send(Command::Seek(768.0));
    ctrl.send(Command::SetCursor(Some(768.0)));
    e.render(&mut buf, 2);
    assert!(e.tick() >= 768.0 && e.tick() < 768.0 + 10.0, "seeked to bar 3: {}", e.tick());
    ctrl.send(Command::Stop);
    e.render(&mut buf, 2);
    assert_eq!(e.tick(), 768.0);
    // Pattern mode / no cursor: the song's own start, as before.
    ctrl.send(Command::SetCursor(None));
    e.render(&mut buf, 2);
    assert_eq!(e.tick(), 0.0);
}
