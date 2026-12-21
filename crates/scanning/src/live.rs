//! Scans while frames arrive (story U-03). Reading never waits for the
//! calculations: frames that don't fit in the queue are dropped and counted.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use calibration::Rectifier;
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use device::RawFrame;
use fusion::{CloudPoint, Extent};
use rayon::prelude::*;
use recording::{FrameSource, RecordingError};

use crate::ScanError;
use crate::cloud::{Finished, Scan, ScanSettings, View};
use crate::preview::{Change, Preview};

/// Frames waiting for calculation: about a third of a second, or 120 MB.
const QUEUE_FRAMES: usize = 32;
/// Frames calculated together. A few per core keep the picture prompt.
const BATCH: usize = 16;
/// A frame is due every 11 ms; this long without one means it stopped.
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
/// Enough points to know how large the cloud is.
const EXTENT_SAMPLE: usize = 20_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub frames: usize,
    pub tracked: usize,
    /// Frames that came too fast to be used.
    pub dropped: usize,
    /// Whether the newest frame could not be placed.
    pub is_lost: bool,
}

/// News for the 3D view.
#[derive(Debug, Clone)]
pub struct Update {
    /// All earlier points must be removed first.
    pub is_new_cloud: bool,
    pub points: Vec<CloudPoint>,
    /// Size of the whole cloud so far.
    pub extent: Extent,
    pub progress: Progress,
}

/// Scans until the source ends. `report` returns `false` to cancel.
pub fn run_live(
    source: &mut (impl FrameSource + Send),
    rectifier: &Rectifier,
    settings: &ScanSettings,
    mut report: impl FnMut(Update) -> bool,
) -> Result<Finished, ScanError> {
    let (sender, frames) = bounded(QUEUE_FRAMES);
    let dropped = AtomicUsize::new(0);
    thread::scope(|scope| {
        scope.spawn(|| read(source, sender, &dropped));
        // Moved in, so that the reader notices when the calculations stop.
        let frames = frames;
        calculate(&frames, &dropped, rectifier, settings, &mut report)
    })
}

type Queued = Result<RawFrame, RecordingError>;

fn read(source: &mut impl FrameSource, queue: Sender<Queued>, dropped: &AtomicUsize) {
    loop {
        match source.next_frame(FRAME_TIMEOUT) {
            Ok(None) => return,
            Ok(Some(frame)) => match queue.try_send(Ok(frame)) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => return,
            },
            Err(error) => {
                // If nobody listens any more, the scan was cancelled.
                _ = queue.send(Err(error));
                return;
            }
        }
    }
}

fn calculate(
    frames: &Receiver<Queued>,
    dropped: &AtomicUsize,
    rectifier: &Rectifier,
    settings: &ScanSettings,
    report: &mut impl FnMut(Update) -> bool,
) -> Result<Finished, ScanError> {
    let mut scan = Scan::default();
    let mut preview = Preview::default();
    let mut progress = Progress::default();
    while let Ok(first) = frames.recv() {
        let batch = std::iter::once(first).chain(frames.try_iter().take(BATCH - 1));
        let batch: Vec<_> = batch.collect::<Result<_, _>>()?;
        let views: Result<Vec<_>, _> = batch
            .par_iter()
            .map(|raw| View::new(raw, rectifier, settings))
            .collect();

        let mut start = Some(preview.shown().len());
        for view in views? {
            let motion = scan.add(view);
            progress.is_lost = motion.is_none();
            if let (Some(motion), Some(view)) = (motion, scan.views().last()) {
                progress.tracked += 1;
                let frame = progress.frames as u32;
                let markers = scan.markers();
                if preview.add(&view.laser, frame, &motion, markers, settings) == Change::Everything
                {
                    start = None;
                }
            }
            progress.frames += 1;
        }
        progress.dropped = dropped.load(Ordering::Relaxed);
        let shown = preview.shown();
        let sample = shown.iter().step_by(shown.len() / EXTENT_SAMPLE + 1);
        let update = Update {
            is_new_cloud: start.is_none(),
            points: shown[start.unwrap_or(0)..].to_vec(),
            extent: Extent::new(sample),
            progress,
        };
        if !report(update) {
            return Err(ScanError::Cancelled);
        }
    }
    scan.finish()
}

#[cfg(test)]
mod tests {
    use device::{STEREO_HEIGHT, STEREO_WIDTH};

    use super::*;
    use crate::load_rectifier;

    /// Dark frames, or an error once they run out.
    struct Dark {
        left: usize,
        fails: bool,
    }

    impl FrameSource for Dark {
        fn next_frame(&mut self, _: Duration) -> Result<Option<RawFrame>, RecordingError> {
            if self.left == 0 && self.fails {
                return Err(RecordingError::Damaged("test"));
            }
            if self.left == 0 {
                return Ok(None);
            }
            self.left -= 1;
            Ok(Some(RawFrame {
                number: 0,
                time: Duration::ZERO,
                data: vec![0; 2 * STEREO_WIDTH * STEREO_HEIGHT],
            }))
        }
    }

    fn run(mut source: Dark, report: impl FnMut(Update) -> bool) -> Result<Finished, ScanError> {
        let text = include_bytes!("../../calibration/testdata/example-camparam.yaml");
        let rectifier = load_rectifier(text).unwrap();
        run_live(&mut source, &rectifier, &ScanSettings::default(), report)
    }

    #[test]
    fn every_frame_is_used_or_counted_as_dropped() {
        let mut last = Progress::default();
        let source = Dark {
            left: 150,
            fails: false,
        };
        let result = run(source, |update| {
            last = update.progress;
            true
        });
        assert!(matches!(result, Err(ScanError::NoMarkers)));
        assert_eq!(last.frames + last.dropped, 150);
        assert!(last.is_lost && last.tracked == 0);
    }

    #[test]
    fn cancelling_stops_an_endless_source() {
        let source = Dark {
            left: usize::MAX,
            fails: false,
        };
        assert!(matches!(run(source, |_| false), Err(ScanError::Cancelled)));
    }

    #[test]
    fn a_failing_source_is_reported() {
        let source = Dark {
            left: 3,
            fails: true,
        };
        assert!(matches!(
            run(source, |_| true),
            Err(ScanError::Recording(_))
        ));
    }
}
