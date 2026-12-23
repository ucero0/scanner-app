//! Pauses and stops a running scan from another thread.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::DistanceRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    Paused,
    /// Finish with the frames so far.
    Stopped,
    /// The result is no longer wanted.
    Cancelled,
}

pub struct Control {
    state: Mutex<State>,
    changed: Condvar,
    brightness: AtomicU32,
    range: Mutex<DistanceRange>,
    is_source_on: AtomicBool,
}

impl Control {
    /// `brightness` is the laser's, from 1 to 255.
    pub fn new(brightness: u32, range: DistanceRange) -> Self {
        Self {
            state: Mutex::new(State::Running),
            changed: Condvar::new(),
            brightness: AtomicU32::new(brightness),
            range: Mutex::new(range),
            is_source_on: AtomicBool::new(true),
        }
    }

    pub fn pause(&self) {
        self.change(|state| (state == State::Running).then_some(State::Paused));
    }

    pub fn resume(&self) {
        self.change(|state| (state == State::Paused).then_some(State::Running));
    }

    pub fn is_paused(&self) -> bool {
        self.state() == State::Paused
    }

    pub fn stop(&self) {
        self.change(|state| (state != State::Cancelled).then_some(State::Stopped));
    }

    pub fn cancel(&self) {
        self.change(|_| Some(State::Cancelled));
    }

    pub fn set_brightness(&self, level: u32) {
        self.brightness.store(level, Ordering::Relaxed);
    }

    /// Counts for new frames only.
    pub fn set_range(&self, range: DistanceRange) {
        *self.range.lock().unwrap_or_else(PoisonError::into_inner) = range;
    }

    pub fn range(&self) -> DistanceRange {
        *self.range.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the source may still be on. Pausing or stopping takes a moment,
    /// and this turns `false` only once it is done.
    pub fn is_source_on(&self) -> bool {
        self.is_source_on.load(Ordering::SeqCst)
    }

    pub(crate) fn set_source_on(&self, is_on: bool) {
        self.is_source_on.store(is_on, Ordering::SeqCst);
    }

    pub(crate) fn brightness(&self) -> u32 {
        self.brightness.load(Ordering::Relaxed)
    }

    pub(crate) fn state(&self) -> State {
        *self.lock()
    }

    /// Waits for the end of a pause, but not longer than `limit`. Returns the
    /// state after that.
    pub(crate) fn wait_while_paused(&self, limit: Duration) -> State {
        let is_paused = |state: &mut State| *state == State::Paused;
        let waited = self
            .changed
            .wait_timeout_while(self.lock(), limit, is_paused);
        *waited.unwrap_or_else(PoisonError::into_inner).0
    }

    fn change(&self, next: impl Fn(State) -> Option<State>) {
        let mut state = self.lock();
        if let Some(next) = next(*state) {
            *state = next;
            self.changed.notify_all();
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A state is always complete, even if another thread panicked.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
