//! Acceptance: malformed AI JSON → readable error, project unchanged.

use beatloom_ai::{apply_arrangement, generate_arrangement, AiSettings, HttpResponse, Transport};
use beatloom_core::Project;
use serde_json::{json, Value};

struct Reply(String);

impl Transport for Reply {
    fn post_json(&self, _: &str, _: &[(&str, String)], _: &Value) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status: 200, body: json!({"content": [{"type": "text", "text": self.0}], "stop_reason": "end_turn"}).to_string(), retry_after: None })
    }
}

fn settings() -> AiSettings {
    AiSettings { api_key: "k".into(), ..AiSettings::default() }
}

#[test]
fn malformed_json_gives_readable_error_and_no_change() {
    let project = Project::starter();
    let before = project.clone();
    for bad in [
        "Sorry, I can't do JSON today.",
        "{\"bpm\": 128, \"instruments\": [",
        r#"{"bpm": 128, "swing": 0, "instruments": [{"id":"k","type":"synth","preset":"kick"}],
            "patterns": [{"name":"A","length_steps":16,"notes":[{"inst":"nobody","step":0,"velocity":1}]}],
            "arrangement": [{"pattern":"A","start_bar":0,"repeat":1}]}"#,
        r#"{"bpm": 5, "swing": 0, "instruments": [{"id":"k","type":"synth","preset":"kick"}],
            "patterns": [{"name":"A","length_steps":16,"notes":[{"inst":"k","step":99,"velocity":-1}]}],
            "arrangement": [{"pattern":"A","start_bar":0,"repeat":1}]}"#,
    ] {
        let err = generate_arrangement(&settings(), "song", &Reply(bad.into())).unwrap_err();
        assert!(err.starts_with("The AI"), "{err}");
        assert!(!err.contains("panicked"));
    }
    assert_eq!(project, before);
}

#[test]
fn valid_reply_loads_as_new_patterns() {
    let good = r#"{"bpm": 140, "swing": 0.1,
      "instruments": [{"id":"kick","type":"synth","preset":"kick"},{"id":"bass","type":"synth","preset":"bass"}],
      "patterns": [{"name":"Verse","length_steps":16,"notes":[
          {"inst":"kick","step":0,"velocity":1},{"inst":"kick","step":8,"velocity":1},
          {"inst":"bass","pitch":40,"step":0,"length_steps":4,"velocity":0.9}]}],
      "arrangement": [{"pattern":"Verse","start_bar":0,"repeat":8}]}"#;
    let arr = generate_arrangement(&settings(), "song", &Reply(good.into())).unwrap();
    let base = Project::empty();
    let p = apply_arrangement(&base, &arr, &|f| f.to_string()).unwrap();
    assert_eq!(p.song_bars(), 8);
    assert!(p.patterns.iter().any(|x| x.name == "Verse"));
    // And it renders.
    let audio = beatloom_core::render::render_project(&p, None, &beatloom_core::SampleLibrary::default(), 44_100);
    assert!(audio.iter().any(|v| v.abs() > 0.1));
}
