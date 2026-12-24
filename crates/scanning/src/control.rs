//! Pauses and stops a running scan from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use device_api::LaserSetup;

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

/// What is known about the laser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// It is on, or may still be on.
    On,
    /// It was told to go off, but no picture could confirm it.
    Unconfirmed,
    Off,
}

pub struct Control {
    state: Mutex<State>,
    changed: Condvar,
    laser: Mutex<LaserSetup>,
    range: Mutex<DistanceRange>,
    light: Mutex<Light>,
    /// Something else waits for the scanner.
    is_camera_wanted: AtomicBool,
}

/// Time between two looks at whether the camera is closed.
const CLOSING_CHECK: Duration = Duration::from_millis(10);

impl Control {
    /// The source must start with this laser.
    pub fn new(laser: LaserSetup, range: DistanceRange) -> Self {
        Self {
            state: Mutex::new(State::Running),
            changed: Condvar::new(),
            laser: Mutex::new(laser),
            range: Mutex::new(range),
            light: Mutex::new(Light::On),
            is_camera_wanted: AtomicBool::new(false),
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

    /// Closes the camera during a pause and waits for that, so that something
    /// else can use the scanner. Resuming opens it again.
    pub fn let_go_of_camera(&self) {
        self.is_camera_wanted.store(true, Ordering::SeqCst);
        // The source closes at the end of a scan anyway.
        while self.is_camera_wanted() && self.is_paused() {
            std::thread::sleep(CLOSING_CHECK);
        }
        self.camera_closed();
    }

    pub(crate) fn is_camera_wanted(&self) -> bool {
        self.is_camera_wanted.load(Ordering::SeqCst)
    }

    pub(crate) fn camera_closed(&self) {
        self.is_camera_wanted.store(false, Ordering::SeqCst);
    }

    pub fn stop(&self) {
        self.change(|state| (state != State::Cancelled).then_some(State::Stopped));
    }

    pub fn cancel(&self) {
        self.change(|_| Some(State::Cancelled));
    }

    /// Also counts for the end of a pause. Changing more than the brightness
    /// interrupts the frames for some seconds.
    pub fn set_laser(&self, laser: LaserSetup) {
        *self.laser.lock().unwrap_or_else(PoisonError::into_inner) = laser;
    }

    /// Counts for new frames only.
    pub fn set_range(&self, range: DistanceRange) {
        *self.range.lock().unwrap_or_else(PoisonError::into_inner) = range;
    }

    pub fn range(&self) -> DistanceRange {
        *self.range.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pausing or stopping takes a moment, and this changes only once it is
    /// done.
    pub fn light(&self) -> Light {
        *self.light.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_light(&self, light: Light) {
        *self.light.lock().unwrap_or_else(PoisonError::into_inner) = light;
    }

    pub(crate) fn laser(&self) -> LaserSetup {
        *self.laser.lock().unwrap_or_else(PoisonError::into_inner)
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
