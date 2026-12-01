//! Times of the parts of a frame, for the perf cases of `tests/e2e/perf.rs`.
//!
//! Tracy shows the same parts live (the `profile` feature), but a test has no
//! profiler to ask. A [`scope`] costs one load of a flag while nobody
//! measures; with [`enable`]d measuring it adds its time to the part's total,
//! which [`take`] reads and clears.
//!
//! The app's slow-frame watch (`telemetry::FrameWatch`) uses a second mode
//! that does not touch what [`take`] reads: with [`watch_frames`] on, every
//! scope also lands in a per-frame list that [`begin_frame`] clears and
//! [`frame`] reads, so a slow frame can say which of its parts were slow.
//! The innermost part still running is kept too, for [`open_part`]: the
//! stuck-frame watchdog reads it from its own thread.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicBool = AtomicBool::new(false);
/// The innermost part running now, while the frame mode is on.
static OPEN: Mutex<Option<&'static str>> = Mutex::new(None);

thread_local! {
    /// The parts in the order they were first met, with their time and how
    /// many times they ran.
    static TIMES: RefCell<Vec<(&'static str, Duration, u32)>> = const { RefCell::new(Vec::new()) };
    /// The parts of the current frame, for [`frame`].
    static FRAME: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
}

/// Starts or stops measuring.
pub fn enable(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Starts or stops keeping the parts of each frame for [`frame`].
pub fn watch_frames(on: bool) {
    FRAMES.store(on, Ordering::Relaxed);
}

/// Whether the parts of each frame are kept.
pub fn watching_frames() -> bool {
    FRAMES.load(Ordering::Relaxed)
}

/// A new frame starts on this thread: forgets the parts of the last one.
pub fn begin_frame() {
    FRAME.with_borrow_mut(Vec::clear);
}

/// The parts measured on this thread since [`begin_frame`], with their time,
/// a part met twice added up. Empty unless [`watch_frames`] is on.
pub fn frame() -> Vec<(&'static str, Duration)> {
    FRAME.with_borrow(Clone::clone)
}

/// The innermost part running now, from any thread. `None` between parts
/// or while the frame mode is off.
pub fn open_part() -> Option<&'static str> {
    *OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_open(part: Option<&'static str>) -> Option<&'static str> {
    std::mem::replace(&mut *OPEN.lock().unwrap_or_else(|e| e.into_inner()), part)
}

/// The time from here to the end of the block is the part `name`'s.
pub fn scope(name: &'static str) -> Scope {
    let frames = FRAMES.load(Ordering::Relaxed);
    let measuring = ON.load(Ordering::Relaxed) || frames;
    let outer = if frames { Some(set_open(Some(name))) } else { None };
    Scope { name, start: measuring.then(Instant::now), outer }
}

pub struct Scope {
    name: &'static str,
    start: Option<Instant>,
    /// The part that was open when this one began, given back at its end;
    /// `None` when the frame mode was off.
    outer: Option<Option<&'static str>>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(outer) = self.outer {
            set_open(outer);
        }
        let Some(start) = self.start else { return };
        let spent = start.elapsed();
        if FRAMES.load(Ordering::Relaxed) {
            FRAME.with_borrow_mut(|parts| match parts.iter_mut().find(|(name, _)| *name == self.name) {
                Some(part) => part.1 += spent,
                None => parts.push((self.name, spent)),
            });
        }
        if !ON.load(Ordering::Relaxed) {
            return;
        }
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

    /// The flags are global: the cases take turns.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_part_is_timed_only_while_measuring_and_its_runs_are_added_up() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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

    #[test]
    fn the_frame_mode_keeps_one_frame_and_leaves_take_alone() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        watch_frames(true);
        begin_frame();
        drop(scope("old"));
        begin_frame();
        for _ in 0..2 {
            let _part = scope("draw");
            std::thread::sleep(Duration::from_millis(1));
        }
        let parts = frame();
        watch_frames(false);
        assert_eq!(parts.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["draw"], "the last frame only");
        assert!(parts[0].1 >= Duration::from_millis(2), "a part met twice is added up");
        assert!(take().iter().all(|(name, _, _)| *name != "draw"), "the frame mode does not feed take");
    }

    #[test]
    fn the_open_part_follows_the_nesting_while_frames_are_watched() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        {
            let _off = scope("unwatched");
            assert_eq!(open_part(), None, "only the frame mode keeps it");
        }
        watch_frames(true);
        {
            let _outer = scope("outer");
            assert_eq!(open_part(), Some("outer"));
            {
                let _inner = scope("inner");
                assert_eq!(open_part(), Some("inner"));
            }
            assert_eq!(open_part(), Some("outer"), "the outer part again");
        }
        watch_frames(false);
        assert_eq!(open_part(), None);
    }
}
