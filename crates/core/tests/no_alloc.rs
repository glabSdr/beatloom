//! The realtime rule, checked mechanically: a counting global allocator watches the callback
//! thread while it runs `CaptureSink::push` (input callback) and `Engine::render` with audio
//! items, count-in, recording, monitoring, seeks, loop wraps and song swaps (output callback).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use beatloom_core::compile::{compile, PlayMode};
use beatloom_core::engine::{Command, Engine};
use beatloom_core::items::secs;
use beatloom_core::model::*;
use beatloom_core::record::{CaptureSink, InputHandle, InputSource, Recorder, TakeTarget};
use beatloom_core::sample::SampleData;
use beatloom_core::spsc::sample_ring;
use beatloom_core::SampleLibrary;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if WATCH.with(|w| w.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn watched<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.load(Ordering::Relaxed);
    WATCH.with(|w| w.set(true));
    let r = f();
    WATCH.with(|w| w.set(false));
    (r, ALLOCS.load(Ordering::Relaxed) - before)
}

/// Input source that hands its sink to the test so the test thread plays "callback".
struct Handoff(Arc<Mutex<Option<CaptureSink>>>);
struct Alive;
impl InputHandle for Alive {
    fn is_alive(&self) -> bool {
        true
    }
}
impl InputSource for Handoff {
    fn name(&self) -> String {
        "handoff".into()
    }
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn channels(&self) -> usize {
        2
    }
    fn start(self: Box<Self>, sink: CaptureSink) -> Result<Box<dyn InputHandle>, String> {
        *self.0.lock().unwrap() = Some(sink);
        Ok(Box::new(Alive))
    }
}

#[test]
fn input_callback_and_render_never_allocate() {
    // The counter itself works (otherwise the zeros below would prove nothing).
    let (v, n) = watched(|| vec![1u8; 16]);
    assert!(n >= 1 && v.len() == 16);
    drop(v);
    // --- input callback ---
    let slot = Arc::new(Mutex::new(None));
    let gate = Arc::new(AtomicBool::new(true));
    let (mon_tx, mon_rx) = sample_ring(48_000);
    let rec = Recorder::start_to(Box::new(Handoff(slot.clone())), TakeTarget::Custom(Box::new(std::io::Cursor::new(Vec::new()))), gate, Some(mon_tx)).unwrap();
    let mut sink = slot.lock().unwrap().take().unwrap();
    let block = vec![0.25f32; 512 * 2];
    let ((), n) = watched(|| {
        for _ in 0..2000 {
            sink.push(&block);
        }
    });
    assert_eq!(n, 0, "CaptureSink::push allocated {n} times");
    drop(sink);
    let _ = rec.stop();

    // --- output callback ---
    let sr = 44_100;
    let mut p = Project::empty();
    p.bpm = 120.0;
    let k = p.add_channel(|id| Channel::synth(id, "kick", SynthPreset::Kick));
    p.patterns[0].set_step(k, 0, Step { on: true, velocity: 1.0, ..Step::default() });
    // A string-model (guitar) channel plays in every song too.
    let g = p.add_channel(|id| Channel::string_model(id, "gtr", beatloom_core::stringmodel::StringPatch::default()));
    for i in [2, 6, 7, 11] {
        p.patterns[0].set_step(g, i, Step { on: true, velocity: 0.8, ..Step::default() });
    }
    p.playlist.clips.push(Clip { pattern: 1, repeat: 4, ..Clip::default() });
    p.playlist.loop_region = Some(LoopRegion { start_bar: 0, end_bar: 2 });
    let mut lib = SampleLibrary::default();
    lib.insert("a.wav", Arc::new(SampleData::mono(vec![0.1; 48_000], 48_000)));
    let src = p.add_asset("a.wav", "a", secs(1.0));
    for i in 0..600u64 {
        let id = p.add_item(src, (i % 8) as u32, i * secs(0.01), secs(0.5));
        p.set_item_fades(id, secs(0.05), secs(0.05));
        if i % 3 == 0 {
            p.toggle_item_loop(id);
        }
    }
    // Effect chains: track and master. Successive songs keep, re-order and add effects, so the
    // engine's state adoption and the preparation of fresh instances run inside the watch.
    use beatloom_core::fx::{lookup, EffectInstance, TrackFx};
    let fx = |ids: &[&str]| TrackFx { enabled: true, chain: ids.iter().map(|id| EffectInstance::new(lookup(id).unwrap())).collect() };
    let variants = [
        (fx(&["eq3", "delay", "reverb"]), fx(&["compressor"])),
        (fx(&["delay", "eq3", "reverb", "chorus"]), fx(&["compressor", "gain_pan"])),
        (TrackFx { enabled: false, ..fx(&["delay", "eq3", "reverb", "chorus"]) }, fx(&["gain_pan"])),
    ];
    let (mut engine, mut ctrl) = Engine::new(sr);
    // Commands are built (allocated) on the UI side, before the watch.
    let songs: Vec<Box<_>> = variants
        .iter()
        .map(|(t, m)| {
            let mut q = p.clone();
            q.playlist.fx.insert(0, t.clone());
            q.playlist.fx.insert(3, fx(&["distortion", "filter", "overdrive"]));
            q.master_fx = m.clone();
            Box::new(compile(&q, PlayMode::Song, &lib))
        })
        .collect();
    let mut buf = vec![0.0f32; 256 * 2];
    let mut cmds = vec![Command::Play, Command::Seek(100.0), Command::SetMonitor(Some((mon_rx, 2)))];
    cmds.extend(songs.into_iter().map(Command::SetSong));
    cmds.push(Command::Stop);
    cmds.push(Command::Record { count_in_bars: 1 });
    // Warm-up render so lazily initialised statics (if any) are not counted.
    engine.render(&mut buf, 2);
    for c in cmds {
        ctrl.send(c);
        let ((), n) = watched(|| {
            for _ in 0..700 {
                engine.render(&mut buf, 2); // ~4 s per command: loop wraps, item churn
            }
        });
        assert_eq!(n, 0, "Engine::render allocated {n} times");
    }
    assert!(ctrl.shared.capture_gate.load(Ordering::Relaxed), "count-in finished inside the watch");
    ctrl.collect_garbage();
}
