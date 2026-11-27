//! Tiny async helpers built on std threads (no extra runtime dependency).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
    started: bool,
}

/// Future resolved by a background thread.
pub struct Background<T> {
    slot: Arc<Mutex<Slot<T>>>,
    job: Option<Box<dyn FnOnce() -> T + Send>>,
}

impl<T: Send + 'static> Future for Background<T> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = s.value.take() {
            return Poll::Ready(v);
        }
        s.waker = Some(cx.waker().clone());
        if !s.started {
            s.started = true;
            drop(s);
            let job = self.job.take().expect("job present until started");
            let slot = self.slot.clone();
            std::thread::spawn(move || {
                let v = job();
                let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
                s.value = Some(v);
                if let Some(w) = s.waker.take() {
                    w.wake();
                }
            });
        }
        Poll::Pending
    }
}

impl<T> Unpin for Background<T> {}

/// Run `f` on a fresh thread; await its result without blocking the UI.
pub fn background<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Background<T> {
    Background { slot: Arc::new(Mutex::new(Slot { value: None, waker: None, started: false })), job: Some(Box::new(f)) }
}

/// Async sleep.
pub async fn sleep(d: Duration) {
    background(move || std::thread::sleep(d)).await
}
