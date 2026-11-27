//! Bounded, lock-free, wait-free single-producer / single-consumer ring buffer.
//!
//! Used for UI → audio commands and audio → UI garbage return. `push`/`pop`
//! never allocate, never lock and never block.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Ring<T> {
    buf: Box<[UnsafeCell<MaybeUninit<T>>]>,
    mask: usize,
    /// Next slot to read (owned by consumer).
    head: AtomicUsize,
    /// Next slot to write (owned by producer).
    tail: AtomicUsize,
}

// SAFETY: slots are handed over between exactly one producer and one consumer
// with acquire/release ordering on head/tail.
unsafe impl<T: Send> Sync for Ring<T> {}
unsafe impl<T: Send> Send for Ring<T> {}

impl<T> Drop for Ring<T> {
    fn drop(&mut self) {
        let head = *self.head.get_mut();
        let tail = *self.tail.get_mut();
        let mut i = head;
        while i != tail {
            // SAFETY: slots in [head, tail) are initialised.
            unsafe { (*self.buf[i & self.mask].get()).assume_init_drop() };
            i = i.wrapping_add(1);
        }
    }
}

/// Sending half.
pub struct Producer<T> {
    ring: Arc<Ring<T>>,
}

/// Receiving half.
pub struct Consumer<T> {
    ring: Arc<Ring<T>>,
}

/// Create a queue holding at least `capacity` items (rounded up to a power of two).
pub fn channel<T: Send>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    let cap = capacity.max(2).next_power_of_two();
    let buf: Box<[UnsafeCell<MaybeUninit<T>>]> =
        (0..cap).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
    let ring = Arc::new(Ring {
        buf,
        mask: cap - 1,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (Producer { ring: ring.clone() }, Consumer { ring })
}

impl<T: Send> Producer<T> {
    /// Push an item; returns it back if the queue is full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let r = &*self.ring;
        let tail = r.tail.load(Ordering::Relaxed);
        let head = r.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) > r.mask {
            return Err(value);
        }
        // SAFETY: slot is free (not between head and tail) and only we write it.
        unsafe { (*r.buf[tail & r.mask].get()).write(value) };
        r.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Number of free slots (approximate from the producer's view; never over-reports).
    pub fn free(&self) -> usize {
        let r = &*self.ring;
        let used = r.tail.load(Ordering::Relaxed).wrapping_sub(r.head.load(Ordering::Acquire));
        r.mask + 1 - used
    }
}

impl<T: Send> Consumer<T> {
    /// Pop the oldest item, if any.
    pub fn pop(&mut self) -> Option<T> {
        let r = &*self.ring;
        let head = r.head.load(Ordering::Relaxed);
        let tail = r.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        // SAFETY: slot was initialised by producer (Release/Acquire on tail).
        let v = unsafe { (*r.buf[head & r.mask].get()).assume_init_read() };
        r.head.store(head.wrapping_add(1), Ordering::Release);
        Some(v)
    }

    pub fn is_empty(&self) -> bool {
        let r = &*self.ring;
        r.head.load(Ordering::Relaxed) == r.tail.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_and_full() {
        let (mut p, mut c) = channel::<u32>(4);
        for i in 0..4 {
            p.push(i).unwrap();
        }
        assert_eq!(p.push(99), Err(99));
        for i in 0..4 {
            assert_eq!(c.pop(), Some(i));
        }
        assert_eq!(c.pop(), None);
    }

    #[test]
    fn threaded_ordering() {
        let (mut p, mut c) = channel::<u64>(64);
        const N: u64 = 200_000;
        let t = std::thread::spawn(move || {
            let mut i = 0;
            while i < N {
                if p.push(i).is_ok() {
                    i += 1;
                } else {
                    std::hint::spin_loop();
                }
            }
        });
        let mut expect = 0;
        while expect < N {
            if let Some(v) = c.pop() {
                assert_eq!(v, expect);
                expect += 1;
            }
        }
        t.join().unwrap();
    }

    #[test]
    fn drops_remaining_items() {
        let marker = Arc::new(());
        {
            let (mut p, _c) = channel::<Arc<()>>(8);
            p.push(marker.clone()).unwrap();
            p.push(marker.clone()).unwrap();
            assert_eq!(Arc::strong_count(&marker), 3);
        }
        assert_eq!(Arc::strong_count(&marker), 1);
    }
}
