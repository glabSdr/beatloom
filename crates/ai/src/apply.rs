//! Turn a validated [`Arrangement`] into new channels, patterns and playlist clips.

use std::collections::HashMap;

use beatloom_core::model::{Channel, ChannelId, Clip, Note, Pattern, Project, Step, SynthPreset};
use beatloom_core::time::ROOT_PITCH;

use crate::contract::{validate, Arrangement};

/// Returns a *new* project; the input is never modified, so a failure leaves it untouched.
///
/// `resolve_file` maps a sampler `file` from the response to the path stored in the channel.
pub fn apply_arrangement(project: &Project, a: &Arrangement, resolve_file: &dyn Fn(&str) -> String) -> Result<Project, String> {
    validate(a).map_err(|e| format!("The AI response was rejected:\n• {}", e.join("\n• ")))?;
    let mut p = project.clone();
    p.bpm = a.bpm;
    p.swing = a.swing as f32;

    let mut chan: HashMap<&str, ChannelId> = HashMap::new();
    for inst in &a.instruments {
        let name = p.unique_channel_name(&inst.id);
        let id = match inst.kind.as_str() {
            "synth" => {
                let preset = inst.preset.as_deref().and_then(SynthPreset::from_id).ok_or("invalid preset")?;
                p.add_channel(|id| Channel::synth(id, name, preset))
            }
            _ => {
                let path = resolve_file(inst.file.as_deref().unwrap_or_default());
                p.add_channel(|id| Channel::sampler(id, name, path))
            }
        };
        chan.insert(inst.id.as_str(), id);
    }

    let mut pats: HashMap<&str, u32> = HashMap::new();
    for spec in &a.patterns {
        let id = p.next_pattern_id();
        let mut pat = Pattern::new(id, p.unique_pattern_name(&spec.name));
        pat.set_length_steps(spec.length_steps as u32);
        let st = pat.step_ticks();
        for n in &spec.notes {
            let ch = chan[n.inst.as_str()];
            let vel = n.velocity as f32;
            if n.pitch.is_none() && n.length_steps.is_none() {
                pat.set_step(ch, n.step as u32, Step { on: vel > 0.0, velocity: vel, ..Step::default() });
            } else {
                pat.notes.push(Note {
                    channel: ch,
                    pitch: n.pitch.unwrap_or(ROOT_PITCH as i64) as u8,
                    start: n.step as u32 * st,
                    length: n.length_steps.unwrap_or(1).max(1) as u32 * st,
                    velocity: vel,
                    ..Note::default()
                });
            }
        }
        pats.insert(spec.name.as_str(), id);
        p.patterns.push(pat);
    }

    let offset = project.song_bars();
    let mut track_of: HashMap<&str, u32> = HashMap::new();
    for item in &a.arrangement {
        let next = track_of.len() as u32;
        let track = *track_of.entry(item.pattern.as_str()).or_insert(next);
        p.playlist.tracks = p.playlist.tracks.max(track + 1).min(64);
        p.playlist.clips.push(Clip {
            pattern: pats[item.pattern.as_str()],
            track: track.min(63),
            start_bar: offset + item.start_bar as u32,
            offset: 0,
            repeat: item.repeat as u32,
            ..Clip::default()
        });
    }
    p.sanitize();
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::parse_response;

    const EX: &str = r#"{"bpm": 128, "swing": 0.25,
      "instruments": [{"id": "kick", "type": "synth", "preset": "kick"},
                      {"id": "keys", "type": "synth", "preset": "keys"},
                      {"id": "vox", "type": "sampler", "file": "samples/vox.wav"}],
      "patterns": [{"name": "A", "length_steps": 16, "notes": [
          {"inst": "kick", "step": 0, "velocity": 1.0},
          {"inst": "kick", "step": 0, "velocity": 1.0},
          {"inst": "keys", "pitch": 60, "step": 0, "length_steps": 8, "velocity": 0.8},
          {"inst": "vox", "step": 8, "velocity": 0.9}]},
        {"name": "B", "length_steps": 32, "notes": []}],
      "arrangement": [{"pattern": "A", "start_bar": 0, "repeat": 4}, {"pattern": "B", "start_bar": 4}]}"#;

    #[test]
    fn applies_into_copy() {
        let base = Project::starter();
        let a = parse_response(EX).unwrap();
        let p = apply_arrangement(&base, &a, &|f| format!("/abs/{f}")).unwrap();
        assert_eq!(p.bpm, 128.0);
        assert_eq!(p.channels.len(), base.channels.len() + 3);
        let kick = p.channels.iter().find(|c| c.name == "kick").unwrap().id;
        let vox = p.channels.iter().find(|c| c.name == "vox").unwrap();
        assert_eq!(vox.sample_path(), Some("/abs/samples/vox.wav"));
        let pa = p.patterns.iter().find(|x| x.name == "A").unwrap();
        assert!(pa.step(kick, 0).on);
        assert_eq!(pa.notes.len(), 1);
        assert_eq!(pa.notes[0].length, 8 * 24);
        // Appended after the existing 4-bar song.
        let new_clips: Vec<_> = p.playlist.clips.iter().skip(base.playlist.clips.len()).collect();
        assert_eq!(new_clips[0].start_bar, 4);
        assert_eq!(new_clips[0].repeat, 4);
        assert_eq!(new_clips[1].start_bar, 8);
        assert_ne!(new_clips[0].track, new_clips[1].track);
        assert_eq!(p.song_bars(), 10);
        // Input untouched.
        assert_eq!(base, Project::starter());
    }

    #[test]
    fn invalid_never_applies() {
        let base = Project::starter();
        let mut a = parse_response(EX).unwrap();
        a.patterns[0].notes[3].velocity = -1.0;
        assert!(apply_arrangement(&base, &a, &|f| f.to_string()).is_err());
    }

    #[test]
    fn empty_project_starts_at_bar_zero() {
        let a = parse_response(EX).unwrap();
        let p = apply_arrangement(&Project::empty(), &a, &|f| f.to_string()).unwrap();
        assert_eq!(p.playlist.clips[0].start_bar, 0);
    }
}
