//! Manual check for real input hardware: lists the input devices, then records 5 seconds from the
//! default input to `take.wav` in the current directory and prints the level and the xrun count.
//!
//! `cargo run -p beatloom-core --example record_input`

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn main() {
    let devices = beatloom_core::list_input_devices();
    if devices.is_empty() {
        println!("No input device found.");
        return;
    }
    for d in &devices {
        println!("{}{} — {} ch @ {} Hz", if d.is_default { "* " } else { "  " }, d.name, d.channels, d.sample_rate);
    }
    let src = match beatloom_core::open_input_source(None, 0, true) {
        Ok(s) => s,
        Err(e) => {
            println!("Cannot open the default input: {e}");
            return;
        }
    };
    println!("Recording 5 s from {}…", src.name());
    let rec = beatloom_core::record::Recorder::start(src, std::path::Path::new("take.wav"), Arc::new(AtomicBool::new(true)), None).expect("start");
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let pk = rec.stats().take_peak();
        let db = beatloom_core::record::peak_dbfs(pk).map_or("-inf".to_string(), |d| format!("{d:.1}"));
        print!("\rlevel {db:>6} dBFS  {:.1} s   ", rec.elapsed_secs());
        use std::io::Write;
        let _ = std::io::stdout().flush();
        if rec.source_lost() {
            println!("\ninput device lost");
            break;
        }
    }
    match rec.stop() {
        Ok(t) => println!("\nSaved take.wav: {:.2} s, {} Hz, {} ch, {} xruns, clipped: {}", t.duration_secs(), t.sample_rate, t.channels, t.xruns, t.clipped),
        Err(e) => println!("\nFailed: {e}"),
    }
}
