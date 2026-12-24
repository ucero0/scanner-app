//! The scanner taking Full-field HD shots and photos (stories H-01 and H-03).

use std::sync::Arc;
use std::time::{Duration, Instant};

use device_api::{DepthSize, FullFieldBrightness, Model, RawFrame, Scanners, VideoError};

use crate::{ColorCamera, LaserCamera, ScanError, full_field};

/// Revo Scan often waits 13 to 15 seconds for the first frame, and gives up
/// after 20.
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
/// A shot takes about 0.7 seconds. Some get no answer, and Revo Scan asks again
/// after 1 to 2 seconds.
const SHOT_TIMEOUT: Duration = Duration::from_secs(2);
const SHOT_TRIES: u32 = 5;
/// How soon it is noticed that the shots are no longer wanted.
const POLL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotNews {
    /// The first frame can take 15 seconds.
    WaitingForVideo,
    /// A shot got no answer, so it is taken again.
    NoAnswer,
}

/// The program that waits for the shots.
#[derive(Clone, Copy)]
pub struct Watcher<'a> {
    /// `false` ends the wait with [`ScanError::Cancelled`].
    pub is_wanted: &'a dyn Fn() -> bool,
    pub report: &'a dyn Fn(ShotNews),
}

/// Takes the pictures of one stop.
pub trait Shots {
    /// The next frame of the small video, or a full shot.
    fn depth(&mut self) -> Result<RawFrame, ScanError>;
    /// Without the blue light, whose stripes would cover the colours.
    fn photo(&mut self) -> Result<RawFrame, ScanError>;
}

/// The depth camera with its light on, and the colour camera if wanted.
/// Dropping it turns the light off.
pub struct ShotCamera<'a> {
    camera: LaserCamera,
    color: Option<ColorCamera>,
    size: DepthSize,
    watcher: Watcher<'a>,
}

impl<'a> ShotCamera<'a> {
    /// **Turns the light on.**
    pub fn open(
        scanners: Arc<dyn Scanners>,
        model: Model,
        size: DepthSize,
        brightness: FullFieldBrightness,
        with_color: bool,
        watcher: Watcher<'a>,
    ) -> Result<Self, ScanError> {
        let mut camera = LaserCamera::open_depth(scanners.clone(), model, size)?;
        (watcher.report)(ShotNews::WaitingForVideo);
        wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, watcher.is_wanted)?;
        let full_field = full_field(model)?;
        let open_color =
            || ColorCamera::open(&*scanners, full_field).map_err(ScanError::ColorCamera);
        let color = with_color.then(open_color).transpose()?;
        camera.light_full_field(size, brightness)?;
        Ok(Self {
            camera,
            color,
            size,
            watcher,
        })
    }
}

impl Shots for ShotCamera<'_> {
    fn depth(&mut self) -> Result<RawFrame, ScanError> {
        let (camera, is_wanted) = (&mut self.camera, self.watcher.is_wanted);
        match self.size {
            DepthSize::Small => wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, is_wanted),
            DepthSize::Full => repeat_unanswered(self.watcher.report, || {
                camera.take_shot()?;
                wait_for_frame(|t| camera.next_frame(t), SHOT_TIMEOUT, is_wanted)
            }),
        }
    }

    /// The scanner only takes one together with a full shot, whose depth is not
    /// used.
    fn photo(&mut self) -> Result<RawFrame, ScanError> {
        let color = self.color.as_ref();
        let color = color.ok_or(ScanError::ColorCamera(VideoError::Ended))?;
        self.camera.set_light(false)?;
        let photo = repeat_unanswered(self.watcher.report, || {
            color.skip_waiting_photos();
            self.camera.take_shot()?;
            let next = |t| color.next_photo(t);
            wait_for_frame(next, SHOT_TIMEOUT, self.watcher.is_wanted)
        })?;
        self.camera.set_light(true)?;
        Ok(photo)
    }
}

/// Asks again when a shot gives no frame, as Revo Scan does (story H-01).
fn repeat_unanswered(
    report: &dyn Fn(ShotNews),
    mut shoot: impl FnMut() -> Result<RawFrame, ScanError>,
) -> Result<RawFrame, ScanError> {
    for _ in 0..SHOT_TRIES {
        match shoot() {
            Err(ScanError::Video(VideoError::Stalled(_))) => report(ShotNews::NoAnswer),
            result => return result,
        }
    }
    Err(ScanError::ShotsUnanswered(SHOT_TRIES))
}

fn wait_for_frame(
    mut next: impl FnMut(Duration) -> Result<RawFrame, VideoError>,
    limit: Duration,
    is_wanted: &dyn Fn() -> bool,
) -> Result<RawFrame, ScanError> {
    let start = Instant::now();
    loop {
        if !is_wanted() {
            return Err(ScanError::Cancelled);
        }
        match next(POLL.min(limit)) {
            Err(VideoError::Stalled(_)) if start.elapsed() < limit => {}
            Err(VideoError::Stalled(_)) => return Err(VideoError::Stalled(limit).into()),
            result => return Ok(result?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> RawFrame {
        RawFrame {
            number: 7,
            time: Duration::ZERO,
            data: Vec::new(),
        }
    }

    #[test]
    fn waits_through_silence_but_not_forever() {
        let go_on = || true;
        let mut calls = 0;
        let late = |t| {
            calls += 1;
            if calls < 3 {
                Err(VideoError::Stalled(t))
            } else {
                Ok(frame())
            }
        };
        assert!(wait_for_frame(late, FRAME_TIMEOUT, &go_on).is_ok());

        let limit = Duration::from_millis(1);
        let silent = |t| {
            std::thread::sleep(t);
            Err(VideoError::Stalled(t))
        };
        let error = wait_for_frame(silent, limit, &go_on).unwrap_err();
        assert!(matches!(error, ScanError::Video(VideoError::Stalled(t)) if t == limit));
        let error = wait_for_frame(|_| Err(VideoError::Ended), limit, &go_on).unwrap_err();
        assert!(matches!(error, ScanError::Video(VideoError::Ended)));
    }

    #[test]
    fn repeats_only_unanswered_shots() {
        let unanswered = std::cell::Cell::new(0);
        let mut calls = 0;
        let result = repeat_unanswered(&|_| unanswered.set(unanswered.get() + 1), || {
            calls += 1;
            if calls < SHOT_TRIES {
                return Err(VideoError::Stalled(SHOT_TIMEOUT).into());
            }
            Ok(frame())
        });
        assert!(result.is_ok());
        assert_eq!(unanswered.get(), SHOT_TRIES - 1);

        for (error, tries) in [
            (VideoError::Stalled(SHOT_TIMEOUT), SHOT_TRIES),
            (VideoError::Ended, 1),
        ] {
            let mut error = Some(error);
            let mut calls = 0;
            let result = repeat_unanswered(&|_| unanswered.set(unanswered.get() + 1), || {
                calls += 1;
                let error = error.take().unwrap_or(VideoError::Stalled(SHOT_TIMEOUT));
                Err(error.into())
            });
            assert!(result.is_err());
            assert_eq!(calls, tries);
        }
    }

    #[test]
    fn stops_without_reading_on_when_not_wanted() {
        let next = |_| panic!("no frame may be read");
        assert!(wait_for_frame(next, FRAME_TIMEOUT, &|| false).is_err());
    }
}
