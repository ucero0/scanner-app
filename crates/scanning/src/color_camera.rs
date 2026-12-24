//! Photos from the colour camera (story H-03).

use std::time::Duration;

use device::{VideoStream, video_formats};
use device_api::{FullField, RawFrame, VideoError};

/// The running colour camera. Dropping it stops the video.
///
/// Known scanners only take a photo together with a [`device_api::DepthSize::Full`]
/// shot.
pub struct ColorCamera(VideoStream);

impl ColorCamera {
    /// Open it after the depth video has started.
    pub fn open(full_field: &dyn FullField) -> Result<Self, VideoError> {
        let camera = full_field.color_camera();
        let format = video_formats(camera)?
            .into_iter()
            .find(|format| full_field.is_photo_format(format))
            .ok_or(VideoError::UnsupportedFormat)?;
        VideoStream::start(camera, &format).map(Self)
    }

    pub fn next_photo(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.0.next_frame(timeout)
    }

    /// Forgets photos of earlier shots.
    pub fn skip_waiting_photos(&self) {
        while self.0.next_frame(Duration::ZERO).is_ok() {}
    }
}
