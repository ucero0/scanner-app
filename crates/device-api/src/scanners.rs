//! How the app reaches scanners. Only the main program knows which
//! implementation it uses.

use std::time::Duration;

use crate::{ConnectError, Model, RawFrame, Scanner, VideoCamera, VideoError, VideoFormat};

/// Finds and connects scanners, and starts their video.
pub trait Scanners: Send + Sync {
    /// The model to assume while no scanner is connected.
    fn default_model(&self) -> Model;
    /// The model with this id, from a recording. Older recordings have none.
    fn recorded_model(&self, id: Option<&str>) -> Option<Model>;
    /// The model of the first connected scanner. Sends no command.
    fn connected_model(&self) -> Result<Model, ConnectError>;
    /// Opens the command channel of the first scanner of this model.
    fn connect_to(&self, model: Model) -> Result<Box<dyn Scanner>, ConnectError>;
    /// Lists the formats a camera offers, without starting its video.
    fn video_formats(&self, camera: VideoCamera) -> Result<Vec<VideoFormat>, VideoError>;
    /// **Opening the stereo camera can light the laser**, even without a
    /// command.
    fn start_video(
        &self,
        camera: VideoCamera,
        format: &VideoFormat,
    ) -> Result<Box<dyn Video>, VideoError>;
}

/// A running camera. **Dropping it must stop the camera**, which is the known
/// way to turn the laser off.
pub trait Video: Send {
    /// Waits for the next frame, up to `timeout`. With a timeout of zero it
    /// only returns a frame that is already waiting.
    fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError>;
}
