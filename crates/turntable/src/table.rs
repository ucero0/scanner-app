//! Follows what the turntable does: one command at a time, and the end of every
//! movement.

use std::time::{Duration, Instant};

use crate::TurntableError;
use crate::command::{Command, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};
use crate::reply::{Replies, Reply, number};

/// Answers normally come within 0.1 s.
const ANSWER_PATIENCE: Duration = Duration::from_secs(2);
/// After this, a message that looks complete is complete.
const SILENCE: Duration = Duration::from_millis(200);
/// How long the table takes to report where it stopped, at most.
const STOP_PATIENCE: Duration = Duration::from_secs(3);
/// The end of a tilt is not reported, so the angle is read this often.
const TILT_INTERVAL: Duration = Duration::from_millis(250);
/// The tilt stops this close to its target, in degrees.
const TILT_TOLERANCE: f64 = 1.0;
/// Reported turn angles are this good, in degrees.
const TURN_TOLERANCE: f64 = 0.5;

/// Two looks at the angle this far apart show whether the table is turning.
const LOOK_INTERVAL: Duration = Duration::from_millis(300);

/// Carries messages to and from the turntable.
pub trait Link {
    fn send(&mut self, message: &str) -> Result<(), TurntableError>;
    /// Waits up to `patience`. `None` means that nothing came.
    fn receive(&mut self, patience: Duration) -> Result<Option<Vec<u8>>, TurntableError>;
}

/// Finds the turntable and connects to it, without moving it. Gives up early
/// once the function it gets returns `false`.
pub type Connect = fn(&dyn Fn() -> bool) -> Result<Box<dyn Link>, TurntableError>;

impl Link for Box<dyn Link> {
    fn send(&mut self, message: &str) -> Result<(), TurntableError> {
        (**self).send(message)
    }

    fn receive(&mut self, patience: Duration) -> Result<Option<Vec<u8>>, TurntableError> {
        (**self).receive(patience)
    }
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnEnd {
    /// Degrees from where it started, never negative.
    pub turned: f64,
    /// `false` when it was stopped on the way.
    pub is_complete: bool,
}

struct Turn {
    /// `None` when the table was already turning when we connected. After a
    /// continuous turn was started elsewhere, it goes on without a connection.
    wanted: Option<TurnAngle>,
    /// `None` when nobody knows when it will end.
    deadline: Option<Instant>,
    is_stopped: bool,
}

struct Tilt {
    /// `None` when it only has to come to rest.
    target: Option<f64>,
    last: Option<f64>,
    next_look: Instant,
    deadline: Instant,
}

/// A connected turntable. Dropping it stops every movement it started.
pub struct Turntable<L: Link> {
    link: L,
    replies: Replies,
    firmware: String,
    turn_speed: Option<TurnSpeed>,
    tilt_speed: Option<TiltSpeed>,
    turn_angle: f64,
    tilt_angle: f64,
    turn: Option<Turn>,
    tilt: Option<Tilt>,
    turn_end: Option<TurnEnd>,
}

impl<L: Link> Turntable<L> {
    /// Only asks for the version and position. Nothing moves.
    pub fn new(link: L) -> Result<Self, TurntableError> {
        let mut table = Self {
            link,
            replies: Replies::default(),
            firmware: String::new(),
            turn_speed: None,
            tilt_speed: None,
            turn_angle: 0.0,
            tilt_angle: 0.0,
            turn: None,
            tilt: None,
            turn_end: None,
        };
        table.firmware = table.ask(Command::AskVersion)?;
        let before = table.ask_angle(Command::AskTurnAngle)?;
        table.tilt_angle = table.ask_angle(Command::AskTilt)?;
        std::thread::sleep(LOOK_INTERVAL);
        let angle = table.ask_angle(Command::AskTurnAngle)?;
        table.turn_angle = angle.rem_euclid(360.0);
        if angle != before {
            table.turn = Some(Turn {
                wanted: None,
                deadline: None,
                is_stopped: false,
            });
        }
        Ok(table)
    }

    pub fn firmware(&self) -> &str {
        &self.firmware
    }

    /// Degrees from where the table was when switched on, from 0 to 360. Not
    /// updated during a turn, because the table reports wrong angles then.
    pub fn turn_angle(&self) -> f64 {
        self.turn_angle
    }

    pub fn tilt_angle(&self) -> f64 {
        self.tilt_angle
    }

    pub fn is_turning(&self) -> bool {
        self.turn.is_some()
    }

    pub fn is_tilting(&self) -> bool {
        self.tilt.is_some()
    }

    /// How the last turn ended, once.
    pub fn take_turn_end(&mut self) -> Option<TurnEnd> {
        self.turn_end.take()
    }

    /// Starts turning. Call [`Self::update`] until it has ended.
    pub fn turn(&mut self, angle: TurnAngle, speed: TurnSpeed) -> Result<(), TurntableError> {
        if self.is_turning() {
            return Err(TurntableError::Busy);
        }
        if angle.degrees() == 0.0 {
            self.turn_end = Some(TurnEnd {
                turned: 0.0,
                is_complete: true,
            });
            return Ok(());
        }
        if self.turn_speed != Some(speed) {
            self.command(Command::SetTurnSpeed(speed))?;
            self.turn_speed = Some(speed);
        }
        // Before the command, because a short turn can end before its answer.
        self.turn = Some(Turn {
            wanted: Some(angle),
            deadline: Some(deadline(angle.degrees().abs(), speed.seconds_per_turn())),
            is_stopped: false,
        });
        let result = self.command(Command::Turn(angle));
        if matches!(result, Err(TurntableError::Refused(_))) {
            self.turn = None;
        }
        result
    }

    /// Turns the shorter way to where the table was when switched on.
    pub fn turn_back(&mut self, speed: TurnSpeed) -> Result<(), TurntableError> {
        let angle = -((self.turn_angle + 180.0).rem_euclid(360.0) - 180.0);
        let angle = TurnAngle::new(angle).expect("half a turn is within the limits");
        self.turn(angle, speed)
    }

    pub fn tilt(&mut self, angle: TiltAngle, speed: TiltSpeed) -> Result<(), TurntableError> {
        self.start_tilt(Command::Tilt(angle), angle.degrees(), speed)
    }

    pub fn level(&mut self, speed: TiltSpeed) -> Result<(), TurntableError> {
        self.start_tilt(Command::Level, 0.0, speed)
    }

    /// Stops all movement.
    pub fn stop(&mut self) -> Result<(), TurntableError> {
        // Before the command, because the turn can end before its answer.
        if let Some(turn) = &mut self.turn {
            turn.is_stopped = true;
        }
        // Both are tried, even if the first fails.
        let turn = self.command(Command::StopTurn);
        if let Some(turn) = &mut self.turn {
            turn.deadline = Some(Instant::now() + STOP_PATIENCE);
        }
        let tilt = self.command(Command::StopTilt);
        if let Some(tilt) = &mut self.tilt {
            tilt.target = None;
            tilt.last = None;
        }
        turn.and(tilt)
    }

    /// Follows the movements, and waits up to `patience` for news.
    pub fn update(&mut self, patience: Duration) -> Result<(), TurntableError> {
        self.receive(patience)?;
        self.check_turn()?;
        self.check_tilt()
    }

    fn check_turn(&mut self) -> Result<(), TurntableError> {
        let Some(turn) = &self.turn else {
            return Ok(());
        };
        if turn.deadline.is_none_or(|d| Instant::now() < d) {
            return Ok(());
        }
        if !turn.is_stopped {
            return Err(TurntableError::Blocked);
        }
        // It may have stood still already, and then reports nothing.
        let angle = self.ask_angle(Command::AskTurnAngle)?;
        self.end_turn(angle);
        Ok(())
    }

    fn check_tilt(&mut self) -> Result<(), TurntableError> {
        let now = Instant::now();
        if self.tilt.as_ref().is_none_or(|t| now < t.next_look) {
            return Ok(());
        }
        let angle = self.ask_angle(Command::AskTilt)?;
        self.tilt_angle = angle;
        let Some(tilt) = &mut self.tilt else {
            return Ok(());
        };
        let is_there = tilt
            .target
            .is_none_or(|t| (t - angle).abs() <= TILT_TOLERANCE);
        if is_there && tilt.last == Some(angle) {
            self.tilt = None;
        } else if now >= tilt.deadline {
            return Err(TurntableError::Blocked);
        } else {
            tilt.last = Some(angle);
            tilt.next_look = now + TILT_INTERVAL;
        }
        Ok(())
    }

    fn start_tilt(
        &mut self,
        command: Command,
        target: f64,
        speed: TiltSpeed,
    ) -> Result<(), TurntableError> {
        if self.is_tilting() {
            return Err(TurntableError::Busy);
        }
        if self.tilt_speed != Some(speed) {
            self.command(Command::SetTiltSpeed(speed))?;
            self.tilt_speed = Some(speed);
        }
        self.tilt = Some(Tilt {
            target: Some(target),
            last: None,
            next_look: Instant::now() + TILT_INTERVAL,
            deadline: deadline((target - self.tilt_angle).abs(), speed.seconds_per_turn()),
        });
        let result = self.command(command);
        if matches!(result, Err(TurntableError::Refused(_))) {
            self.tilt = None;
        }
        result
    }

    fn end_turn(&mut self, angle: f64) {
        let start = self.turn_angle;
        self.turn_angle = angle.rem_euclid(360.0);
        let Some(turn) = self.turn.take() else {
            return;
        };
        let Some(wanted) = turn.wanted.map(TurnAngle::degrees) else {
            return;
        };
        let turned = if turn.is_stopped {
            turned(start, angle, wanted)
        } else {
            wanted.abs()
        };
        self.turn_end = Some(TurnEnd {
            turned,
            is_complete: !turn.is_stopped,
        });
    }

    fn command(&mut self, command: Command) -> Result<(), TurntableError> {
        match self.request(command)? {
            Reply::Accepted => Ok(()),
            other => Err(unexpected(&other)),
        }
    }

    fn ask(&mut self, question: Command) -> Result<String, TurntableError> {
        match self.request(question)? {
            Reply::Data(data) => Ok(data),
            other => Err(unexpected(&other)),
        }
    }

    fn ask_angle(&mut self, question: Command) -> Result<f64, TurntableError> {
        let data = self.ask(question)?;
        number(&data).ok_or(TurntableError::Unexpected(data))
    }

    /// Sends a command and waits for its answer. The ends of movements that
    /// arrive meanwhile are handled too.
    fn request(&mut self, command: Command) -> Result<Reply, TurntableError> {
        let message = command.to_string();
        tracing::debug!(message, "to the turntable");
        self.link.send(&message)?;
        let deadline = Instant::now() + ANSWER_PATIENCE;
        loop {
            let patience = deadline.saturating_duration_since(Instant::now());
            if patience.is_zero() {
                return Err(TurntableError::NoAnswer(ANSWER_PATIENCE));
            }
            match self.receive(patience)? {
                Some(Reply::Refused(number)) => {
                    return Err(TurntableError::Refused(meaning(&number)));
                }
                Some(reply) => return Ok(reply),
                None => {}
            }
        }
    }

    /// Returns the answer to a command, if one came.
    fn receive(&mut self, patience: Duration) -> Result<Option<Reply>, TurntableError> {
        let replies = match self.link.receive(patience.min(SILENCE))? {
            Some(piece) => self.replies.add(&piece),
            None => self.replies.after_silence().into_iter().collect(),
        };
        let mut answer = None;
        for reply in replies {
            tracing::debug!(?reply, "from the turntable");
            match reply {
                Reply::TurnEnded(angle) => self.end_turn(angle),
                // The tilt angle shows this as well, also when nothing is sent.
                Reply::Levelled => {}
                other => answer = Some(other),
            }
        }
        Ok(answer)
    }
}

impl<L: Link> Drop for Turntable<L> {
    fn drop(&mut self) {
        let is_our_turn = self.turn.as_ref().is_some_and(|t| t.wanted.is_some());
        if (is_our_turn || self.is_tilting())
            && let Err(error) = self.stop()
        {
            tracing::warn!("the turntable may still move: {error}");
        }
    }
}

/// How far the table got from `start` when it was stopped. The angles only have
/// a meaning modulo 360, so a value just below a full turn can also be a tiny
/// movement the wrong way. It then counts as none, so that nothing is left out.
fn turned(start: f64, end: f64, wanted: f64) -> f64 {
    let turned = ((end - start) * wanted.signum()).rem_euclid(360.0);
    if turned > (wanted.abs() + TURN_TOLERANCE).min(360.0 - TURN_TOLERANCE) {
        0.0
    } else {
        turned.min(wanted.abs())
    }
}

/// Generous, because it only has to notice a blocked table.
fn deadline(degrees: f64, seconds_per_turn: f64) -> Instant {
    let expected = degrees / 360.0 * seconds_per_turn;
    Instant::now() + Duration::from_secs_f64(expected * 1.5 + 5.0)
}

fn unexpected(reply: &Reply) -> TurntableError {
    TurntableError::Unexpected(format!("{reply:?}"))
}

fn meaning(error_number: &str) -> &'static str {
    match error_number {
        "001" => "it does not know it",
        "003" => "the tilt is out of range",
        "004" => "the turn speed is out of range",
        "007" => "the tilt speed is out of range",
        _ => "it gave an unknown error number",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::{Simulator, Switches};

    fn table() -> (Turntable<Simulator>, Switches) {
        let (simulator, switches) = Simulator::new();
        (Turntable::new(simulator).unwrap(), switches)
    }

    fn turn_speed() -> TurnSpeed {
        TurnSpeed::new(20.0).unwrap()
    }

    fn tilt_speed() -> TiltSpeed {
        TiltSpeed::new(40.0).unwrap()
    }

    fn angle(degrees: f64) -> TurnAngle {
        TurnAngle::new(degrees).unwrap()
    }

    fn wait(table: &mut Turntable<Simulator>) -> Option<TurnEnd> {
        let start = Instant::now();
        while table.is_turning() || table.is_tilting() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never ends");
            table.update(Duration::from_millis(5)).unwrap();
        }
        table.take_turn_end()
    }

    #[test]
    fn connecting_only_asks() {
        let (table, switches) = table();
        assert_eq!(table.firmware(), "HW.V0.02,SW.V3.28");
        assert_eq!((table.turn_angle(), table.tilt_angle()), (0.0, 0.5));
        drop(table);
        assert!(switches.sent().iter().all(|m| m.starts_with("+Q")));
    }

    #[test]
    fn a_turn_ends_at_its_angle() {
        let (mut table, switches) = table();
        for (degrees, expected) in [(90.0, 90.0), (-120.0, 330.0), (360.0, 330.0)] {
            table.turn(angle(degrees), turn_speed()).unwrap();
            assert!(matches!(
                table.turn(angle(1.0), turn_speed()),
                Err(TurntableError::Busy)
            ));
            let end = wait(&mut table).unwrap();
            assert_eq!((end.turned, end.is_complete), (degrees.abs(), true));
            assert!((table.turn_angle() - expected).abs() < 0.05);
        }
        table.turn_back(turn_speed()).unwrap();
        wait(&mut table);
        let sent = switches.sent();
        assert_eq!(sent.last().unwrap(), "+CT,TURNANGLE=30;");
        let speeds = sent.iter().filter(|m| m.contains("SPEED")).count();
        assert_eq!(speeds, 1, "the speed is sent only when it changes");
    }

    #[test]
    fn a_turn_of_nothing_ends_at_once() {
        let (mut table, switches) = table();
        table.turn(angle(0.0), turn_speed()).unwrap();
        assert!(!table.is_turning());
        assert!(table.take_turn_end().unwrap().is_complete);
        assert!(switches.sent().iter().all(|m| m.starts_with("+Q")));
    }

    #[test]
    fn a_stopped_turn_tells_how_far_it_got() {
        // In a real scan the end came first, and the turn counted as complete.
        for (direction, ends_first) in [(1.0, false), (-1.0, false), (1.0, true), (-1.0, true)] {
            let (mut table, switches) = table();
            if ends_first {
                switches.end_before_answer();
            }
            table.turn(angle(direction * 360.0), turn_speed()).unwrap();
            std::thread::sleep(Duration::from_millis(60));
            table.stop().unwrap();
            let end = wait(&mut table).unwrap();
            assert!(!end.is_complete);
            assert!(end.turned > 5.0 && end.turned < 355.0, "{end:?}");
            let expected = (direction * end.turned).rem_euclid(360.0);
            assert!((table.turn_angle() - expected).abs() < 0.01);
        }
    }

    #[test]
    fn stopping_a_table_that_stands_still_changes_nothing() {
        let (mut table, _) = table();
        table.stop().unwrap();
        assert!(!table.is_turning() && !table.is_tilting());
        assert_eq!(table.take_turn_end(), None);
    }

    #[test]
    fn a_table_that_was_already_turning_can_be_stopped() {
        let (simulator, switches) = Simulator::already_turning();
        let mut table = Turntable::new(simulator).unwrap();
        assert!(table.is_turning());
        assert!(matches!(
            table.turn(angle(10.0), turn_speed()),
            Err(TurntableError::Busy)
        ));
        assert!(switches.sent().iter().all(|m| m.starts_with("+Q")));
        table.stop().unwrap();
        assert_eq!(wait(&mut table), None, "it was not our turn");
        table.turn(angle(10.0), turn_speed()).unwrap();
        assert!(wait(&mut table).unwrap().is_complete);
    }

    #[test]
    fn a_turn_started_elsewhere_goes_on_after_disconnecting() {
        let (simulator, switches) = Simulator::already_turning();
        drop(Turntable::new(simulator).unwrap());
        assert!(switches.sent().iter().all(|m| m.starts_with("+Q")));
    }

    #[test]
    fn unclear_angles_never_count_as_turned() {
        assert_eq!(turned(10.0, 100.0, 360.0), 90.0);
        assert_eq!(turned(100.0, 10.0, -360.0), 90.0);
        assert_eq!(turned(350.0, 20.0, 90.0), 30.0);
        assert_eq!(turned(10.0, 9.98, 360.0), 0.0);
        assert_eq!(turned(10.0, 9.98, 90.0), 0.0);
        assert_eq!(turned(0.0, 90.02, 90.0), 90.0);
    }

    #[test]
    fn a_tilt_ends_when_the_table_rests() {
        let (mut table, _) = table();
        let tilt = TiltAngle::new(-20.0).unwrap();
        table.tilt(tilt, tilt_speed()).unwrap();
        assert!(matches!(
            table.level(tilt_speed()),
            Err(TurntableError::Busy)
        ));
        wait(&mut table);
        assert_eq!(table.tilt_angle(), -20.0);
        table.level(tilt_speed()).unwrap();
        wait(&mut table);
        assert_eq!(table.tilt_angle(), 0.5);
    }

    #[test]
    fn dropping_it_stops_every_movement() {
        let (mut table, switches) = table();
        table.turn(angle(360.0), turn_speed()).unwrap();
        drop(table);
        let sent = switches.sent();
        assert_eq!(sent[sent.len() - 2..], ["+CT,STOP;", "+CR,STOP;"]);
    }

    #[test]
    fn a_refusal_leaves_it_usable() {
        let (mut table, switches) = table();
        switches.refuse_next();
        let error = table.turn(angle(10.0), turn_speed()).unwrap_err();
        assert!(error.is_harmless(), "{error}");
        assert!(!table.is_turning());
        table.turn(angle(10.0), turn_speed()).unwrap();
        assert!(wait(&mut table).unwrap().is_complete);
    }

    #[test]
    fn a_lost_or_silent_table_is_reported() {
        let (mut table, switches) = table();
        switches.go_silent();
        assert!(matches!(
            table.turn(angle(10.0), turn_speed()),
            Err(TurntableError::NoAnswer(_))
        ));
        switches.disconnect();
        assert!(matches!(
            table.update(Duration::ZERO),
            Err(TurntableError::Lost)
        ));
    }
}
