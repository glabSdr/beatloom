//! M2: sequencer + offline render tests (acceptance criteria, determinism, golden files, edge cases).

use beatloom_core::model::*;
use beatloom_core::render::{export_wav, render_project, wav_bytes, BitDepth, EXPORT_SAMPLE_RATE};
use beatloom_core::sample::decode_file;
use beatloom_core::SampleLibrary;

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("beatloom-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn four_bar_project(bpm: f64) -> Project {
    let mut p = Project::starter();
    p.bpm = bpm;
    p.playlist.clips = vec![Clip { pattern: 1, track: 0, start_bar: 0, offset: 0, repeat: 4, ..Clip::default() }];
    p
}

#[test]
fn acceptance_four_bars_at_128_bpm_duration() {
    let p = four_bar_project(128.0);
    let path = tmpdir("accept").join("four_bars.wav");
    let secs = export_wav(&p, None, &SampleLibrary::default(), &path, BitDepth::Sixteen, &|_| {}, None).unwrap();
    let expected = 4.0 * 4.0 * 60.0 / 128.0;
    assert!((secs - expected).abs() <= 0.010, "{secs} vs {expected}");
    let r = hound::WavReader::open(&path).unwrap();
    assert_eq!(r.spec().sample_rate, 44_100);
    assert_eq!(r.spec().bits_per_sample, 16);
    let dur = r.duration() as f64 / 44_100.0;
    assert!((dur - expected).abs() <= 0.010, "file duration {dur}");
}

#[test]
fn export_24_bit_readable() {
    let p = four_bar_project(140.0);
    let path = tmpdir("24").join("out 24bit ✓.wav");
    export_wav(&p, None, &SampleLibrary::default(), &path, BitDepth::TwentyFour, &|_| {}, None).unwrap();
    let s = decode_file(&path).unwrap();
    assert_eq!(s.channels, 2);
    assert!(s.data.iter().any(|v| v.abs() > 0.05));
}

#[test]
fn deterministic_bit_identical_render() {
    let mut p = four_bar_project(128.0);
    p.swing = 0.37;
    let lib = SampleLibrary::default();
    let a = wav_bytes(&render_project(&p, None, &lib, EXPORT_SAMPLE_RATE), EXPORT_SAMPLE_RATE, BitDepth::TwentyFour);
    let b = wav_bytes(&render_project(&p, None, &lib, EXPORT_SAMPLE_RATE), EXPORT_SAMPLE_RATE, BitDepth::TwentyFour);
    assert_eq!(a, b);
    // And through a JSON round-trip (same project *file*).
    let q = Project::from_json(&p.to_json()).unwrap();
    let c = wav_bytes(&render_project(&q, None, &lib, EXPORT_SAMPLE_RATE), EXPORT_SAMPLE_RATE, BitDepth::TwentyFour);
    assert_eq!(a, c);
}

/// Per-16th RMS (left channel), rounded — tolerant of last-ulp libm differences across OSes.
fn rms_profile(audio: &[f32], bpm: f64) -> Vec<f64> {
    let frames_per_16th = (EXPORT_SAMPLE_RATE as f64 * 60.0 / bpm / 4.0) as usize;
    let left: Vec<f32> = audio.iter().step_by(2).copied().collect();
    left.chunks(frames_per_16th)
        .map(|c| {
            let r = (c.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt();
            (r * 1e4).round() / 1e4
        })
        .collect()
}

fn golden(name: &str, actual: Vec<f64>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    if std::env::var_os("BEATLOOM_BLESS").is_some() || !path.exists() {
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap()).unwrap();
        eprintln!("golden written: {}", path.display());
        return;
    }
    let expected: Vec<f64> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(expected.len(), actual.len(), "{name}: length changed");
    for (i, (e, a)) in expected.iter().zip(&actual).enumerate() {
        assert!((e - a).abs() <= 2e-3, "{name}: 16th #{i}: expected {e}, got {a} (re-bless with BEATLOOM_BLESS=1 if intended)");
    }
}

#[test]
fn golden_starter_song() {
    let p = Project::starter();
    let audio = render_project(&p, None, &SampleLibrary::default(), EXPORT_SAMPLE_RATE);
    golden("starter_song", rms_profile(&audio, p.bpm));
}

#[test]
fn golden_swing_all_presets() {
    let mut p = Project::empty();
    p.bpm = 100.0;
    p.swing = 0.5;
    for (i, preset) in SynthPreset::ALL.into_iter().enumerate() {
        let id = p.add_channel(|id| Channel::synth(id, preset.label(), preset));
        p.patterns[0].set_step(id, i as u32, Step { on: true, velocity: 0.8, ..Step::default() });
        p.patterns[0].notes.push(Note { channel: id, pitch: 48 + i as u8, start: (i as u32) * 24 + 12, length: 18, velocity: 0.6, ..Note::default() });
    }
    let audio = render_project(&p, None, &SampleLibrary::default(), EXPORT_SAMPLE_RATE);
    golden("swing_all_presets", rms_profile(&audio, p.bpm));
}

#[test]
fn empty_project_exports_one_silent_bar() {
    let p = Project::empty();
    let audio = render_project(&p, None, &SampleLibrary::default(), EXPORT_SAMPLE_RATE);
    assert_eq!(audio.len(), 2 * (EXPORT_SAMPLE_RATE as usize * 2)); // 1 bar @120 = 2 s
    assert!(audio.iter().all(|v| *v == 0.0));
}

#[test]
fn single_channel_pattern_mode_export() {
    let mut p = Project::empty();
    let k = p.add_channel(|id| Channel::synth(id, "k", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let audio = render_project(&p, Some(1), &SampleLibrary::default(), EXPORT_SAMPLE_RATE);
    assert!(audio.iter().any(|v| v.abs() > 0.3));
}

#[test]
fn bpm_extremes() {
    for bpm in [20.0, 999.0] {
        let p = four_bar_project(bpm);
        let audio = render_project(&p, None, &SampleLibrary::default(), EXPORT_SAMPLE_RATE);
        let secs = audio.len() as f64 / 2.0 / EXPORT_SAMPLE_RATE as f64;
        let expected = 16.0 * 60.0 / bpm;
        assert!((secs - expected).abs() < 0.010, "{bpm}: {secs}");
        assert!(audio.iter().all(|v| v.is_finite()));
    }
}

fn write_test_wav(path: &std::path::Path, sr: u32, secs: f64) {
    let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    let n = (sr as f64 * secs) as usize;
    for i in 0..n {
        w.write_sample(((i as f64 * 0.03).sin() * 12_000.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

#[test]
fn short_and_ten_minute_samples_with_rate_mismatch() {
    let dir = tmpdir("long");
    write_test_wav(&dir.join("short 0.5s.wav"), 48_000, 0.5);
    write_test_wav(&dir.join("ten minutes 🎵.wav"), 8_000, 600.0);
    let mut p = Project::empty();
    p.bpm = 999.0;
    let a = p.add_channel(|id| Channel::sampler(id, "short", "short 0.5s.wav"));
    let b = p.add_channel(|id| Channel::sampler(id, "long", "ten minutes 🎵.wav"));
    p.patterns[0].set_step(a, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    p.patterns[0].set_step(b, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let mut lib = SampleLibrary::new(Some(dir.clone()));
    assert!(lib.resolve_project(&mut p).is_empty());
    let long = lib.get("ten minutes 🎵.wav").unwrap();
    assert!((long.duration_secs() - 600.0).abs() < 1e-6);
    let audio = render_project(&p, None, &lib, EXPORT_SAMPLE_RATE);
    assert!(audio.iter().any(|v| v.abs() > 0.1));
}

#[test]
fn missing_sample_project_still_renders() {
    let mut p = Project::starter();
    let v = p.add_channel(|id| Channel::sampler(id, "Vox", "gone/🎤 vox.wav"));
    p.patterns[0].set_step(v, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let dir = tmpdir("missing");
    let path = dir.join("proj.json");
    p.save(&path).unwrap();
    let mut loaded = Project::load(&path).unwrap();
    let mut lib = SampleLibrary::new(Some(dir));
    let warnings = lib.resolve_project(&mut loaded);
    assert_eq!(warnings.len(), 1);
    assert!(loaded.channel(v).unwrap().missing);
    let audio = render_project(&loaded, None, &lib, EXPORT_SAMPLE_RATE);
    assert!(!audio.is_empty());
}

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// gap-28: MP3, OGG (Vorbis) and FLAC decode to the right rate, channel count,
/// duration and pitch (fixtures: 0.5 s, 440 Hz sine, see tests/fixtures/README.md).
#[test]
fn decodes_mp3_ogg_flac_fixtures() {
    for (file, rate, channels) in [
        ("tone440_mono_44k.mp3", 44_100u32, 1usize),
        ("tone440_mono_22k.ogg", 22_050, 1),
        ("tone440_stereo_48k.flac", 48_000, 2),
    ] {
        let s = decode_file(&fixtures().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(s.sample_rate, rate, "{file}: sample rate");
        assert_eq!(s.channels, channels, "{file}: channels");
        // Lossy codecs add encoder delay/padding: allow 60 ms.
        assert!((s.duration_secs() - 0.5).abs() < 0.06, "{file}: duration {}", s.duration_secs());
        let left: Vec<f32> = (0..s.frames()).map(|i| s.frame(i).0).collect();
        let peak = left.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05 && peak <= 1.0, "{file}: peak {peak}");
        // 440 Hz → 880 zero crossings per second. Measure the middle 80 %: lossy
        // encoders pad the ends with near-silent noise that adds spurious crossings.
        let body = &left[left.len() / 10..left.len() * 9 / 10];
        let zc = body.windows(2).filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0)).count() as f64;
        let hz = zc / 2.0 / (body.len() as f64 / s.sample_rate as f64);
        assert!((hz - 440.0).abs() < 25.0, "{file}: estimated {hz} Hz");
    }
}

/// gap-28: each compressed format plays through a sampler channel end to end.
#[test]
fn sampler_channels_play_mp3_ogg_flac() {
    let mut p = Project::empty();
    let names = ["tone440_mono_44k.mp3", "tone440_mono_22k.ogg", "tone440_stereo_48k.flac"];
    for (i, f) in names.iter().enumerate() {
        let id = p.add_channel(|id| Channel::sampler(id, *f, *f));
        p.patterns[0].set_step(id, (i * 4) as u32, Step { on: true, velocity: 1.0, ..Step::default() });
    }
    let mut lib = SampleLibrary::new(Some(fixtures()));
    assert!(lib.resolve_project(&mut p).is_empty(), "all three load");
    assert!(p.channels.iter().all(|c| !c.missing));
    let audio = render_project(&p, None, &lib, EXPORT_SAMPLE_RATE);
    // 120 BPM: a beat is 0.5 s. Each beat window must contain that channel's tone.
    let beat = EXPORT_SAMPLE_RATE as usize / 2;
    for i in 0..3 {
        let w = &audio[2 * i * beat..2 * (i * beat + beat / 2)];
        assert!(w.iter().any(|v| v.abs() > 0.05), "{} silent", names[i]);
    }
}

/// B17: export can be cancelled mid-render; nothing is written.
#[test]
fn export_cancel_mid_render_writes_nothing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let p = four_bar_project(60.0); // 16 s of audio → many progress callbacks
    let dir = tmpdir("cancel");
    let path = dir.join("cancelled.wav");
    let _ = std::fs::remove_file(&path);
    let cancel = AtomicBool::new(false);
    let calls = std::cell::Cell::new(0u32);
    let progress = |f: f32| {
        calls.set(calls.get() + 1);
        if f > 0.0 {
            cancel.store(true, Ordering::Relaxed); // user presses "Cancel render" mid-way
        }
    };
    let r = export_wav(&p, None, &SampleLibrary::default(), &path, BitDepth::Sixteen, &progress, Some(&cancel));
    assert_eq!(r, Err("export cancelled".to_string()));
    assert!(calls.get() >= 2, "cancel happened after rendering started");
    assert!(!path.exists(), "no partial file left behind");
    // Not cancelled → the same call succeeds.
    let ok = AtomicBool::new(false);
    assert!(export_wav(&p, None, &SampleLibrary::default(), &path, BitDepth::Sixteen, &|_| {}, Some(&ok)).is_ok());
    assert!(path.exists());
}

/// One bar at 120 BPM (2 s) with a pad note in the last beat: its 0.8 s release runs past the end.
fn tail_project() -> Project {
    let mut p = Project::empty();
    let pad = p.add_channel(|id| Channel::synth(id, "pad", SynthPreset::Pad));
    p.patterns[0].notes.push(Note { channel: pad, pitch: 60, start: 288, length: 96, velocity: 1.0, ..Note::default() });
    p
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// gap-68: export tail modes (FL "Exporting Audio & MIDI" › Project type › Tail).
#[test]
fn export_tail_cut_leave_wrap() {
    use beatloom_core::render::{render_project_with, ExportOptions, TailMode, MAX_TAIL_SECS};
    let p = tail_project();
    let lib = SampleLibrary::default();
    let sr = EXPORT_SAMPLE_RATE as usize;
    let song = 2 * sr; // stereo frames → interleaved samples = 2 × frames
    let opts = |tail| ExportOptions { tail, ..ExportOptions::default() };
    let cut = render_project_with(&p, None, &lib, &opts(TailMode::Cut));
    let leave = render_project_with(&p, None, &lib, &opts(TailMode::Leave));
    let wrap = render_project_with(&p, None, &lib, &opts(TailMode::Wrap));
    // Cut: exact song length (the acceptance criterion's default).
    assert_eq!(cut.len(), 2 * song);
    assert!(rms(&cut[cut.len() - 2000..]) > 0.01, "pad still sounding when cut");
    // Leave: the release rings out after the song end, then stops.
    assert!(leave.len() > cut.len(), "tail appended");
    assert!(leave.len() <= cut.len() + 2 * (MAX_TAIL_SECS as usize * sr), "tail is capped");
    assert_eq!(&leave[..cut.len()], &cut[..], "song part identical");
    assert!(rms(&leave[cut.len()..cut.len() + 4000]) > 0.01, "tail is audible");
    assert!(leave[leave.len() - 200..].iter().all(|v| v.abs() < 1e-3), "tail ends in silence");
    // Wrap: song length, with the tail mixed into the start (seamless loop).
    assert_eq!(wrap.len(), cut.len());
    assert!(rms(&cut[..4000]) < 1e-6, "song start is silent without wrap");
    assert!(rms(&wrap[..4000]) > 0.01, "wrapped tail sounds at the start");
    let tail = &leave[cut.len()..];
    for i in 0..tail.len().min(cut.len()) {
        assert!((wrap[i] - (cut[i] + tail[i])).abs() < 1e-6, "wrap = song + tail at sample {i}");
    }
    // Default stays Cut; an empty project has no tail to leave.
    assert_eq!(ExportOptions::default().tail, TailMode::Cut);
    let e = render_project_with(&Project::empty(), None, &lib, &opts(TailMode::Leave));
    assert_eq!(e.len(), 2 * song);
}

/// gap-64: 32-bit float WAV and selectable export sample rates.
#[test]
fn export_float32_and_sample_rates() {
    use beatloom_core::render::{export_wav_with, render_song_with, ExportOptions, TailMode, EXPORT_RATES};
    let p = four_bar_project(128.0);
    let lib = SampleLibrary::default();
    let dir = tmpdir("rates");
    assert_eq!(EXPORT_RATES, [44_100, 48_000, 88_200, 96_000]);
    assert_eq!(ExportOptions::default().sample_rate, EXPORT_SAMPLE_RATE);
    // 32-bit float: header says float, samples are the renderer's f32 values exactly.
    let path = dir.join("float.wav");
    let opts = ExportOptions { depth: BitDepth::Float32, ..ExportOptions::default() };
    export_wav_with(&p, None, &lib, &path, &opts, &|_| {}, None).unwrap();
    let mut r = hound::WavReader::open(&path).unwrap();
    assert_eq!((r.spec().sample_format, r.spec().bits_per_sample), (hound::SampleFormat::Float, 32));
    let written: Vec<f32> = r.samples::<f32>().map(|s| s.unwrap()).collect();
    let song = beatloom_core::compile_for_export(&p, None, &lib);
    let rendered = render_song_with(song, EXPORT_SAMPLE_RATE, TailMode::Cut, &|_| {}, None).unwrap();
    assert_eq!(written, rendered, "float export is lossless");
    // Every rate keeps the exact 7.5 s duration (4 bars @ 128 BPM) and writes its rate.
    for rate in EXPORT_RATES {
        let path = dir.join(format!("r{rate}.wav"));
        let secs = export_wav_with(&p, None, &lib, &path, &ExportOptions { sample_rate: rate, ..ExportOptions::default() }, &|_| {}, None).unwrap();
        assert!((secs - 7.5).abs() <= 0.010, "{rate}: {secs}");
        let r = hound::WavReader::open(&path).unwrap();
        assert_eq!(r.spec().sample_rate, rate);
        assert!((r.duration() as f64 / rate as f64 - 7.5).abs() <= 0.010);
    }
    // Unsupported rates are refused before anything is written.
    let bad = dir.join("bad.wav");
    let e = export_wav_with(&p, None, &lib, &bad, &ExportOptions { sample_rate: 12_345, ..ExportOptions::default() }, &|_| {}, None);
    assert!(e.is_err() && !bad.exists());
}

/// gap-65: FLAC export (in-house encoder) decodes back to exactly the quantised render.
#[test]
fn export_flac_lossless_roundtrip() {
    use beatloom_core::render::{export_wav_with, render_song_with, ExportFormat, ExportOptions, TailMode};
    let p = four_bar_project(128.0);
    let lib = SampleLibrary::default();
    let dir = tmpdir("flac");
    let song = beatloom_core::compile_for_export(&p, None, &lib);
    let rendered = render_song_with(song, EXPORT_SAMPLE_RATE, TailMode::Cut, &|_| {}, None).unwrap();
    for (depth, bits) in [(BitDepth::Sixteen, 16), (BitDepth::TwentyFour, 24)] {
        let path = dir.join(format!("song{bits}.flac"));
        let opts = ExportOptions { depth, format: ExportFormat::Flac, ..ExportOptions::default() };
        let secs = export_wav_with(&p, None, &lib, &path, &opts, &|_| {}, None).unwrap();
        assert!((secs - 7.5).abs() <= 0.010);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"fLaC");
        let d = decode_file(&path).unwrap();
        assert_eq!((d.sample_rate, d.channels, d.frames()), (EXPORT_SAMPLE_RATE, 2, rendered.len() / 2));
        let max = ((1i64 << (bits - 1)) - 1) as f32;
        let scale = (1i64 << (bits - 1)) as f32; // decoders normalise by 2^(bits-1)
        for (i, (&want, &got)) in rendered.iter().zip(d.data.iter()).enumerate() {
            let q = (want.clamp(-1.0, 1.0) * max).round() / scale;
            assert!((q - got).abs() < 1e-7, "{bits}-bit sample {i}: wrote {q}, decoded {got}");
        }
        // Lossless compression actually compresses (the song has long quiet tails).
        let wav_size = 44 + rendered.len() * (bits as usize / 8);
        assert!(bytes.len() < wav_size * 9 / 10, "{bits}-bit: flac {} vs wav {wav_size}", bytes.len());
    }
    // FLAC is integer-only (FL: "FLAC: 16 or 24 bit").
    let bad = dir.join("float.flac");
    let opts = ExportOptions { depth: BitDepth::Float32, format: ExportFormat::Flac, ..ExportOptions::default() };
    assert!(export_wav_with(&p, None, &lib, &bad, &opts, &|_| {}, None).is_err() && !bad.exists());
}

/// gap-67: stems — one file per audible channel (FL "Split Mixer Tracks" analogue; Beatloom has no mixer).
#[test]
fn export_stems_per_channel_sum_to_mix() {
    use beatloom_core::render::{export_stems, ExportOptions};
    let mut p = four_bar_project(128.0);
    p.master_volume = 0.25; // keep the mix below the soft-clip knee so stems add up exactly
    let muted = p.channels[1].id;
    p.channel_mut(muted).unwrap().mute = true;
    let dir = tmpdir("stems");
    let lib = SampleLibrary::default();
    let files = export_stems(&p, None, &lib, &dir, "My Song", true, &ExportOptions::default(), &|_| {}, None).unwrap();
    let names: Vec<String> = files.iter().map(|f| f.file_name().unwrap().to_string_lossy().to_string()).collect();
    // Starter: Kick, Clap (muted), Closed Hat, Bass, Keys (no content) → 3 stems + master.
    assert_eq!(names, vec!["My Song - Master.wav", "My Song - 1 Kick.wav", "My Song - 3 Closed Hat.wav", "My Song - 4 Bass.wav"]);
    let read = |f: &std::path::Path| -> Vec<f32> { hound::WavReader::open(f).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect() };
    let master = read(&files[0]);
    let mut sum = vec![0.0f32; master.len()];
    for f in &files[1..] {
        let st = read(f);
        assert_eq!(st.len(), master.len(), "stems are sample-aligned and equally long");
        for (a, b) in sum.iter_mut().zip(st) {
            *a += b;
        }
    }
    let worst = sum.iter().zip(&master).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 4.0 / 32768.0, "stems sum to the master within rounding: {worst}");
    // Without the master option only stems are written.
    let dir2 = tmpdir("stems2");
    assert_eq!(export_stems(&p, None, &lib, &dir2, "x", false, &ExportOptions::default(), &|_| {}, None).unwrap().len(), 3);
}

/// gap-63: zipped project — the archive carries the project and its samples (FL "FL Studio project files" › .zip).
#[test]
fn zipped_project_roundtrip_and_zip_slip_guard() {
    use beatloom_core::library::{load_project_zip, save_project_zip};
    let dir = tmpdir("zip");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    write_test_wav(&src.join("🥁 kick ü.wav"), 44_100, 0.25);
    let mut p = Project::starter();
    let k = p.add_channel(|id| Channel::sampler(id, "Kick sample", src.join("🥁 kick ü.wav").display().to_string()));
    let gone = p.add_channel(|id| Channel::sampler(id, "Gone", "nowhere/missing.wav"));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    let lib = SampleLibrary::new(Some(src.clone()));
    let zip = dir.join("song.zip");
    let warnings = save_project_zip(&p, &lib, &zip).unwrap();
    assert_eq!(warnings.len(), 1, "the missing sample is reported: {warnings:?}");
    let bytes = std::fs::read(&zip).unwrap();
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    // Move the original away: the zip must be self-contained.
    std::fs::rename(&src, dir.join("moved")).unwrap();
    let out = dir.join("opened");
    let (mut q, base) = load_project_zip(&zip, &out).unwrap();
    assert_eq!(q.channels.len(), p.channels.len());
    let path = q.channel(k).unwrap().sample_path().unwrap().to_string();
    assert!(path.starts_with("samples/"), "rewritten to a relative path inside the archive: {path}");
    let mut lib2 = SampleLibrary::new(Some(base));
    let w = lib2.resolve_project(&mut q);
    assert!(!q.channel(k).unwrap().missing, "bundled sample loads");
    assert!(q.channel(gone).unwrap().missing && w.len() == 1, "missing stays missing");
    let a = decode_file(&dir.join("moved").join("🥁 kick ü.wav")).unwrap();
    assert_eq!(lib2.get(&path).unwrap().data, a.data, "bit-identical sample");
    // A hostile archive that tries to write outside the target folder is refused.
    let evil = dir.join("evil.zip");
    std::fs::write(&evil, beatloom_core::library::zip_stored(&[("../escape.txt", b"x".as_slice())])).unwrap();
    assert!(load_project_zip(&evil, &dir.join("evil_out")).is_err());
    assert!(!dir.join("escape.txt").exists());
}
