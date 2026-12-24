//! The scanner taking Full-field HD shots and photos (stories H-01 and H-03).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use device::UsbScanners;
use device_api::{
    CalibrationFiles, DepthSize, FullFieldBrightness, Model, RawFrame, Scanner, VideoError,
};
use scanning::{ColorCamera, DepthCalibration, LaserCamera, full_field};

/// Revo Scan often waits 13 to 15 seconds for the first frame, and gives up
/// after 20.
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
/// A shot takes about 0.7 seconds. Some get no answer, and Revo Scan asks again
/// after 1 to 2 seconds.
const SHOT_TIMEOUT: Duration = Duration::from_secs(2);
const SHOT_TRIES: u32 = 5;
/// How soon Ctrl+C is noticed.
const POLL: Duration = Duration::from_millis(250);

/// The files a coloured scan needs, checked to belong to this scanner.
pub fn read_calibration(scanner: &dyn Scanner) -> Result<(DepthCalibration, CalibrationFiles)> {
    full_field(scanner.model())?;
    let files = scanner.read_calibration(&DepthCalibration::PARTS)?;
    let calibration = DepthCalibration::new(scanner.model(), &files)?;
    calibration.check_serial(scanner.serial())?;
    Ok((calibration, files))
}

/// The depth camera with its light on, and the colour camera if wanted.
/// Dropping it turns the light off.
pub struct ShotCamera {
    camera: LaserCamera,
    color: Option<ColorCamera>,
    size: DepthSize,
    interrupted: Arc<AtomicBool>,
}

impl ShotCamera {
    pub fn open(
        model: Model,
        size: DepthSize,
        brightness: FullFieldBrightness,
        with_color: bool,
        interrupted: Arc<AtomicBool>,
    ) -> Result<Self> {
        let mut camera = LaserCamera::open_depth(Arc::new(UsbScanners), model, size).context(
            "could not open Full-field HD video; `scanner formats` lists what is offered",
        )?;
        println!("Waiting for a frame. The first one can take 15 seconds.");
        wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, &interrupted)?;
        let open_color = || anyhow::Ok(ColorCamera::open(&UsbScanners, full_field(model)?)?);
        let color = with_color.then(open_color).transpose();
        let color = color.context("could not open the colour camera")?;
        camera.light_full_field(size, brightness)?;
        Ok(Self {
            camera,
            color,
            size,
            interrupted,
        })
    }

    /// The next frame of the small video, or a full shot.
    pub fn depth(&mut self) -> Result<RawFrame> {
        let (camera, interrupted) = (&mut self.camera, &self.interrupted);
        match self.size {
            DepthSize::Small => {
                wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, interrupted)
            }
            DepthSize::Full => repeat_unanswered(|| {
                camera.take_shot()?;
                wait_for_frame(|t| camera.next_frame(t), SHOT_TIMEOUT, interrupted)
            }),
        }
    }

    /// Takes a photo without the blue light, whose stripes would cover the
    /// colours. The scanner only takes one together with a full shot, whose
    /// depth is not used.
    pub fn photo(&mut self) -> Result<RawFrame> {
        let color = self.color.as_ref().context("the colour camera is closed")?;
        self.camera.set_light(false)?;
        let photo = repeat_unanswered(|| {
            color.skip_waiting_photos();
            self.camera.take_shot()?;
            wait_for_frame(|t| color.next_photo(t), SHOT_TIMEOUT, &self.interrupted)
        })?;
        self.camera.set_light(true)?;
        Ok(photo)
    }
}

/// Asks again when a shot gives no frame, as Revo Scan does (story H-01).
fn repeat_unanswered(mut shoot: impl FnMut() -> Result<RawFrame>) -> Result<RawFrame> {
    for _ in 0..SHOT_TRIES {
        match shoot() {
            Err(error) if is_stalled(&error) => println!("A shot got no answer"),
            result => return result,
        }
    }
    bail!("the scanner did not answer {SHOT_TRIES} shots; start again")
}

fn is_stalled(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(VideoError::Stalled(_)))
}

fn wait_for_frame(
    mut next: impl FnMut(Duration) -> Result<RawFrame, VideoError>,
    limit: Duration,
    interrupted: &AtomicBool,
) -> Result<RawFrame> {
    let start = Instant::now();
    loop {
        if interrupted.load(Ordering::Relaxed) {
            bail!("stopped with Ctrl+C");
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
        let go_on = AtomicBool::new(false);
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
        assert!(matches!(error.downcast_ref(), Some(VideoError::Stalled(t)) if *t == limit));
        let error = wait_for_frame(|_| Err(VideoError::Ended), limit, &go_on).unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(VideoError::Ended)));
    }

    #[test]
    fn repeats_only_unanswered_shots() {
        let mut calls = 0;
        let result = repeat_unanswered(|| {
            calls += 1;
            if calls < SHOT_TRIES {
                bail!(VideoError::Stalled(SHOT_TIMEOUT));
            }
            Ok(frame())
        });
        assert!(result.is_ok());

        for (error, tries) in [
            (VideoError::Stalled(SHOT_TIMEOUT), SHOT_TRIES),
            (VideoError::Ended, 1),
        ] {
            let mut error = Some(error);
            let mut calls = 0;
            let result = repeat_unanswered(|| {
                calls += 1;
                bail!(error.take().unwrap_or(VideoError::Stalled(SHOT_TIMEOUT)));
            });
            assert!(result.is_err());
            assert_eq!(calls, tries);
        }
    }

    #[test]
    fn stops_on_interrupt_without_reading_on() {
        let next = |_| panic!("no frame may be read");
        assert!(wait_for_frame(next, FRAME_TIMEOUT, &AtomicBool::new(true)).is_err());
    }
}
