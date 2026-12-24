//! Runs the turntable on its own thread, so that a window never has to wait.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::TurntableError;
use crate::command::{TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};
use crate::table::{Link, TurnEnd, Turntable};

/// How long a request may have to wait before the thread sees it.
const INTERVAL: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Connecting,
    Connected(State),
    /// Not connected any more, and why.
    Ended(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub firmware: String,
    /// Degrees from where the table was when switched on. Old during a turn.
    pub turn_angle: f64,
    pub tilt_angle: f64,
    pub is_turning: bool,
    pub is_tilting: bool,
    pub last_turn: Option<FinishedTurn>,
    /// Why the last request was refused.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FinishedTurn {
    /// What [`Remote::turn`] returned.
    pub number: u64,
    pub end: TurnEnd,
}

enum Request {
    Turn(u64, TurnAngle, TurnSpeed),
    TurnBack(u64, TurnSpeed),
    Tilt(TiltAngle, TiltSpeed),
    Level(TiltSpeed),
    Stop,
}

/// Dropping it stops every movement it started, disconnects and waits until that is done.
pub struct Remote {
    requests: Sender<Request>,
    status: Arc<Mutex<Status>>,
    is_wanted: Arc<AtomicBool>,
    turns: u64,
    thread: Option<JoinHandle<()>>,
}

impl Remote {
    /// Starts connecting. `connect` runs on the new thread and gives up once the
    /// function it gets returns `false`. `on_change` is called whenever the
    /// status changes.
    pub fn connect<L: Link>(
        connect: impl FnOnce(&dyn Fn() -> bool) -> Result<L, TurntableError> + Send + 'static,
        on_change: impl Fn() + Send + 'static,
    ) -> Self {
        let (requests, receiver) = channel();
        let status = Arc::new(Mutex::new(Status::Connecting));
        let is_wanted = Arc::new(AtomicBool::new(true));
        let thread = thread::spawn({
            let (status, is_wanted) = (status.clone(), is_wanted.clone());
            move || {
                let report = |new: Status| {
                    let mut status = status.lock().unwrap_or_else(PoisonError::into_inner);
                    if *status != new {
                        *status = new;
                        drop(status);
                        on_change();
                    }
                };
                let is_wanted = || is_wanted.load(Ordering::SeqCst);
                let result = connect(&is_wanted)
                    .and_then(Turntable::new)
                    .and_then(|table| run(table, &receiver, &is_wanted, &report));
                if let Err(error) = result {
                    tracing::warn!("turntable: {error}");
                    report(Status::Ended(error.to_string()));
                }
            }
        });
        Self {
            requests,
            status,
            is_wanted,
            turns: 0,
            thread: Some(thread),
        }
    }

    pub fn status(&self) -> Status {
        let status = self.status.lock();
        status.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Returns a number to find the end of this turn in [`State::last_turn`].
    pub fn turn(&mut self, angle: TurnAngle, speed: TurnSpeed) -> u64 {
        self.turns += 1;
        self.request(Request::Turn(self.turns, angle, speed));
        self.turns
    }

    /// Turns the shorter way to where the table was when switched on.
    pub fn turn_back(&mut self, speed: TurnSpeed) {
        self.turns += 1;
        self.request(Request::TurnBack(self.turns, speed));
    }

    pub fn tilt(&self, angle: TiltAngle, speed: TiltSpeed) {
        self.request(Request::Tilt(angle, speed));
    }

    pub fn level(&self, speed: TiltSpeed) {
        self.request(Request::Level(speed));
    }

    /// Stops all movement.
    pub fn stop(&self) {
        self.request(Request::Stop);
    }

    fn request(&self, request: Request) {
        // The status already tells when the thread has ended.
        _ = self.requests.send(request);
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.is_wanted.store(false, Ordering::SeqCst);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the turntable thread failed; the table may still move");
        }
    }
}

/// Returns once it is no longer wanted. Dropping the table then stops it.
fn run<L: Link>(
    mut table: Turntable<L>,
    requests: &Receiver<Request>,
    is_wanted: &dyn Fn() -> bool,
    report: &dyn Fn(Status),
) -> Result<(), TurntableError> {
    let mut problem = None;
    let mut last_turn = None;
    let mut current = 0;
    while is_wanted() {
        match requests.try_recv() {
            Ok(request) => {
                let number = match request {
                    Request::Turn(number, ..) | Request::TurnBack(number, _) => Some(number),
                    _ => None,
                };
                match perform(&mut table, request) {
                    Ok(()) => {
                        problem = None;
                        current = number.unwrap_or(current);
                    }
                    Err(error) if error.is_harmless() => {
                        problem = Some(error.to_string());
                        // Whoever waits for this turn must not wait forever.
                        let end = TurnEnd {
                            turned: 0.0,
                            is_complete: false,
                        };
                        last_turn = number
                            .map(|number| FinishedTurn { number, end })
                            .or(last_turn);
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(TryRecvError::Empty) => table.update(INTERVAL)?,
            Err(TryRecvError::Disconnected) => break,
        }
        if let Some(end) = table.take_turn_end() {
            last_turn = Some(FinishedTurn {
                number: current,
                end,
            });
        }
        report(Status::Connected(State {
            firmware: table.firmware().to_owned(),
            turn_angle: table.turn_angle(),
            tilt_angle: table.tilt_angle(),
            is_turning: table.is_turning(),
            is_tilting: table.is_tilting(),
            last_turn,
            problem: problem.clone(),
        }));
    }
    Ok(())
}

fn perform<L: Link>(table: &mut Turntable<L>, request: Request) -> Result<(), TurntableError> {
    match request {
        Request::Turn(_, angle, speed) => table.turn(angle, speed),
        Request::TurnBack(_, speed) => table.turn_back(speed),
        Request::Tilt(angle, speed) => table.tilt(angle, speed),
        Request::Level(speed) => table.level(speed),
        Request::Stop => table.stop(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::simulator::{Simulator, Switches};

    fn remote() -> (Remote, Switches) {
        let (simulator, switches) = Simulator::new();
        // Boxed, as the window gets the real one.
        let connect = |_: &dyn Fn() -> bool| Ok(Box::new(simulator) as Box<dyn Link>);
        (Remote::connect(connect, || {}), switches)
    }

    fn wait_for(remote: &Remote, is_there: impl Fn(&Status) -> bool) -> Status {
        let start = Instant::now();
        loop {
            let status = remote.status();
            if is_there(&status) {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{status:?}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn finished(remote: &Remote, number: u64) -> TurnEnd {
        let find = |status: &Status| match status {
            Status::Connected(state) => state.last_turn.filter(|t| t.number == number),
            _ => None,
        };
        find(&wait_for(remote, |s| find(s).is_some())).unwrap().end
    }

    fn full_turn() -> (TurnAngle, TurnSpeed) {
        let speed = TurnSpeed::new(60.0).unwrap();
        (TurnAngle::new(360.0).unwrap(), speed)
    }

    #[test]
    fn every_turn_reports_its_own_end() {
        let (mut remote, _) = remote();
        let (angle, speed) = full_turn();
        let first = remote.turn(angle, speed);
        // Refused, because the first one is still going on.
        let second = remote.turn(angle, speed);
        assert!(!finished(&remote, second).is_complete);
        assert!(finished(&remote, first).is_complete);
        let third = remote.turn(angle, speed);
        remote.stop();
        assert!(!finished(&remote, third).is_complete);
    }

    #[test]
    fn dropping_it_stops_the_table() {
        let (mut remote, switches) = remote();
        let (angle, speed) = full_turn();
        remote.turn(angle, speed);
        wait_for(
            &remote,
            |s| matches!(s, Status::Connected(state) if state.is_turning),
        );
        drop(remote);
        assert!(switches.sent().contains(&"+CT,STOP;".to_owned()));
    }

    #[test]
    fn a_lost_connection_is_reported() {
        let (remote, switches) = remote();
        wait_for(&remote, |s| matches!(s, Status::Connected(_)));
        switches.disconnect();
        let status = wait_for(&remote, |s| matches!(s, Status::Ended(_)));
        assert!(matches!(status, Status::Ended(why) if why.contains("lost")));
    }

    #[test]
    fn connecting_can_be_cancelled() {
        let start = Instant::now();
        let remote = Remote::connect(
            |is_wanted| -> Result<Simulator, _> {
                while is_wanted() {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(TurntableError::Cancelled)
            },
            || {},
        );
        assert_eq!(remote.status(), Status::Connecting);
        drop(remote);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
