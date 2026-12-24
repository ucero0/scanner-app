//! New versions of the app (story Q-05). [`Session`](crate::Session) decides
//! when: never beside a scan.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use update::{Release, Staged, UpdateError, Updates};

use crate::{Refusal, UpdateCommand, Wake};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePhase {
    /// Nothing happens. There can still be a newer version.
    Idle,
    Checking,
    Downloading {
        /// Bytes so far.
        done: u64,
    },
    /// Loaded and checked, but the program is still the old one.
    Ready,
    /// The new version takes its place as soon as the window is closed.
    Closing,
}

type Found = Result<Option<Release>, UpdateError>;

/// Dropping one stops the download soon. It never waits.
struct Download {
    is_wanted: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    result: Receiver<Result<Staged, UpdateError>>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.is_wanted.store(false, Ordering::Relaxed);
    }
}

enum Work {
    Check(Receiver<Found>),
    Download(Download),
    Ready(Staged),
    Closing,
}

pub struct Updater {
    wake: Wake,
    /// What this copy needs, and who installs the new version after the end of the
    /// session. `None` for a copy that is not from a release.
    offer: Option<(Updates, Sender<Staged>)>,
    release: Option<Release>,
    was_checked: bool,
    work: Option<Work>,
    problem: Option<String>,
}

impl Updater {
    pub(crate) fn new(wake: Wake) -> Self {
        Self {
            wake,
            offer: None,
            release: None,
            was_checked: false,
            work: None,
            problem: None,
        }
    }

    pub(crate) fn offer(&mut self, updates: Updates, installer: Sender<Staged>) {
        self.offer = Some((updates, installer));
    }

    /// Whether this copy can be replaced by a newer one.
    pub fn is_possible(&self) -> bool {
        self.offer.is_some()
    }

    /// The newer version, once one was found.
    pub fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }

    /// Whether GitHub has answered since the start.
    pub fn was_checked(&self) -> bool {
        self.was_checked
    }

    /// Why the last command failed.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn phase(&self) -> UpdatePhase {
        match &self.work {
            None => UpdatePhase::Idle,
            Some(Work::Check(_)) => UpdatePhase::Checking,
            Some(Work::Download(download)) => UpdatePhase::Downloading {
                done: download.done.load(Ordering::Relaxed),
            },
            Some(Work::Ready(_)) => UpdatePhase::Ready,
            Some(Work::Closing) => UpdatePhase::Closing,
        }
    }

    pub(crate) fn check(&self, command: UpdateCommand) -> Result<(), Refusal> {
        let phase = self.phase();
        match command {
            UpdateCommand::Cancel => Ok(()),
            _ if self.offer.is_none() => Err(Refusal::NoUpdates),
            UpdateCommand::Install { .. } if phase == UpdatePhase::Ready => Ok(()),
            UpdateCommand::Install { .. } => Err(Refusal::UpdateNotLoaded),
            _ if phase != UpdatePhase::Idle => Err(Refusal::UpdateBusy),
            UpdateCommand::Download if self.release.is_none() => Err(Refusal::NoNewVersion),
            UpdateCommand::Check | UpdateCommand::Download => Ok(()),
        }
    }

    /// Only after [`Self::check`].
    pub(crate) fn execute(&mut self, command: UpdateCommand) {
        match command {
            UpdateCommand::Check => self.start_check(),
            UpdateCommand::Download => self.start_download(),
            UpdateCommand::Cancel => self.cancel(),
            UpdateCommand::Install { .. } => self.hand_over(),
        }
    }

    fn start_check(&mut self) {
        let Some((updates, _)) = self.offer.clone() else {
            return;
        };
        self.problem = None;
        let (sender, result) = channel();
        let wake = self.wake.clone();
        thread::spawn(move || {
            // Nobody waits for it when the app is closing.
            _ = sender.send(updates.check());
            wake();
        });
        self.work = Some(Work::Check(result));
    }

    fn start_download(&mut self) {
        let (Some((updates, _)), Some(release)) = (self.offer.clone(), self.release.clone()) else {
            return;
        };
        self.problem = None;
        let (sender, result) = channel();
        let is_wanted = Arc::new(AtomicBool::new(true));
        let done = Arc::new(AtomicU64::new(0));
        self.work = Some(Work::Download(Download {
            is_wanted: is_wanted.clone(),
            done: done.clone(),
            result,
        }));
        let wake = self.wake.clone();
        thread::spawn(move || {
            let progress = |bytes| {
                done.store(bytes, Ordering::Relaxed);
                is_wanted.load(Ordering::Relaxed)
            };
            let result = updates.download(&release, &progress);
            if let Err(unsent) = sender.send(result)
                && let Ok(staged) = unsent.0
            {
                // Cancelled at the last moment.
                staged.delete();
            }
            wake();
        });
    }

    fn cancel(&mut self) {
        match self.work.take() {
            Some(Work::Ready(staged)) => staged.delete(),
            // The window is closing already.
            Some(Work::Closing) => self.work = Some(Work::Closing),
            Some(Work::Check(_) | Work::Download(_)) | None => {}
        }
    }

    /// A scan needs the disk and the processor.
    pub(crate) fn make_way(&mut self) {
        if matches!(self.work, Some(Work::Download(_))) {
            tracing::info!("the download of the update gives way to the scan");
            self.work = None;
            self.problem = Some("The download was stopped, because a scan began.".to_owned());
        }
    }

    fn hand_over(&mut self) {
        let Some(Work::Ready(staged)) = self.work.take() else {
            return;
        };
        self.work = Some(Work::Closing);
        let installer = self.offer.as_ref().map(|(_, installer)| installer);
        if let Some(Err(unsent)) = installer.map(|i| i.send(staged)) {
            unsent.0.delete();
            self.work = None;
        }
    }

    /// Takes the results of the threads.
    pub(crate) fn follow(&mut self) {
        let result = match &self.work {
            Some(Work::Check(result)) => match result.try_recv() {
                Ok(found) => found.map(|release| {
                    self.was_checked = true;
                    self.release = release;
                    None
                }),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(UpdateError::Cancelled),
            },
            Some(Work::Download(download)) => match download.result.try_recv() {
                Ok(staged) => staged.map(|staged| Some(Work::Ready(staged))),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(UpdateError::Cancelled),
            },
            Some(Work::Ready(_) | Work::Closing) | None => return,
        };
        self.work = result.unwrap_or_else(|error| {
            let error = crate::EngineError::from(error);
            tracing::warn!("update: {}", error.whole_text());
            self.problem = Some(error.sentence());
            None
        });
    }
}
