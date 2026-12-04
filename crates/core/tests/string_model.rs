//! String-model phase acceptance tests (headless). The console synth is the oracle: its
//! `synthesize_note` is compiled here verbatim (a sed-generated slice of
//! `tests/reference/guitar_synth.rs`, checked to still be a substring of it), and the ported
//! engine must reproduce it within 1e-6 per sample (f64, before the f32 convert).

// The oracle (only its DSP: SAMPLE_RATE, PI and synthesize_note — the console's mp3 encoder,
// note table and CLI never cross into the build).
include!("oracle/synthesize_note.rs");

use beatloom_core::envelope::Adsr;
use beatloom_core::instrument::{Instrument, NoteCtx, VoiceState};
use beatloom_core::stringmodel::dsp::{note_hz, oracle_seed, SmParams, SmVoice, StringModel};
use beatloom_core::stringmodel::{StringPatch, Tuning};

const SR: u32 = 44_100;
const ORACLE_SRC: &str = include_str!("../../../tests/reference/guitar_synth.rs");
const ORACLE_FNV: u64 = 17_774_000_781_431_222_994;
const EXTRACT: &str = include_str!("oracle/synthesize_note.rs");

#[test]
fn oracle_extract_is_verbatim() {
    let slices: Vec<&str> = EXTRACT.split("// ---- slice ----\n").skip(1).collect();
    assert_eq!(slices.len(), 3);
    for s in slices {
        let s = s.trim_end_matches('\n');
        assert!(s.len() > 10 && ORACLE_SRC.contains(s), "slice is not verbatim in the oracle:\n{s}");
    }
    // The fixture itself is untouched: its FNV-1a hash was recorded when it was placed
    // (sha256 bf4e3aba…bd9a7, see docs/decisions.md); any edit fails here.
    let fnv = ORACLE_SRC.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    assert_eq!((ORACLE_SRC.len(), fnv), (24_141, ORACLE_FNV), "tests/reference/guitar_synth.rs was modified");
    assert!(ORACLE_SRC.starts_with("use mp3lame_encoder::{Builder, FlushNoGap, InterleavedPcm};"));
}

fn port(freq: f64, secs: f64, p: &SmParams, seed: u32) -> Vec<f64> {
    let mut v = SmVoice::default();
    v.start(freq, SR as f64, seed, p);
    (0..(secs * SR as f64) as usize).map(|_| v.next_f64()).collect()
}

/// Open strings E2 A2 D3 G3 B3 E4, and each string's fret 12 and fret 24.
fn golden_notes() -> Vec<u8> {
    Tuning::Standard.open_midi().iter().flat_map(|&m| [m, m + 12, m + 24]).collect()
}

fn max_diff(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

#[test]
fn ported_engine_matches_the_console_oracle_within_1e6() {
    let mut worst = 0.0f64;
    for midi in golden_notes() {
        let f = note_hz(midi as f64);
        let want = synthesize_note(f, 2.0, 1.0, 3.0);
        let got = port(f, 2.0, &SmParams::oracle(3.0), oracle_seed(f));
        let d = max_diff(&want, &got);
        assert!(d <= 1e-6, "MIDI {midi} ({f:.2} Hz): max |Δ| = {d:e}");
        assert!(want.iter().any(|x| x.abs() > 0.1), "the oracle made sound");
        worst = worst.max(d);
    }
    eprintln!("worst per-sample difference vs the console: {worst:e}");
}

#[test]
fn the_literal_closed_form_port_is_bit_identical_and_streaming_stays_within_1e12_for_60_s() {
    for midi in golden_notes() {
        let f = note_hz(midi as f64);
        let want = synthesize_note(f, 2.0, 1.0, 3.0);
        let mut v = SmVoice::default();
        v.start(f, SR as f64, oracle_seed(f), &SmParams::oracle(3.0));
        let lit: Vec<f64> = (0..want.len()).map(|_| v.next_closed_form()).collect();
        assert_eq!(lit, want, "MIDI {midi}: the literal port is the console, bit for bit");
    }
    // A slow decay keeps the string loud for a minute: the recursive form never drifts.
    let f = note_hz(40.0);
    let want = synthesize_note(f, 60.0, 1.0, 0.1);
    let got = port(f, 60.0, &SmParams::oracle(0.1), oracle_seed(f));
    let d = max_diff(&want, &got);
    assert!(want[want.len() - 1000..].iter().any(|x| x.abs() > 5e-4), "still ringing at 60 s (≈ −60 dB)");
    eprintln!("60 s streaming vs console: max |Δ| = {d:e}");
    assert!(d <= 1e-12, "{d:e}");
}

#[test]
fn other_decays_and_the_console_note_table_frequencies_match_too() {
    // The console's own table values (not 12-TET) and other decay settings, incl. the 100 Hz
    // inharmonicity branch on both sides and a note with partials above Nyquist.
    for (f, decay) in [(41.20, 3.0), (82.41, 1.0), (99.99, 6.0), (100.0, 3.0), (1318.51, 10.0), (2093.0, 3.0), (329.63, 0.5)] {
        let want = synthesize_note(f, 2.0, 1.0, decay);
        let got = port(f, 2.0, &SmParams::oracle(decay), oracle_seed(f));
        let d = max_diff(&want, &got);
        assert!(d <= 1e-6, "{f} Hz decay {decay}: {d:e}");
    }
}

fn instrument(patch: StringPatch) -> StringModel {
    StringModel::new(patch)
}

/// Render one voice through the `Instrument` path (left channel, f32); note-off at `off` s.
fn voice(patch: &StringPatch, pitch: u8, velocity: f32, secs: f64, off: Option<f64>, sr: u32, seed: u32) -> Vec<f32> {
    let inst = instrument(patch.clone());
    let mut v = VoiceState::default();
    inst.start(&mut v, &NoteCtx { pitch, velocity, sample_rate: sr as f32, transpose: 0.0, adsr: Adsr::default(), seed: 7, excite_seed: seed });
    let n = (secs * sr as f64) as usize;
    let off = off.map(|s| (s * sr as f64) as usize);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if Some(i) == off {
            v.env.release();
        }
        let mut f = [0.0f32; 2];
        let alive = inst.next(&mut v, &mut f);
        out.push(f[0]);
        if !alive {
            out.resize(n, 0.0);
            break;
        }
    }
    out
}

#[test]
fn the_instrument_path_is_the_oracle_converted_to_f32() {
    for midi in [40u8, 64, 88] {
        let f = note_hz(midi as f64);
        let want = synthesize_note(f, 1.0, 1.0, 3.0);
        let got = voice(&StringPatch::default(), midi, 1.0, 1.0, None, SR, oracle_seed(f));
        for (i, (w, g)) in want.iter().zip(&got).enumerate() {
            assert!((*g as f64 - w).abs() <= 1e-6, "MIDI {midi} sample {i}: gate 1, velocity 1 → the oracle as f32");
        }
    }
}

#[test]
fn the_same_note_at_two_times_gets_different_noise_and_the_same_body() {
    let p = StringPatch::default();
    let seed_at = |frame: u64| beatloom_core::polysynth::string::excite_seed(frame, 45, 3);
    let (s1, s2) = (seed_at(0), seed_at(22_050));
    assert_ne!(s1, s2);
    let a = voice(&p, 45, 1.0, 0.1, None, SR, s1);
    let b = voice(&p, 45, 1.0, 0.1, None, SR, s2);
    let noise_end = (0.015 * SR as f64).ceil() as usize;
    assert!(a[..noise_end].iter().zip(&b[..noise_end]).any(|(x, y)| x != y), "the pluck noise differs");
    assert_eq!(a[noise_end + 1..], b[noise_end + 1..], "after 15 ms only the (identical) string sounds");
    // Same seed → bit-identical.
    assert_eq!(a, voice(&p, 45, 1.0, 0.1, None, SR, s1));
}

#[test]
fn the_noise_window_is_15_ms_at_48k_too() {
    let p = StringPatch::default();
    let a = voice(&p, 52, 1.0, 0.05, None, 48_000, 11);
    let b = voice(&p, 52, 1.0, 0.05, None, 48_000, 99);
    let last_diff = a.iter().zip(&b).rposition(|(x, y)| x != y).unwrap();
    assert_eq!(last_diff, 719, "15 ms at 48 kHz = samples 0..720");
}

#[test]
fn note_off_releases_from_the_current_level_without_a_click() {
    let p = StringPatch::default(); // release 250 ms
    let held = voice(&p, 40, 1.0, 1.0, None, SR, 5);
    let rel = voice(&p, 40, 1.0, 1.0, Some(0.5), SR, 5);
    let (off, end) = ((0.5 * SR as f64) as usize, (0.75 * SR as f64) as usize);
    assert_eq!(held[..off], rel[..off], "nothing changes before note-off");
    let peak_after = rel[end..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(20.0 * (peak_after.max(1e-30) as f64).log10() <= -60.0, "≤ −60 dBFS from 750 ms: {peak_after}");
    // y = g·x: |Δy| ≤ |Δx| + |x|·(gate step). The gate step is 1/(0.25 s · sr).
    let step = 1.0 / (0.25 * SR as f32);
    let x_peak = held[off..end].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let dx_max = held[off - 1..end].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let dy_max = rel[off - 1..end + 1].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(dy_max <= dx_max + x_peak * step + 1e-6, "no click: {dy_max} vs {dx_max} + {}", x_peak * step);
}

#[test]
fn velocity_scales_linearly_and_extremes_are_safe() {
    let p = StringPatch::default();
    let full = voice(&p, 50, 1.0, 0.3, None, SR, 9);
    let quarter = voice(&p, 50, 0.25, 0.3, None, SR, 9);
    for (a, b) in full.iter().zip(&quarter) {
        assert!((a * 0.25 - b).abs() <= 1e-7);
    }
    assert!(voice(&p, 50, 0.0, 0.3, None, SR, 9).iter().all(|x| *x == 0.0));
}

#[test]
fn b_param_extremes_and_decay_floor_stay_bounded() {
    for patch in [
        StringPatch { inharmonicity: 0.0, ..StringPatch::default() },
        StringPatch { inharmonicity: 4.0, ..StringPatch::default() },
        StringPatch { decay: 0.0, ..StringPatch::default() }, // clamps to the minimum
        StringPatch { decay: 20.0, noise: 1.0, body: 0.2, vibrato: 0.01, ..StringPatch::default() },
    ] {
        for midi in [28u8, 40, 64, 88] {
            let y = voice(&patch, midi, 1.0, 0.5, None, SR, 3);
            assert!(y.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{patch:?} {midi}");
            assert!(y.iter().any(|x| x.abs() > 0.01));
        }
    }
    // Fret 24 on the high E (E6) and the lowest bass string (B0).
    assert!(voice(&StringPatch::default(), 88, 1.0, 0.2, None, SR, 1).iter().any(|x| x.abs() > 0.05));
    assert!(voice(&StringPatch::default(), 23, 1.0, 0.2, None, SR, 1).iter().any(|x| x.abs() > 0.05));
}

#[test]
fn a_short_note_under_80_ms_never_engages_vibrato_and_ends_cleanly() {
    let with = voice(&StringPatch::default(), 45, 1.0, 0.2, Some(0.05), SR, 4);
    let without = voice(&StringPatch { vibrato: 0.0, ..StringPatch::default() }, 45, 1.0, 0.2, Some(0.05), SR, 4);
    let cut = (0.08 * SR as f64) as usize;
    assert_eq!(with[..cut], without[..cut], "vibrato starts at 80 ms");
    // Released at 50 ms with 250 ms release: silent by 300 ms.
    assert!(voice(&StringPatch::default(), 45, 1.0, 0.31, Some(0.05), SR, 4)[(0.3 * SR as f64) as usize..].iter().all(|x| *x == 0.0));
}


// ---------------------------------------------------------------------------------------------
// GS2 — the channel kind: compile, voice pool, save/load, determinism, legacy, performance.

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::Engine;
use beatloom_core::model::{Channel, ChannelKind, Note, Project};
use beatloom_core::render::{render_project, wav_bytes, BitDepth};
use beatloom_core::SampleLibrary;

fn guitar_engine(patch: StringPatch) -> Engine {
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", patch));
    let mut e = Engine::offline(SR, compile(&p, PlayMode::Pattern(1), &SampleLibrary::default()));
    e.play();
    e
}

fn run(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for c in out.chunks_mut(512 * 2) {
        e.render(c, 2);
    }
    out.iter().step_by(2).copied().collect()
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

pub fn fingerprint(audio: &[f32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in audio {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    format!("{h:016x}:{}", audio.len())
}

fn guitar_project() -> Project {
    let mut p = Project::empty();
    p.bpm = 110.0;
    let g = p.add_user_channel(|id| Channel::string_model(id, "Guitar", StringPatch::default()));
    let b = p.add_user_channel(|id| Channel::string_model(id, "Bass", StringPatch { tuning: Tuning::Bass4, decay: 2.0, ..StringPatch::default() }));
    for k in 0..8u32 {
        // Repeated pitches: every repeat gets its own pluck noise.
        p.patterns[0].notes.push(Note { channel: g, pitch: [52, 55, 52, 59][k as usize % 4], start: k * 48, length: 40, velocity: 0.6 + 0.05 * k as f32, ..Default::default() });
        p.patterns[0].notes.push(Note { channel: b, pitch: 28 + (k % 2) as u8 * 7, start: k * 48 + 2, length: 44, velocity: 0.9, ..Default::default() });
    }
    p
}

#[test]
fn the_same_guitar_project_renders_bit_identical_wavs() {
    let lib = SampleLibrary::default();
    let p = guitar_project();
    let a = render_project(&p, None, &lib, SR);
    let b = render_project(&p, None, &lib, SR);
    assert!(wav_bytes(&a, SR, BitDepth::TwentyFour) == wav_bytes(&b, SR, BitDepth::TwentyFour));
    assert!(a.iter().any(|v| v.abs() > 0.05), "the strings sound");
    assert!(render_project(&Project::from_json(&p.to_json()).unwrap(), None, &lib, SR) == a, "save / load keeps the render");
    // Golden for this phase onwards (recorded on first run).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/string_model_bit_identity.json");
    let fp = fingerprint(&a);
    if std::env::var_os("BEATLOOM_BLESS_BITS").is_some() || !path.exists() {
        std::fs::write(&path, format!("\"{fp}\"\n")).unwrap();
    }
    assert_eq!(serde_json::from_str::<String>(&std::fs::read_to_string(&path).unwrap()).unwrap(), fp);
}

#[test]
fn the_same_note_at_two_times_gets_different_noise_bursts_in_the_engine() {
    let mut e = guitar_engine(StringPatch::default());
    e.trigger(0, 52, 1.0, (0.2 * SR as f64) as i64);
    let a = run(&mut e, SR as usize);
    e.trigger(0, 52, 1.0, (0.2 * SR as f64) as i64);
    let b = run(&mut e, SR as usize);
    let n = (0.015 * SR as f64) as usize;
    assert_ne!(a[..n], b[..n], "the second pluck has its own noise");
    assert_eq!(a[n + 1..4000], b[n + 1..4000], "the string itself is the same note");
}

#[test]
fn save_load_round_trips_tuning_and_params_through_the_legacy_wire_format() {
    let mut p = Project::empty();
    let patch = StringPatch { decay: 4.25, release_s: 0.6, noise: 0.4, body: 0.1, vibrato: 0.004, inharmonicity: 2.5, polyphony: 9, tuning: Tuning::DropD };
    let id = p.add_user_channel(|id| Channel::string_model(id, "Gtr", patch.clone()));
    let json = p.to_json();
    assert!(json.contains("\"type\": \"poly-synth\"") || json.contains("\"type\":\"poly-synth\""), "{json}");
    assert!(json.contains("string-model") && json.contains("drop_d"));
    let q = Project::from_json(&json).unwrap();
    assert_eq!(q.channel(id).unwrap().string_patch(), Some(&patch));
    assert_eq!(q.to_json(), json, "save → load → save is byte-identical");
    // Defaults survive bit-exactly (the console's values are f64).
    let mut d = Project::empty();
    let id = d.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch::default()));
    assert_eq!(Project::from_json(&d.to_json()).unwrap().channel(id).unwrap().string_patch(), Some(&StringPatch::default()));
}

#[test]
fn an_old_app_loads_a_project_with_guitar_channels_and_marks_them_missing() {
    // An app from before this phase knows exactly the wire kinds (`ChannelKindWire` is that
    // enum, unchanged) and a poly-synth `PatchField` that keeps unreadable patches raw.
    let mut p = Project::empty();
    let id = p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch { tuning: Tuning::Bass4, ..StringPatch::default() }));
    let json = p.to_json();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let kind = &v["channels"][0]["kind"];
    let old: beatloom_core::model::ChannelKindWire = serde_json::from_value(kind.clone()).expect("the old kind enum accepts it");
    let beatloom_core::model::ChannelKindWire::PolySynth { patch, .. } = old else { panic!("a poly-synth to the old app") };
    // Its strict SynthPatch cannot read it (no oscillators) → raw, i.e. missing, plays INIT
    // (old `presets::resolve_project`: `missing = patch.raw.is_some()`).
    assert!(patch.patch.is_none() && patch.raw.is_some());
    assert!(serde_json::from_value::<beatloom_core::polysynth::SynthPatch>(patch.raw.clone().unwrap()).is_err());
    // And it saves the patch back verbatim, so this build reads the guitar again.
    let back = serde_json::to_value(beatloom_core::model::ChannelKindWire::PolySynth { patch, preset: None }).unwrap();
    assert_eq!(&back, kind);
    let k: ChannelKind = serde_json::from_value(back).unwrap();
    assert!(matches!(k, ChannelKind::StringModel { .. }));
    assert_eq!(Project::from_json(&json).unwrap().channel(id).unwrap().string_patch().unwrap().tuning, Tuning::Bass4);
}

#[test]
fn an_unreadable_guitar_patch_loads_missing_plays_the_default_and_saves_verbatim() {
    let mut p = Project::empty();
    let id = p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch::default()));
    let json = p.to_json().replace("\"standard\"", "\"open_g\"");
    let mut q = Project::from_json(&json).unwrap();
    beatloom_core::polysynth::presets::resolve_project(&mut q, &[]);
    let c = q.channel(id).unwrap();
    assert!(c.is_string_model() && c.missing && c.string_patch().is_none());
    assert_eq!(q.to_json(), json, "kept verbatim");
    let lib = SampleLibrary::default();
    q.patterns[0].notes.push(Note { channel: id, pitch: 40, start: 0, length: 96, velocity: 1.0, ..Default::default() });
    assert!(render_project(&q, None, &lib, SR).iter().any(|v| v.abs() > 0.05), "plays the default patch");
}

#[test]
fn legacy_channel_kinds_serialize_exactly_as_before() {
    // The pre-phase derive is `ChannelKindWire`; every legacy kind goes through it unchanged.
    let kinds = [
        ChannelKind::Sampler { path: "a.wav".into() },
        ChannelKind::Synth { preset: beatloom_core::model::SynthPreset::ALL[0], params: Default::default() },
        ChannelKind::PolySynth { patch: beatloom_core::polysynth::PatchField::new(beatloom_core::polysynth::SynthPatch::init()), preset: Some("factory:init".into()) },
        ChannelKind::PolySynth { patch: Default::default(), preset: Some("user:x".into()) },
        ChannelKind::Layer { children: vec![1, 2], mode: Default::default() },
    ];
    for k in kinds {
        let wire: beatloom_core::model::ChannelKindWire = k.clone().into();
        assert_eq!(serde_json::to_string(&k).unwrap(), serde_json::to_string(&wire).unwrap());
        assert_eq!(serde_json::from_str::<ChannelKind>(&serde_json::to_string(&k).unwrap()).unwrap(), k);
    }
    // A poly-synth patch with an unknown wave (the pluck/kick policy) is still a poly-synth.
    let raw = serde_json::json!({"type": "poly-synth", "patch": {"osc": "future"}});
    assert!(matches!(serde_json::from_value::<ChannelKind>(raw).unwrap(), ChannelKind::PolySynth { .. }));
}

#[test]
fn polyphony_defaults_to_six_and_steals_the_oldest_with_a_ramp() {
    let mut e = guitar_engine(StringPatch::default());
    for k in 0..6u8 {
        e.trigger(0, 40 + 5 * k, 1.0, -1);
    }
    run(&mut e, 512);
    assert_eq!(e.voice_pitches(0), vec![40, 45, 50, 55, 60, 65]);
    let before = run(&mut e, 4410);
    e.trigger(0, 70, 1.0, -1);
    let x = run(&mut e, 4096);
    assert_eq!(e.voice_pitches(0), vec![45, 50, 55, 60, 65, 70], "the oldest was stolen");
    // The steal ramps out over 64 samples: no step beyond the strings' own slopes + the new pluck.
    let fresh = {
        let mut f = guitar_engine(StringPatch { polyphony: 1, ..StringPatch::default() });
        f.trigger(0, 70, 1.0, -1);
        max_step(&run(&mut f, 64))
    };
    assert!(max_step(&x[..64]) <= max_step(&before) + fresh + 1e-3, "{} vs {} + {fresh}", max_step(&x[..64]), max_step(&before));
}

#[test]
fn a_hundred_rapid_note_ons_never_leak_voices() {
    let mut e = guitar_engine(StringPatch { decay: 20.0, release_s: 0.05, ..StringPatch::default() });
    for k in 0..100u32 {
        e.trigger(0, 40 + (k % 25) as u8, 1.0, (0.05 * SR as f64) as i64);
        run(&mut e, 64);
        assert!(e.voice_pitches(0).len() <= 6);
    }
    run(&mut e, SR as usize * 2);
    assert_eq!(e.active_voices(), 0, "every voice ended (released and rung out)");
}

#[test]
fn voices_ring_out_and_end_without_a_note_off() {
    let mut e = guitar_engine(StringPatch { decay: 10.0, ..StringPatch::default() });
    e.trigger(0, 45, 1.0, -1);
    run(&mut e, SR as usize);
    assert_eq!(e.active_voices(), 1);
    // decay 10: ends ≈ ln(9.4e4)/5 ≈ 2.3 s after note-on.
    run(&mut e, SR as usize * 2);
    assert_eq!(e.active_voices(), 0);
}

#[test]
fn sixteen_voices_for_sixty_seconds_render_faster_than_4x_realtime() {
    let mut e = guitar_engine(StringPatch { polyphony: 16, decay: 0.1, ..StringPatch::default() });
    for k in 0..16u8 {
        e.trigger(0, 28 + 3 * k, 0.5, -1);
    }
    let t = std::time::Instant::now();
    let x = run(&mut e, SR as usize * 60);
    let secs = t.elapsed().as_secs_f64();
    assert_eq!(e.voice_pitches(0).len(), 16);
    assert!(x.iter().all(|v| v.is_finite()));
    eprintln!("16 string-model voices × 60 s: {secs:.2} s ({:.1}× realtime)", 60.0 / secs);
    assert!(secs < 15.0, "{secs:.2} s ≥ 15 s (4× realtime)");
}

// ---------------------------------------------------------------------------------------------
// GS3 — the fretboard driving the channel: pitch per position, strum, flood, routing, highlight.

use beatloom_core::engine::Command;
use beatloom_core::fretboard::{note_at, row_of_string, Strum};

/// Goertzel amplitude at `f` Hz of `x` (Hann-windowed inside).
fn goertzel(x: &[f64], f: f64) -> f64 {
    let w = std::f64::consts::TAU * f / SR as f64;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s = v + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt()
}

/// The strongest frequency within ±60 cents of `f0` (0.25-cent steps).
fn peak_freq(x: &[f32], f0: f64) -> f64 {
    let n = x.len() as f64;
    let w: Vec<f64> = x.iter().enumerate().map(|(i, &v)| v as f64 * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos())).collect();
    (-240..=240).map(|k| f0 * (k as f64 / 4.0 / 1200.0).exp2()).map(|f| (f, goertzel(&w, f))).fold((f0, -1.0), |b, c| if c.1 > b.1 { c } else { b }).0
}

fn cents(f: f64, want: f64) -> f64 {
    1200.0 * (f / want).log2()
}

/// Play the fretboard position through the channel (engine command path) and measure its pitch.
fn fretboard_pitch(tuning: Tuning, string: usize, fret: u8) -> f64 {
    let (mut e, mut ctrl) = Engine::new(SR);
    let mut p = Project::empty();
    p.master_volume = 1.0;
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch { tuning, ..StringPatch::default() }));
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &SampleLibrary::default())));
    let pitch = note_at(tuning, row_of_string(string), fret).unwrap();
    ctrl.send(Command::PlayNote { channel: 0, pitch, velocity: 1.0, gate_secs: 3.0, delay_secs: 0.0, track: beatloom_core::compile::NO_TRACK });
    let x = run(&mut e, (2.5 * SR as f64) as usize);
    let want = note_hz(pitch as f64);
    peak_freq(&x[(0.1 * SR as f64) as usize..], want)
}

#[test]
fn fretboard_positions_render_the_right_pitch_within_10_cents() {
    for (tuning, string, fret, hz, name) in [
        (Tuning::Standard, 6, 5, 110.0, "E2 string fret 5 = A2"),
        (Tuning::Standard, 6, 0, 82.41, "E2 open"),
        (Tuning::DropD, 6, 0, 73.42, "Drop D string 6 open = D2"),
        (Tuning::Bass4, 4, 0, 41.2, "Bass 4 lowest string open = E1"),
        (Tuning::Standard, 1, 24, 1318.51, "high E fret 24 = E6"),
    ] {
        let f = fretboard_pitch(tuning, string, fret);
        eprintln!("{name}: {f:.3} Hz ({:+.2} ct)", cents(f, hz));
        assert!(cents(f, hz).abs() <= 10.0, "{name}: {f:.2} Hz vs {hz}");
    }
}

#[test]
fn a_strum_across_six_rows_starts_six_voices_staggered_and_the_pool_survives() {
    let (mut e, mut ctrl) = Engine::new(SR);
    let mut p = Project::empty();
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch::default()));
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &SampleLibrary::default())));
    let t = Tuning::Standard;
    let mut s = Strum::default();
    // Mouse down on row 0 (plays it), one 30 ms flick to the bottom row.
    s.begin(0.4, 0.05, 0.0, 6);
    let mut notes = vec![(0usize, beatloom_core::fretboard::fret_at(0.05), 0.0f32)];
    notes.extend(s.moved(5.8, 0.05, 0.030, 6).into_iter().map(|h| (h.row, h.fret, h.delay_secs)));
    assert_eq!(notes.len(), 6);
    for (row, fret, delay) in &notes {
        ctrl.send(Command::PlayNote { channel: 0, pitch: note_at(t, *row, *fret).unwrap(), velocity: 0.8, gate_secs: 1.0, delay_secs: *delay, track: beatloom_core::compile::NO_TRACK });
    }
    run(&mut e, 512);
    assert!(e.voice_pitches(0).len() < 6, "the later strings wait for their stagger");
    run(&mut e, (0.04 * SR as f64) as usize);
    let mut sounding = e.voice_pitches(0);
    sounding.sort();
    assert_eq!(sounding, vec![41, 46, 51, 56, 60, 65], "6 note-ons, one per string (fret 1)");
    run(&mut e, SR as usize * 9);
    assert_eq!(e.active_voices(), 0);
}

#[test]
fn a_delayed_note_starts_on_its_sample() {
    let (mut e, mut ctrl) = Engine::new(SR);
    let mut p = Project::empty();
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch::default()));
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &SampleLibrary::default())));
    ctrl.send(Command::PlayNote { channel: 0, pitch: 52, velocity: 1.0, gate_secs: 0.5, delay_secs: 0.01, track: beatloom_core::compile::NO_TRACK });
    let x = run(&mut e, 2048);
    let first = x.iter().position(|v| *v != 0.0).unwrap();
    assert!((441..=443).contains(&first), "first sample at {first} (10 ms = 441)");
}

#[test]
fn a_hundred_rapid_clicks_never_deadlock_or_leak() {
    let (mut e, mut ctrl) = Engine::new(SR);
    let mut p = Project::empty();
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch { decay: 8.0, ..StringPatch::default() }));
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &SampleLibrary::default())));
    for k in 0..100u32 {
        assert!(ctrl.send(Command::PlayNote { channel: 0, pitch: 40 + (k % 30) as u8, velocity: 1.0, gate_secs: 1.5, delay_secs: (k % 4) as f32 * 0.003, track: beatloom_core::compile::NO_TRACK }));
        if k % 10 == 0 {
            run(&mut e, 256);
        }
    }
    run(&mut e, SR as usize);
    assert!(e.voice_pitches(0).len() <= 6, "the pool keeps the polyphony");
    run(&mut e, SR as usize * 6);
    assert_eq!(e.active_voices(), 0, "no leaked voices");
    assert_eq!(ctrl.shared.dropped_commands.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn an_audition_on_a_track_goes_through_that_tracks_fx_chain() {
    use beatloom_core::fx::{lookup, EffectInstance, TrackFx};
    let render_on = |track: u16| {
        let (mut e, mut ctrl) = Engine::new(SR);
        let mut p = Project::empty();
        p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch::default()));
        p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![EffectInstance::new(lookup("distortion").unwrap())] });
        e.set_song(Box::new(compile(&p, PlayMode::Song, &SampleLibrary::default())));
        ctrl.send(Command::PlayNote { channel: 0, pitch: 45, velocity: 1.0, gate_secs: 0.5, delay_secs: 0.0, track });
        run(&mut e, 8192)
    };
    let dry = render_on(beatloom_core::compile::NO_TRACK);
    let wet = render_on(0);
    assert!(dry.iter().any(|v| v.abs() > 0.01) && wet.iter().any(|v| v.abs() > 0.01));
    assert_ne!(dry, wet, "track 0's distortion shapes the audition");
}

#[test]
fn the_watched_channel_publishes_its_sounding_pitches() {
    let (mut e, mut ctrl) = Engine::new(SR);
    let mut p = Project::empty();
    p.add_user_channel(|id| Channel::string_model(id, "Gtr", StringPatch { release_s: 0.05, ..StringPatch::default() }));
    e.set_song(Box::new(compile(&p, PlayMode::Pattern(1), &SampleLibrary::default())));
    ctrl.shared.set_watch(Some(0));
    for pitch in [45u8, 52, 88] {
        ctrl.send(Command::PlayNote { channel: 0, pitch, velocity: 1.0, gate_secs: 0.2, delay_secs: 0.0, track: beatloom_core::compile::NO_TRACK });
    }
    run(&mut e, 1024);
    assert_eq!(ctrl.shared.sounding(), (1u128 << 45) | (1 << 52) | (1 << 88));
    run(&mut e, SR as usize * 8);
    assert_eq!(ctrl.shared.sounding(), 0, "rung out");
    ctrl.shared.set_watch(None);
    ctrl.send(Command::PlayNote { channel: 0, pitch: 45, velocity: 1.0, gate_secs: 0.2, delay_secs: 0.0, track: beatloom_core::compile::NO_TRACK });
    run(&mut e, 512);
    assert_eq!(ctrl.shared.sounding(), 0, "nothing watched");
}
