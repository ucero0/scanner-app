//! Turns the table once around, as one part of a scan (story T-10). It only decides, so
//! it can be tested without a turntable or a scanner.

use turntable::FinishedTurn;

use crate::Phase;

pub const FULL_TURN: f64 = 360.0;
/// A pause turns the laser off at once, but the table rolls on for a moment.
/// Going back for as long as it takes to turn this many seconds scans that part
/// too. In a real scan it rolled on for 0.25 s (2026-12-23).
const ROLLS_ON: f64 = 0.5;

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
    EndTurn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Until the table is connected and the scanner knows its position in more
    /// than this many frames. Turning earlier would leave a part of the object
    /// out.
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

/// One full turn that belongs to a scan.
pub struct TableScan {
    remaining: f64,
    /// Degrees to go back before the rest, after a pause.
    back: f64,
    /// How far the table can roll on, in degrees.
    roll: f64,
    stage: Stage,
}

impl TableScan {
    /// `tracked` counts the frames of the scan so far, as in [`Self::step`].
    pub fn new(seconds_per_turn: f64, tracked: usize) -> Self {
        Self {
            remaining: FULL_TURN,
            back: 0.0,
            roll: ROLLS_ON * FULL_TURN / seconds_per_turn,
            stage: Stage::Waiting { tracked },
        }
    }

    pub fn turn_started(&mut self, number: u64) {
        self.stage = Stage::Turning { number };
    }

    /// While the table is still connecting. A pause counts here too.
    pub fn wait_for_table(&mut self, phase: Phase, tracked: usize) {
        if phase != Phase::Scanning {
            self.stage = Stage::Waiting { tracked };
        }
    }

    /// `tracked` counts the frames of this scan with a known position.
    pub fn step(&mut self, phase: Phase, tracked: usize, last: Option<FinishedTurn>) -> Step {
        let is_scanning = phase == Phase::Scanning;
        match self.stage {
            Stage::Waiting { .. } if !is_scanning => {
                self.stage = Stage::Waiting { tracked };
                Step::None
            }
            Stage::Waiting { tracked: before } if self.back > 0.0 => {
                if tracked > before {
                    Step::Turn(-self.back)
                } else {
                    Step::None
                }
            }
            Stage::Waiting { .. } if self.remaining <= 0.0 => Step::EndTurn,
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
                let went_back = self.back > 0.0;
                self.remaining = if went_back {
                    self.remaining + finished.end.turned
                } else if finished.end.is_complete {
                    0.0
                } else {
                    self.remaining - finished.end.turned
                };
                let was_paused = !is_scanning || was_expected;
                // Not further back than where the scan began.
                let scanned = (FULL_TURN - self.remaining).max(0.0);
                self.back = if was_paused {
                    self.roll.min(scanned)
                } else {
                    0.0
                };
                self.stage = Stage::Waiting { tracked };
                if was_paused || (went_back && finished.end.is_complete) {
                    Step::None
                } else if finished.end.is_complete {
                    Step::EndTurn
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
        let mut scan = TableScan::new(60.0, 0);
        assert_eq!(scan.step(Phase::Scanning, 1, None), Step::Turn(360.0));
        scan.turn_started(5);
        scan
    }

    #[test]
    fn the_table_waits_until_the_position_is_known() {
        let mut scan = TableScan::new(60.0, 0);
        // The end of an older turn means nothing.
        let old = finished(4, 360.0, true);
        assert_eq!(scan.step(Phase::Scanning, 0, old), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 1, old), Step::Turn(360.0));
        scan.turn_started(5);
        assert_eq!(scan.step(Phase::Scanning, 2, old), Step::None);
        let done = finished(5, 360.0, true);
        assert_eq!(scan.step(Phase::Scanning, 900, done), Step::EndTurn);
    }

    #[test]
    fn another_turn_waits_for_new_frames() {
        let mut scan = TableScan::new(60.0, 900);
        assert_eq!(scan.step(Phase::Scanning, 900, None), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 901, None), Step::Turn(360.0));
    }

    #[test]
    fn a_table_that_connects_late_starts_when_the_position_is_known() {
        let mut scan = TableScan::new(60.0, 0);
        scan.wait_for_table(Phase::Scanning, 40);
        assert_eq!(scan.step(Phase::Scanning, 41, None), Step::Turn(360.0));

        // Frames from before a pause say nothing about the position now.
        let mut scan = TableScan::new(60.0, 0);
        scan.wait_for_table(Phase::Paused, 40);
        assert_eq!(scan.step(Phase::Scanning, 40, None), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 41, None), Step::Turn(360.0));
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
        // First back over what the table did after the laser went off.
        let back = scan.step(Phase::Scanning, 54, stopped);
        assert_eq!(back, Step::Turn(-3.0));
        scan.turn_started(6);
        let done = finished(6, 3.0, true);
        assert_eq!(scan.step(Phase::Scanning, 70, done), Step::None);
        let rest = scan.step(Phase::Scanning, 71, done);
        assert_eq!(rest, Step::Turn(263.0));
        scan.turn_started(7);
        let done = finished(7, 263.0, true);
        assert_eq!(scan.step(Phase::Scanning, 99, done), Step::EndTurn);
    }

    #[test]
    fn a_pause_at_the_beginning_never_asks_for_more_than_a_full_turn() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 5, None), Step::StopTable);
        let stopped = finished(5, 1.0, false);
        assert_eq!(scan.step(Phase::Paused, 5, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 6, stopped), Step::Turn(-1.0));
        scan.turn_started(6);
        let done = finished(6, 1.0, true);
        assert_eq!(scan.step(Phase::Scanning, 7, done), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 8, done), Step::Turn(360.0));
    }

    #[test]
    fn a_pause_while_going_back_goes_back_again() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        let stopped = finished(5, 100.0, false);
        assert_eq!(scan.step(Phase::Paused, 50, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 51, stopped), Step::Turn(-3.0));
        scan.turn_started(6);
        assert_eq!(scan.step(Phase::Paused, 52, None), Step::StopTable);
        let stopped = finished(6, 1.0, false);
        assert_eq!(scan.step(Phase::Paused, 52, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 53, stopped), Step::Turn(-3.0));
        scan.turn_started(7);
        let done = finished(7, 3.0, true);
        assert_eq!(scan.step(Phase::Scanning, 54, done), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 55, done), Step::Turn(264.0));
    }

    #[test]
    fn resuming_before_the_table_stopped_works() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        assert_eq!(scan.step(Phase::Scanning, 50, None), Step::None);
        let stopped = finished(5, 10.0, false);
        assert_eq!(scan.step(Phase::Scanning, 50, stopped), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 51, stopped), Step::Turn(-3.0));
    }

    #[test]
    fn a_turn_that_ended_during_the_pause_repeats_its_end() {
        let mut scan = turning();
        assert_eq!(scan.step(Phase::Paused, 50, None), Step::StopTable);
        let done = finished(5, 360.0, true);
        assert_eq!(scan.step(Phase::Paused, 50, done), Step::None);
        // Its last part was not scanned.
        assert_eq!(scan.step(Phase::Scanning, 51, done), Step::Turn(-3.0));
        scan.turn_started(6);
        let done = finished(6, 3.0, true);
        assert_eq!(scan.step(Phase::Scanning, 52, done), Step::None);
        assert_eq!(scan.step(Phase::Scanning, 53, done), Step::Turn(3.0));
        scan.turn_started(7);
        let done = finished(7, 3.0, true);
        assert_eq!(scan.step(Phase::Scanning, 60, done), Step::EndTurn);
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
