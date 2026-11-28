//! Waveform peak cache: computed once per asset on a background thread, kept for the session.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use beatloom_core::peaks::Peaks;
use dioxus::prelude::*;

use crate::state::Studio;

#[derive(Default)]
pub struct PeakCache {
    map: HashMap<String, Arc<Peaks>>,
    pending: HashSet<String>,
}

impl PeakCache {
    pub fn get(&self, path: &str) -> Option<Arc<Peaks>> {
        self.map.get(path).cloned()
    }
    pub fn insert(&mut self, path: &str, p: Peaks) {
        self.pending.remove(path);
        self.map.insert(path.to_string(), Arc::new(p));
    }
}

/// Start background peak computation for every loaded asset that has none yet.
pub fn ensure(s: Studio) {
    let todo: Vec<(String, Arc<beatloom_core::sample::SampleData>)> = {
        let p = s.project.peek();
        let lib = s.library.peek();
        let cache = s.peaks.peek();
        p.assets
            .iter()
            .filter(|a| !a.missing && !cache.map.contains_key(&a.path) && !cache.pending.contains(&a.path))
            .filter_map(|a| lib.get(&a.path).map(|d| (a.path.clone(), d)))
            .collect()
    };
    for (path, data) in todo {
        let mut peaks = s.peaks;
        peaks.write().pending.insert(path.clone());
        spawn(async move {
            let p = crate::asyncx::background(move || Peaks::of(&data)).await;
            peaks.write().insert(&path, p);
        });
    }
}
