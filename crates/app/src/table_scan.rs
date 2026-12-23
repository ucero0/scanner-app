//! Turns the table once around during a scan (story T-10). It only decides, so
//! it can be tested without a turntable or a scanner.

use turntable::FinishedTurn;

use crate::controller::Phase;

pub const FULL_TURN: f64 = 360.0;

/// What has to happen now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    None,
    /// Turn by this many degrees, then tell the number with
    /// [`TableScan::turn_started`].
    Turn(f64),
    StopTable,
    PauseScan,
    /// The full turn is done.
    FinishScan,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Until the scanner knows its position in more than this many frames.
    /// Turning earlier would leave a part of the object out.
    Waiting {
        tracked: usize,
    },
    Turning {
        number: u64,
    },
    /// The table was told to stop, but has not said where it is.
    Stopping {
        number: u64,
    },
}

/// One full turn that belongs to one scan.
pub struct TableScan {
    remaining: f64,
    stage: Stage,
}

impl TableScan {
    pub fn new() -> Self {
        Self {
            remaining: FULL_TURN,
            stage: Stage::Waiting { tracked: 0 },
        }
    }

    pub fn turn_started(&mut self, number: u64) {
        self.stage = Stage::Turning { number };
    }

    /// `tracked` counts the frames of this scan with a known position.
    pub fn step(&mut self, phase: Phase, tracked: usize, last: Option<FinishedTurn>) -> Step {
        let is_scanning = phase == Phase::Scanning;
        match self.stage {
            Stage::Waiting { .. } if !is_scanning => {
                self.stage = Stage::Waiting { tracked };
                Step::None
            }
            Stage::Waiting { .. } if self.remaining <= 0.0 => Step::FinishScan,
            Stage::Waiting { tracked: before } if tracked > before => Step::Turn(self.remaining),
            Stage::Waiting { .. } => Step::None,
            Stage::Turning { number } | Stage::Stopping { number } => {
                let Some(finished) = last.filter(|t| t.number == number) else {
                    let is_turning = matches!(self.stage, Stage::Turning { .. });
                    if is_turning && !is_scanning {
                        self.stage = Stage::Stopping { number };
                        return Step::StopTable;
                    }
                    return Step::None;
                };
                let was_expected = matches!(self.stage, Stage::Stopping { .. });
                self.remaining = if finished.end.is_complete {
                    0.0
                } else {
                    self.remaining - finished.end.turned
                };
                self.stage = Stage::Waiting { tracked };
                if !is_scanning || was_expected {
                    Step::None
                } else if finished.end.is_complete {
                    Step::FinishScan
                } else {
                    // Someone stopped the table, so there is nothing new to see.
                    Step::PauseScan
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use turntable::TurnEnd;

    use super::*;

    fn finished(number: u64, turned: f64, is_complete: bool) -> Option<FinishedTurn> {
        let end = TurnEnd {
            turned,
            is_complete,
        };
        Some(FinishedTurn { number, end })
    }

    /// A scan whose turn number 5 is going on.
    fn turning() -> TableScan {
        let mut scan = TableScan::new();
        assert_eq!(scan.step(Phase::Scanning, 1, None), Step::Turn(360.0));
        scan.turn_started(5);
        scan
    }

    #[test]
    fn the_table_waits_until_the_position_is_known() {
        let mut scan = TableScan::new();
        // The end of an older turn means nothing.
        let old = finished(4, 360.0, true);
        assert_eq!(scan.step(Phase::Scanning, 0, old), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 1, old), Step::Turn(360.0));
        scan.turn_started(5);
        assert_eq!(scan.step(Phase::Scanning, 2, old), Step::None);
        let done = finished(5, 360.0, true);
        assert_eq!(scan.step(Phase::Scanning, 900, done), Step::FinishScan);
    }

    #[test]
    fn a_pause_stops_the_table_and_the_rest_follows() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        assert_eq!(scan.step(Phase::Paused, 51, None), Step::None, "only once");
        let stopped = finished(5, 100.0, false);
        assert_eq!(scan.step(Phase::Paused, 52, stopped), Step::None);
        // Frames from before the pause can still arrive.
        assert_eq!(scan.step(Phase::Paused, 53, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 53, stopped), Step::None);
        let rest = scan.step(Phase::Scanning, 54, stopped);
        assert_eq!(rest, Step::Turn(260.0));
        scan.turn_started(6);
        let done = finished(6, 260.0, true);
        assert_eq!(scan.step(Phase::Scanning, 99, done), Step::FinishScan);
    }

    #[test]
    fn resuming_before_the_table_stopped_works() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        assert_eq!(scan.step(Phase::Scanning, 50, None), Step::None);
        let stopped = finished(5, 10.0, false);
        assert_eq!(scan.step(Phase::Scanning, 50, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 51, stopped), Step::Turn(350.0));
    }

    #[test]
    fn a_turn_that_ended_during_the_pause_ends_the_scan_afterwards() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        let done = finished(5, 360.0, true);
        assert_eq!(scan.step(Phase::Paused, 50, done), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 50, done), Step::FinishScan);
    }

    #[test]
    fn stopping_the_table_pauses_the_scan() {
        let mut scan = turning();
        let stopped = finished(5, 90.0, false);
        assert_eq!(scan.step(Phase::Scanning, 50, stopped), Step::PauseScan);
        assert_eq!(scan.step(Phase::Paused, 50, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 51, stopped), Step::Turn(270.0));
    }

    #[test]
    fn ending_the_scan_stops_the_table() {
        for phase in [Phase::Finishing, Phase::Ready] {
            assert_eq!(turning().step(phase, 50, None), Step::StopTable);
        }
    }
}
