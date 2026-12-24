//! Real scanners for the rest of the app.

use std::time::Duration;

use device_api::{
    ConnectError, Model, RawFrame, Scanner, Scanners, Video, VideoCamera, VideoError, VideoFormat,
};

use crate::models::{connect_to, connected_model, default_model, recorded_model};
use crate::video::{VideoStream, video_formats};

/// The scanners connected by USB.
pub struct UsbScanners;

impl Scanners for UsbScanners {
    fn default_model(&self) -> Model {
        default_model()
    }

    fn recorded_model(&self, id: Option<&str>) -> Option<Model> {
        recorded_model(id)
    }

    fn connected_model(&self) -> Result<Model, ConnectError> {
        connected_model()
    }

    fn connect_to(&self, model: Model) -> Result<Box<dyn Scanner>, ConnectError> {
        connect_to(model)
    }

    fn video_formats(&self, camera: VideoCamera) -> Result<Vec<VideoFormat>, VideoError> {
        video_formats(camera)
    }

    fn start_video(
        &self,
        camera: VideoCamera,
        format: &VideoFormat,
    ) -> Result<Box<dyn Video>, VideoError> {
        Ok(Box::new(VideoStream::start(camera, format)?))
    }
}

impl Video for VideoStream {
    fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        VideoStream::next_frame(self, timeout)
    }
}
