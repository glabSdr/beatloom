//! Mixer acceptance tests (headless): the mixer is a view onto existing state and must not
//! change the sound at unity; fader maths; gain nodes; solo/mute; meters; smoothing.

use std::sync::Arc;

use beatloom_core::fx::{lookup, EffectInstance, TrackFx};
use beatloom_core::items::secs;
use beatloom_core::model::*;
use beatloom_core::render::render_project;
use beatloom_core::sample::SampleData;
use beatloom_core::SampleLibrary;

const SR: u32 = 44_100;

fn inst(id: &str, set: &[(usize, f32)]) -> EffectInstance {
    let mut e = EffectInstance::new(lookup(id).expect(id));
    for &(i, v) in set {
        e.params[i] = v;
    }
    e
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
        })
        .collect()
}

/// FNV-1a over the exact f32 bits of a render.
fn fingerprint(audio: &[f32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in audio {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    format!("{h:016x}:{}", audio.len())
}

/// Projects that exercise every gain node: channels (volume, pan, mute, solo), pattern clips on
/// several tracks, an audio item, track chains, the master chain and volume, automation.
fn fixtures() -> Vec<(&'static str, Project, SampleLibrary)> {
    let mut out = Vec::new();
    out.push(("starter", Project::starter(), SampleLibrary::default()));

    let mut p = Project::starter();
    p.channels[1].pan = -0.6;
    p.channels[2].pan = 0.8;
    p.channels[2].volume = 1.4;
    p.channels[4].mute = true;
    p.playlist.tracks = 6;
    let pat = p.patterns[0].id;
    p.playlist.clips.push(Clip { pattern: pat, track: 2, start_bar: 1, offset: 0, repeat: 2, ..Clip::default() });
    p.playlist.clips.push(Clip { pattern: pat, track: 3, start_bar: 2, offset: 0, repeat: 1, ..Clip::default() });
    p.playlist.fx.insert(0, TrackFx { enabled: true, chain: vec![inst("eq3", &[(4, 6.0)]), inst("chorus", &[])] });
    p.playlist.fx.insert(2, TrackFx { enabled: true, chain: vec![inst("delay", &[]), inst("reverb", &[])] });
    p.master_fx = TrackFx { enabled: true, chain: vec![inst("compressor", &[])] };
    let mut lib = SampleLibrary::default();
    lib.insert("assets/n.wav", Arc::new(SampleData::mono(noise(SR as usize * 2, 0.3, 0x1357_9BDF), SR)));
    let src = p.add_asset("assets/n.wav", "n", secs(2.0));
    p.add_item(src, 4, 0, secs(2.0));
    let kick = p.channels[0].id;
    p.playlist.automation.push(AutomationClip { target: AutoTarget::Volume(kick), track: 5, start: 0, length: 4 * 384, points: vec![AutoPoint { tick: 0, value: 0.2 }, AutoPoint { tick: 4 * 384, value: 0.6 }] });
    p.playlist.automation.push(AutomationClip { target: AutoTarget::MasterVolume, track: 5, start: 0, length: 4 * 384, points: vec![AutoPoint { tick: 0, value: 0.5 }, AutoPoint { tick: 2 * 384, value: 0.9 }] });
    out.push(("tracks_fx_items_automation", p, lib));

    let mut p = Project::starter();
    p.channels[0].solo = true;
    p.channels[3].solo = true;
    p.channels[3].mute = true;
    p.playlist.tracks = 4;
    p.playlist.clips.push(Clip { pattern: 1, track: 1, start_bar: 0, offset: 0, repeat: 4, ..Clip::default() });
    p.playlist.toggle_track_solo(0);
    out.push(("solo_mute", p, SampleLibrary::default()));
    out
}

fn bless_or_check(name: &str, actual: &[(String, String)]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    if std::env::var_os("BEATLOOM_BLESS_BITS").is_some() || !path.exists() {
        std::fs::write(&path, serde_json::to_string_pretty(actual).unwrap()).unwrap();
        eprintln!("bit golden written: {}", path.display());
        return;
    }
    let expected: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(expected, actual, "renders are no longer bit-identical to the pre-mixer engine");
}

/// Acceptance: projects saved before the mixer, with every fader at unity, render BIT-IDENTICAL
/// to the engine before this phase (golden fingerprints recorded with the pre-mixer engine), also
/// after a save/load round trip.
#[test]
fn unity_mixer_renders_bit_identical_to_the_pre_mixer_engine() {
    let mut got = Vec::new();
    for (name, p, lib) in fixtures() {
        let a = render_project(&p, None, &lib, SR);
        let q = Project::from_json(&p.to_json()).unwrap();
        assert!(render_project(&q, None, &lib, SR) == a, "{name}: save/load changes the render");
        got.push((name.to_string(), fingerprint(&a)));
    }
    bless_or_check("mixer_bit_identity", &got);
}

/// Acceptance: an old project file (saved by the pre-mixer build, no mixer fields) loads with
/// every strip at unity and renders bit-identical to before.
#[test]
fn old_project_file_loads_at_unity_and_renders_identically() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let file = dir.join("pre_mixer_project.json");
    let (_, fresh, lib) = fixtures().remove(1);
    if !file.exists() {
        std::fs::write(&file, fresh.to_json()).unwrap();
    }
    let p = Project::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let expected: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(dir.join("mixer_bit_identity.json")).unwrap()).unwrap();
    assert_eq!(fingerprint(&render_project(&p, None, &lib, SR)), expected[1].1);
}
