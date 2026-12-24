//! Sends commands to the engine and shows what happens, as the window does
//! (story S-05).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::Result;
use device_api::Scanners;
use engine::{Command, Event, Phase, ScanCommand, Session};
use turntable::Connect;

use crate::video::{check_laser_allowed, watch_for_interrupt};

/// How long to wait for news before looking at Ctrl+C again.
const PATIENCE: Duration = Duration::from_millis(50);

pub struct Front {
    session: Session,
    changes: Receiver<()>,
}

impl Front {
    pub fn new(scanners: Arc<dyn Scanners>, connect_turntable: Connect) -> Self {
        let (sender, changes) = channel();
        let wake = move || {
            // At the end of the program nobody listens any more.
            _ = sender.send(());
        };
        Self {
            session: Session::new(Arc::new(wake), scanners, connect_turntable),
            changes,
        }
    }

    /// For a command without news.
    pub fn send(&mut self, command: impl Into<Command>) -> Result<()> {
        Ok(self.session.execute(command.into())?)
    }

    /// Whether a scan was begun and is not finished.
    pub fn has_open_scan(&self) -> bool {
        self.session.scan().phase() != Phase::Ready
    }

    /// Runs a command until `show` returns `true` for its last news. It is
    /// refused if it lights the laser without `allow_laser`.
    pub fn run(
        &mut self,
        command: impl Into<Command>,
        allow_laser: bool,
        mut show: impl FnMut(Event) -> Result<bool>,
    ) -> Result<()> {
        let command = command.into();
        let effect = self.session.effect(&command);
        if effect.lights_laser {
            check_laser_allowed(allow_laser)?;
        }
        // Without it, Ctrl+C would end the program with the laser on or the table
        // turning. Everything else can end at once.
        let needs_care = effect.lights_laser || effect.moves_table;
        let interrupted = needs_care.then(watch_for_interrupt).transpose()?;
        self.session.execute(command)?;
        loop {
            while let Some(event) = self.session.next_event() {
                if show(event)? {
                    return Ok(());
                }
            }
            self.session.follow_table();
            if interrupted
                .as_ref()
                .is_some_and(|flag| flag.swap(false, Ordering::Relaxed))
            {
                println!("Stopping...");
                self.session.execute(ScanCommand::Stop.into())?;
            }
            // Either there is news, or it is time to look again.
            _ = self.changes.recv_timeout(PATIENCE);
        }
    }
}

#[cfg(test)]
mod tests {
    use device_api::FullFieldBrightness;
    use device_api::other_scanner::NoScanners;
    use engine::{HdTurn, JoinNews};
    use turntable::{TurnAngle, TurntableError};

    use super::*;

    #[test]
    fn a_command_that_lights_the_laser_needs_permission() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("turn");
        let mut front = Front::new(Arc::new(NoScanners), |_| Err(TurntableError::NotFound));
        let turn = ScanCommand::HdTurn(HdTurn {
            folder: folder.clone(),
            step: TurnAngle::new(15.0).unwrap(),
            stops: 1,
            brightness: FullFieldBrightness::new(1).unwrap(),
            above: 1.0,
        });
        let error = front.run(turn, false, |_| Ok(true)).unwrap_err();
        assert!(error.to_string().contains("--allow-laser"), "{error}");
        assert!(!folder.exists(), "nothing happened");

        let join = ScanCommand::JoinShots { folder, above: 1.0 };
        let mut is_failed = false;
        front
            .run(join, false, |event| {
                is_failed = matches!(event, Event::Join(JoinNews::Done(Err(_))));
                Ok(is_failed)
            })
            .unwrap();
        assert!(is_failed);
    }
}
