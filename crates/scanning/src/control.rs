//! Pauses and stops a running scan from another thread.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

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
}

impl Control {
    /// `brightness` is the laser's, from 1 to 255.
    pub fn new(brightness: u32) -> Self {
        Self {
            state: Mutex::new(State::Running),
            changed: Condvar::new(),
            brightness: AtomicU32::new(brightness),
        }
    }

    pub fn pause(&self) {
        self.change(|state| (state == State::Running).then_some(State::Paused));
    }

    pub fn resume(&self) {
        self.change(|state| (state == State::Paused).then_some(State::Running));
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

    pub(crate) fn brightness(&self) -> u32 {
        self.brightness.load(Ordering::Relaxed)
    }

    pub(crate) fn state(&self) -> State {
        *self.lock()
    }

    /// Returns the state that ended the pause.
    pub(crate) fn wait_while_paused(&self) -> State {
        let is_paused = |state: &mut State| *state == State::Paused;
        let state = self.changed.wait_while(self.lock(), is_paused);
        *state.unwrap_or_else(PoisonError::into_inner)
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
