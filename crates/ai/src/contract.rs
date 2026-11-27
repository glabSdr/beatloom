//! The strict JSON arrangement contract and its validation.

use std::collections::HashSet;

use beatloom_core::model::{SynthPreset, MAX_PATTERN_STEPS};
use beatloom_core::time::{BPM_MAX, BPM_MIN, PITCH_MAX, PITCH_MIN};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub bpm: f64,
    #[serde(default)]
    pub swing: f64,
    pub instruments: Vec<Instrument>,
    pub patterns: Vec<PatternSpec>,
    pub arrangement: Vec<ArrangementItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternSpec {
    pub name: String,
    pub length_steps: i64,
    #[serde(default)]
    pub notes: Vec<NoteSpec>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteSpec {
    pub inst: String,
    pub step: i64,
    #[serde(default)]
    pub pitch: Option<i64>,
    #[serde(default)]
    pub length_steps: Option<i64>,
    pub velocity: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArrangementItem {
    pub pattern: String,
    pub start_bar: i64,
    #[serde(default = "one")]
    pub repeat: i64,
}

fn one() -> i64 {
    1
}

pub const MAX_NOTES: usize = 20_000;
pub const MAX_BARS: i64 = 1000;

/// Extract and parse the JSON object from a model reply (tolerates ``` fences and prose around it).
pub fn parse_response(text: &str) -> Result<Arrangement, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("The AI returned an empty response.".into());
    }
    let start = t.find('{');
    let end = t.rfind('}');
    let json = match (start, end) {
        (Some(s), Some(e)) if e > s => &t[s..=e],
        _ => return Err("The AI response did not contain a JSON object.".into()),
    };
    serde_json::from_str::<Arrangement>(json).map_err(|e| format!("The AI response is not valid arrangement JSON: {e}"))
}

/// Validate everything; returns *all* problems found (human-readable).
pub fn validate(a: &Arrangement) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    if !a.bpm.is_finite() || a.bpm < BPM_MIN || a.bpm > BPM_MAX {
        errs.push(format!("bpm {} is outside {BPM_MIN}–{BPM_MAX}", a.bpm));
    }
    if !a.swing.is_finite() || !(0.0..=1.0).contains(&a.swing) {
        errs.push(format!("swing {} must be between 0.0 and 1.0", a.swing));
    }
    if a.instruments.is_empty() {
        errs.push("no instruments defined".into());
    }
    let mut ids = HashSet::new();
    for inst in &a.instruments {
        if inst.id.trim().is_empty() {
            errs.push("an instrument has an empty id".into());
        }
        if !ids.insert(inst.id.as_str()) {
            errs.push(format!("instrument id \"{}\" is used twice", inst.id));
        }
        match inst.kind.as_str() {
            "synth" => match inst.preset.as_deref() {
                None => errs.push(format!("synth instrument \"{}\" has no preset", inst.id)),
                Some(p) if SynthPreset::from_id(p).is_none() => errs.push(format!(
                    "instrument \"{}\": unknown preset \"{p}\" (allowed: {})",
                    inst.id,
                    SynthPreset::ALL.iter().map(|p| p.id()).collect::<Vec<_>>().join(", ")
                )),
                _ => {}
            },
            "sampler" => {
                if inst.file.as_deref().map(str::trim).unwrap_or("").is_empty() {
                    errs.push(format!("sampler instrument \"{}\" has no file", inst.id));
                }
            }
            other => errs.push(format!("instrument \"{}\": unknown type \"{other}\" (use \"synth\" or \"sampler\")", inst.id)),
        }
    }
    if a.patterns.is_empty() {
        errs.push("no patterns defined".into());
    }
    let mut names = HashSet::new();
    let mut total_notes = 0usize;
    for p in &a.patterns {
        if p.name.trim().is_empty() {
            errs.push("a pattern has an empty name".into());
        }
        if !names.insert(p.name.as_str()) {
            errs.push(format!("pattern name \"{}\" is used twice", p.name));
        }
        if p.length_steps < 1 || p.length_steps > MAX_PATTERN_STEPS as i64 {
            errs.push(format!("pattern \"{}\": length_steps {} must be 1–{MAX_PATTERN_STEPS}", p.name, p.length_steps));
        }
        total_notes += p.notes.len();
        for (i, n) in p.notes.iter().enumerate() {
            let at = format!("pattern \"{}\" note #{}", p.name, i + 1);
            if !ids.contains(n.inst.as_str()) {
                errs.push(format!("{at}: unknown instrument id \"{}\"", n.inst));
            }
            if n.step < 0 || n.step >= p.length_steps {
                errs.push(format!("{at}: step {} is out of range 0–{}", n.step, p.length_steps - 1));
            }
            if let Some(pitch) = n.pitch {
                if pitch < PITCH_MIN as i64 || pitch > PITCH_MAX as i64 {
                    errs.push(format!("{at}: pitch {pitch} is out of range {PITCH_MIN}–{PITCH_MAX} (C0–B8)"));
                }
            }
            if let Some(len) = n.length_steps {
                if len < 1 || n.step + len > p.length_steps {
                    errs.push(format!("{at}: length_steps {len} must be ≥ 1 and end within the pattern"));
                }
            }
            if !n.velocity.is_finite() || n.velocity < 0.0 {
                errs.push(format!("{at}: negative or invalid velocity {}", n.velocity));
            } else if n.velocity > 1.0 {
                errs.push(format!("{at}: velocity {} is above 1.0", n.velocity));
            }
        }
    }
    if total_notes > MAX_NOTES {
        errs.push(format!("too many notes ({total_notes} > {MAX_NOTES})"));
    }
    if a.arrangement.is_empty() {
        errs.push("the arrangement is empty".into());
    }
    for (i, item) in a.arrangement.iter().enumerate() {
        let at = format!("arrangement entry #{}", i + 1);
        if !names.contains(item.pattern.as_str()) {
            errs.push(format!("{at}: unknown pattern \"{}\"", item.pattern));
        }
        if item.start_bar < 0 || item.start_bar > MAX_BARS {
            errs.push(format!("{at}: start_bar {} must be 0–{MAX_BARS}", item.start_bar));
        }
        if item.repeat < 1 || item.repeat > MAX_BARS {
            errs.push(format!("{at}: repeat {} must be 1–{MAX_BARS}", item.repeat));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SPEC_EXAMPLE: &str = r#"{
      "bpm": 128, "swing": 0.0,
      "instruments": [
        {"id": "kick", "type": "synth", "preset": "kick"},
        {"id": "keys", "type": "synth", "preset": "pluck"},
        {"id": "vox", "type": "sampler", "file": "samples/vox.wav"}
      ],
      "patterns": [
        {"name": "A", "length_steps": 16, "notes": [
          {"inst": "kick", "step": 0, "velocity": 1.0},
          {"inst": "keys", "pitch": 60, "step": 0, "length_steps": 8, "velocity": 0.8}
        ]}
      ],
      "arrangement": [ {"pattern": "A", "start_bar": 0, "repeat": 4} ]
    }"#;

    #[test]
    fn spec_example_is_valid() {
        let a = parse_response(SPEC_EXAMPLE).unwrap();
        validate(&a).unwrap();
    }

    #[test]
    fn fenced_and_prose_wrapped() {
        let t = format!("Here you go:\n```json\n{SPEC_EXAMPLE}\n```\nEnjoy!");
        assert!(parse_response(&t).is_ok());
    }

    fn errs_for(mutate: impl FnOnce(&mut Arrangement)) -> Vec<String> {
        let mut a = parse_response(SPEC_EXAMPLE).unwrap();
        mutate(&mut a);
        validate(&a).unwrap_err()
    }

    #[test]
    fn rejects_each_rule() {
        assert!(errs_for(|a| a.bpm = 1500.0)[0].contains("bpm"));
        assert!(errs_for(|a| a.bpm = 19.9)[0].contains("bpm"));
        assert!(errs_for(|a| a.patterns[0].notes[0].inst = "ghost".into())[0].contains("unknown instrument"));
        assert!(errs_for(|a| a.patterns[0].notes[0].step = 16)[0].contains("out of range"));
        assert!(errs_for(|a| a.patterns[0].notes[0].step = -1)[0].contains("out of range"));
        assert!(errs_for(|a| a.patterns[0].notes[1].pitch = Some(127))[0].contains("pitch"));
        assert!(errs_for(|a| a.patterns[0].notes[1].length_steps = Some(20))[0].contains("length_steps"));
        assert!(errs_for(|a| a.patterns[0].notes[0].velocity = -0.1)[0].contains("negative"));
        assert!(errs_for(|a| a.arrangement[0].pattern = "Z".into())[0].contains("unknown pattern"));
        assert!(errs_for(|a| a.instruments[0].preset = Some("theremin".into()))[0].contains("unknown preset"));
        assert!(errs_for(|a| a.instruments[1].id = "kick".into()).iter().any(|e| e.contains("twice")));
    }

    #[test]
    fn malformed_json_is_readable() {
        for bad in ["", "no json here", "{\"bpm\": }", "{\"bpm\": 120}", "[1,2,3]", "{\"bpm\":\"fast\",\"instruments\":[],\"patterns\":[],\"arrangement\":[]}"] {
            let e = parse_response(bad).unwrap_err();
            assert!(e.starts_with("The AI"), "{e}");
        }
    }
}
