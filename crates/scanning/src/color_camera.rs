//! Photos from the colour camera (story H-03).

use std::time::Duration;

use device::{ColorFrame, RawFrame, VideoCamera, VideoError, VideoStream, video_formats};

/// The running colour camera. Dropping it stops the video.
///
/// The scanner takes a photo with every 1600x1200 depth frame, and none
/// without one: no video arrived alone or with 800x600 depth (tested on
/// 2026-12-23).
pub struct ColorCamera(VideoStream);

impl ColorCamera {
    /// Open it after the depth video has started, as Revo Scan does.
    pub fn open() -> Result<Self, VideoError> {
        let format = video_formats(VideoCamera::Color)?
            .into_iter()
            .find(ColorFrame::is_format)
            .ok_or(VideoError::UnsupportedFormat)?;
        VideoStream::start(VideoCamera::Color, &format).map(Self)
    }

    pub fn next_photo(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.0.next_frame(timeout)
    }

    /// Forgets photos of earlier shots.
    pub fn skip_waiting_photos(&self) {
        while self.0.next_frame(Duration::ZERO).is_ok() {}
    }
}
