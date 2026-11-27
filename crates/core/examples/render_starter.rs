//! Renders the starter project to `starter.wav` and prints its peak level.
use beatloom_core::render::{export_wav, BitDepth};
use beatloom_core::{Project, SampleLibrary};

fn main() {
    let p = Project::starter();
    let out = std::env::args().nth(1).unwrap_or_else(|| "starter.wav".into());
    let secs = export_wav(&p, None, &SampleLibrary::default(), out.as_ref(), BitDepth::Sixteen, &|_| {}, None).expect("export");
    let s = beatloom_core::sample::decode_file(out.as_ref()).unwrap();
    let peak = s.data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    println!("wrote {out}: {secs:.3} s, peak {peak:.3}");
}
