//! A stand-in for the turntable, 100 times faster than the real one. It follows
//! the protocol description, including the odd angles and the missing `;`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::TurntableError;
use crate::table::Link;

const FASTER: f64 = 100.0;
/// What the table reads when level.
const LEVEL: f64 = 0.5;

struct Movement {
    from: f64,
    to: f64,
    start: Instant,
    seconds: f64,
}

impl Movement {
    fn resting(angle: f64) -> Self {
        Self {
            from: angle,
            to: angle,
            start: Instant::now(),
            seconds: 0.0,
        }
    }

    fn new(from: f64, to: f64, seconds_per_turn: f64) -> Self {
        let seconds = (to - from).abs() / 360.0 * seconds_per_turn / FASTER;
        let start = Instant::now();
        Self {
            from,
            to,
            start,
            seconds,
        }
    }

    fn is_over(&self) -> bool {
        self.start.elapsed().as_secs_f64() >= self.seconds
    }

    fn angle(&self) -> f64 {
        if self.is_over() {
            return self.to;
        }
        let part = self.start.elapsed().as_secs_f64() / self.seconds;
        self.from + (self.to - self.from) * part
    }
}

#[derive(Default)]
struct Shared {
    sent: Vec<String>,
    refuses_next: bool,
    is_silent: bool,
    is_disconnected: bool,
    ends_before_answer: bool,
}

/// Lets a test look inside and cause problems.
#[derive(Clone, Default)]
pub struct Switches(Arc<Mutex<Shared>>);

impl Switches {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn sent(&self) -> Vec<String> {
        self.lock().sent.clone()
    }

    pub fn refuse_next(&self) {
        self.lock().refuses_next = true;
    }

    /// Tells the end of a stopped turn before it answers the command.
    pub fn end_before_answer(&self) {
        self.lock().ends_before_answer = true;
    }

    pub fn go_silent(&self) {
        self.lock().is_silent = true;
    }

    pub fn disconnect(&self) {
        self.lock().is_disconnected = true;
    }
}

pub struct Simulator {
    switches: Switches,
    pieces: VecDeque<String>,
    turn: Movement,
    is_turning: bool,
    turn_speed: f64,
    tilt: Movement,
    tilt_speed: f64,
}

impl Simulator {
    pub fn new() -> (Self, Switches) {
        let switches = Switches::default();
        let simulator = Self {
            switches: switches.clone(),
            pieces: VecDeque::new(),
            turn: Movement::resting(0.0),
            is_turning: false,
            turn_speed: 90.0,
            tilt: Movement::resting(LEVEL),
            tilt_speed: 90.0,
        };
        (simulator, switches)
    }

    /// As after a continuous turn was started by another program.
    pub fn already_turning() -> (Self, Switches) {
        let (mut simulator, switches) = Self::new();
        simulator.turn = Movement::new(0.0, -36_000.0, simulator.turn_speed);
        simulator.is_turning = true;
        (simulator, switches)
    }

    fn end_turn(&mut self) {
        let angle = self.turn.angle();
        self.turn = Movement::resting(angle);
        self.is_turning = false;
        // Like the real one: in two pieces, wrapped with its sign kept, no `;`.
        let message = format!("+OK,TURNANGLE={:.2}", angle % 360.0);
        let (first, second) = message.split_at(9);
        self.pieces.extend([first.to_owned(), second.to_owned()]);
    }

    fn answer(&mut self, message: &str) -> String {
        let message = message.trim_end_matches(';');
        let (name, value) = message.split_once('=').unwrap_or((message, "0"));
        let Ok(value) = value.parse() else {
            return "+FAIL,ERR=001;".to_owned();
        };
        match name {
            "+QR,VERSION" => return "+DATA=HW.V0.02,SW.V3.28;".to_owned(),
            "+QT,CHANGEANGLE" => return format!("+DATA={:.1};", self.turn.angle() % 360.0),
            "+QR,TILTVALUE" => return format!("+DATA={:.1};", self.tilt.angle()),
            "+CT,TURNSPEED" => self.turn_speed = value,
            "+CR,TILTSPEED" => self.tilt_speed = value,
            "+CT,TURNANGLE" => {
                let from = self.turn.angle();
                self.turn = Movement::new(from, from + value, self.turn_speed);
                self.is_turning = true;
            }
            "+CR,TILTVALUE" => {
                self.tilt = Movement::new(self.tilt.angle(), value, self.tilt_speed);
            }
            "+CR,TOZERO" => self.tilt = Movement::new(self.tilt.angle(), LEVEL, self.tilt_speed),
            "+CR,STOP" => self.tilt = Movement::resting(self.tilt.angle()),
            "+CT,STOP" => {}
            _ => return "+FAIL,ERR=001;".to_owned(),
        }
        "+OK;".to_owned()
    }
}

impl Link for Simulator {
    fn send(&mut self, message: &str) -> Result<(), TurntableError> {
        let (is_refused, is_silent) = {
            let mut shared = self.switches.lock();
            if shared.is_disconnected {
                return Err(TurntableError::Lost);
            }
            shared.sent.push(message.to_owned());
            (std::mem::take(&mut shared.refuses_next), shared.is_silent)
        };
        if is_silent {
            return Ok(());
        }
        if is_refused {
            self.pieces.push_back("+FAIL,ERR=004;".to_owned());
            return Ok(());
        }
        let is_turn_stopped = message == "+CT,STOP;" && self.is_turning;
        let ends_first = self.switches.lock().ends_before_answer;
        if is_turn_stopped && ends_first {
            self.end_turn();
        }
        let answer = self.answer(message);
        self.pieces.push_back(answer);
        if is_turn_stopped && !ends_first {
            self.end_turn();
        }
        Ok(())
    }

    fn receive(&mut self, patience: Duration) -> Result<Option<Vec<u8>>, TurntableError> {
        if self.switches.lock().is_disconnected {
            return Err(TurntableError::Lost);
        }
        if self.is_turning && self.turn.is_over() {
            self.end_turn();
        }
        if self.pieces.is_empty() {
            std::thread::sleep(patience);
        }
        Ok(self.pieces.pop_front().map(String::into_bytes))
    }
}
