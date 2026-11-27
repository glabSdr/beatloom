//! Prints the audio output devices Beatloom can use.
fn main() {
    let devices = beatloom_core::list_output_devices();
    if devices.is_empty() {
        println!("no output devices found");
    }
    for d in devices {
        println!("{d}");
    }
}
