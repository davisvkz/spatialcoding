//! Times of the parts of a frame, for the perf cases of `tests/e2e/perf.rs`.
//!
//! Tracy shows the same parts live (the `profile` feature), but a test has no
//! profiler to ask. A [`scope`] costs one load of a flag while nobody
//! measures; with [`enable`]d measuring it adds its time to the part's total,
//! which [`take`] reads and clears.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The parts in the order they were first met, with their time and how
    /// many times they ran.
    static TIMES: RefCell<Vec<(&'static str, Duration, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Starts or stops measuring.
pub fn enable(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The time from here to the end of the block is the part `name`'s.
pub fn scope(name: &'static str) -> Scope {
    Scope { name, start: ON.load(Ordering::Relaxed).then(Instant::now) }
}

pub struct Scope {
    name: &'static str,
    start: Option<Instant>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let spent = start.elapsed();
        TIMES.with_borrow_mut(|times| match times.iter_mut().find(|(name, _, _)| *name == self.name) {
            Some(part) => {
                part.1 += spent;
                part.2 += 1;
            }
            None => times.push((self.name, spent, 1)),
        });
    }
}

/// What was measured on this thread since the last time, part by part.
pub fn take() -> Vec<(&'static str, Duration, u32)> {
    TIMES.with_borrow_mut(std::mem::take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_timed_only_while_measuring_and_its_runs_are_added_up() {
        take();
        drop(scope("idle"));
        assert!(take().is_empty(), "nobody measures: nothing is kept");
        enable(true);
        for _ in 0..3 {
            let _part = scope("busy");
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(scope("other"));
        enable(false);
        let times = take();
        assert_eq!(times.iter().map(|(name, _, runs)| (*name, *runs)).collect::<Vec<_>>(), [("busy", 3), ("other", 1)]);
        assert!(times[0].1 >= Duration::from_millis(3));
        assert!(take().is_empty());
    }
}
